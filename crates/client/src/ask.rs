//! A question about past meetings, answered by the person's own language
//! model (engine answer.rs), never brainy's. brainy only finds the
//! meetings, under the meetings' page of the settings and nowhere else:
//!
//! 1. The model makes the question a query on the meetings' collection
//!    (`answer::plan`): filters on its fields (project, date, people…), an
//!    order, how many rows, and the words to search their text for.
//! 2. brainy runs the query (`query_collection`): on fields, in its
//!    database, so the last meeting on a subject is found among ten
//!    thousand as among ten.
//! 3. When the plan has words, brainy's search (by words and meaning)
//!    adds the meetings whose fields do not name the subject: a few, after
//!    the rows. A meeting's transcript page it finds (a sub-page of its
//!    row, `brainy::TRANSCRIPT_OF`) adds the passage around the words found
//!    to its meeting's page, never the whole transcript: what the report
//!    left out is read where it was said.
//! 4. The pages are read and the model answers from them, told how they
//!    were chosen ("12 meetings match; the latest 5"). Too many for one
//!    request (a question over a year of meetings), they are read in
//!    groups first: the model takes notes of each group for the question,
//!    citing the pages, and answers from the notes (`answer::notes`).
//!    The time it takes grows with the meetings the question needs, never
//!    with all of them.
//!
//! The conversation is the caller's: it sends the earlier turns with each
//! question. Why: docs/decisions/2026-11-30-questions-answered-by-logbook.md.

use std::sync::Arc;

use anyhow::{Result, bail};
use futures_util::StreamExt;
use logbook_engine::answer::{self, Material, Passage, Plan, Turn};
use logbook_engine::llm;
use logbook_engine::protocol::Field;
use serde::Serialize;
use tracing::{info, warn};

use crate::brainy::{self, Brainy, Collection, Hit, Row, Rows};
use crate::finishing::HttpStatus;

/// Pages brainy's search is asked for.
const FOUND: u32 = 20;
/// Pages the search adds after the query's rows.
const ADDED: usize = 8;
/// The text read in one request to the model, pages or notes: some 20 000
/// tokens, within the context of small models. More is read in groups.
const ONE_REQUEST: usize = 80_000;
/// The longest page given to the model: a report of hours is some
/// 10 000 characters; a longer page is cut, and marked so.
const PAGE_CHARS: usize = 30_000;
/// Pages read from brainy at once.
const READ_AT_ONCE: usize = 8;
/// Requests to the model at once, for the notes of the groups: a CLI is a
/// process each, an API has a rate.
const NOTES_AT_ONCE: usize = 3;
/// brainy's longest query.
const QUERY_CHARS: usize = 500;
/// The passage of a transcript given with its meeting's page: some
/// minutes of talk around the words the search found.
const EXCERPT_CHARS: usize = 6_000;

/// A page the answer may cite, as `[n]`.
#[derive(Clone, Debug, Serialize)]
pub struct Source {
    pub n: usize,
    pub page_id: String,
    pub title: String,
    pub url: String,
    /// The meeting's date, from the collection's date field: none for a
    /// page the search found.
    pub date: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Answer {
    pub markdown: String,
    pub sources: Vec<Source>,
    /// What was looked at, for the person: "8 meetings where Progetto is
    /// BCservice, newest first: 3 read". A wrong filter shows here.
    pub looked: String,
    /// The query it was answered from, sent back with the next question
    /// (`Turn::query`): a follow-up keeps it.
    pub query: Option<serde_json::Value>,
}

/// A page to read for the question.
struct Candidate {
    page_id: String,
    title: String,
    url: String,
    date: Option<String>,
    /// The words around the search's best match in it: where a
    /// transcript's passage is taken. Empty for a row of the query.
    snippet: String,
}

/// A query in words: "8 meetings where Progetto is BCservice, by Data,
/// newest first: 3 read".
fn describe(query: &serde_json::Value, total: usize, read: usize) -> String {
    let text = |v: &serde_json::Value, key: &str| {
        v.get(key)
            .map(|x| x.as_str().map_or_else(|| x.to_string(), String::from))
            .unwrap_or_default()
    };
    let filters: Vec<String> = query["filters"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|f| {
            let value = text(f, "value");
            let operator = text(f, "operator").replace('_', " ");
            format!("{} {operator} {value}", text(f, "property"))
                .trim()
                .to_string()
        })
        .collect();
    let joint = if query["match"] == "any" {
        " or "
    } else {
        " and "
    };
    let meetings = if total == 1 { "meeting" } else { "meetings" };
    let mut out = if filters.is_empty() {
        format!("{total} {meetings}")
    } else {
        format!("{total} {meetings} where {}", filters.join(joint))
    };
    if let Some(sort) = query["sort"].as_array().and_then(|s| s.first()) {
        let order = if sort["direction"] == "ascending" {
            "oldest first"
        } else {
            "newest first"
        };
        out.push_str(&format!(", by {}, {order}", text(sort, "property")));
    }
    out.push_str(&format!(": {read} read"));
    out
}

/// Where an answer is, for a page that shows it: it may take minutes.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "step", rename_all = "camelCase")]
pub enum Progress {
    /// The question made a query.
    Planning,
    /// The meetings found, read from brainy.
    Reading { done: usize, total: usize },
    /// Too many for one request: notes taken of them in groups.
    Notes { done: usize, total: usize },
    /// The answer being written.
    Answering,
}

/// `items` (their lengths in characters) in consecutive groups of at most
/// `max` characters each; one longer than `max` alone.
fn groups(lengths: &[usize], max: usize) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let (mut start, mut size) = (0, 0);
    for (i, &n) in lengths.iter().enumerate() {
        if i > start && size + n > max {
            out.push(start..i);
            start = i;
            size = 0;
        }
        size += n;
    }
    if start < lengths.len() {
        out.push(start..lengths.len());
    }
    out
}

/// The page without the header `fetch_page` puts above it (its id,
/// address, workspace and parent between `---` lines): characters the
/// model has no use for.
fn without_header(page: &str) -> &str {
    page.strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
        .map_or(page, |(_, body)| body)
        .trim()
}

/// The collection's fields as the plan takes them.
fn fields_of(collection: &Collection) -> Vec<Field> {
    collection
        .properties
        .iter()
        .map(|p| Field {
            name: p.name.clone(),
            kind: p.kind.clone(),
            options: p.options.clone(),
        })
        .collect()
}

/// brainy answered 400: a request it refuses as it is.
fn refused(e: &anyhow::Error) -> bool {
    e.downcast_ref::<HttpStatus>()
        .is_some_and(|h| h.status == 400)
}

/// The pages brainy's search finds for `words` under `parent`, and
/// whether every one is under it: searched under it when it is a
/// top-level page; else everywhere, and only the rows of `collections`
/// kept, and the pages titled as transcripts (whose meeting must then be
/// among the rows read: `transcript_of`).
async fn search(
    brainy: &Brainy,
    parent: &str,
    collections: &[Collection],
    words: &str,
) -> Result<(Vec<Hit>, bool)> {
    let words: String = words.chars().take(QUERY_CHARS).collect();
    match brainy.search(&words, Some(parent), FOUND).await {
        Ok(found) => Ok((found.results, true)),
        Err(e) if refused(&e) => {
            if collections.is_empty() {
                // Nothing to keep the search within: no search.
                return Ok((Vec::new(), false));
            }
            let found = brainy.search(&words, None, 50).await?;
            let transcript = brainy::transcript_title("");
            Ok((
                found
                    .results
                    .into_iter()
                    .filter(|h| match &h.row_of {
                        Some(r) => collections.iter().any(|c| c.id == r.collection_id),
                        None => h.title.starts_with(&transcript),
                    })
                    .collect(),
                false,
            ))
        }
        Err(e) => Err(e),
    }
}

/// The meeting's page whose transcript `page` (as `fetch_page` gives it,
/// with its header) is: its parent, when its first line after its title
/// is `TRANSCRIPT_OF` and a link to that parent (meeting.rs,
/// `transcript_markdown`).
fn transcript_of(page: &str) -> Option<String> {
    let (header, _) = page.strip_prefix("---\n")?.split_once("\n---\n")?;
    let parent = header
        .lines()
        .find_map(|l| l.strip_prefix("parent: block "))?
        .trim();
    let first = without_header(page)
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with("# "))?;
    (first.starts_with(brainy::TRANSCRIPT_OF) && first.contains(&format!("]({parent})")))
        .then(|| parent.to_string())
}

/// A value of `fetch_page`'s header (`url`).
fn header_value<'a>(page: &'a str, key: &str) -> Option<&'a str> {
    let (header, _) = page.strip_prefix("---\n")?.split_once("\n---\n")?;
    header
        .lines()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix(": "))
        .map(str::trim)
}

/// The words of `text` a passage is matched by: lowercase, of three
/// letters or more.
fn words_of(text: &str) -> std::collections::HashSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .map(str::to_lowercase)
        .collect()
}

/// A turn's heading line, "**Luca** · 12:04".
fn is_turn(paragraph: &str) -> bool {
    paragraph.starts_with("**") && paragraph.contains("** · ")
}

/// The passage of `transcript` (a transcript page's text) around the
/// phrase sharing most words with `snippet`, the search's best match in
/// it: phrases taken on both sides up to `EXCERPT_CHARS`, with the
/// heading of the turn it starts in. The transcript's beginning when no
/// phrase shares a word.
fn excerpt(transcript: &str, snippet: &str) -> String {
    // The turns, after the header's rule.
    let body = transcript
        .split_once("\n---\n")
        .map_or(transcript, |(_, b)| b);
    let paragraphs: Vec<&str> = body
        .split("\n\n")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    if paragraphs.is_empty() {
        return String::new();
    }
    let wanted = words_of(snippet);
    let best = paragraphs
        .iter()
        .enumerate()
        .filter(|(_, p)| !is_turn(p))
        .map(|(i, p)| (i, words_of(p).intersection(&wanted).count()))
        .fold(
            (0, 0),
            |best, (i, n)| if n > best.1 { (i, n) } else { best },
        );
    let (mut lo, mut hi) = (best.0, best.0 + 1);
    let mut size = paragraphs[best.0].len();
    loop {
        // Each with the blank line that parts it from the next.
        let before = lo.checked_sub(1).map(|i| paragraphs[i].len() + 2);
        let after = paragraphs.get(hi).map(|p| p.len() + 2);
        let grew = match (before, after) {
            (Some(b), Some(a)) if a <= b && size + a <= EXCERPT_CHARS => {
                hi += 1;
                size += a;
                true
            }
            (Some(b), _) if size + b <= EXCERPT_CHARS => {
                lo -= 1;
                size += b;
                true
            }
            (_, Some(a)) if size + a <= EXCERPT_CHARS => {
                hi += 1;
                size += a;
                true
            }
            _ => false,
        };
        if !grew {
            break;
        }
    }
    let mut out = Vec::new();
    if lo > 0 {
        out.push("…".to_string());
        if !is_turn(paragraphs[lo])
            && let Some(turn) = paragraphs[..lo].iter().rev().find(|p| is_turn(p))
        {
            out.push(turn.to_string());
        }
    }
    out.extend(paragraphs[lo..hi].iter().map(|p| p.to_string()));
    if hi < paragraphs.len() {
        out.push("…".to_string());
    }
    // One phrase longer than the room: its beginning.
    out.join("\n\n").chars().take(EXCERPT_CHARS * 2).collect()
}

/// Two values of a row's property in the query's order: numbers as
/// numbers, the rest (dates as `YYYY-MM-DD`) as text; a row without one
/// after those with it, whichever the direction.
fn by_value(
    a: Option<&serde_json::Value>,
    b: Option<&serde_json::Value>,
    descending: bool,
) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    fn present(v: Option<&serde_json::Value>) -> Option<&serde_json::Value> {
        v.filter(|v| !v.is_null() && v.as_str() != Some(""))
    }
    let (a, b) = match (present(a), present(b)) {
        (Some(a), Some(b)) => (a, b),
        (Some(_), None) => return Ordering::Less,
        (None, Some(_)) => return Ordering::Greater,
        (None, None) => return Ordering::Equal,
    };
    let order = match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => x.total_cmp(&y),
        _ => {
            let text =
                |v: &serde_json::Value| v.as_str().map_or_else(|| v.to_string(), String::from);
            text(a).cmp(&text(b))
        }
    };
    if descending { order.reverse() } else { order }
}

/// The rows of every year's collection as one query's: in its order
/// (each year's are in order already, the newest year first), its limit
/// kept; and how many match in all.
fn merged<'a>(
    query: &serde_json::Value,
    found: Vec<(Rows, &'a Collection)>,
) -> (usize, Vec<(Row, &'a Collection)>) {
    let total = found.iter().map(|(r, _)| r.total_rows).sum();
    let mut rows: Vec<(Row, &Collection)> = found
        .into_iter()
        .flat_map(|(r, c)| r.rows.into_iter().map(move |row| (row, c)))
        .collect();
    let sort: Vec<(String, bool)> = query["sort"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            Some((
                s["property"].as_str()?.to_string(),
                s["direction"] == "descending",
            ))
        })
        .collect();
    if !sort.is_empty() {
        rows.sort_by(|(a, _), (b, _)| {
            sort.iter()
                .map(|(p, d)| by_value(a.properties.get(p), b.properties.get(p), *d))
                .find(|o| o.is_ne())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    if let Some(limit) = query["limit"].as_u64() {
        rows.truncate(limit as usize);
    }
    (total, rows)
}

/// `query` run on every collection: none refused, or the error.
async fn query_all<'a>(
    brainy: &Brainy,
    collections: &'a [Collection],
    query: &serde_json::Value,
) -> Result<Vec<(Rows, &'a Collection)>> {
    let mut found = Vec::new();
    for collection in collections {
        found.push((brainy.query(&collection.id, query).await?, collection));
    }
    Ok(found)
}

/// `question`, asked after the `earlier` turns, answered by the model at
/// `options` from the meetings under `parent` (a page id: the settings'
/// meetings page, or their collection).
pub async fn ask(
    brainy: &Brainy,
    parent: &str,
    options: llm::Options,
    earlier: Vec<Turn>,
    question: &str,
    progress: &(dyn Fn(Progress) + Sync),
) -> Result<Answer> {
    progress(Progress::Planning);
    let today = chrono::Local::now()
        .format("%A %-d %B %Y (%Y-%m-%d)")
        .to_string();
    // Each year's collection, the newest first: the plan is made on its
    // fields, which the ones after it were copied from.
    let collections = brainy.meeting_collections(parent).await?;
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut found = String::new();
    let mut looked = Vec::new();
    let mut used = None;
    // Whether the search kept to the meetings' page: a transcript found
    // there brings its meeting along.
    let mut scoped = false;
    let words = match collections.first() {
        Some(newest) => {
            let fields = fields_of(newest);
            let plan = {
                let (options, today, fields) = (options.clone(), today.clone(), fields.clone());
                let question = question.to_string();
                let last: Vec<Turn> = earlier
                    .last()
                    .map(|t| Turn {
                        question: t.question.clone(),
                        answer: String::new(),
                        query: t.query.clone(),
                    })
                    .into_iter()
                    .collect();
                tokio::task::spawn_blocking(move || {
                    answer::plan(
                        &llm::agent(&options),
                        &options,
                        &today,
                        &fields,
                        &last,
                        &question,
                    )
                })
                .await?
            };
            let plan = plan.unwrap_or_else(|e| {
                warn!("the question was not made a query: {e:#}");
                answer::fallback(&fields, question)
            });
            info!(query = %plan.query, search = ?plan.search, years = collections.len(), "the question as a query");
            let (rows, query) = match query_all(brainy, &collections, &plan.query).await {
                Ok(rows) => (rows, plan.query.clone()),
                // A filter brainy does not take (an operator a field lacks,
                // a field an older year lacks): the latest meetings, and the
                // search.
                Err(e) if refused(&e) => {
                    warn!("the query was refused: {e:#}");
                    let fallback = answer::fallback(&fields, question);
                    let rows = query_all(brainy, &collections, &fallback.query).await?;
                    (rows, fallback.query)
                }
                Err(e) => return Err(e),
            };
            let (total, rows) = merged(&query, rows);
            looked.push(describe(&query, total, rows.len()));
            found = format!(
                "{total} meetings match the question's query on the meetings' fields ({}); the \
                 pages are the first {} of them in its order",
                query,
                rows.len()
            );
            used = Some(query);
            for (row, collection) in rows {
                let date = collection.date().map(|d| d.name.clone());
                candidates.push(Candidate {
                    title: row.title(collection),
                    date: date
                        .as_ref()
                        .and_then(|d| row.properties.get(d))
                        .and_then(|v| v.as_str())
                        .filter(|d| !d.is_empty())
                        .map(String::from),
                    page_id: row.page_id,
                    url: row.url,
                    snippet: String::new(),
                });
            }
            let Plan { search, .. } = plan;
            search
        }
        None => {
            // No collection (meetings written before there was one): the
            // question's words, with the one before it for a follow-up.
            let mut words = question.trim().to_string();
            if let Some(last) = earlier.last() {
                words = format!("{words} {}", last.question.trim());
            }
            Some(words)
        }
    };
    if let Some(words) = words {
        let (hits, within) = search(brainy, parent, &collections, &words).await?;
        scoped = within;
        let room = if collections.is_empty() {
            FOUND as usize
        } else {
            ADDED
        };
        let mut added = 0;
        for hit in hits {
            if added == room {
                break;
            }
            if hit.page_id == parent
                || collections.iter().any(|c| c.id == hit.page_id)
                || candidates.iter().any(|c| c.page_id == hit.page_id)
            {
                continue;
            }
            candidates.push(Candidate {
                page_id: hit.page_id,
                title: hit.title,
                url: hit.url,
                date: None,
                snippet: hit.snippet,
            });
            added += 1;
        }
        if added > 0 {
            looked.push(format!(
                "{added} found by searching \u{201c}{words}\u{201d}"
            ));
            if !found.is_empty() {
                found.push_str("; ");
            }
            found.push_str(&format!(
                "{added} more pages found by searching the meetings' text for \"{words}\", by relevance"
            ));
        }
    }
    // Read a few at a time, in order: brainy's limit is per person.
    let total = candidates.len();
    let ids: Vec<String> = candidates.iter().map(|c| c.page_id.clone()).collect();
    progress(Progress::Reading { done: 0, total });
    let mut read = futures_util::stream::iter(
        ids.into_iter()
            .map(|id| async move { brainy.fetch_page(&id).await }),
    )
    .buffered(READ_AT_ONCE);
    let mut pages = Vec::new();
    // A transcript's passage, by its meeting's page.
    let mut excerpts: Vec<(String, String)> = Vec::new();
    let mut done = 0;
    let mut candidates = candidates.into_iter();
    while let Some(page) = read.next().await {
        let candidate = candidates.next().expect("one page per candidate");
        done += 1;
        progress(Progress::Reading { done, total });
        match page {
            Ok(text) => match transcript_of(&text) {
                Some(meeting) => {
                    excerpts.push((meeting, excerpt(without_header(&text), &candidate.snippet)))
                }
                None => pages.push((candidate, without_header(&text).to_string())),
            },
            Err(e) => warn!("brainy page {} not read: {e:#}", candidate.page_id),
        }
    }
    drop(read);
    // A transcript whose meeting was not read: its meeting is, when the
    // search kept to the meetings' page; else it may be anyone's.
    for (meeting, _) in &excerpts {
        if !scoped || pages.iter().any(|(c, _)| c.page_id == *meeting) {
            continue;
        }
        match brainy.fetch_page(meeting).await {
            Ok(text) => {
                let body = without_header(&text).to_string();
                pages.push((
                    Candidate {
                        page_id: meeting.clone(),
                        title: body
                            .lines()
                            .find_map(|l| l.strip_prefix("# "))
                            .unwrap_or("Meeting")
                            .to_string(),
                        url: header_value(&text, "url").unwrap_or_default().to_string(),
                        date: None,
                        snippet: String::new(),
                    },
                    body,
                ));
            }
            Err(e) => warn!("brainy page {meeting} not read: {e:#}"),
        }
    }
    let mut passages = Vec::new();
    let mut sources = Vec::new();
    let mut excerpted = 0;
    for (candidate, text) in pages {
        let n = sources.len() + 1;
        let cut = text.chars().count() > PAGE_CHARS;
        let transcript = excerpts
            .iter()
            .find(|(meeting, _)| *meeting == candidate.page_id)
            .map(|(_, e)| e.clone())
            .filter(|e| !e.is_empty());
        excerpted += usize::from(transcript.is_some());
        passages.push(Passage {
            n,
            title: candidate.title.clone(),
            text: text.chars().take(PAGE_CHARS).collect(),
            cut,
            transcript,
        });
        sources.push(Source {
            n,
            page_id: candidate.page_id,
            title: candidate.title,
            url: candidate.url,
            date: candidate.date,
        });
    }
    if excerpted > 0 {
        looked.push(format!("{excerpted} with a passage of their transcript"));
        found.push_str(&format!(
            "; {excerpted} of the pages come with a passage of their meeting's transcript, \
             where the search found its words"
        ));
    }
    let lengths: Vec<usize> = passages
        .iter()
        .map(|p| {
            p.text.chars().count() + p.transcript.as_ref().map_or(0, |t| t.chars().count()) + 80
        })
        .collect();
    let options = Arc::new(options);
    let today = Arc::new(today);
    let question = question.to_string();
    let markdown = if lengths.iter().sum::<usize>() <= ONE_REQUEST {
        progress(Progress::Answering);
        let options = options.clone();
        tokio::task::spawn_blocking(move || {
            answer::write(
                &llm::agent(&options),
                &options,
                &today,
                &earlier,
                &question,
                &found,
                Material::Pages(&passages),
            )
        })
        .await??
    } else {
        // Notes of the pages in groups, then of the notes while they are
        // still too long for one request.
        let parts: Vec<Vec<Passage>> = {
            let mut passages = passages.into_iter();
            groups(&lengths, ONE_REQUEST)
                .into_iter()
                .map(|r| passages.by_ref().take(r.len()).collect())
                .collect()
        };
        found.push_str(&format!(
            "; they were too many for one request: read in {} groups, the answer is written \
             from the notes taken of each",
            parts.len()
        ));
        let mut notes = take_notes(&options, &today, &question, parts, progress).await?;
        while notes.iter().map(String::len).sum::<usize>() > ONE_REQUEST {
            let before: usize = notes.iter().map(String::len).sum();
            let lengths: Vec<usize> = notes.iter().map(|n| n.chars().count()).collect();
            let mut all = notes.into_iter();
            let parts: Vec<Vec<String>> = groups(&lengths, ONE_REQUEST)
                .into_iter()
                .map(|r| all.by_ref().take(r.len()).collect())
                .collect();
            notes = take_notes(&options, &today, &question, parts, progress).await?;
            if notes.iter().map(String::len).sum::<usize>() >= before {
                bail!("the notes of the meetings are no shorter than what they were taken from");
            }
        }
        progress(Progress::Answering);
        let options = options.clone();
        tokio::task::spawn_blocking(move || {
            answer::write(
                &llm::agent(&options),
                &options,
                &today,
                &earlier,
                &question,
                &found,
                Material::Notes(&notes),
            )
        })
        .await??
    };
    // Only the pages it cites: the others were read and not used.
    let cited: Vec<Source> = sources
        .into_iter()
        .filter(|s| markdown.contains(&format!("[{}]", s.n)))
        .collect();
    Ok(Answer {
        markdown,
        sources: cited,
        looked: looked.join("; "),
        query: used,
    })
}

/// A group to take notes of: pages, or notes of pages.
trait Part: Send + 'static {
    fn material(&self) -> Material<'_>;
}

impl Part for Vec<Passage> {
    fn material(&self) -> Material<'_> {
        Material::Pages(self)
    }
}

impl Part for Vec<String> {
    fn material(&self) -> Material<'_> {
        Material::Notes(self)
    }
}

/// The notes of each part for `question`, in the parts' order, a few
/// requests at once; parts that bear on nothing give none.
async fn take_notes<P: Part>(
    options: &Arc<llm::Options>,
    today: &Arc<String>,
    question: &str,
    parts: Vec<P>,
    progress: &(dyn Fn(Progress) + Sync),
) -> Result<Vec<String>> {
    let total = parts.len();
    progress(Progress::Notes { done: 0, total });
    let mut taken = futures_util::stream::iter(parts.into_iter().map(|part| {
        let (options, today, question) = (options.clone(), today.clone(), question.to_string());
        tokio::task::spawn_blocking(move || {
            answer::notes(
                &llm::agent(&options),
                &options,
                &today,
                &question,
                part.material(),
            )
        })
    }))
    .buffered(NOTES_AT_ONCE);
    let mut notes = Vec::new();
    let mut done = 0;
    while let Some(note) = taken.next().await {
        done += 1;
        progress(Progress::Notes { done, total });
        let note = note??;
        if !note.is_empty() {
            notes.push(note);
        }
    }
    Ok(notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transcript_is_known_by_its_link_to_its_parent() {
        let page = "---\npage_id: t\nurl: https://b/t\nparent: block m1\n---\n\n\
                    # Transcript: Weekly\n\nTranscript of [Weekly](m1)\n\nRecorded …";
        assert_eq!(transcript_of(page).as_deref(), Some("m1"));
        assert_eq!(header_value(page, "url"), Some("https://b/t"));
        // A link to another page than its parent, or a row: not one.
        let other = page.replace("(m1)", "(m2)");
        assert_eq!(transcript_of(&other), None);
        let row = page.replace("parent: block m1", "parent: collection c");
        assert_eq!(transcript_of(&row), None);
    }

    #[test]
    fn a_transcript_s_passage_is_around_the_words_found() {
        let mut transcript = String::from("Transcript of [W](m)\n\nRecorded …\n\n---\n\n");
        for turn in 0..400 {
            transcript.push_str(&format!("**Speaker {}** · 00:{turn:02}\n\n", turn % 2 + 1));
            transcript.push_str(&format!("phrase number {turn} of the meeting\n\n"));
            if turn == 200 {
                transcript.push_str("the budget is forty thousand euros\n\n");
            }
        }
        let passage = excerpt(&transcript, "budget is forty thousand");
        assert!(
            passage.contains("the budget is forty thousand euros"),
            "{passage}"
        );
        assert!(passage.starts_with("…\n\n**Speaker"), "{passage}");
        assert!(passage.ends_with('…'), "{passage}");
        assert!(passage.len() <= EXCERPT_CHARS + 100, "{}", passage.len());
        assert!(!passage.contains("Recorded"));
        // No word in common: its beginning.
        let start = excerpt(&transcript, "zzz");
        assert!(start.starts_with("**Speaker 1** · 00:00"), "{start}");
    }

    fn rows(dates: &[&str]) -> Rows {
        Rows {
            total_rows: dates.len() + 10,
            rows: dates
                .iter()
                .map(|d| Row {
                    page_id: d.to_string(),
                    url: String::new(),
                    properties: serde_json::json!({ "Data": d })
                        .as_object()
                        .unwrap()
                        .clone(),
                })
                .collect(),
        }
    }

    #[test]
    fn the_years_rows_are_one_query_s() {
        let (newer, older) = (
            Collection {
                id: "2027".into(),
                properties: Vec::new(),
            },
            Collection {
                id: "2026".into(),
                properties: Vec::new(),
            },
        );
        let query = serde_json::json!({
            "sort": [{"property": "Data", "direction": "descending"}],
            "limit": 3,
        });
        let (total, merged) = merged(
            &query,
            vec![
                (rows(&["2027-01-04", ""]), &newer),
                (rows(&["2026-12-30", "2026-12-01"]), &older),
            ],
        );
        assert_eq!(total, 24);
        let order: Vec<(&str, &str)> = merged
            .iter()
            .map(|(r, c)| (r.page_id.as_str(), c.id.as_str()))
            .collect();
        // Undated last, whichever the direction; the limit kept.
        assert_eq!(
            order,
            [
                ("2027-01-04", "2027"),
                ("2026-12-30", "2026"),
                ("2026-12-01", "2026")
            ]
        );
    }

    #[test]
    fn pages_are_grouped_in_order_within_the_limit() {
        assert_eq!(
            groups(&[40, 30, 50, 10, 200, 5], 100),
            vec![0..2, 2..4, 4..5, 5..6]
        );
        assert_eq!(groups(&[10, 20], 100), vec![0..2]);
        assert!(groups(&[], 100).is_empty());
    }

    #[test]
    fn a_query_is_described_in_words() {
        let query = serde_json::json!({
            "filters": [{"property": "Progetto", "operator": "is", "value": "BCservice"}],
            "match": "all",
            "sort": [{"property": "Data", "direction": "descending"}],
            "limit": 3,
        });
        assert_eq!(
            describe(&query, 8, 3),
            "8 meetings where Progetto is BCservice, by Data, newest first: 3 read"
        );
        let all = serde_json::json!({"filters": [], "sort": []});
        assert_eq!(describe(&all, 1, 1), "1 meeting: 1 read");
    }

    #[test]
    fn the_header_of_fetch_page_goes() {
        let page = "---\npage_id: x\nurl: y\n---\n\n# Title\n\ntext\n";
        assert_eq!(without_header(page), "# Title\n\ntext");
        assert_eq!(without_header("# Title"), "# Title");
    }
}
