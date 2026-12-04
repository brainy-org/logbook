//! A question about past meetings, in two steps, both by the person's own
//! language model (llm.rs: an OpenAI-compatible endpoint or a CLI), never
//! brainy's (client ask.rs drives them):
//!
//! - `plan`: the question made a query on the meetings' collection (its
//!   fields: date, project, people…), filters and an order, and the words
//!   to search their text for. A query on fields finds the last meeting on
//!   a subject among ten thousand as among ten; a search ranked by
//!   relevance does not know which is the latest.
//! - `write`: the answer, from the pages the query and the search found,
//!   numbered: it cites them by number, so the person can open what it
//!   comes from. Pages too many for one request (a question over a year
//!   of meetings) are read in groups first (`notes`): the model takes
//!   down, from each group, what bears on the question, citing the pages,
//!   and the answer is written from the notes; notes still too long are
//!   taken again the same way, as a long meeting's report is.

use anyhow::{Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::llm::{self, Options};
use crate::protocol::Field;
use crate::report::clean;

/// The most rows a query reads: a question over a year of meetings on a
/// subject is a few hundred at most; past this the answer says it covers
/// only these.
pub const MAX_ROWS: u32 = 200;
/// The rows read when the plan says none.
const ROWS: u32 = 10;

/// The longest text of the earlier answers sent with a question, each.
const EARLIER_ANSWER: usize = 2_000;
/// The earlier turns of the conversation sent with a question, the latest.
pub const EARLIER_TURNS: usize = 6;

const INSTRUCTIONS: &str = "\
You answer questions about the person's past meetings, as their assistant, from the pages \
given to you: meeting reports (summary, notes, decisions, action items, details) and perhaps \
other pages of their workspace. Each page has a number.

Rules:
- Answer in the language of the question, whatever the language of these instructions or \
of the pages.
- Use only what the pages say: never invent names, dates, numbers, decisions or tasks. When \
the pages do not answer the question, say so in one sentence, and say what they do say that \
comes close, if anything.
- Do not trust the pages' order to be by date. A meeting's date is in its \
title, in a date field (Data, Date) or in its first line (\"Recorded 2026-11-25 10:00\"). A \
meeting's subject may be only in a field (Progetto, Project, Tipo) or in its text, not in its \
title. For the last or the next meeting on a subject, look at every page on that subject and \
compare their dates before answering.
- A page marked cut=\"yes\" is only its beginning.
- A meeting's page may end with a passage of its transcript, word for word as it was said, \
turn by turn (<transcript>): use it for what the report leaves out (a number, a name, who said \
what), and cite it by its page's number. It is only part of the meeting.
- Never say how many pages or meetings you were given or how they were found: the person \
sees it under the answer. Only when the question asks about all of something (every \
decision, everything on a subject) and the pages are only some of the meetings that match, \
say in a few words that the answer covers those.
- You see only these pages and cannot search: never say you checked, searched or looked \
again. Asked to look better, answer from these pages, found again for the new question, \
and say what they show.
- After each fact, cite the page it comes from by its number in square brackets, [2]; \
several as [1][3].
- When meetings disagree, the latest one wins: say so, with both dates.
- Questions about what is still to do are about the action items and open questions of the \
latest meetings on that subject; give who owns each one and when it is due when the pages say.
- Be brief and direct: the answer first, then the details that support it. Markdown: short \
paragraphs or a list, no headings, no preamble, no closing remark.";

const PLAN_INSTRUCTIONS: &str = "\
You turn a question about the person's past meetings into a query on their table of meetings \
(one row per meeting, with the fields listed) and into the words to search the meetings' text \
for. Answer with one JSON object only:

{\"filters\": [{\"property\": \"<field>\", \"operator\": \"<operator>\", \"value\": <value>}], \
\"match\": \"all\" or \"any\", \"sort\": [{\"property\": \"<field>\", \"direction\": \
\"ascending\" or \"descending\"}], \"limit\": <rows to read, 1 to 200>, \"search\": \"<words>\" or null}

Operators: text: contains, does_not_contain, is; number: eq, gt, lt, gte, lte; select: is, \
is_not; multi_select: contains; date: on_or_after, on_or_before, after, before, is (a value \
\"YYYY-MM-DD\"); checkbox: is (true or false); any field: is_empty, is_not_empty (no value).

Rules:
- Filter only on what the question asks to tell apart. Words that just mean a meeting (call, \
meeting, riunione, incontro, sessione, chiamata) are not a filter, even when a field has a \
matching option (\"Call\"): \"the last call with X\" is the last meeting with X. Filter on a \
meeting's type only when the question opposes types (\"only the dailies\", \"the 1:1s\"). \
Every filter that is not the question's subject, period or people drops meetings unseen.
- A subject that is one of a select's or multi-select's options: filter on that field with the \
option written exactly as listed (\"bcservice\" asked, \"BCservice\" listed: \"BCservice\").
- The last, latest, next or most recent meeting on something, or what is left to do: sort by \
the date field, descending, and read 3 to 5 rows.
- A period (\"in October\", \"last week\", \"since the 10th\"): filters on the date field, \
from today's date.
- Everything about a subject over a period (\"all the decisions on X this year\", \"how did X \
go\"): every row that matches, up to 200, sorted by date. Each row read costs time: read no \
more than the question needs.
- `match` applies to every filter. Never put two alternative subjects with \"all\".
- `search`: the subject's own words (names, terms), never the whole question: it finds \
meetings whose fields do not name the subject, and the passages of the meetings' transcripts \
that say it, for what their reports leave out. Give it whenever the question asks about \
something said (a figure, a name, a detail, who said what). Null only when the filters find \
the meetings for sure and the question is about them as a whole.
- No filter fits (a subject in no field's options): no filters, sort by date descending, \
`search` with the subject's words.
- Only the fields listed, named exactly as listed.
- No preamble, no comment, no code fence: the JSON object alone.";

/// The question as a query on the meetings' collection (`filters`,
/// `match`, `sort` and `limit` as brainy's `query_collection` takes them)
/// and the words to search the meetings' text for.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub query: Value,
    pub search: Option<String>,
}

/// `question`, asked on `today` (`YYYY-MM-DD` among its words) after the
/// `earlier` turns, as a query on a collection of `fields` by the model at
/// `options`. Fields it names that the collection lacks are dropped.
/// Blocks: run it off the async threads.
pub fn plan(
    agent: &llm::Agent,
    options: &Options,
    today: &str,
    fields: &[Field],
    earlier: &[Turn],
    question: &str,
) -> Result<Plan> {
    let mut user = format!("Today is {today}.\n\nFields:\n");
    for f in fields {
        user.push_str(&format!("- \"{}\" ({})", f.name, f.kind));
        if !f.options.is_empty() {
            let options: Vec<String> = f.options.iter().map(|o| format!("\"{o}\"")).collect();
            user.push_str(&format!(", options: {}", options.join(", ")));
        }
        user.push('\n');
    }
    if let Some(last) = earlier.last() {
        user.push_str(&format!(
            "\nThe question before it: <question>{}</question>\n",
            last.question.trim()
        ));
        if let Some(query) = &last.query {
            user.push_str(&format!(
                "Its query, to keep (filters, order) unless this question changes the subject, \
                 the period or the people: {query}\n"
            ));
        }
    }
    user.push_str(&format!(
        "\nQuestion:\n<question>{}</question>",
        question.trim()
    ));
    let answer = clean(&llm::ask(agent, options, PLAN_INSTRUCTIONS, user)?);
    let raw = answer
        .find('{')
        .zip(answer.rfind('}'))
        .and_then(|(a, b)| serde_json::from_str::<RawPlan>(&answer[a..=b]).ok());
    let Some(raw) = raw else {
        bail!("the model's plan is not a JSON object: {answer}");
    };
    Ok(checked(raw, fields))
}

#[derive(Deserialize)]
struct RawPlan {
    #[serde(default)]
    filters: Vec<Value>,
    #[serde(default, rename = "match")]
    any_or_all: Option<String>,
    #[serde(default)]
    sort: Vec<Value>,
    #[serde(default)]
    limit: Option<f64>,
    #[serde(default)]
    search: Option<String>,
}

/// The plan with only the collection's fields, and a limit within bounds.
fn checked(raw: RawPlan, fields: &[Field]) -> Plan {
    let known = |v: &Value| {
        v.get("property")
            .and_then(Value::as_str)
            .is_some_and(|p| fields.iter().any(|f| f.name == p))
    };
    let filters: Vec<Value> = raw
        .filters
        .into_iter()
        .filter(|f| known(f) && f.get("operator").and_then(Value::as_str).is_some())
        .take(20)
        .collect();
    let sort: Vec<Value> = raw.sort.into_iter().filter(known).take(5).collect();
    let limit = raw
        .limit
        .map_or(ROWS, |l| (l.round().max(1.0) as u32).min(MAX_ROWS));
    let any_or_all = match raw.any_or_all.as_deref() {
        Some("any") => "any",
        _ => "all",
    };
    let search = raw
        .search
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    Plan {
        query: json!({ "filters": filters, "match": any_or_all, "sort": sort, "limit": limit }),
        search,
    }
}

/// The plan when the model gave none: the latest meetings, and the question's
/// words searched.
pub fn fallback(fields: &[Field], question: &str) -> Plan {
    let sort: Vec<Value> = fields
        .iter()
        .find(|f| f.kind == "date")
        .map(|d| json!({ "property": d.name, "direction": "descending" }))
        .into_iter()
        .collect();
    Plan {
        query: json!({ "filters": [], "match": "all", "sort": sort, "limit": ROWS }),
        search: Some(question.trim().to_string()),
    }
}

const NOTES_INSTRUCTIONS: &str = "\
You read part of the person's past meetings for a question about them, for whoever writes the \
answer from the notes of every part. Take down everything in these pages that bears on the \
question, and nothing else.

Rules:
- Bullets, in the language of the question, each with the meeting's date and the page's \
number in square brackets, [12], exactly as the pages are numbered.
- Keep names, dates, numbers, decisions, tasks with who owns them and when they are due, and \
questions left open, exactly.
- A page's <transcript> is a passage of its meeting's transcript, word for word: take from it \
what bears on the question as from the page.
- Only what the pages say: never invent anything.
- A page that bears on nothing: leave it out. No page bears on the question: answer \"Nothing.\"
- At most about 800 words. No preamble, no closing remark.";

/// What the answer is written from: the pages, or the notes taken of them
/// in groups (`notes`), which cite the pages by their numbers.
pub enum Material<'a> {
    Pages(&'a [Passage]),
    Notes(&'a [String]),
}

/// Notes of `passages` (one group of the pages, keeping their numbers)
/// that bear on `question`, from the model at `options`; empty when none
/// does. Blocks: run it off the async threads.
pub fn notes(
    agent: &llm::Agent,
    options: &Options,
    today: &str,
    question: &str,
    material: Material<'_>,
) -> Result<String> {
    let mut user = format!("Today is {today}.\n\n");
    push_material(&mut user, &material);
    user.push_str(&format!(
        "Question:\n<question>{}</question>",
        question.trim()
    ));
    let taken = clean(&llm::ask(agent, options, NOTES_INSTRUCTIONS, user)?);
    let none = taken
        .trim_end_matches('.')
        .trim()
        .eq_ignore_ascii_case("nothing");
    Ok(if none { String::new() } else { taken })
}

/// The pages, or the notes, as the model reads them.
fn push_material(user: &mut String, material: &Material<'_>) {
    match material {
        Material::Pages(passages) => {
            if passages.is_empty() {
                user.push_str("No page was found for this question.\n\n");
            }
            for p in *passages {
                let transcript = p.transcript.as_deref().map_or(String::new(), |t| {
                    format!("\n<transcript>\n{}\n</transcript>", t.trim())
                });
                user.push_str(&format!(
                    "<page n=\"{}\" title=\"{}\" cut=\"{}\">\n{}{transcript}\n</page>\n\n",
                    p.n,
                    p.title.replace('"', "'"),
                    if p.cut { "yes" } else { "no" },
                    p.text.trim()
                ));
            }
        }
        Material::Notes(notes) => {
            user.push_str(
                "The pages were too many to give whole: these are notes taken from them in \
                 groups, citing the pages by number. Cite those numbers as the notes do.\n\n",
            );
            if notes.is_empty() {
                user.push_str("No page bore on the question.\n\n");
            }
            for (i, n) in notes.iter().enumerate() {
                user.push_str(&format!(
                    "<notes part=\"{}\">\n{}\n</notes>\n\n",
                    i + 1,
                    n.trim()
                ));
            }
        }
    }
}

/// A page found for the question, as the model reads it.
pub struct Passage {
    /// Its number, from 1: the answer cites it as `[n]`.
    pub n: usize,
    pub title: String,
    pub text: String,
    /// Only its beginning: the pages' room is shared.
    pub cut: bool,
    /// A passage of the meeting's transcript where the search found the
    /// question's words: what its report may leave out.
    pub transcript: Option<String>,
}

/// An earlier question of the conversation and its answer.
pub struct Turn {
    pub question: String,
    pub answer: String,
    /// The query it was answered from (`Plan::query`), when it had one:
    /// a follow-up keeps it unless it changes the subject.
    pub query: Option<Value>,
}

/// The answer's Markdown, from the model at `options`, to `question`
/// asked on `today` after the `earlier` turns (the latest
/// `EARLIER_TURNS`), from `material`; `found` says how they were chosen
/// ("12 meetings match; the latest 5"). Blocks: run it off the async
/// threads.
pub fn write(
    agent: &llm::Agent,
    options: &Options,
    today: &str,
    earlier: &[Turn],
    question: &str,
    found: &str,
    material: Material<'_>,
) -> Result<String> {
    let question = question.trim();
    if question.is_empty() {
        bail!("the question is empty");
    }
    let mut user = format!("Today is {today}.\n\n");
    if !found.is_empty() {
        user.push_str(&format!(
            "How the pages were found (the person sees it under the answer: do not repeat \
             it): {found}\n\n"
        ));
    }
    push_material(&mut user, &material);
    let skip = earlier.len().saturating_sub(EARLIER_TURNS);
    let earlier = &earlier[skip..];
    if !earlier.is_empty() {
        user.push_str("The conversation so far (its page numbers were of other pages):\n");
        for turn in earlier {
            let answer: String = turn.answer.trim().chars().take(EARLIER_ANSWER).collect();
            user.push_str(&format!(
                "<question>{}</question>\n<answer>{answer}</answer>\n",
                turn.question.trim()
            ));
        }
        user.push('\n');
    }
    user.push_str(&format!("Question:\n<question>{question}</question>"));
    let markdown = clean(&llm::ask(agent, options, INSTRUCTIONS, user)?);
    if markdown.is_empty() {
        bail!("the model wrote an empty answer");
    }
    Ok(markdown)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(name: &str, kind: &str) -> Field {
        Field {
            name: name.into(),
            kind: kind.into(),
            options: Vec::new(),
        }
    }

    #[test]
    fn a_plan_keeps_only_the_collection_s_fields() {
        let fields = [field("Data", "date"), field("Progetto", "select")];
        let raw: RawPlan = serde_json::from_value(json!({
            "filters": [
                {"property": "Progetto", "operator": "is", "value": "BCservice"},
                {"property": "Project", "operator": "is", "value": "BCservice"},
            ],
            "sort": [{"property": "Data", "direction": "descending"}],
            "limit": 500,
            "search": "  ",
        }))
        .unwrap();
        let plan = checked(raw, &fields);
        assert_eq!(
            plan.query,
            json!({
                "filters": [{"property": "Progetto", "operator": "is", "value": "BCservice"}],
                "match": "all",
                "sort": [{"property": "Data", "direction": "descending"}],
                "limit": 200,
            })
        );
        assert_eq!(plan.search, None);
    }
}
