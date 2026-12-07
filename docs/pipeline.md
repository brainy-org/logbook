# The live pipeline

What happens to a channel's audio between the socket and an utterance.
Code: `crates/engine/src/{channel,session,batcher}.rs`, run by the server
or, without `--server`, by the CLI itself (`crates/cli/src/local.rs`).
On the server the audio arrives in Opus (or PCM from an older client)
and is decoded before it reaches the session, sample for sample what the
client captured (docs/protocol.md, "The audio"); without a server there
is no codec.

```
audio ──▶ VAD stream (Silero) ── phrase closed at a pause ──▶ batcher ──▶ tdt-0.6b-v3
   │                                                                        │
   └──▶ diarization stream (Nemotron-3, 1.04 s) ──▶ turns                   │
                                     │                                      ▼
                                     └────────▶ speaker per word ◀── transcript
                                                     │
                                                     ▼
                                     utterances, in order, one per speaker run
```

## Phrases

- The VAD stream (`min_pause` 0.15 s, `min_speech` 0.25 s, `speech_pad`
  0.05 s) reports every pause from 0.15 s on; `Phrasing` decides which
  close a phrase: a pause of `--min-pause` (0.5 s), or any pause once the
  phrase is `SOFT_PHRASE` (6 s) long. A phrase still without a pause at
  `MAX_PHRASE` (20 s) is cut where it stands; a word on the cut can be lost
  or split. Every word waits for its phrase's end: continuous speech (a
  talk, a video) closed only at 0.5 s pauses made words wait up to 20 s.
- A clip is the phrase plus `CLIP_PAD` (0.1 s) on both ends.
- The channel keeps audio only back to the open phrase's start minus
  `KEEP` (2 s): a session of hours holds seconds of audio.

## Transcription

The ASR model (tdt-0.6b-v3) is offline, not a streaming model: it reads
whole phrases, which is why text arrives per phrase rather than per word.
The batcher thread owns every call to it. It takes the first phrase
waiting and whatever else is queued (up to `--max-batch`), and transcribes
them in one call; a phrase never waits for a batch to fill. The log line
`batch` gives the phrases, the audio, the compute time and the longest
wait in the queue of each call.

The model picks the language of each clip by itself (it takes no
language hint: the `_lang` functions of the C API are for prompt models),
and a short phrase alone can come out in another one: "Ma va là." read
as "Mais voilà.", two people talking Italian shown as English and French.
So each clip carries up to `--context` seconds (3) of the channel's audio
before the phrase; the words centred before the previous phrase's end
(by the VAD) are that phrase's again and are dropped
(`Channel::ready`, `Phrase::boundary`;
`docs/decisions/2026-10-24-audio-context-for-the-language.md`).

## Speakers

- Each diarized channel has its own diarization stream; streams are
  spread over `--diarization-contexts` copies of the model, and calls on
  one copy are serialized (`Model::serial`).
- A phrase leaves only once the stream's diarized time has reached its
  end: diarization trails the audio by up to its latency (1.04 s in mode
  `low`), so on a diarized channel the latency is about the larger of that
  and the transcription.
- Each word goes to the speaker whose turns (ended, plus those still open)
  overlap it most, or to the nearest turn up to 1 s away: the rule of
  brainy-worker's `_speaker_of`. Turns older than the oldest phrase still
  to place, minus 10 s, are dropped.

## Echo

Without headphones, the client first cancels the call from the mic's
audio (AEC3, `crates/cli/src/aec.rs`,
`docs/decisions/2026-10-24-echo-cancellation-on-the-client.md`): the
server gets the mic mostly without the call. What is left is filtered by
words.

A channel with `echo_of` (the mic, when the client records the call too
and the person has no headphones) is filtered against that channel
(`crates/engine/src/echo.rs`). Its utterances are held until the other
channel has sent everything up to their end (`Channel::settled`); then
each word that the other channel said within 0.8 s, as the same word or
one or two letters off in a long word, is dropped. Of an utterance with
echo, only runs of at least 3 words of its own are kept (someone talking
over the call); an utterance without echo is untouched.

- It needs both channels on one clock: the client's `Timeline`.
- While the call speaks, the mic waits for the call's phrase to close
  (seconds); when the call is quiet, it leaves at once.
- It compares words, so it fails where both copies are transcribed badly
  and differently (a robotic synthetic voice left fragments), and it
  cannot give back words of the person's that the call's covered: that
  is the canceller's job.
- `RUST_LOG=logbook_server=debug` logs every mic utterance with echo as
  the filter saw it, the words it kept in [brackets]: the meeting's words,
  in the server's log, only at debug.

## Final pass

The final pass follows the meeting instead of reading it once it ends
(`crates/engine/src/progressive.rs`), so what is left at the end is the
last minute or so, whatever the meeting's length, nothing reads a whole
meeting at once, and the speakers are not limited to the diarization
model's eight
(`docs/decisions/2026-10-24-speakers-across-a-long-meeting.md`). With
`final_pass`, the session records each channel as it arrives
(`crates/engine/src/recording.rs`: raw s16le in the server's
`--recordings`, or the CLI's pending folder, 32 KB a second per channel), and:

1. **Ranges**: the live channel tells where it is quiet
   (`Channel::quiet_point`: where the VAD last heard speech end, or a
   little before now in silence; never inside speech). Once a channel has
   45 s of new audio, its range from the last cut to the latest quiet
   point between 45 and 60 s on (or, with none there, the first one
   after 45 s) goes to the finalizer thread, one job at a time for every
   session; none while the session has more than 2 s of audio queued,
   until it is under 1 s (`HOLD_FINAL`): the live transcript first, the final pass catches up at
   the end (`docs/decisions/2026-10-29-a-server-on-a-cpu-falls-behind.md`).
   A pause before 45 s is never an end: taken as "the latest
   within 60 s" after more than 60 s of speech, it held the channel, and
   with it every channel's final segments, until the meeting ended.
2. **Words**: the finalizer reads the range from the recording, cuts it
   with Silero VAD into pieces of at most 30 s and transcribes them 8 a
   call.
3. **Speakers**: a diarized range is diarized alone (Nemotron-3, offline,
   on the final passes' context): at most eight voices in a minute, which
   the model's eight slots hold. The diarization and the voices hear the
   range conditioned (`crates/engine/src/conditioning.rs`: 100 Hz–7.5 kHz,
   one gain per range to -23 LUFS, ±30 dB, a limiter) when its speech is
   more than 10 dB from -23 LUFS, and as it came otherwise: a channel is
   conditioned from its first such range until two ranges in a row are
   within 7 dB, a switch cross-faded over 0.5 s. Its state (filters,
   gain, whether it is conditioned) is carried from the channel's last
   range in the `Range` and back in its result, so ranges join without a
   click; the words are read from the audio as it came. A table
   microphone, 15–30 dB under a headset, misses less speech so; audio
   at speech level, which the band-pass made worse, is left alone
   (`docs/decisions/2026-11-06-a-meeting-through-the-satellite.md`). Each slot's voice, from up to 30 s where
   it speaks alone, is a WeSpeaker embedding, matched to the meeting's
   speakers by cosine: above 0.45 the same speaker; two slots of one range
   never one speaker; only a voice of 4 s or more founds a new speaker (a
   shorter one joins the most similar above 0.2, or is no one); a slot
   heard alone for under 1.5 s has no voice, and its words go to the
   nearest turn (`crates/engine/src/speakers.rs`). A range's slots are its
   own, unrelated to the next range's: only voices link them, so the
   encoder (`--voice`) is required. The meeting has no limit of eight, and
   its numbering holds from the first minute to the last. A channel keeps
   64 speakers at most (`MAX_SPEAKERS`): past that, the one heard least
   recently is forgotten, and a voice like it later is a new speaker with
   a new number. Numbers are never given twice in a meeting, so those
   kept are not renumbered and the client's names hold; the voices sent
   and saved may skip numbers.
4. **Segments**: words become segments with brainy-worker's rules (a
   change of speaker, a pause of 1.2 s, a sentence end past 8 s, 30 s at
   most), and are sent as `final_segments` up to the earliest cut of all
   channels, so they come in order; a channel with `echo_of` stops 2 s
   before the cut of the channel it echoes, whose words the echo filter
   must have heard.
5. **The end**: after `stop`, every channel's rest is cut in ranges the
   same way; then `final` and `done`. The session lives until then even
   if the client has gone, and the result is kept under the `finalizing`
   id: the segments of the last ten minutes or so of meeting
   (`KEEP_SENT`), from `from`, not the whole meeting's. A client that lost
   the end has every segment before its last `until`, minutes behind at
   most; one whose segments stop before `from` uploads from there
   (docs/protocol.md, `GET /finals/{id}`). A session holds minutes of
   segments, not hours, on a server with tens of meetings.

A meeting read whole (uploaded with `POST /finals`, or kept by a client
without a server) goes through the same steps (`final_pass.rs`): each
channel is read once for its pauses (Silero VAD, ten minutes at a time; a
pause at a part's very end is not one), then range by range. Neither
holds a whole channel.

**Taken up, never started again.** A pass that stopped (the connection
was lost, the server restarted, the client crashed) goes on from where
its final segments stopped, with the speakers it had found: a session
opened again after a lost connection is sent the audio kept from there
(docs/protocol.md, "Reconnection"), and a pass at the end reads or
uploads only that. The client merges: the segments it kept before that
point, the new pass's after it (client `meeting.rs`, `merged`). A word
said across that point may be cut; a meeting of days with a lost
connection costs a minute or so of audio read twice, not days.

The recording is kept in files of 5 minutes per channel, and the files the
pass has transcribed past are deleted as it goes (`Recording::forget_before`):
the server holds minutes of a meeting, not hours (115 MB an hour a channel
otherwise, on a server with tens of meetings). What is left is deleted
when dropped (`Recording`, `RecordedFile`): when the session ends, with or
without a final pass, when the connection is lost, after an upload's pass; a server that dies leaves its files, and
deletes them when it starts again, having first taken the folder's lock
(a second server on the same folder is refused, not let loose on the
first one's live recordings). An uploaded meeting (`POST /finals`)
is decoded into the same files as it arrives and read by the same pass.

A pass's state and result are in the data folder, not in the recordings
folder (engine `finals.rs`): replicas sharing it answer `GET /finals/{id}`
for one another, while each runs the passes whose audio it holds. One
that stops leaves its running passes unknown within a minute
(`docs/decisions/2026-10-29-replicas-share-the-data-folder.md`).

## The page's clock

A meeting is shown from its first word (client `transcript.rs`,
`Writer::offset`): the page's header ("Recorded … · duration ·
speakers"), the default title, the history's start and duration, and
every turn's time, which reads 00:00 at the first word. The offset is
the start of the first final segment, down to a whole second, fixed
when the final transcript is made (`transcript_of`) and saved with the
writer in `meeting.json`, so a `finish` that tries again prints the same
clock. A meeting of notes only has 0. Nothing else moves: segments,
`until` and `final_until` stay on the meeting's samples. What
is printed and read back (the report's transcript, the app's turns) is
all on the displayed
clock
(`docs/decisions/2026-10-29-the-meeting-starts-at-its-first-word.md`).

## Report

Once the meeting is published, a language model can write its report
(`crates/engine/src/report.rs`), as Granola does: a summary, the notes
the person took during the meeting completed from what was said (nested
under each of their points, in their order), the decisions, the action
items with their owners, and the details: what else was said, by
subject, with its facts (names, numbers, dates, technical details, doubts
left open), at most about 1000 words. The details are there because the
page holds the report, the transcript only a sub-page under it: a report
of decisions and actions alone left a 96-minute call's facts (the system
being ported, the dates of the contract, the doubts of the customer)
only in the transcript. With notes, the details hold only the
subjects the notes do not cover. One request to the
model (`crates/engine/src/llm.rs`: an OpenAI-compatible API, or the
`claude` or `codex` CLI run as a subprocess, `llm_cli.rs`), with the whole transcript, up to
320 000 characters (six to nine hours). A longer meeting is reported in
steps, never cut (a report of part of a meeting reads as one of all of
it): the transcript is split between paragraphs into parts of 80 000
characters (two to three hours), the model takes detailed notes of each
in order (subjects with who said what, names and numbers exactly,
decisions, tasks with owners and dates, open questions, what touches the
person's notes; at most about 1500 words), and the report is written
from the notes as from the transcript. Notes still too long for one
request (a meeting of weeks) are taken again the same way. Ten hours
cost six requests instead of one. The transcript is the one
the client printed, with the names it gave the speakers: the server
never sees the client's voices, so the client sends the Markdown
(`POST /reports`, docs/protocol.md), not the segments. The server answers
it only with `--llm-url` or `--llm-provider claude|codex`; without a server the client asks the model
itself (`LOGBOOK_LLM_URL` or `LOGBOOK_LLM_PROVIDER`, the app's settings).

With speakers still without a name (`unnamed`: the labels no voice
named, "Speaker 3 (Luca?)" included), the model is also asked, in the
same request, who they are when the meeting makes it certain: someone
addressed by their name who answers, or someone saying it. It answers
after the report with a `<names>` block of label, name and the words that
show it, which `split_names` takes out of the Markdown. A name is kept
(`names`) only if its label is one asked about, the name is at most four
words and is among the words of its quote, and the quote is in the
transcript word for word (punctuation, case and Markdown escapes aside);
a speaker given two names, or a name given to two speakers, keeps none.
On a long meeting the notes of each part keep, in quotes, the words
where a labelled speaker is named. The client keeps them with the
meeting as suggestions (`Kept::name_hints`, without the names its
speakers already have); the person names the speaker from them, which
saves the voice as any rename, or says no. Never a rename by itself
(`docs/decisions/2026-12-01-speakers-named-by-the-meeting.md`).

For a call the person gave no title (`call`: the title of the call
app's window, as the app writes it, its words maybe in it), the model is
also asked for the meeting's title, after the report, in a `<title>`
block (`split_title`): the meeting's name the window holds without the
app's words, or a short one from what was said. One line of at most 150
characters, kept only when asked; the client makes it the meeting's
title (`docs/decisions/2026-12-01-a-call-named-by-its-window.md`).

## Fields

A meeting written under a parent page is a row of its year's collection
there, "Logbook <year>" by the meeting's start (client meeting.rs,
`Pages::meetings`). At a year's first meeting logbook makes it, inline in
the page above the newest collection there, which becomes a sub-page
linked where it was (the page shows this year's meetings, the years before
are a click away), made like the newest collection there
(brainy's `create_collection` with `like`: its properties, options and
views, no rows; a two-way relation becomes one-way), or with logbook's
own fields ("Date, Duration (min), Project, Topics, People,
Summary") when there is none (client brainy.rs, `Shape`). A parent that is a collection itself holds
every year. A collection made before the years (any other title) keeps
its meetings and is still read by Ask; renamed "Logbook <year>" it is
that year's. Its date is
set when the row is made: the meeting's start, with its time and its
zone's offset (`2026-12-04T09:34:00+01:00`; brainy keeps the instant and
shows it on each reader's clock); once the report is written, the report's
model fills the collection's other fields from it
(`crates/engine/src/fields.rs`, `fill_fields`, `POST /fields` on a
server): text, numbers, selects, multi-selects and checkboxes, by the
collection's own names and options, in the report's language. With
them go the collection's latest 40 rows, newest first (title, texts cut
to 200 characters, selects): a project the meeting does not name (a
ship, a colleague, a subproject) is given as the person files it, and a
value corrected by hand in brainy is an example for the next meeting. A
project neither the report nor the rows tell is left empty, never put
in a catch-all option ("Interno") as a guess: an empty field is seen, a
wrong one hides among the right ones
(`docs/decisions/2026-12-03-the-project-learnt-from-past-meetings.md`).
A select value the collection lacks is added as an option first (`extend`). The
fields are what Ask queries (client ask.rs): a question about the last
meeting on a subject is a filter and an order on them, which finds it
among ten thousand meetings as among ten; a search ranked by relevance
found an older one already among a hundred. A failure only warns: the
meeting is published without them, and writing the report again fills
them again.

A CLI answers with the account it is signed in with on that machine
(the person's subscription, no API key): one process per request, in an
empty folder of its own, with no tools, MCP servers, settings or hooks
(Claude: `--tools "" --setting-sources ""`; Codex: a read-only sandbox,
the instructions at the head of the prompt, since `codex exec` has no
system prompt), the prompt on stdin and the instructions in a file, so
nothing long goes on a command line. Whether it is signed in is asked of
the CLI itself (`claude auth status`, `codex login status`, about 0.2 s,
exit 1 when signed out) before a meeting with a report is recorded, at
the server's start and from the app's settings; a request that fails is
asked again, so a sign-in that expired during the meeting says how to sign
in rather than the CLI's own message. A request may take 600 s by default
(an API's, 120): a reasoning model on a meeting takes minutes. Each
request costs a process start (about a second) on top of the model's
time; on a server, `--report-parallel` bounds the processes as it
bounds requests
(`docs/decisions/2026-11-21-reports-by-a-cli.md`).

The report goes on the page under its header line, and holds the notes.
Without one (not asked for, or the model failed: a wrong key, a model
down), the notes go there as they were written, under "Notes", in the
report's place: a report written again later replaces them
(`meeting.rs`, `finish`). Notes written only into a report that failed
reach the page nowhere.

The report is written in the meeting's language, headings included. The
instructions say so in so many words and give the headings in two
languages: with an Italian example alone, Qwen3.8 27B wrote an English
meeting's report in Italian; with no example, an Italian meeting's
headings in English. A German meeting still gets English headings over
German text.

The page is made once the meeting is finished, after the report
(`meeting.rs`, `new_page`): its header line, and the report right under
it (`insert_under_header`); asked again, it replaces the blocks of the
last one (`history::Kept::report_blocks`). The transcript goes on a
sub-page of it, made before the report goes on the page
(`meeting.rs`, `put_transcript`;
`docs/decisions/2026-12-04-the-transcript-on-a-sub-page.md`). A
report that fails leaves the meeting published without it. A report
written is kept in the pending folder (`report.md`) until it is on the
page: a meeting finished again does not ask the model again.

A speaker renamed afterwards (the app's meeting page) is renamed on the
page (where the report names them) and in the history; the app then writes the report again with the
new names (docs/app.md). Renamed to another speaker's name, the two are
one speaker from then on: diarization split one person in two
(`Writer::rename`).

## Measured

On the dev Mac (M3, Metal), one session: the text of a phrase arrives
0.5–1.4 s after its last word with diarization, 0.5–1.0 s without. The
final pass read 23.6 s in 1.0 s and 45.3 s in 1.7 s. Load tests on this
machine say little about a server: see the decision records.
