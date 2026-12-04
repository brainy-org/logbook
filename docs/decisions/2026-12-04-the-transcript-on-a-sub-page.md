# The transcript goes to brainy, on a sub-page of the meeting's page

A meeting's transcript now goes to brainy too: on a page of its own,
"Transcript: <title>", made under the meeting's page (its row of
"Logbook 2026") right after it, before the report goes on it. brainy
shows it as a link at the end of the meeting's page, under the report,
after a blank line. It is always written, with
no setting to turn it off, and never expires on brainy: only the copy on
the computer does (`2026-12-01-kept-meetings-expire.md`). This replaces
`2026-11-02-the-page-holds-the-report.md`: the meeting's page still holds
the header and the report, never the transcript itself.

## Why

A report sometimes leaves out what the transcript has: a figure, a name,
who said what. With the transcript only on the computer of whoever
recorded it, nobody else could find it, and they could find it only until
it expired. brainy indexes pages in chunks (by words and by meaning),
which is what finding a detail in hours of talk needs, so it goes there
and not to Galley.

## What the old decision feared, and how it is answered

- **A report buried under pages of text.** The transcript is on its own
  page, so the meeting's page shows its header, its report, and one link.
- **Ask reading transcripts whole.** Ask reads the meeting rows its query
  finds, as before. When its search finds a transcript page, Ask takes
  only the passage around the words found (`EXCERPT_CHARS`, some minutes
  of talk, with the heading of the turn it starts in) and gives it to the
  model with its meeting's page, cited under that page's number (client
  `ask.rs`, `excerpt`). The cost of a question still grows with the
  meetings it reads, not with their length. The plan is told to give
  search words whenever the question asks about something said.
- **Every word said, by people who never used logbook, in a shared
  workspace.** This is what the owner chose. The page sits under the
  meeting's page and has the same readers. The README says so.

## How

- **A transcript page says which meeting it is.** Its first line is
  `Transcript of [<title>](<meeting page id>)`
  (`brainy::TRANSCRIPT_OF`), followed by the header and the turns. Ask
  knows a transcript by that line, and by the `parent: block <id>` that
  `fetch_page` gives for the same id. brainy's search results name no
  parent and no matched block, so this is the only cheap way to tell a
  transcript from another page and get back to its meeting.
- **The id is kept with the meeting's page** (`Page::transcript`, in
  `meeting.json` and in the history). It is saved as soon as the page is
  made, before any content goes on it. A `finish` that tries again
  replaces the content, and never makes a second page. A failure there
  keeps the meeting pending, like a failure to make the meeting's page.
  It happens before the report goes on the page, so a retry never puts
  the report there twice.
- **The page is written whole, in place of what it held**
  (`Brainy::replace_content`: the blocks deleted, then the Markdown in
  parts of at most 150 000 characters). This happens after a speaker is
  renamed or phrases are given a speaker (`rename_speaker`,
  `assign_phrases`). Only the speakers' labels change, so rewriting is
  simpler than renaming turn by turn, and these are rare acts of a
  person, not something done per meeting.
- **On kept meetings a failure is only warned of.** This covers sending a
  meeting to brainy, a rename, and writing the report again. Writing the
  report again also puts a transcript page that is missing (from a
  failure, or from a meeting published by an older version). Renaming
  the meeting renames its transcript page.
- **An expired meeting writes nothing.** Its transcript is no longer on
  the computer, and the one on brainy stays as it was.
- **The link at the end, after a blank line.** brainy puts a new
  sub-page's link at the end of its parent, and the report goes right
  under the header, so the link ends up below the report. A paragraph
  holding only a zero-width space parts the two (`brainy::BLANK`). brainy
  keeps no empty paragraph from Markdown, drops one made only of spaces
  (a no-break space too), and shows `&nbsp;` as written.

## Rejected

- **The link at the top, under the header**, with the report inserted
  after it. brainy moves a sub-page only next to another page, so that
  was the only way to get it there. Tried, and not liked.
- **A "Transcript" column holding a URL.** brainy shows the raw address
  and opens it in a new tab.
- **The transcript at the end of the meeting's page**, which is how it
  was before 2026-11-02. It buries the report again, and Ask would read
  hours of text for every meeting.
- **Galley.** brainy chunks and indexes pages the same way, and a second
  service would mean a second token and scope for logbook.
- **Ask reading the local transcripts.** Only the person who recorded a
  meeting has its transcript, and only until it expires.
- **A setting to turn it off, and expiry on brainy.** The owner chose to
  have it always on and never expiring. Expiry would lose the detail
  again after a year, and depends on the computer that wrote the page
  still being in use.
