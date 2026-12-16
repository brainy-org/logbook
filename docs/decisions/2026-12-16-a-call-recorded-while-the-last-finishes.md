# A call is recorded while the last meeting finishes

A meeting that has stopped and is finishing (final pass, report, brainy
page) no longer keeps the next one from starting: the recorder keeps it
behind the new recording until it ends
(`apps/logbook/src-tauri/src/recorder.rs`, `Recordings`). Only one
recording takes audio at a time, as before.

## What happened

With `calls.record` on, the second of two calls in a row was often not
recorded, and nothing said so. The recorder held one meeting from its
start to its page, so for the minutes the first took to finish it was
busy; the watcher (calls.rs) looks at a call once, as it starts, and one
that started in those minutes was neither recorded nor notified. The
pages hid their notice too. Found by reading the code, from a report of
calls often missed; the longer the finishing, the likelier.

## Why not something else

- **Recording the call once the last meeting has finished**: simpler, and
  it loses the first minutes of the call, where people say what it is
  about.
- **Leaving the finishing meeting to the pending ones** (finisher.rs):
  its session, with the final pass made as the meeting went, would be
  dropped and the rest sent again.

## What it costs

Two sessions at once for the minutes of the overlap, on the server or on
this computer: what a recording cut into meetings (client series.rs)
already does at each cut. Nothing per sample.

## What stays

- Two calls less than 10 s apart are still one call, in one meeting
  (`ENDED_AFTER`, `2026-12-01-a-call-s-end-ends-its-meeting.md`). If the
  first was stopped by hand, the second is then not noticed.
- On Android a meeting starts only when the last has finished: one
  foreground service keeps the process alive, and ends with its meeting.
