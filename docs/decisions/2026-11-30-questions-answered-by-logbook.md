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
fields and plans on its schema, no names fixed by logbook. There is one
per year, "Logbook <year>", each made with the fields of the one before
(`2026-11-30-a-collection-per-year.md`); the plan is made on the newest's
fields and run on every year's.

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
- **Pages.** Read eight at a time, each cut at 30 000 characters (and
  marked so). Up to 80 000 characters in all (some 20 000 tokens, within
  small models' context) are answered from in one request.
- **Many meetings.** A question over many ("every decision of November,
  by project") reads up to 200 rows. Past 80 000 characters they are read
  in consecutive groups of that size: the model takes notes of each group
  for the question, citing the pages by their numbers, three requests at
  once; notes still too long are taken again the same way; the answer is
  written from the notes and keeps their citations. Measured: 46 meetings
  of November, 4 groups, 60 s with Claude Code (sonnet); the last meeting
  on a subject, 3 rows, 10 s. The page shows where the answer is
  (`ask-progress`: reading, notes part k of n, writing).
- **Answer.** Told how the pages were chosen ("8 meetings match; the first
  5 by date"), so it says when it covers only some. It may not claim to
  have searched.
- **Filters only on what the question tells apart.** "The last call with
  BCservice" was planned as `Tipo is Call` and `Progetto is BCservice`:
  the meetings of 19 and 17 November had `Tipo` "BCservice", were dropped
  unseen, and the answer named 12 and 9 November as the ones before. Words
  that just mean a meeting (call, riunione, incontro…) are no filter; a
  type is filtered on only when the question opposes types ("only the
  dailies"). The person sees the query under the answer ("8 meetings
  where Progetto is BCservice, by Data, newest first: 3 read"), so a wrong
  filter shows; the answer itself does not repeat it.
- **Follow-ups.** The conversation is the page's, the latest six turns
  sent with each question, each with the query it was answered from: the
  next plan keeps it unless the question changes the subject, the period
  or the people. Without it a follow-up was planned anew and contradicted
  the answer before. Not saved.
- **A type field is the kind of meeting.** The fields' model copied a
  collection's habit of putting the project in `Tipo`; it is told a type
  is the kind of meeting, never the project.

## Cost

Per question: two requests to the model (the plan, the answer), one
query, one search, one page read per meeting the question needs (up to
200; brainy allows 600 requests a minute per user), and for more than
some 80 000 characters of them one request per group of notes (200
reports of 5 000 characters: 13 groups, five rounds of three). Per
meeting written: one more request to the model, for its fields. The cost
follows the meetings a question needs, never all of them; past 200 the
answer says it covers those.

## Not yet

- Decisions and actions as rows of their own (linked to the meeting)
  would make "what is left to do on X" a query on open actions.
- Meetings written as pages of their own before this (or rows whose
  report was moved elsewhere) are found by the search only, or answer
  from their fields alone.
