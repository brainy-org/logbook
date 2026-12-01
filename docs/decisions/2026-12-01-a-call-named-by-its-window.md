# A call is named by the window that opened with it

A call noticed on macOS or Windows is named from the title of a window
of its app: the first that opened from 60 s before the call on, or
else the latest other than the app's main one. The title is read
without knowing how the app writes it: the parts every other window of
the app shares, addresses and the app's own name are dropped, and the
rest is shown as it is. The meeting's title is made from it by the
report's model, which also runs for the report, unless the person gave
one (`apps/logbook/src-tauri/src/calls.rs`, `Namer` and `call_name`;
engine `report.rs`, `TITLE`; client `meeting.rs`, `finish`;
docs/app.md).

## Why the window that opened with the call

Every Teams window has a title of that kind, its view first. The main
window's first part is its view ("Chat", "Calendar", in the app's
language), so a list of views to skip would be a list per language that
breaks with each new view. The meeting has a window of its own that
opens when it is joined (a pre-join screen, then the meeting), so "new
since the call" picks it in any language without knowing Teams' views.
60 s covers an app that opens its meeting before the microphone (Zoom
joins the audio after the window).

- The chosen window stays the call's until it closes, and its title is
  followed: a pre-join screen's title becomes the meeting's. A window
  that opens later (Teams' compact view) does not take its place.
- No window opened within 60 s: a pre-join screen, or a lobby, can stay
  open for minutes before the microphone. The latest window with a name
  other than the oldest, which is the app's main one, is taken, and
  chosen again at each look, so a window opening with the call takes its
  place. With Logbook started after the app every window is first seen at
  once: their ids order them (on macOS window numbers grow; on Windows
  handles do not, and the main window may be taken; the report's model
  then has a view's name to make a title of). Windows open at Logbook's
  first look are never "opened with the call": installed and started a
  minute before a call, it took Teams' main window ("Chat | <person>"),
  the oldest of those all first seen at once.

## Why the model makes the title, not a rule on the title's parts

The first real call (Teams on macOS 27, in Italian) had the window
"Partecipazione alla riunione | <meeting> | <org> | <account>": the
meeting's name second, after words of Teams', not before the first
` | ` as the first rule had it (it would have named every meeting
"Partecipazione alla riunione"). A rule for which part is the name holds
until the app changes its titles, and differs by app and language.

- **Live**, nothing is assumed of the format: what every other window of
  the app has too (the organization, the account, found by comparing,
  not listed) and parts with an address go; the rest is shown, the
  app's words with it. A word too many, never a wrong name.
- **At the end**, the report's model gets that name with the transcript
  and gives the meeting's title in a `<title>` block: the meeting's name
  without the app's words, in any format or language, or a short one
  from what was said when the window names nothing. One request: the
  report's. Without a report, or if the model gives none, the name as
  shown is the title.
- A person's title is never replaced: the call's name goes beside it
  (`call`), never in it, and the model is not asked for a title then.
  The title field shows the call's name as its text, to be edited (a
  placeholder cannot be: the first try showed the name and let nobody
  change it); a title left equal to the call's name is still the call's.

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
The title adds a few lines to the report's request and its answer, once
per meeting.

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
