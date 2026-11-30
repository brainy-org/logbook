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
//!    the rows.
//! 4. The pages are read and the model answers from them, told how they
//!    were chosen ("12 meetings match; the latest 5").
//!
//! The conversation is the caller's: it sends the earlier turns with each
//! question. Why: docs/decisions/2026-11-30-questions-answered-by-logbook.md.

use anyhow::Result;
use futures_util::future::join_all;
use logbook_engine::answer::{self, Passage, Plan, Turn};
use logbook_engine::llm;
use logbook_engine::protocol::Field;
use serde::Serialize;
use tracing::{info, warn};

use crate::brainy::{Brainy, Collection, Hit};
use crate::finishing::HttpStatus;

/// Pages brainy's search is asked for.
const FOUND: u32 = 20;
/// Pages the search adds after the query's rows.
const ADDED: usize = 8;
/// The text of all the pages together: some 20 000 tokens, within the
/// context of small models. Shared fairly (`shares`): short pages whole,
/// the long ones cut to what is left.
const ALL_CHARS: usize = 80_000;
/// brainy's longest query.
const QUERY_CHARS: usize = 500;

/// A page the answer may cite, as `[n]`.
#[derive(Clone, Debug, Serialize)]
pub struct Source {
    pub n: usize,
    pub page_id: String,
    pub title: String,
    pub url: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Answer {
    pub markdown: String,
    pub sources: Vec<Source>,
}

/// A page to read for the question.
struct Candidate {
    page_id: String,
    title: String,
    url: String,
}

/// How many characters of each text fit in `budget`, in the texts' order:
/// as many as possible taken whole, the longest cut to equal shares of
/// what is left.
fn shares(lengths: &[usize], budget: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..lengths.len()).collect();
    order.sort_by_key(|&i| lengths[i]);
    let mut out = vec![0; lengths.len()];
    let mut left = budget;
    for (k, &i) in order.iter().enumerate() {
        let share = left / (order.len() - k);
        out[i] = lengths[i].min(share);
        left -= out[i];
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

/// The pages brainy's search finds for `words` under `parent`: searched
/// under it when it is a top-level page; else everywhere, and only the
/// rows of `collection` kept.
async fn search(
    brainy: &Brainy,
    parent: &str,
    collection: Option<&Collection>,
    words: &str,
) -> Result<Vec<Hit>> {
    let words: String = words.chars().take(QUERY_CHARS).collect();
    match brainy.search(&words, Some(parent), FOUND).await {
        Ok(found) => Ok(found.results),
        Err(e) if refused(&e) => {
            let Some(collection) = collection else {
                // Nothing to keep the search within: no search.
                return Ok(Vec::new());
            };
            let found = brainy.search(&words, None, 50).await?;
            Ok(found
                .results
                .into_iter()
                .filter(|h| {
                    h.row_of
                        .as_ref()
                        .is_some_and(|r| r.collection_id == collection.id)
                })
                .collect())
        }
        Err(e) => Err(e),
    }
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
) -> Result<Answer> {
    let today = chrono::Local::now()
        .format("%A %-d %B %Y (%Y-%m-%d)")
        .to_string();
    let collection = brainy.collection_of(parent).await?;
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut found = String::new();
    let words = match &collection {
        Some(collection) => {
            let fields = fields_of(collection);
            let plan = {
                let (options, today, fields) = (options.clone(), today.clone(), fields.clone());
                let question = question.to_string();
                let last: Vec<Turn> = earlier
                    .last()
                    .map(|t| Turn {
                        question: t.question.clone(),
                        answer: String::new(),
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
            info!(query = %plan.query, search = ?plan.search, "the question as a query");
            let rows = match brainy.query(&collection.id, &plan.query).await {
                Ok(rows) => rows,
                // A filter brainy does not take (an operator a field lacks):
                // the latest meetings, and the search.
                Err(e) if refused(&e) => {
                    warn!("the query was refused: {e:#}");
                    let fallback = answer::fallback(&fields, question);
                    brainy.query(&collection.id, &fallback.query).await?
                }
                Err(e) => return Err(e),
            };
            found = format!(
                "{} meetings match the question's query on the meetings' fields ({}); the pages \
                 are the first {} of them in its order",
                rows.total_rows,
                plan.query,
                rows.rows.len()
            );
            for row in rows.rows {
                candidates.push(Candidate {
                    title: row.title(collection),
                    page_id: row.page_id,
                    url: row.url,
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
        let hits = search(brainy, parent, collection.as_ref(), &words).await?;
        let room = if collection.is_some() {
            ADDED
        } else {
            FOUND as usize
        };
        let mut added = 0;
        for hit in hits {
            if added == room {
                break;
            }
            if hit.page_id == parent
                || collection.as_ref().is_some_and(|c| c.id == hit.page_id)
                || candidates.iter().any(|c| c.page_id == hit.page_id)
            {
                continue;
            }
            candidates.push(Candidate {
                page_id: hit.page_id,
                title: hit.title,
                url: hit.url,
            });
            added += 1;
        }
        if added > 0 {
            if !found.is_empty() {
                found.push_str("; ");
            }
            found.push_str(&format!(
                "{added} more pages found by searching the meetings' text for \"{words}\", by relevance"
            ));
        }
    }
    // Read together: one round trip, not thirty.
    let read = join_all(candidates.iter().map(|c| brainy.fetch_page(&c.page_id))).await;
    let mut pages = Vec::new();
    for (candidate, page) in candidates.into_iter().zip(read) {
        match page {
            Ok(text) => pages.push((candidate, without_header(&text).to_string())),
            Err(e) => warn!("brainy page {} not read: {e:#}", candidate.page_id),
        }
    }
    let lengths: Vec<usize> = pages.iter().map(|(_, t)| t.chars().count()).collect();
    let fit = shares(&lengths, ALL_CHARS);
    let mut passages = Vec::new();
    let mut sources = Vec::new();
    for ((candidate, text), (keep, length)) in pages.into_iter().zip(fit.into_iter().zip(lengths)) {
        let n = sources.len() + 1;
        passages.push(Passage {
            n,
            title: candidate.title.clone(),
            text: text.chars().take(keep).collect(),
            cut: keep < length,
        });
        sources.push(Source {
            n,
            page_id: candidate.page_id,
            title: candidate.title,
            url: candidate.url,
        });
    }
    let question = question.to_string();
    let markdown = tokio::task::spawn_blocking(move || {
        answer::write(
            &llm::agent(&options),
            &options,
            &today,
            &earlier,
            &question,
            &found,
            &passages,
        )
    })
    .await??;
    // Only the pages it cites: the others were read and not used.
    let cited: Vec<Source> = sources
        .into_iter()
        .filter(|s| markdown.contains(&format!("[{}]", s.n)))
        .collect();
    Ok(Answer {
        markdown,
        sources: cited,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_pages_whole_long_ones_share_the_rest() {
        assert_eq!(
            shares(&[100, 50_000, 2_000, 50_000], 10_000),
            vec![100, 3_950, 2_000, 3_950]
        );
        assert_eq!(shares(&[10, 20], 1_000), vec![10, 20]);
        assert_eq!(shares(&[], 1_000), Vec::<usize>::new());
    }

    #[test]
    fn the_header_of_fetch_page_goes() {
        let page = "---\npage_id: x\nurl: y\n---\n\n# Title\n\ntext\n";
        assert_eq!(without_header(page), "# Title\n\ntext");
        assert_eq!(without_header("# Title"), "# Title");
    }
}
