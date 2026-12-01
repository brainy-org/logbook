# Kept meetings are listed by their summaries, and their transcripts expire

The app lists its kept meetings from a summary beside each one
(`<data>/meetings/<id>.summary`), never from the meetings, and shows the
latest 100 with the earlier ones on request. A meeting on a brainy page
loses its transcript and screenshots on the computer after the settings'
months (`meetings.keepMonths`, 12 by default, 0 for never), keeping its
title, notes, report and link (`crates/client/src/history.rs`,
`history::expire`; docs/app.md).

## Why

Measured on one person's computer after a month: 42 meetings, 3.5 MB of
meetings (85 KB each, 300 KB for an hour and a half) and 9.1 MB of
screenshots in 5 of them. The disk is not the problem: some 150 MB a year.

- **The list.** `history::list` read and parsed every meeting, transcript
  included, at each refresh of the sidebar: some 40 MB after a year,
  growing for ever, as the bounded-state rule says it must not
  (`2026-10-29-bounded-meetings.md`). A summary is a few hundred bytes:
  some 150 KB after a year. The sidebar rendering hundreds of rows at
  each refresh is bounded the same way, by `SHOWN`.
- **The transcript.** The page holds the report, never the transcript
  (`2026-11-02-the-page-holds-the-report.md`), so the transcript lives on
  the computer only, with what other people said in the call, and kept
  it for ever. A year leaves time to name speakers and write a report
  again, which need it, and then it goes.

## How

- A summary is written after its meeting (`history::save`), so one older
  than its meeting, missing (meetings kept before summaries) or
  unreadable is made again from the meeting by `list`, once; it moves
  with its meeting to the trash and back. A file per meeting, replaced
  whole, like everything else in the data folder.
- `expire` reads the summaries only, and loads each meeting it expires
  once: an expired one says so in its summary. It runs at the app's
  start and every 6 h, for an app left running for weeks.
- Expired, a meeting has no utterances, no screenshot folder and no
  voices kept to be named (voices.rs), and `expired` is its date.
  `ensure_transcript` refuses to name its speakers or write its report
  again; its page says the report and screenshots are in brainy.

## Rejected

- **Removing the whole meeting** at the end: its report and link in the
  list are what finds the page again, and weigh nothing.
- **Expiring a meeting on no brainy page**: the computer holds its only
  copy, of the report too. It stays until deleted by hand.
- **Going through the trash** as a delete does: nothing to undo but the
  transcript, and an undo of minutes for a choice made a year before is
  noise.
- **One index file for every meeting**: several processes (the app and
  `logbook finish`) write meetings; a shared file written by both loses
  one's change, which is why the data folder is a file per record
  (`2026-10-29-replicas-share-the-data-folder.md`).
