# A kept meeting's audio stays for a few days, to be heard again

**Verdict.** The app keeps a meeting's audio, compressed, beside the kept
meeting for the settings' days (`meetings.keepAudioDays`, 3 by default, 0
for none), so that each phrase of its transcript can be heard again: to
tell by ear who a speaker is before naming them. The pending folder's
raw files are compressed as they go (Opus, 16 kbit/s, a file per 5
minutes), the folder moves to `<data>/meetings/<id>.audio` when the
meeting is kept, and goes after its days, with the meeting, or with its
transcript (`crates/client/src/clips.rs`, `history::expire_audio`). The
CLI keeps none. This amends "the audio stays only until the final
transcript has read it" (`2026-10-24-the-client-keeps-the-meeting.md`).

## Why

Naming a speaker saves their voice under that name for every later
meeting (`2026-10-27-speakers-named-by-voice.md`). The transcript says
what a speaker said, not how they sound: in a call of six, "Speaker 3"
asking a question is anyone. A voice saved under the wrong name names
the wrong person in every meeting after it, silently. Hearing a phrase
settles it in a second.

A few days because naming happens in the days after a meeting, while the
person remembers who was there; after that the audio is the voices of
everyone in the call kept for nothing.

## How

- **Compressed as the raw audio goes, not at the end.** `trim` deletes the
  pending folder's 5-minute files as the final segments pass them; a
  meeting with `Saved::keep_audio` compresses each one first (2 s for 5
  minutes of a channel on the dev Mac, on a blocking thread:
  meeting.rs's `publisher` runs each step with `spawn_blocking`). The last
  minutes are compressed by `save_final`, inside `finish`: up to 2 s a
  channel. Compressing it all at the end would hold the whole meeting raw
  on disk (115 MB an hour a channel) and take minutes after a long one.
- **A file per 5 minutes, by channel name** (`mic-0.lbo`): a phrase is
  read by decoding its 5 minutes only, 70 ms, whatever the meeting's
  length. One stream per channel would need an index or a decode from
  the start (seconds for an hour).
- **16 kbit/s**, half the upload's: 0.5 MB for 5 minutes, some 6 MB an
  hour a channel; three days of four hours a day with two channels,
  some 150 MB.
- **The page plays raw samples** (`phrase_audio`: f32 at 16 kHz, a binary
  answer, the phrase with 0.3 s around it, at most 2 minutes) through Web
  Audio: no media URL for the content security policy to allow.
- **Expiry by the folder's time**: when its last file was written, at the
  meeting's end; checked with the transcripts' expiry, at start and every
  6 hours. Trash, restore and purge move or remove it with the meeting.

## Costs

- The voices of everyone in the meeting stay on the person's computer for
  days, in the clear, as the transcript does for months. The settings
  say so, and offer "Don't keep".
- CPU during a meeting: 2 s a channel every 5 minutes, under 1 % of a core.

## Rejected

| What | Why not |
|---|---|
| Keep the raw files | 115 MB an hour a channel |
| Keep the live socket's Opus frames | a meeting transcribed in this process has none, and a reconnection leaves a gap |
| Compress on the capture thread, as it is written | per-frame work on the path every sample takes, for audio that is raw on disk anyway |
| Keep the audio of a speaker's phrases only | which phrases matter is known only once the person looks |
| Keep it in the CLI | the CLI keeps no meeting to listen to (`Saved::keep`) |
