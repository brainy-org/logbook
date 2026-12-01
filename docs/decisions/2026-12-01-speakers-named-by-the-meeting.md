# Speakers named by what the meeting says

A speaker no voice named ("Speaker 2") gets a suggested name when the
meeting itself says it: someone addresses them by name and they answer,
or they say their own name. The model that writes the report finds it,
in the same request, with the words that show it; the engine keeps it
only if those words are in the transcript and hold the name; the
person accepts it with one click, which names the speaker and saves the
voice as any rename, or drops it. Never a rename by itself
(`crates/engine/src/report.rs`, `names`; docs/pipeline.md, "Report").

## Why this way

The participants' names were wanted for calls. Reading them from Teams'
window (its accessibility tree: on macOS AXUIElement reads the whole
web content, 1279 elements on a chat window) was rejected: it depends on
labels Teams translates and changes, and needs the Accessibility
permission. The calendar (Microsoft Graph, or macOS's EventKit) gives the
people invited, not those who spoke, and a sign-in or an account in
Calendar. What people say is there in every meeting, on any app, in a
room too, and needs nothing new: the report's model reads the transcript
already.

- **In the report's request**: a few lines of JSON after the Markdown,
  asked only when some speaker has no name; no second request with the
  transcript again.
- **Checked by the engine, not trusted**: the quote must be in the
  transcript (its words, punctuation, case and Markdown escapes aside),
  the name among the quote's words, the label one asked about; one
  speaker with two names, or one name for two speakers, keeps none. A
  name the model made up has no quote that passes. The client drops a
  name a speaker of the meeting already has.
- **A suggestion**: whom "Luca, can you send the slides?" names is the
  next voice that answers, which the model infers. It is right most of
  the time, and the person, who was in the call, knows. Accepted, the
  voice is saved, so the next meetings name them by voice, which is the
  lasting way.

## Seen

On a made-up Italian meeting with Claude Sonnet (the `claude` CLI):
Speaker 1, answering "Luca, ci mandi le slide del rilascio?", got Luca;
Speaker 2, saying "sono Giulia Neri del team QA", got Giulia Neri;
Speaker 3, never named, got nothing, and Paolo, named but not in the
call, was given to no one. The block was gone from the report.

## Not done

- A report kept by a meeting finished again (`report.md` in its pending
  folder) has lost its names: they are suggestions, and a report written
  again (after a rename) asks for them anew.
- The CLI keeps no meetings, so it shows no suggestion.
