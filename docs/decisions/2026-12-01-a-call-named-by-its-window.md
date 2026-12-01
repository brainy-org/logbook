# A call is named by the window that opened with it

A call noticed on macOS or Windows takes its name from the title of a
window of its app that opened from 60 s before the call on: what comes
before the title's first ` | `, unless it is only the app's name. The
name shows in the notice and the notification, and becomes the title of
the meeting tied to the call unless the person gave it one
(`apps/logbook/src-tauri/src/calls.rs`, `Namer`; docs/app.md).

## Why the window that opened with the call

Teams' titles are "<what it shows> | <organization> | <account>" for
every window. The main window's first part is its view ("Chat",
"Calendar", in the app's language), so a list of views to skip would be
a list per language that breaks with each new view. The meeting has a
window of its own that opens when it is joined (a pre-join screen, then
the meeting), so "new since the call" picks it in any language without
knowing Teams' views. 60 s covers an app that opens its meeting before
the microphone (Zoom joins the audio after the window). A window kept
from before is not the call's: none at all is better than a wrong name,
since a wrong name ends up as the brainy page's title.

- The chosen window stays the call's until it closes, and its title is
  followed: a pre-join screen's title becomes the meeting's. A window
  that opens later (Teams' compact view) does not take its place.
- A person's title is never replaced: the recording takes the call's
  name only when its title is empty, or still the name the call gave it.

## Rejected

- **The calendar** (Graph, Outlook): the meeting's real title, but a
  Microsoft 365 sign-in for the app, and nothing for calls made on the
  spot or a meeting that is not the one planned at that time.
- **Teams' local API**: it says whether a meeting is going on, not its
  title.
- **Accessibility** (the window titles through AXUIElement on macOS): a
  permission of its own, while the Screen Recording one the window list
  needs is the one screenshots ask for already.

## Cost

One window list every 2 s (CoreGraphics on macOS; `EnumWindows` and the
process snapshot on Windows), only with `calls.notice` on: a few
milliseconds on one thread, whatever the number of meetings. What it
keeps is a first sight per window open, never more than the windows open.

## Found on the way

- On macOS the titles came through CoreGraphics for a process whose
  terminal has the Screen Recording permission; Teams keeps a hidden
  layer-0 window titled "Teams NRC", skipped like "Microsoft Teams".
- On Windows 11 (26100), over SSH, a test program named `ms-teams.exe`
  holding the microphone with a window titled "Weekly sync | Contoso |
  …" gave a Teams call and that window (`zoom.exe` with "Zoom Meeting":
  a Zoom call and its window, a title that names nothing). Only with the
  visibility check taken out: an SSH session's processes run in a
  window station that is not interactive (`Service-0x0-…`), where no
  window is ever visible. In a desktop session the meeting's window is
  visible, minimized too; the check stays, for the hidden windows apps
  keep with a title.
