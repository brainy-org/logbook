# A call's end ends its meeting, on macOS and Windows

A meeting recorded in the Call mode stops when the call ends and is
finished as by Stop (final transcript, report, brainy page), whether it
was started for the call or by hand, before the call or during it, as
long as the settings' `calls.notice` is on. A meeting in Room or Room +
call never stops with the call. Calls are now noticed on Windows too,
by the capture sessions of WASAPI (`apps/logbook/src-tauri/src/calls.rs`,
docs/app.md). It extends `2026-11-10-calls-noticed-by-the-microphone.md`,
which tied only the recordings the call's notice started.

## Why a meeting started by hand

People press Record on the home page and then join, or join and then
press Record, rather than wait for the notice: such a recording went on
after the call until someone noticed, and its report waited with it. In
the Call mode the meeting is the call, so its end is the meeting's.

- **Only the Call mode**: in Room + call the people in the room usually
  go on talking after the remote ones leave; stopping there would cut
  the meeting. In Room there is no call to follow.
- **Only with `calls.notice`**: a person who never turned calls on is
  not surprised by a meeting that stops on its own. The settings' help
  says it.
- **Tied at the start, call or not** (`Calls::tie` in `start_meeting`):
  the watcher stops the tied recording at the next call's end. A
  meeting in the Call mode with no call ever noticed (a call in a
  browser) stops only by hand, as before.
- Rejected, **asking at the end** ("the call ended: stop?"): the person
  has left the call and often the computer; the meeting would wait, and
  the point is that it does not. The notification says it was stopped.
- Two calls in a row in one meeting become two meetings if more than
  10 s pass between them. Accepted: the second is noticed, and can be
  recorded, at once.

## Windows

Every 2 s, for each active capture device (`IMMDeviceEnumerator`), its
`IAudioSessionManager2` lists the sessions; an active one gives its
process (`IAudioSessionControl2::GetProcessId`). One snapshot of the
processes (ToolHelp) gives each process's executable and parent; the
process, or a parent up to four levels, named like a call app
(`ms-teams.exe`, `zoom.exe`…) is a call. The parents are there because
new Teams draws in WebView2 (`msedgewebview2.exe`, a child of
`ms-teams.exe`), which may be the one holding the microphone. A browser's
pages are children of the browser, never of a call app, so Meet or Teams
on the web stay unnoticed, as on macOS.

The cost is a few dozen COM calls and one process snapshot every 2 s, on
one thread, whatever the number of meetings: nothing per sample.

The toast comes from Tauri's notification plugin on Windows only: there
it uses WinRT's toasts, which work for an installed app (macOS keeps
UserNotifications, for the reasons in the earlier record).

- Rejected, **Teams' local API** on Windows: the same reasons as on macOS.
- Rejected, **the session's display name or icon**: apps leave it empty;
  the process is what is reliable.

## Seen, and not yet

The probe ran on Windows 11 (26100), over SSH, with a test program that
holds the default microphone through WASAPI, copied under call apps'
names: nothing open and another app (`recorder.exe`) are no call;
`zoom.exe` is a Zoom call; a `msedgewebview2.exe` started by
`ms-teams.exe` is a Teams call, through the walk up the parents; and
none once the microphone is let go. Sessions of a process in the SSH
session are listed like any other.

Not seen: the app itself on Windows (its watcher, the toast and the stop
need a desktop session) and a real call app, so the executables' names
are those the apps are known to ship, and which Teams process holds the
session is a guess the walk up the parents covers.
