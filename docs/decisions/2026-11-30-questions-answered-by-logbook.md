# Questions about past meetings answered by logbook's own model, from a query on their fields

**Verdict.** The app's Ask answers a question about past meetings ("what
do we have to do on BCservice next time?") with the language model of
logbook's settings, never brainy's, from the meetings under the settings'
meetings page, and nowhere else. Each meeting there is a row of a
collection, dated when it is written, its other fields (project, topics,
people, a summary, or the collection's own) filled by the report's model
(engine fields.rs). The model makes the question a query on those fields
(engine answer.rs, `plan`), brainy runs it (`query_collection`), its
search adds meetings whose fields do not name the subject, and the model
answers from the pages read (client ask.rs).

## Why not brainy's Q&A

brainy has one (`POST /api/ai/ask`), but it takes the browser's session
only, not a personal token, and its model is the workspace's. The person
wants the model they chose for the reports, under the same terms.

## Why a query on fields, not a search

The first Ask searched (`GET /api/v1/search`, by words and meaning) and
read the first pages. Asked "when was our last meeting with BCservice?"
among some fifty meetings, it answered 19 November: the 25 November
meeting was the 18th result, its title ("Meeting 2026-11-25 10:00") not
naming the project, only its `Progetto` field. Asked again, it said it had
"checked again", which it cannot do. Reading twenty pages found it for one
wording and missed it for the next ("what do we have to do on BCservice
next time?"): ranked by relevance, the words of the question ("meeting",
"do", "time") are in every report, and nothing in a ranking says which
meeting is the latest. Semantic search does not either: it finds the
subject, not the order in time. With a thousand meetings, or ten
thousand, the latest drops further, and brainy returns at most fifty.

A query on the collection (`Progetto is BCservice`, sorted by `Data`
descending) finds the latest among ten thousand as among ten, in brainy's
database. The fields are filled where the meeting is known best: from its
report, by the model that wrote it. The collection is the person's
(theirs had Italian names and their own options): the model fills its
fields and plans on its schema, no names fixed by logbook. With none in
the parent, logbook makes one ("Meetings": Date, Time, Duration (min),
Project, Topics, People, Summary).

The page's creation date is not the meeting's: pages imported or moved
carry the day they were moved. The date is a field, set from the meeting.

## Why the REST API, not MCP

brainy's operations are one catalog exposed both as MCP tools and as REST
routes, same input and answer. REST is one request with the personal
token; MCP needs `initialize`, a session header kept and renewed,
JSON-RPC, the answer parsed again from a text content. brainy.rs speaks
REST for everything else.

## How it reads

- **Plan.** One short request: the collection's fields (with a select's
  options), today's date, the question and the one before it. Back: filters,
  `match`, an order, how many rows (3 to 5 for "the last", up to 30 for
  "everything this year"), and the subject's words to search, or none.
  Fields it names that the collection lacks are dropped; a query brainy
  refuses falls back to the latest meetings and the search.
- **Search.** Under the meetings page when it is a top-level page (brainy
  scopes a search only to those), else everywhere with only the
  collection's rows kept; at most eight pages after the rows.
- **Pages.** Read together; 80 000 characters in all, shared fairly: short
  rows whole, long reports cut to what is left and marked so.
- **Answer.** Told how the pages were chosen ("8 meetings match; the first
  5 by date"), so it says when it covers only some. It may not claim to
  have searched.
- **Follow-ups.** The conversation is the page's, the latest six turns
  sent with each question. Not saved.

## Cost

Per question: two requests to the model (the plan, the answer), one
query, one search, up to some forty page reads (brainy allows 600
requests a minute per user). Per meeting written: one more request to the
model, for its fields. Nothing grows with the number of meetings.

## Not yet

- A question over many meetings ("every decision on X this year") reads
  thirty at most and says so; reading them in groups and merging the
  answers is the next step.
- Decisions and actions as rows of their own (linked to the meeting)
  would make "what is left to do on X" a query on open actions.
- Meetings written as pages of their own before this (or rows whose
  report was moved elsewhere) are found by the search only, or answer
  from their fields alone.
