//! The meeting's report, written by a language model from the final
//! transcript and the notes the person took during the meeting, as
//! Granola does: a summary, the notes completed from what was said, the
//! decisions, the action items and the details of what else was said
//! (docs/pipeline.md, "Report").
//!
//! One request to the model (llm.rs: an OpenAI-compatible endpoint or a
//! CLI), with the whole transcript, when it is up to
//! `ONE_REQUEST`: six to nine hours. A longer meeting is reported in
//! steps: the model takes detailed notes of each part of the transcript
//! (`PART`, two to three hours), in order, and writes the report from
//! them as from a transcript; notes too long for one request are taken
//! again, part by part, until they fit. Nothing is cut: every hour of the
//! meeting reaches the report. The transcript comes with the speakers'
//! names the client gave them (the server never sees the client's
//! voices), so the report names people as the page does.
//!
//! With speakers still without a name (`ReportRequest::unnamed`), the
//! model may add after the report who they are, when the meeting itself
//! says it: someone called by their name, or saying it. Each comes with
//! the words that show it, and is kept only if those words are in the
//! transcript and hold the name (`names`): a suggestion the person accepts
//! or not, never a rename (docs/decisions/2026-12-01-speakers-named-by-the-meeting.md).
//!
//! For a call the person gave no title (`ReportRequest::call`, the title
//! of the call app's window, however the app writes it), the model also
//! gives the meeting's title: the meeting's name the window holds without
//! the app's words, or one from what was said
//! (docs/decisions/2026-12-01-a-call-named-by-its-window.md).

use anyhow::{Context, Result, bail};
use tracing::info;

use crate::llm::{self, Options};
use crate::protocol::{NameHint, Report, ReportRequest};

/// The longest transcript sent in one request, in characters: some
/// 90 000 tokens, six to nine hours of speech (a 28-minute meeting was
/// 16 800 characters). A longer one is reported in steps.
pub const ONE_REQUEST: usize = 320_000;
/// A part of a long transcript the model takes notes of: some 22 000
/// tokens, two to three hours, within the context of small models too.
pub(crate) const PART: usize = 80_000;
/// The longest notes sent.
pub const MAX_NOTES: usize = 40_000;

const INSTRUCTIONS: &str = "\
You write the report of a meeting from its transcript and from the notes the person \
recording it took during the meeting, as a careful assistant would for the minutes.

First decide which language most of the transcript is in. Write the whole report, headings \
included, in that language, whatever the language of these instructions or of the notes. \
Answer with Markdown only, in this order, leaving out a section with nothing to put in it. \
Each heading is the word in angle brackets in the transcript's language: an English meeting \
has \"## Summary\", \"## Notes\", \"## Decisions\", \"## Action items\", \"## Details\"; an \
Italian one \"## Riepilogo\", \"## Note\", \"## Decisioni\", \"## Azioni\", \"## Dettagli\"; another \
language its own words.

## <Summary>
Three to six sentences: what the meeting was about and how it ended.

## <Notes>
Only when there are notes: the person's notes as they wrote them, in their order, in their \
words and in their Markdown: a heading stays a heading (one level below this section's), a \
paragraph a paragraph, a list a list; never turn them all into a list. After each point, a \
bulleted list of what the transcript says about it. A point the transcript says nothing \
about stays alone: never put a sentence under a point it \
does not concern, never the same thing under two points, never the transcript copied out. \
The notes say what mattered to the person: follow them. A line of the notes that is only \
an image, ![...](name.png), is a screenshot the person took at that point: copy each such line \
as it is, on a line of its own after the point it belongs to and its bullets, outside any list.

## <Decisions>
A bulleted list of what was decided.

## <Action items>
A task list (- [ ] ...), one per line, each starting with a verb, with who owns it \
(\" — Name\") and when it is due when the meeting says so.

## <Details>
What was said beyond the sections above, for whoever reads this report instead of the \
transcript: one \"### \" heading per subject, in the order it was discussed, each with a \
bulleted list of its facts: who said what, names, numbers, amounts, dates, technical details, \
the reasons given, the doubts and questions left open. When there are notes, only the subjects \
the notes do not cover. Never repeat a decision or an action item, never copy the transcript \
out, leave out greetings and small talk; at most about 1000 words.

Rules:
- Only what the transcript or the notes say: never invent names, numbers, dates or decisions.
- Call people as the transcript does. \"Speaker 2\" is someone whose name is not known: \
keep the label, unless the meeting itself makes their name certain.
- The transcript comes from speech recognition: read misheard words for what they must have been.
- No preamble, no closing remark, no title above the first heading.";

/// For a meeting too long for one request: notes of one part, from which
/// the report is written with the notes of the others.
const PART_INSTRUCTIONS: &str = "\
You take notes of one part of a long meeting, for whoever writes the meeting's report from \
the notes of all its parts. What you are given is the transcript of that part, or the notes \
already taken of several consecutive parts of it: keep their order and their detail.

First decide which language most of the text is in, and write the notes in that language, \
whatever the language of these instructions: an Italian meeting gets Italian notes. Answer \
with Markdown only: bullets in the \
order things were said, with the time where the text gives one. Keep:
- every subject discussed, with who said what about it, and how it ended;
- names, numbers, amounts, dates and places, exactly;
- every decision, with who made it;
- every task someone takes on or is given, with who and when it is due;
- questions left open;
- whatever touches the points of the person's notes, when there are notes.

Rules:
- Only what the text says: never invent names, numbers, dates or decisions.
- Call people as the text does; keep labels such as \"Speaker 2\".
- When someone labelled like \"Speaker 2\" is called by their name, or says it, note it with \
the exact words, in quotes.
- The transcript comes from speech recognition: read misheard words for what they must have been.
- At most about 1500 words. No preamble, no closing remark.";

/// What the model is asked after the report when speakers have no name;
/// `{unnamed}` their labels.
const NAMES: &str =
    "These speakers have no name yet: {unnamed}. After the report, on lines of its own, add who \
they are when the meeting itself makes it certain: someone addresses them by their name and \
they answer, or they say their own name. A guess from the subject, a role or a voice is not \
certain: leave it out. Write it as a JSON array between <names> and </names>, each item with \
the speaker's label as given, the name as said, and the exact words of the transcript that \
show it (one sentence, holding the name):
<names>
[{\"label\": \"Speaker 2\", \"name\": \"Luca\", \"quote\": \"Luca, can you send the slides?\"}]
</names>
With nobody certain, leave the block out.";

/// What the model is asked after the report for a call without a title;
/// `{call}` its window's title.
const TITLE: &str = "The meeting was a call, and the title of the call app's window was: \
\"{call}\". Besides the meeting's name it may hold words of the app (its name, \"Meeting\", \
\"Joining the meeting\", the name of a view), in any language. After the report, on a line \
of its own, give the meeting's title between <title> and </title>: the meeting's name as the \
window writes it, without the app's words; if the window names no meeting, a short title of \
at most eight words, in the transcript's language, for what the meeting was about. Plain \
text, no quotes.";

/// The longest title kept, in characters.
const MAX_TITLE: usize = 150;

/// The longest quote kept, in characters: one sentence.
const MAX_QUOTE: usize = 300;
/// The longest name kept, in words: "Anna Maria De Luca".
const MAX_NAME_WORDS: usize = 4;

/// The report's Markdown, from the model at `options`, and the names it
/// found for the speakers without one. Blocks for one request, or one per
/// part of a long meeting: run it off the async threads.
pub fn write(agent: &llm::Agent, options: &Options, request: &ReportRequest) -> Result<Report> {
    if request.transcript.trim().is_empty() {
        bail!("the meeting has no transcript to report on");
    }
    if request.notes.chars().count() > MAX_NOTES {
        bail!("the notes are longer than {MAX_NOTES} characters");
    }
    let mut source = Source::Transcript(request.transcript.trim().to_string());
    let mut round = 1;
    while source.text().chars().count() > ONE_REQUEST {
        let parts = parts(source.text(), PART);
        let total = parts.len();
        info!(
            round,
            parts = total,
            "the meeting is long: its report is written in steps"
        );
        let mut notes = Vec::with_capacity(total);
        for (i, part) in parts.iter().enumerate() {
            let user = format!(
                "{}Part {} of {total}:\n<part>\n{part}\n</part>",
                header(request),
                i + 1
            );
            let answer = llm::ask(agent, options, PART_INSTRUCTIONS, user)
                .with_context(|| format!("the notes of part {} of {total}", i + 1))?;
            let taken = clean(&answer);
            if taken.is_empty() {
                bail!("the model wrote no notes for part {} of {total}", i + 1);
            }
            notes.push(format!("## Part {} of {total}\n\n{taken}", i + 1));
        }
        let shorter = Source::Notes(notes.join("\n\n"));
        if shorter.text().len() >= source.text().len() {
            bail!("the model's notes of the meeting are no shorter than what they were taken from");
        }
        source = shorter;
        round += 1;
    }
    let mut user = match &source {
        Source::Transcript(text) => {
            format!(
                "{}Transcript:\n<transcript>\n{text}\n</transcript>",
                header(request)
            )
        }
        Source::Notes(text) => format!(
            "{}The meeting was too long to give whole: these are detailed notes of its \
             consecutive parts, in order, taken from its transcript. Write the report from \
             them as from the transcript.\n\nTranscript notes:\n<transcript>\n{text}\n</transcript>",
            header(request)
        ),
    };
    if !request.unnamed.is_empty() {
        user.push_str("\n\n");
        user.push_str(&NAMES.replace("{unnamed}", &request.unnamed.join(", ")));
    }
    let call = request
        .call
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty());
    if let Some(call) = call {
        user.push_str("\n\n");
        user.push_str(&TITLE.replace("{call}", call));
    }
    let answer = llm::ask(agent, options, INSTRUCTIONS, user)?;
    let (answer, title) = split_title(&answer);
    let title = title.filter(|_| call.is_some());
    let (answer, found) = split_names(&answer);
    let markdown = clean(&answer);
    if markdown.is_empty() {
        bail!("the model wrote an empty report");
    }
    let names = names(found, request);
    if !names.is_empty() {
        info!(
            names = names.len(),
            "the meeting names speakers without a name"
        );
    }
    Ok(Report {
        markdown,
        names,
        title,
    })
}

/// The answer without its `<title>` block, and the title in it: one line,
/// at most `MAX_TITLE` characters, its quotes and Markdown off; none when
/// there is no block or it holds nothing like a title.
fn split_title(answer: &str) -> (String, Option<String>) {
    let (Some(start), Some(end)) = (answer.rfind("<title>"), answer.rfind("</title>")) else {
        return (answer.to_string(), None);
    };
    if end < start {
        return (answer.to_string(), None);
    }
    let rest = format!("{}{}", &answer[..start], &answer[end + "</title>".len()..]);
    let title = answer[start + "<title>".len()..end]
        .trim()
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '*' | '#' | '`' | '“' | '”' | '«' | '»'))
        .trim();
    let title = (!title.is_empty() && !title.contains('\n') && title.chars().count() <= MAX_TITLE)
        .then(|| title.to_string());
    (rest, title)
}

/// The answer without its `<names>` block, and the names in it; none
/// when there is no block or it does not read.
fn split_names(answer: &str) -> (String, Vec<NameHint>) {
    let (Some(start), Some(end)) = (answer.rfind("<names>"), answer.rfind("</names>")) else {
        return (answer.to_string(), Vec::new());
    };
    if end < start {
        return (answer.to_string(), Vec::new());
    }
    let inside = answer[start + "<names>".len()..end].trim();
    let inside = inside
        .strip_prefix("```json")
        .or_else(|| inside.strip_prefix("```"))
        .and_then(|rest| rest.trim_end().strip_suffix("```"))
        .unwrap_or(inside)
        .trim();
    let rest = format!("{}{}", &answer[..start], &answer[end + "</names>".len()..]);
    (rest, serde_json::from_str(inside).unwrap_or_default())
}

/// The names to keep: each for a speaker asked about (its label as asked,
/// a label without its "(Luca?)" too), with a short name its quote holds
/// as words, and a quote the transcript holds word for word (punctuation,
/// case and Markdown aside). A speaker given two names, or a name given
/// to two speakers, keeps none: the meeting did not make it certain.
fn names(found: Vec<NameHint>, request: &ReportRequest) -> Vec<NameHint> {
    let transcript = format!(" {} ", words(&request.transcript));
    let mut kept: Vec<NameHint> = Vec::new();
    for hint in found {
        let Some(label) = request
            .unnamed
            .iter()
            .find(|u| **u == hint.label || u.starts_with(&format!("{} (", hint.label)))
        else {
            continue;
        };
        let name = hint.name.trim().to_string();
        let said = words(&name);
        let quote = words(&hint.quote);
        if said.is_empty()
            || said.split(' ').count() > MAX_NAME_WORDS
            || hint.quote.chars().count() > MAX_QUOTE
            || !format!(" {quote} ").contains(&format!(" {said} "))
            || !transcript.contains(&format!(" {quote} "))
        {
            continue;
        }
        kept.push(NameHint {
            label: label.clone(),
            name,
            quote: hint.quote.trim().to_string(),
        });
    }
    let doubtful = |h: &NameHint| {
        kept.iter().any(|o| {
            (o.label == h.label && words(&o.name) != words(&h.name))
                || (o.label != h.label && words(&o.name) == words(&h.name))
        })
    };
    let mut out: Vec<NameHint> = Vec::new();
    for hint in kept.iter().filter(|h| !doubtful(h)) {
        if !out.iter().any(|o| o.label == hint.label) {
            out.push(hint.clone());
        }
    }
    out
}

/// `text` as its words: lowercase, letters and digits only, one space
/// between words. The transcript's Markdown escapes (`\*`) and headings
/// fall away with the punctuation.
fn words(text: &str) -> String {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// What the report is written from: the transcript, or notes of its parts.
enum Source {
    Transcript(String),
    Notes(String),
}

impl Source {
    fn text(&self) -> &str {
        match self {
            Source::Transcript(text) | Source::Notes(text) => text,
        }
    }
}

/// `text` in parts of at most `max` characters, cut between paragraphs
/// (a paragraph longer than that, between words).
pub(crate) fn parts(text: &str, max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut length = 0;
    for paragraph in text.split("\n\n") {
        let n = paragraph.chars().count();
        if length > 0 && length + 2 + n > max {
            out.push(std::mem::take(&mut current));
            length = 0;
        }
        if n > max {
            for word in paragraph.split(' ') {
                let w = word.chars().count();
                if length > 0 && length + 1 + w > max {
                    out.push(std::mem::take(&mut current));
                    length = 0;
                }
                if length > 0 {
                    current.push(' ');
                    length += 1;
                }
                current.push_str(word);
                length += w;
            }
            continue;
        }
        if length > 0 {
            current.push_str("\n\n");
            length += 2;
        }
        current.push_str(paragraph);
        length += n;
    }
    if !current.trim().is_empty() {
        out.push(current);
    }
    out
}

/// The meeting's title and the person's notes, before what is reported on.
fn header(request: &ReportRequest) -> String {
    let mut user = String::new();
    if !request.title.trim().is_empty() {
        user.push_str(&format!("Meeting: {}\n\n", request.title.trim()));
    }
    if request.notes.trim().is_empty() {
        user.push_str("Notes: none.\n\n");
    } else {
        user.push_str(&format!(
            "Notes:\n<notes>\n{}\n</notes>\n\n",
            request.notes.trim()
        ));
    }
    user
}

/// The Markdown past what models put around it: a `<think>` block, a
/// code fence around the whole answer.
pub fn clean(answer: &str) -> String {
    let answer = match answer.rfind("</think>") {
        Some(i) => &answer[i + "</think>".len()..],
        None => answer,
    };
    let answer = answer.trim();
    let unfenced = answer
        .strip_prefix("```markdown")
        .or_else(|| answer.strip_prefix("```md"))
        .or_else(|| answer.strip_prefix("```"))
        .and_then(|rest| rest.trim_end().strip_suffix("```"));
    unfenced.unwrap_or(answer).trim().to_string()
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::Duration;

    use serde_json::json;

    use super::*;

    #[test]
    fn what_models_put_around_the_report_is_dropped() {
        assert_eq!(
            clean("<think>hm</think>\n## Summary\nOk."),
            "## Summary\nOk."
        );
        assert_eq!(
            clean("```markdown\n## Summary\nOk.\n```"),
            "## Summary\nOk."
        );
        assert_eq!(clean("  ## Summary\nOk.  "), "## Summary\nOk.");
    }

    /// A model at a local address answering `answers` requests in turn,
    /// each by what it was asked; returns the requests.
    fn model(
        answers: usize,
        answer: fn(&str) -> String,
    ) -> (Options, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for _ in 0..answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = Vec::new();
                let mut buffer = [0u8; 65536];
                // Headers, then the body by Content-Length.
                loop {
                    let n = stream.read(&mut buffer).unwrap();
                    request.extend_from_slice(&buffer[..n]);
                    let text = String::from_utf8_lossy(&request);
                    if let Some(end) = text.find("\r\n\r\n") {
                        let length: usize = text
                            .lines()
                            .find_map(|l| {
                                l.to_lowercase()
                                    .strip_prefix("content-length: ")
                                    .map(str::to_string)
                            })
                            .and_then(|v| v.trim().parse().ok())
                            .unwrap_or(0);
                        if request.len() >= end + 4 + length {
                            break;
                        }
                    }
                }
                let request = String::from_utf8_lossy(&request).into_owned();
                let content = answer(&request);
                let body = json!({"choices": [{"message": {"content": content}}]}).to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
                requests.push(request);
            }
            requests
        });
        let options = Options {
            provider: llm::Provider::Api,
            url: format!("http://{address}/v1"),
            model: "m".into(),
            key: None,
            timeout: Duration::from_secs(5),
        };
        (options, server)
    }

    #[test]
    fn notes_and_transcript_go_to_the_model() {
        let (options, server) = model(1, |_| "## Summary\nDone.".into());
        let request = ReportRequest {
            title: "Weekly".into(),
            notes: "- budget".into(),
            transcript: "**Luca** · 00:04\n\nIl budget è approvato.".into(),
            unnamed: Vec::new(),
            call: None,
        };
        let report = write(&llm::agent(&options), &options, &request).unwrap();
        assert_eq!(report.markdown, "## Summary\nDone.");
        assert!(report.names.is_empty());
        let sent = server.join().unwrap();
        assert!(sent[0].contains("- budget"));
        assert!(!sent[0].contains("<names>"));
        assert!(sent[0].contains("Il budget"));
        let empty = ReportRequest {
            transcript: " ".into(),
            ..request
        };
        assert!(write(&llm::agent(&options), &options, &empty).is_err());
    }

    #[test]
    fn a_long_meeting_is_reported_from_notes_of_its_parts() {
        // Ten hours or so: 390 000 characters, in turns of 400.
        let turn = format!("**Luca** · 00:00\n\n{}", "parola ".repeat(55));
        let turns = 390_000 / turn.len();
        let transcript = vec![turn; turns].join("\n\n");
        assert!(transcript.chars().count() > ONE_REQUEST);
        // Five parts of at most 80 000, then the report.
        let (options, server) = model(6, |request| {
            if request.contains("<part>") {
                "- Luca spoke.".into()
            } else {
                "## Summary\nLong.".into()
            }
        });
        let request = ReportRequest {
            title: "Offsite".into(),
            notes: "- hiring".into(),
            transcript,
            unnamed: Vec::new(),
            call: None,
        };
        let report = write(&llm::agent(&options), &options, &request).unwrap();
        assert_eq!(report.markdown, "## Summary\nLong.");
        let sent = server.join().unwrap();
        assert!(sent[0].contains("Part 1 of 5") && sent[0].contains("- hiring"));
        assert!(sent[4].contains("Part 5 of 5"));
        assert!(sent[5].contains("## Part 5 of 5") && sent[5].contains("- Luca spoke."));
        assert!(!sent[5].contains("parola"));
    }

    fn hint(label: &str, name: &str, quote: &str) -> NameHint {
        NameHint {
            label: label.into(),
            name: name.into(),
            quote: quote.into(),
        }
    }

    #[test]
    fn names_come_after_the_report_and_only_when_asked() {
        let (options, server) = model(1, |_| {
            "## Riepilogo\nFatto.\n\n<names>\n[{\"label\": \"Speaker 2\", \"name\": \"Luca\", \
             \"quote\": \"Luca, ci mandi le slide?\"}]\n</names>"
                .into()
        });
        let request = ReportRequest {
            title: String::new(),
            notes: String::new(),
            transcript:
                "**Marco** · 00:04\n\nLuca, ci mandi le slide?\n\n**Speaker 2** · 00:06\n\nSì."
                    .into(),
            unnamed: vec!["Speaker 2".into()],
            call: None,
        };
        let report = write(&llm::agent(&options), &options, &request).unwrap();
        assert_eq!(report.markdown, "## Riepilogo\nFatto.");
        assert_eq!(
            report.names,
            [hint("Speaker 2", "Luca", "Luca, ci mandi le slide?")]
        );
        let sent = server.join().unwrap();
        assert!(sent[0].contains("These speakers have no name yet: Speaker 2."));
    }

    #[test]
    fn a_call_s_title_comes_after_the_report_and_only_when_asked() {
        let (options, server) = model(2, |_| {
            "## Riepilogo\nFatto.\n\n<title>BCService: sessione AI assisted</title>".into()
        });
        let call = "Partecipazione alla riunione | BCService: sessione AI assisted";
        let request = ReportRequest {
            transcript: "**Marco** · 00:04\n\nIniziamo.".into(),
            call: Some(call.into()),
            ..ReportRequest::default()
        };
        let report = write(&llm::agent(&options), &options, &request).unwrap();
        assert_eq!(report.markdown, "## Riepilogo\nFatto.");
        assert_eq!(
            report.title.as_deref(),
            Some("BCService: sessione AI assisted")
        );
        // Not asked: a title the model gives anyway is dropped.
        let request = ReportRequest {
            call: None,
            ..request
        };
        let report = write(&llm::agent(&options), &options, &request).unwrap();
        assert_eq!(report.title, None);
        let sent = server.join().unwrap();
        assert!(sent[0].contains(call));
        assert!(!sent[1].contains("<title>"));
    }

    #[test]
    fn a_name_is_kept_only_where_the_transcript_says_it() {
        let request = ReportRequest {
            title: String::new(),
            notes: String::new(),
            transcript: "**Marco** · 00:04\n\nCiao Anna, ti sento? \\*Luca\\* ha le slide.\n\n\
                         **Speaker 2** · 00:06\n\nSono Giulia Neri, buongiorno."
                .into(),
            unnamed: vec!["Speaker 2 (Paola?)".into(), "Speaker 3".into()],
            call: None,
        };
        let kept = |found: Vec<NameHint>| names(found, &request);
        // As said, punctuation and case aside; a label without its question.
        assert_eq!(
            kept(vec![hint("Speaker 2", "Giulia Neri", "sono giulia neri")]),
            [hint(
                "Speaker 2 (Paola?)",
                "Giulia Neri",
                "sono giulia neri"
            )]
        );
        // Words not in the transcript, a name not in its quote, a speaker
        // not asked about, a name too long: none.
        assert!(kept(vec![hint("Speaker 3", "Anna", "Anna, sei d'accordo?")]).is_empty());
        assert!(kept(vec![hint("Speaker 3", "Paolo", "Ciao Anna, ti sento?")]).is_empty());
        assert!(kept(vec![hint("Marco", "Anna", "Ciao Anna, ti sento?")]).is_empty());
        assert!(kept(vec![hint("Speaker 3", "Ann", "Ciao Anna, ti sento?")]).is_empty());
        assert!(kept(vec![hint("Speaker 3", "a b c d e", "Ciao Anna, ti sento?")]).is_empty());
        // Escaped Markdown in the transcript reads as its words.
        assert_eq!(
            kept(vec![hint("Speaker 3", "Luca", "Luca ha le slide")]).len(),
            1
        );
        // Two names for one speaker, or one name for two: none of them.
        assert!(
            kept(vec![
                hint("Speaker 3", "Anna", "Ciao Anna, ti sento?"),
                hint("Speaker 3", "Luca", "Luca ha le slide"),
            ])
            .is_empty()
        );
        assert!(
            kept(vec![
                hint("Speaker 2", "Anna", "Ciao Anna, ti sento?"),
                hint("Speaker 3", "Anna", "Ciao Anna, ti sento?"),
            ])
            .is_empty()
        );
    }

    #[test]
    fn a_call_s_title_is_one_short_line() {
        let (rest, title) = split_title("## Summary\nOk.\n<title>\"BCService\"</title>\n");
        assert_eq!(clean(&rest), "## Summary\nOk.");
        assert_eq!(title.as_deref(), Some("BCService"));
        let (_, title) = split_title("## Summary\nOk.\n<title>a\nb</title>");
        assert_eq!(title, None);
        let (_, title) = split_title(&format!("<title>{}</title>", "x".repeat(MAX_TITLE + 1)));
        assert_eq!(title, None);
        let (rest, title) = split_title("## Summary\nOk.");
        assert_eq!((rest.as_str(), title), ("## Summary\nOk.", None));
    }

    #[test]
    fn a_names_block_that_does_not_read_is_dropped_with_its_names() {
        let (rest, names) = split_names("## Summary\nOk.\n<names>\nnot json\n</names>");
        assert_eq!(clean(&rest), "## Summary\nOk.");
        assert!(names.is_empty());
        let (rest, names) = split_names("## Summary\nOk.");
        assert_eq!(rest, "## Summary\nOk.");
        assert!(names.is_empty());
    }

    #[test]
    fn parts_are_cut_between_paragraphs() {
        let text = "aaaa\n\nbbbb\n\ncccc";
        assert_eq!(parts(text, 10), ["aaaa\n\nbbbb", "cccc"]);
        assert_eq!(parts("one two three", 7), ["one two", "three"]);
        assert_eq!(parts(text, 100), [text]);
    }
}
