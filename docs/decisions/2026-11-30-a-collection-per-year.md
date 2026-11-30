# A collection of meetings per year

**Verdict.** Under the settings' parent page, a meeting is a row of its
year's collection, "Logbook 2026", "Logbook 2027"…, by the meeting's
start (client meeting.rs, `Pages::meetings`). logbook makes it at the
year's first meeting, inline in the parent above the year before (the
latest year on top), and turns the year before into a sub-page linked
where it was (`make_collection_page`: its id, rows and views stay), with
the fields of the newest
collection there and their options (client brainy.rs, `year_properties`).
Ask runs its one query on every year's collection, the newest first, and
merges the rows in the query's order and limit (client ask.rs, `merged`).

## Why

brainy holds at most `COLLECTION_MAX_ROWS` rows in a collection (100 000
by default; past it a row is refused), the size at which a filtered view
still answers in 25 to 250 ms (brainy's
`docs/decisions/2026-10-18-server-side-views.md`). One person's ten
meetings a day fill a year with some 2 500 rows; a team of twenty on one
parent page, 50 000. A collection per year never reaches the limit.

## Why not one per project

- The project is known only from the report, once the meeting is over:
  it is a field the model fills (engine fields.rs). The collection must
  be chosen before the row is made, so a project wrongly guessed would put
  the meeting in the wrong place, where today it is one field to correct.
- A meeting on two projects is one multi-select, not two rows.
- Projects are not the same size: the largest reaches the limit first.
- Questions across projects ("every decision of November") would query
  every project's collection, each with its own fields.

A project's meetings are a view: a linked view of the year's collection
filtered on the project, in the project's page.

## How

- **A year's collection is found by its title**, "Logbook <year>" (any
  case), among the collections the parent shows or holds (`list_pages`).
  Renamed, it is no longer that year's: the next meeting of that year
  makes another.
- **One made before the years** (any other title) keeps its meetings and
  is read by Ask after the years; the new year's is made with its fields.
  Renamed "Logbook <year>", it is that year's.
- **A parent that is a collection itself** holds every year: it can hold
  no collection inside.
- **The latest year on top**: brainy adds an inline collection at the end
  of the page; logbook moves it right before the newest collection there
  (`move_before`), so text above the tables stays above. A meeting of a
  year older than every collection there (finished late) leaves its
  year's at the end. A failed move only warns.
- **The years before are sub-pages**: the parent shows this year's
  meetings, the ones looked at most, and a link per year before (one
  page per year with the collection inside would add a click and a level
  for logbook to look into). A linked view is not turned into a page
  (brainy refuses: its collection lives elsewhere); it stays, with a
  warning.
- **No icon**: brainy refuses one on an inline collection, and the
  collection would not be made.
- **Views are not copied**: a new year has brainy's default table; a
  board or a calendar of the year before is made again by hand.
- **Fields copied**: those `create_collection` makes from a name and
  options (text, number, select, multi-select, status, date, checkbox,
  url, email, phone, person, the times and authors); a relation, formula,
  rollup or button needs settings `query_collection` does not describe.
  A date is added if none is copied: the meeting's goes there.
- **Ask** makes its plan on the newest collection's fields, which the
  others were copied from. A query an older year refuses (a field it
  lacks) falls back, for every year, to the latest meetings and the
  search.

## Cost

Per meeting written: one `list_pages` of the parent and one
`query_collection` of its year's collection; at a year's first meeting,
one more each, a `create_collection`, a move and a `make_collection_page`. Per question: one query per
year (ten after ten years), in turn; the rows merged are at most the
plan's limit per year. Two meetings finished at once as a year begins
can both make "Logbook <year>": the first is written to after, and Ask
reads both.
