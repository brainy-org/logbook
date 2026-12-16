# The app

`apps/logbook`, one app for the desktop (macOS, Windows) and Android: Tauri 2, the pages in React (`src/`, the family's look: brainy's, with
Bosun's typeface and colours; copied from galley-client's app), the Rust side in `src-tauri/`. Why it
is built so: `docs/decisions/2026-10-27-desktop-app.md`. The same app
builds for Android, as a recorder for a server ("Android" below).

| File | What it does |
|---|---|
| `src-tauri/src/lib.rs` | the commands the pages call; the data folder (the CLI's; the app's own on Android); how the local models get ready (`models`: fetched with their bytes, all files together, loaded, ready, failed; `models_state`, `load_models` to try again); signing in to brainy in the browser (`brainy_sign_in`, `_cancel`, `brainy_sign_out`: docs/decisions/2026-12-02-signed-in-to-brainy.md) |
| `src-tauri/src/recorder.rs` | the recording, one at a time, beside those stopped before it and still finishing (`Recordings`: the pages are shown the latest, and what they send for a meeting names its recording, `State::id`, and its `part`; on Android none starts until the last has finished, the service being one; docs/decisions/2026-12-16-a-call-recorded-while-the-last-finishes.md): `series::meetings` run with the settings' channels and the default limits (a meeting closes after 15 minutes without a phrase, or at 8 hours), events to the pages (`meeting-state`, whose `part` counts the meetings of the recording; `utterance`, on the recording's clock; `levels`; `meetings-changed` or `meeting-failed` for a meeting that ends while the next records; `meeting-done` or `meeting-failed` at the end, `meetings-changed` in place of `meeting-done` for one that ends behind a later recording, which stays in view) |
| `src-tauri/src/settings.rs` | `settings.json` in the app's config folder (the meeting's `Mode`, chosen on the home page and saved by `start_meeting`, decides the channels: the call, the microphone diarized); the server's token, brainy's sign-in (`BrainyGrant`, renewed by one `Keeper` for the whole app: `signed_in`, `sign_in`, `sign_out`) or token, and the model's key in `secrets.json` beside it (mode 600); the backend, one `Local` kept while its model settings stay the same (the models load once) |
| `src-tauri/src/calls.rs` | macOS and Windows: a call noticed as it starts and as it ends. Every 2 s the system says which processes have an input running (`probe`): on macOS CoreAudio's process objects (14.4), matched by the start of the bundle id (`com.microsoft.teams` for Teams' helpers…); on Windows the active sessions of every capture device (WASAPI, `IAudioSessionManager2`) and each one's process, matched by its executable's name or a parent's up to `PARENTS` levels (new Teams' audio runs in its WebView2, `msedgewebview2.exe`, a child of `ms-teams.exe`; a browser's pages are never children of a call app). One of them is a call, the microphone free for 10 s its end. The call's name (`Namer`) is from the title of a window of its app: the first with a name that opened from 60 s before the call on (`OPENED_BEFORE`), kept until it closes, its title followed as it changes; without one, the latest other than the app's oldest window (its main one), a pre-join screen open for minutes, chosen again at each look. The windows open at the first look (Logbook started after them) never count as opened with the call: started a minute before a call, it took Teams' main window. The title is read without knowing the app's format (`call_name`): cut by ` | `, it loses the parts every other window of the app has too (Teams' organization and account), any part with an address, and parts that are only the app's name ("Zoom Meeting"; "Teams NRC", a hidden window Teams keeps); the rest is the name, words of the app included ("Partecipazione alla riunione | Weekly sync"). Windows' first sight is kept only for those open, and looked at only with `calls.notice`. macOS: CoreGraphics' window list (titles need the Screen Recording permission; without it no name), each owner's bundle id by `NSRunningApplication`; Windows: `EnumWindows`, a visible window's process (or a parent) a call app. Its titles are logged as the call starts, to check the rule on real calls. The name goes in the `call` event and the notification, and to a tied recording as its `call` (`Recorder::set_call`, never its title): shown as the title field's text while the person has typed none (text to edit, not a placeholder, which cannot be edited; changed, it is their title; left as it was, it is still the call's), and kept with the pending meeting (`Saved::call`), whose report's model makes the meeting's title of it unless the person gave one (client meeting.rs, `finish`; without a report, or if the model gives none, the name itself). With the settings' `calls.notice`, a notification (macOS: UserNotifications, asked for before each one: macOS asks the person once; Tauri's notification plugin, on the deprecated NSUserNotificationCenter, delivered nothing and never asked; shown as a banner even with Logbook in front, by its delegate (`presenter`), else macOS puts it only in the Notification Center; refused, the call's `notificationsOff` and the notice's Turn them on, `open_notification_settings`; none outside an `.app`, as in `scripts/app.sh dev`: UserNotifications throws for a process with no bundle, which aborts the app. Windows: a toast through Tauri's notification plugin, called from Rust, so no capability) and `call` to the pages (their notice's Record is `start_call_meeting`); with `calls.record` too, recorded at once (`record_call`: the mode last chosen if it takes the call, else Call). A recording tied to the call (`Calls::tie`) stops at its end, is finished as by Stop and says so in a notification: one started for the call, or by hand in the Call mode with `calls.notice` on (`start_meeting`), whether the call is going on or starts later. One in Room or Room + call never does: the room goes on after the call. Why the microphone: `docs/decisions/2026-11-10-calls-noticed-by-the-microphone.md`; why hand-started meetings and Windows: `docs/decisions/2026-12-01-a-call-s-end-ends-its-meeting.md` |
| `src-tauri/src/updater.rs` | desktop: new versions from the GitHub releases (`plugins.updater` in tauri.conf.json: `releases/latest/download/latest.json`, which `scripts/release.sh` attaches, every file signed with the updater's key, its public half in tauri.conf.json), looked for 20 s after the start and every 6 hours (`update` to the pages, `update_state`, `check_update`); `install_update` refused while a meeting is recorded, the download's progress (`update-progress`), then the app restarted: on macOS by a detached shell that waits for the process to be gone, then for LaunchServices to forget it, and opens the bundle (`open -n`), never `app.restart()`, whose new process would come after the exit event, where `parakeet::exit` ends the app first; on Windows the passive NSIS installer closes and reopens it. No release published (GitHub's 404, `ReleaseNotFound`) is no newer version, not an error. A draft release is not `latest`: nobody is offered it until it is published. Why: `docs/decisions/2026-11-21-the-app-updates-itself.md` |
| `src-tauri/src/logs.rs` | crates/client's `tracing` lines to the pages (`log`) |
| `src-tauri/src/finisher.rs` | the meetings left pending finished while the app is open, desktop and Android alike: `finishing::finish_all` with `wait`, at the app's start, at a recording's end, from Finish now or Try again (`finish_pending`) and when the settings are saved (a token or an address changed); each meeting's state to the pages as it changes (`finishing`: its step, `meeting::Step`, and how far, or what stopped it, `finishing::Problem`, and when it is tried again), kept for `list_pending` |
| `src-tauri/src/screenshot.rs` | the desktop's screenshots for the notes: the screen under the pointer (xcap), the app's window hidden while it is taken when it is in front, or on macOS an area (`screencapture -i`, the system's ⌘⇧4 selection, Esc to give up); the buttons (`take_screenshot`) or `SCREEN` (⌘⇧1, Ctrl+Shift+1) and `AREA` (⌘⇧2), macOS's order without its keys, registered only while a meeting is recorded (`screenshot` events); the system's shutter sound for both, so a screenshot taken from another app is heard; the `shot` scheme the pages load them from |
| `src/App.tsx` | the frame; the recorder's state lives here, across views (the live transcript's last 300 phrases: a meeting of hours has tens of thousands); whether brainy is set up (`brainyConfigured`: on, its address and a token), read at the start and after the settings are saved: without it the pages offer nothing of brainy's (Open in brainy, Send to brainy, Ask) |
| `src/components/AskPage.tsx` | questions about past meetings, as a conversation (the sidebar's Ask, only when brainy is set up): `ask_meetings` with the question and the earlier turns answered (client `ask.rs`, engine `answer.rs`). Only the meetings under the settings' meetings page (none set: an error), resolved once per address and parent (`App::scope`): the settings' language model (`Settings::llm`, whichever transcribes; never brainy's) makes the question a query on their collections' fields (one per year, "Logbook 2026", all queried) (filters, order, how many rows), brainy runs it, its search adds the meetings whose fields do not name the subject, and the model answers from the pages read (too many for one request: notes of them in groups first, the page showing where it is from `ask-progress`), citing them as `[n]`, listed under it with their dates (the row's date field): a meeting kept here opens here (matched by page id), another page in brainy; under them what was looked at (`looked`: the query in words), and each answer's query goes back with the next question (`query`), so a follow-up keeps it. The conversation lives in App.tsx, across pages, and is not saved; New conversation empties it. Why: `docs/decisions/2026-11-30-questions-answered-by-logbook.md` |
| `src/components/UpdateNotice.tsx` | the newer version's notice, bottom right (not over a call's notice): Install, disabled while recording, its download's progress, or its error; closed, back at the next look |
| `src/components/Home.tsx` | before a meeting: its title and mode (Call, In the room, Room + call) with what each records, who is expected among the voices known by name (none: every voice; a field that offers up to 6 matching names, only the people chosen shown, so hundreds of voices take no room; `Publish::expected`, client voices.rs); the page is centred with `justify-center-safe`, so a page taller than the window starts at its top instead of losing it, what will happen to it, the pending meetings |
| `src/components/PendingMeetings.tsx` | the pending meetings on the home page, oldest first: each one's step with a bar where it says how far (sending, the server's pass), the time it has taken otherwise; what stopped it (the server or brainy not reached, with the countdown to the next try; a token refused, with Open settings; refused or failed, with Try again) and its full error under Details |
| `src/lib/finishing.ts` | the steps' labels and how far they are, and the problems' texts, for the card and the recorder's pill |
| `src/components/Recorder.tsx` | notes, live transcript, the meter and stop; drawn again (`key`: the state's `part`) when the recording's next meeting starts, its notes empty; its notes asked of the app (`meeting_state`) each time it is drawn, back from another page too, never taken from the last `meeting-state` event, which leaves them empty: an editor drawn empty sends its first key over the notes typed before; a screenshot put where the cursor is (or was last); the title edited in place, sent as the notes are (`set_title(part, title)`: this meeting and the next ones of the recording, `series::Notebook`); no speaker is named while it records (`docs/decisions/2026-11-04-speakers-named-during-the-meeting.md`) |
| `src/lib/shots.ts` | the screenshots' `shot` addresses and shortcuts (their lines in the notes, `![Screenshot 10:32](screenshot-….png)`, are crates/client `shots.rs`) |
| `src/components/NotesEditor.tsx` | the notes, edited as they look, for writing while listening (from a UX review): paragraphs, headings 1–3 (Backspace at the start makes a paragraph), lists, actions (`[] `), code (left with Enter on an empty last line, ⌘Enter or Esc), screenshots (a block with its caption: a click selects, a double click, Space or its button enlarges, draggable; put in place of an empty line, or after the line being written without moving the cursor); no quotes, rules or strikes, no toolbar or menu; a paragraph always last. In and out as Markdown (tiptap-markdown), the form the client keeps and the report reads: a screenshot is written as a block of its own (`addStorage`), or the next block starts on its line; any image that is not a screenshot is left out |
| `src/index.css`, `src/components/form-styles.ts`, `src/components/Notice.tsx` | the look, one with brainy, Galley and Bosun: brainy's base styles and controls (`form-styles.ts`, copied from brainy), with the family's Inter (`cv11`, `ss01`; Geist Mono kept) and Bosun's colours on Tailwind's names by role (`neutral-*` greys of one cool hue, the teal `accent`, `accent-fill` under `accent-fg`: dark text on the bright teal of the dark theme, never `text-white`; `red-*` a failure and an irreversible fill, `amber-*` a warning, `green-*` done, `blue-*` a step to take), each pair's WCAG ratio in a comment. The family's shared patterns (bosun/web/CLAUDE.md): a `Notice` toned by its meaning (`error` only for a failure, `warn`, `info`) with its action as a button; something folded away a `Disclosure`; an icon-only button `iconButtonClass` (32 px, 44 on touch) with `aria-label` and `title`; one primary per row of actions; section headings in sentence case, never small uppercase labels; a pill only for an exception. Why: `docs/decisions/2026-12-03-the-family-s-new-look.md` |
| `icon-source.png` | the app's icon, as the family's: the dark theme's teal fill (#2cc0ae) under a near-black sign (#04201d): every size, the `.icns`, the `.ico` and Android's launcher icons (`gen/android/.../mipmap-*`, adaptive on a white background) are made from it with `pnpm tauri icon icon-source.png` in `apps/logbook`, then `src-tauri/icons/ios/` removed (no iOS app). Android's were Tauri's own logo until 2026-12-03 |
| `src/components/Shots.tsx` | a screenshot over the whole window, from the report or the notes |
| `src/components/ModelsProgress.tsx` | the models' download and loading as a bar, on the home page and in the live transcript until they are ready |
| `src/components/MeetingPage.tsx` | a kept meeting: its title edited in place, saved on Enter or on leaving the field, Escape gives it up (`rename_meeting`, client `meeting::rename_meeting`: the brainy page renamed first, then the kept meeting; empty is "Meeting <start>"; not while the report is written or the page sent, which load and save the kept meeting and would undo it); Send to brainy for one published without it, Open in brainy for one with a page, both only when brainy is set up (brainy off in the settings when it ended: `send_to_brainy`, client `meeting::send_to_brainy`, a new page under the settings' parent with the report, or the notes, under its header, and the transcript on a sub-page; Write it again rewrites the report of a page there is, and puts a transcript sub-page that is missing; a rename of a speaker, or phrases given one, writes the transcript sub-page again), report, notes (the same editor, saved 400 ms after typing stops, on blur and on leaving; the report and the brainy page are not rewritten), transcript (a phrase after 30 s of silence shows its time, any on hover, with ▶ to hear it while the meeting's audio is kept: `phrase_audio`; a turn's speaker, when it can be named, opens the chips' naming field in its place (`NameForm`, one field open at a time, from the chips or a turn: `Naming`); a turn with no speaker's voice ("Unknown speaker": the call's words no diarized turn covers, mostly a short "Okay" or "Mm-hmm" over someone else, often several people, so never named all together) opens the same field for that turn's phrases only (`byHand`, `assign_phrases`, client `meeting::assign_phrases`, `Writer::assign`): the meeting's speakers offered first, any name, or "Unknown speaker" again; no voice saved, the report written again as after a rename; a rename of the speaker they were given carries them along; `get_meeting` sends the times on the displayed clock, 00:00 at the first word, as the page has them), renaming speakers (the field searches the voices known by name as the name is typed, those the speaker's voice is close to first, marked: `speaker_candidates`, from the voices kept for the last 20 meetings; the meeting's other speakers offered too, marked "same speaker": a name another speaker has joins the two into one (one person split in two by diarization: `Renamed::merged`, client `meeting::rename_speaker`; the transcript, its header, the page's header and the chips list them once; the voice saved under it only when it is a person's name, `Writer::person`, both voices then the person's prints, `voices::name`), never under "Speaker 2"; arrows and Enter pick one, Enter again names; a voice that sounds like someone else's, or unlike the name's own, is not saved, and the notice offers to save it anyway (`voice_doubt`, `save_voice`, `Library::doubt`); the report written again 8 s after the last rename, or on leaving the meeting, never while a name is being typed or one is being written: `write_report` and `rename_speaker` each load and save the kept meeting, and one would undo the other); the names the meeting itself gives to speakers without one (`nameHints`, engine report.rs), each with the words that show it: "Name them X" renames as the speaker chips do (their voice saved too, the report written again), × drops it (`dismiss_name_hint`); a meeting whose transcript expired shows none |
| `src/components/VoicesPage.tsx` | the voices known by name, a page of their own (the sidebar's Voices, or Manage voices in the settings), made for hundreds of people: searched as one types (any case or accent, ⌘F), sorted by when they were last heard (`Person::last_heard`: the latest meeting a speaker took their name in by voice, kept at the meeting's end by `voices::heard_in`, or the latest print's; linked when the meeting is still kept) or by name, either way round (newest or oldest first, A–Z or Z–A), those with no print of 30 s (`GOOD_ENROLL`) marked "Needs more voice" and filterable; renamed in place (`rename_voice`, `Library::rename`: refused onto someone else's name, any case; meetings already written keep the old one) or forgotten after asking (`forget_voice`) |
| `src/lib/platform.ts` | `android`: what the pages hide or say otherwise on a phone |
| `src/components/SettingsPage.tsx` | the settings (Calls, macOS and Windows only: noticed, and recorded at once; brainy's account: Sign in with brainy (it saves the settings first: the sign-in is for the address saved) or Sign out, a personal token on Android; brainy's parent page, checked by "Save and check": `check_brainy` resolves it; the language model of the report (and of Ask: shown with a server too when brainy is on, since a server writes the reports but never answers Ask): a provider, its address kept and the provider read back from it, then one of the models it lists at `/models`: `list_models`, engine `llm::models`; or the claude or codex CLI, `model.provider`, whose `list_models` is the sign-in check, run when it is chosen and when the page opens), how many voices are known by name with a link to their page, the data folder; desktop: the version and Check for updates |

## Language

The interface speaks the system's language: Italian when the system's
first language is Italian, English otherwise, read once at the start
(`src-tauri/src/language.rs`, `sys-locale`; the `system_language`
command). The pages ask before the first is drawn (`main.tsx`): the
webview's own `navigator.language` is the bundle's, English, whatever the
system's. Every text a page shows goes through `t()` (`src/lib/i18n.ts`)
with its English as the key and `{name}` placeholders, never a template
literal or pieces joined, and is called while drawing, never in a
module-level constant (made before the language is known); dates take
`locale()`. The Italian is in `src/i18n/it/*.json`, one file per group of
pages; a text missing there shows in English, and `pnpm i18n:check` lists
the missing, the unused and the placeholders that differ. The call's
notifications are made in Rust in both languages (`calls.rs`). What is
not the interface stays as it is: transcripts, reports, the speaker
labels ("Speaker 2", "Unknown speaker", made by the client and compared by
the pages), errors from the Rust side, the logs.

## Traps

- **What a meeting does is decided in crates/client** (`meeting.rs`):
  the app only chooses its options (`Settings::publish`, `sources`). A
  step added in `recorder.rs` is a step `logbook finish` skips for the
  same meeting left pending.
- **Pending meetings are finished through `Pending::claim`**
  (`finisher.rs`): a meeting the recorder (or a `logbook finish`)
  holds is left to it. `Pending::open` only reads, for the list.
- **A run of the finisher is started again, never cut short.** Asked for
  while one goes on, it ends that run before its next meeting (or its
  wait), then starts one with the settings then. Stopping a run in the
  middle of a meeting would drop it between a brainy write and the note
  of it, and the next attempt would write that part again.
- **Voiceprints never go to the pages.** `list_voices` sends each
  person's name, seconds, meetings and whether they need more voice;
  their embeddings stay in the Rust side, like the library itself
  (`voices.rs`). Anything the webview holds is within reach of whatever
  it renders.
- **Secrets never go to the pages.** `get_settings` says whether the
  token and the key are set; `save_settings` takes new ones and writes
  them to `secrets.json` (mode 600, beside `settings.json`). A command that returns one puts it within reach
  of anything rendered in the webview.
- **Secrets are not in the keychain.** Without an Apple Team ID a
  keychain item's partition list names the reader by its cdhash, which
  every build changes: macOS asked again after each build, "Always" or
  not. `Secret` keeps them in `secrets.json` and moves there, once, any
  the keychain still holds from an earlier version. Back to the keychain
  only with a Developer ID (decision record, "Found on the way").
- **The certificate keeps the privacy permissions** (microphone, the
  call's audio): macOS ties them to the designated requirement, the same
  for every build signed with it. `scripts/app.sh dev` signs the
  debug binary with it too (cargo's runner, `signed-run`).
- **The report and the notes are rendered as React elements**
  (`Markdown.tsx`, react-markdown without raw HTML). A model's output in
  `dangerouslySetInnerHTML` is markup in a window that can call the
  app's commands. Its images are the meeting's screenshots only, by
  file name through the `shot` scheme, which serves
  `screenshots/<name>` and `meetings/<id>/<name>` and nothing else of
  the data folder: an image from anywhere else is not loaded, so a
  report cannot make the window fetch an address.
- **A screenshot is a line of the notes, the file kept beside the
  meeting** (crates/client `shots.rs`): taken into `<data>/screenshots`,
  copied into the pending folder when the meeting ends (the notes name
  the files), into `<data>/meetings/<id>/` once it is published, and
  uploaded to brainy as an image block in its line's place
  (`Brainy::insert_with_images`: brainy's Markdown drops any image that
  is not an http(s) address). The report's model is asked to copy the
  lines where they belong; one it drops is added at the report's end
  (`shots::with_missing`). `<data>/screenshots` is emptied when the next
  recording starts, not when a meeting ends: a meeting of the series
  still finishing copies its screenshots from there.
- **A meeting is deleted at once, with a notice to undo it** (App.tsx,
  8 s, ⌘Z; ⌘⌫ deletes the one shown, Backspace or Delete a row of the
  list, the system's menu on a right click): no confirmation, which
  people learn to click through. It is moved to `<data>/trash`
  (`history::trash`), back with `restore_meeting`, gone with
  `purge_meeting` when the notice goes, and the whole trash at the app's
  next start (`history::empty_trash`): a delete is never left half done
  by the app closing during the undo. The brainy page stays.
- **The list reads summaries, never the meetings** (client
  history.rs): each kept meeting has `<id>.summary` beside it (title,
  start, length, speakers, page, expired), written after the meeting by
  `history::save`, moved with it to the trash and back. One missing
  (meetings kept before), unreadable or older than its meeting is made
  again from the meeting by `list`, once. Reading every meeting instead
  is 85 KB a meeting at each refresh of the list: 40 MB after a year.
  The sidebar lists the latest 100 (`SHOWN`), the earlier ones 100 at a
  time.
- **A meeting on a brainy page loses its transcript here after the
  settings' months** (`meetings.keepMonths`, 12 by default, 0 never):
  `expire_meetings` runs `history::expire` at start and every 6 h. It
  clears the utterances, removes the screenshots and the voices kept to
  be named, and sets `expired`; title, notes, report and link stay. The
  meeting's page then says so, hides "Write it again", and its speakers
  cannot be named (`ensure_transcript` refuses both in the commands
  too). The notes' screenshots are gone with the folder: the notes show
  their lines without images. A meeting on no page never expires: the
  transcript is its only copy
  (`docs/decisions/2026-12-01-kept-meetings-expire.md`).
- **A kept meeting's audio stays the settings' days**
  (`meetings.keepAudioDays`, 3 by default, 0 none: `Publish::keep_audio`),
  compressed in `<data>/meetings/<id>.audio` (client clips.rs), so that
  the transcript's phrases can be heard (▶ on hover, `phrase_audio`: raw
  f32 samples at 16 kHz played through Web Audio, one phrase at a time,
  the last click winning). `expire_meetings` removes it after its days
  (`history::expire_audio`, by the folder's time), as `expire` does with
  the transcript; it goes to the trash and back with its meeting. A
  setting changed to "Don't keep" removes what is kept at the next check
  (up to 6 h), and keeps nothing of meetings started after it
  (`docs/decisions/2026-12-02-the-audio-is-kept-for-days.md`).
- **A kept meeting is renamed from its page or from the list** (the
  title in place; Rename in the system's menu on a right click turns the
  row into a field, Sidebar.tsx): both call `rename_meeting`, which
  renames the brainy page first, then the kept meeting (a page deleted or in brainy's trash, which answers 404 and takes no changes, is left as it is: the meeting is renamed alone, its link kept). The page shown
  follows a rename from the list (`listedTitle`), and `write_report`
  keeps the title on disk when it saves, so a rename made while a
  report is written is not undone by it.
- **The shortcuts are registered only while a meeting is recorded**
  (`screenshot::listen`, `unlisten`): a global shortcut takes the keys
  from every other app. macOS asks for Screen Recording the first time;
  refused, the capture holds the desktop without the other apps'
  windows.
- **The bundle needs its plists**: `Info.plist` (merged by Tauri) has the
  microphone's and the call's usage strings, without which macOS refuses
  them silently; `Entitlements.plist` the microphone under the hardened
  runtime and `disable-library-validation` for libparakeet.
- **Recording starts at the click, the models loaded or not.** They are
  loaded at the app's start and after the settings are saved
  (`App::preload`), in the background; a meeting started before they are
  ready records at once, its audio waiting in the channel to the session
  (about 64 KB a second) until they are (`State::ready`). Loading them
  before opening the microphone, as the CLI does, loses what is said
  meanwhile. On a first start they are fetched first (about 1 GB): the
  mirror reports the bytes of all the missing files together, counted
  against the sizes pinned beside their sha256 (`Mirror::with_progress`,
  one report a MiB), and `Local` turns them into a `Status` the pages
  show as one bar. **The pages name no model and no file**: the person
  sees the transcription getting ready, not what it is made of.
- **`minimumSystemVersion` stays at 11.0**: 14 or more breaks the
  build's proc macros on macOS 27 (the decision record, "Found on the
  way").

- **Windows is cross-built from a Mac** (`scripts/app.sh windows`:
  cargo-xwin, LLVM, makensis), into an NSIS installer, not signed:
  SmartScreen warns at first open (More info → Run anyway). libparakeet
  comes from the mirror as on macOS (`win-vulkan-x64` when System32 has
  the GPU driver's `vulkan-1.dll`, `win-cpu-x64` otherwise) and needs the
  Visual C++ runtime (msvcp140, vcomp140). The installer carries
  Microsoft's `vc_redist.x64.exe` (`tauri.windows.conf.json`, fetched by
  `scripts/app.sh windows`, 30 days at most old) and its hook
  (`src-tauri/windows/hooks.nsh`) runs it quietly only when the runtime is
  missing or older than 14.40, through ShellExecute since it needs
  administrator rights a per-user installer lacks; an update finds it there
  and asks nothing. Refused, the error opening libparakeet says what is
  missing.
- **On Windows a console program the app starts opens a window** unless
  it is started with `CREATE_NO_WINDOW`: the claude and codex CLIs are
  (`command` in engine `llm_cli.rs`), and a new subprocess must be too, or
  a console flashes up every time it runs.
- **An effect's body is a block unless it returns its cleanup**:
  `useEffect(() => { el.scrollIntoView(); }, …)`, never
  `useEffect(() => el.scrollIntoView(), …)`. WebView2's `scrollIntoView`
  returns a promise (WebKit's returns nothing); React takes it for the
  cleanup, calls it at the next change or on leaving the page, and the
  error unmounts the whole window: white on Windows, fine on macOS.
  Ask did this up to 0.3.9.
- **The app ends with `parakeet::exit`** (`RunEvent::Exit`, `lib.rs`),
  never `process::exit`: that runs libparakeet's static teardown, which
  on Windows crashes in the GPU driver after a meeting (0xc0000409) and
  on macOS frees the Metal backend under a session still running
  (SIGSEGV) (`docs/decisions/2026-10-27-windows-exit-without-teardown.md`).
- **On macOS the red button hides the window** (`CloseRequested`,
  `lib.rs`): the app goes on recording and noticing calls, the Dock
  (`RunEvent::Reopen`) shows it again, ⌘Q quits.

## Android

The app on a phone records the microphone, sends it to a logbook-server
and publishes as the desktop app does with a server; it links no model
code. Why, and what it is not: `docs/decisions/2026-10-29-android-app.md`.
Built with `scripts/app.sh android` (README).

| File | What it does |
|---|---|
| `src-tauri/src/android.rs` | before the microphone opens: the permissions, the battery exemption asked once, the foreground service started (its Stop is `Recorder::stop`); at the end the service stopped and the finisher started (finisher.rs) |
| `plugins/recording/` | `tauri-plugin-recording`: the Rust handle (`RecordingExt`, `run_mobile_plugin`) and `android/` (Kotlin): `RecordingPlugin` (permissions, start, update, stop, battery optimization) and `RecordingService` (foreground service of type microphone, its notification, the wake and Wi-Fi locks); its manifest brings the permissions and the service |
| `src-tauri/gen/android/` | the Android project `tauri android init` made (kept; its build outputs are not): `minSdk` 28, `MainActivity` keeping the pages inside the system bars and the keyboard |
| crates/client `audio.rs`, `aaudio` | the microphone through AAudio with the `UNPROCESSED` preset, else `VOICE_RECOGNITION` (cpal sets none) |

### Traps

- **Model code stays out by features, not by `cfg`.** The app's
  `Cargo.toml` takes logbook-client and logbook-engine without default
  features and adds `local`/`models` for non-Android targets only. A
  dependency (or a `use`) that pulls `logbook-engine/models` into the
  Android build links libparakeet's loader into the phone; check with
  `cargo tree -p logbook-app --target aarch64-linux-android -e features`.
- **`run` is `tauri::mobile_entry_point`.** Without it the Android library
  exports nothing and the linker drops the whole app: an APK that opens on
  nothing.
- **The service starts from the start button.** Android 12+ refuses a
  foreground service started from the background, and 14+ a microphone
  one before `RECORD_AUDIO` is granted: `android::begin` asks first, in the
  recording's task, never at the app's start.
- **The plugin's calls block** (a permission waits for the person): from
  `spawn_blocking`, never on the main thread or an async worker.
- **Settings on Android**: a server always (`Settings::server`), the
  microphone only (`sources`), no echo, `Gain::Max` when the gain is on
  (on by default). Secrets in `secrets.json` in the app's config folder,
  mode 600: weaker than a keychain (the decision record, "Secrets").

## Not yet

- On Android the notification keeps the title the meeting started
  with: the plugin's `update` changes its text only.

- A recording cut into meetings shows one recorder: the clock counts the
  whole recording, the live transcript runs on across meetings, and
  nothing on the page says a new one started but the notes emptying
  (the meeting that closed keeps its own: the app sends notes with the
  meeting they were typed in, `set_notes(part, notes)`, and the recorder
  sends what it had not sent yet as it is drawn again). A meeting that
  ends meanwhile only refreshes the list.
  The limits are the defaults, not settings.

- Run on a real meeting through the app (the CLI's flow is the same, and
  was run; the app's pages were only built, not clicked through).
- The rename on a real brainy page: `rename_speaker` matches the
  header's list of speakers as `list_blocks` returns it, read from
  brainy's code, not seen (the report under it is written again with
  the new names; the turn headings it also matches are only on pages
  made before the page held the report alone).
- Windows: the installer is built (`scripts/app.sh windows`), never
  run; the window's frame (`titleBarStyle` is macOS's) is untried. The
  app and the CLI, built on Windows and run over Remote Desktop (`pnpm
  tauri dev`), record, transcribe on the Vulkan build and finish a
  meeting, the microphone once its buffer was raised
  (`docs/decisions/2026-10-27-windows-audio-buffer.md`). Building there
  needs Visual Studio's C++ Build Tools and CMake (Opus).
- Linux: not built.
- Android: built (a debug APK, arm64), never run on a phone.
- The call's name on real calls: Teams on macOS 27, in Italian, during
  a meeting: "Partecipazione alla riunione | <meeting> | <org> |
  <account>" beside the main window's "Chat | <person> | <org> |
  <account>" and a hidden "Teams NRC". The window of a 1:1 call is not
  seen. The log line "<app>'s windows as the call starts" says what it
  saw. On Windows the windows
  were read over SSH only without the visibility check (a session that
  is not interactive shows no window:
  `docs/decisions/2026-12-01-a-call-named-by-its-window.md`).
- Calls on Windows: the probe ran on Windows 11 (26100) with stand-ins,
  a test program holding the microphone under call apps' names: no
  call with nothing open or with another app, a call for `zoom.exe`,
  and for a `msedgewebview2.exe` started by `ms-teams.exe`; none once
  it let go. Not seen: the app's watcher, toast and stop in a desktop
  session, and a real call app, so the executables' names (`APPS` in
  calls.rs) and which Teams process holds the session are still what
  the apps are known to ship.
- A meeting started from the calendar.
