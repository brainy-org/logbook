//! Calls noticed as they start, on macOS and Windows: a call app (Teams,
//! Zoom…) that opens the microphone is a call starting, and one that lets
//! it go for `ENDED_AFTER` is its end. The system says which process has
//! an input running: on macOS CoreAudio's process objects
//! (`kAudioHardwarePropertyProcessObjectList`, macOS 14.4), the same family
//! as the call's tap, so no other permission; on Windows the active
//! sessions of every capture device (WASAPI) and the process holding each,
//! or the call app it was started by (Teams' audio runs in a child).
//!
//! The call's name is the title of the call app's window that opened with
//! it (`Namer`): the meeting's own window, not the main one, whatever
//! language the app speaks. On macOS window titles need the Screen
//! Recording permission (the screenshots' too): without it there is no
//! name, and nothing else changes.
//!
//! With the settings' `calls.notice` the person is told (a notification,
//! and `call` to the pages, whose notice has Record); with `calls.record`
//! too the recording starts at once. A recording tied to the call stops
//! when the call ends, and the meeting is finished as by Stop: one started
//! for the call, or by hand in the Call mode (`tie`, lib.rs
//! `start_meeting`), before the call or during it. One in another mode
//! never does: the room goes on after the call. A tied recording is told
//! the call's name: shown while it has no title, and made the meeting's
//! title by the report's model unless the person gives one.
//!
//! A call in a browser (Meet, Teams on the web) is not noticed: its
//! microphone is the browser's, as for any page.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::language::Language;

/// How often the system is asked: a few dozen property reads, and the
/// windows of the call apps.
#[cfg(any(target_os = "macos", windows))]
const EVERY: Duration = Duration::from_secs(2);

/// How long the microphone stays free before the call is over: an app
/// opens it again when a device changes.
#[cfg(any(target_os = "macos", windows))]
const ENDED_AFTER: Duration = Duration::from_secs(10);

/// How long before the microphone opens the call's window may have
/// opened: Zoom shows its meeting a few seconds before joining the audio.
/// A window older than that is the app's main one, or another meeting's.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
const OPENED_BEFORE: Duration = Duration::from_secs(60);

/// What the pages are told of the call going on. Elsewhere than macOS
/// and Windows no call is ever noticed.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Call {
    /// "Teams".
    pub app: &'static str,
    /// The meeting's name, from its window's title, once it is known.
    pub title: Option<String>,
    /// Being recorded since it started (`calls.record`).
    pub recording: bool,
    /// macOS refused its notification: they are off for Logbook in the
    /// system's settings, which only the person can turn on. Never on
    /// Windows, which does not say.
    pub notifications_off: bool,
}

#[derive(Default)]
pub struct Calls {
    current: Mutex<Option<Call>>,
    /// The recording going on is the call's: it stops with it.
    tied: AtomicBool,
}

impl Calls {
    pub fn current(&self) -> Option<Call> {
        self.current.lock().unwrap().clone()
    }

    /// The recording just started is the call's, the one going on or the
    /// next to start.
    pub fn tie(&self) {
        self.tied.store(true, Ordering::SeqCst);
    }
}

/// A window of a call app, as the probe lists them: only those with a
/// title.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
#[derive(Clone, Debug)]
pub struct Window {
    /// The system's id for it, as long as it is open.
    pub id: u64,
    /// The call app it belongs to: "Teams".
    pub app: &'static str,
    pub title: String,
}

/// The call's name in the title of its window, read without knowing how
/// the app writes its titles, which change with its versions and its
/// language. Titles cut by " | " lose the parts every other such window
/// of the app has too (in Teams the organization and the account:
/// "Partecipazione alla riunione | Weekly sync | Contoso | me@contoso.com"
/// beside "Chat | Someone | Contoso | me@contoso.com"), and any part with
/// an address in it; a title, or what is left of it, that is only the
/// app's name names nothing ("Zoom Meeting", "Microsoft Teams"). What is
/// left is shown as it is: a word of the app's ("Partecipazione alla
/// riunione") may stay in it, and the report's model makes the meeting's
/// title of it (engine report.rs).
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
fn call_name(title: &str, app: &str, others: &[&str]) -> Option<String> {
    let cut = |t: &str| -> Vec<String> {
        t.split(" | ")
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect()
    };
    let mut parts = cut(title);
    if parts.len() > 1 {
        let others: Vec<Vec<String>> = others
            .iter()
            .map(|t| cut(t))
            .filter(|o| o.len() > 1 && *o != parts)
            .collect();
        if !others.is_empty() {
            parts.retain(|p| !others.iter().all(|o| o.contains(p)));
        }
        parts.retain(|p| !p.contains('@'));
    }
    let generic: &[&str] = match app {
        // "Teams NRC": a hidden window Teams keeps open (seen on macOS 27).
        "Teams" => &["microsoft teams", "teams nrc"],
        "Webex" => &["webex", "cisco webex"],
        other => &[other],
    };
    parts.retain(|p| {
        let lower = p.to_lowercase();
        !generic.iter().any(|g| lower.starts_with(&g.to_lowercase()))
    });
    (!parts.is_empty()).then(|| parts.join(" | "))
}

/// Names the call from the windows of its app; each window's first sight
/// is kept. The call's window is the first of its app with a name that
/// opened from `OPENED_BEFORE` before the call on: it stays the call's
/// until it closes, and its title is followed (a pre-join screen, then the
/// meeting). Without one, a meeting window opened earlier (a pre-join
/// screen left open for minutes): the latest of the app's windows with a
/// name other than the oldest, which is the app's main one; it is chosen
/// again at each look, and gives way to a window that opens with the call.
/// The windows open at the first look are of an unknown age (Logbook
/// started after them, maybe a minute before the call): never taken as
/// opened with the call, only as the latest; their ids order them.
#[derive(Default)]
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
struct Namer {
    /// When each window open was first seen; only those still open.
    seen: HashMap<u64, Instant>,
    /// The window that opened with the call.
    chosen: Option<u64>,
    /// The first look with windows: what it saw was open before.
    first: Option<Instant>,
}

#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
impl Namer {
    /// The windows open now: those closed are forgotten, so what it keeps
    /// is bounded by the windows open, never by the time the app runs.
    fn saw(&mut self, windows: &[Window], now: Instant) {
        if self.first.is_none() && !windows.is_empty() {
            self.first = Some(now);
        }
        self.seen
            .retain(|id, _| windows.iter().any(|w| w.id == *id));
        for window in windows {
            self.seen.entry(window.id).or_insert(now);
        }
    }

    /// The call's name, for the call of `app` that started at `since`.
    fn name(&mut self, windows: &[Window], app: &str, since: Instant) -> Option<String> {
        let titles: Vec<&str> = windows
            .iter()
            .filter(|w| w.app == app)
            .map(|w| w.title.as_str())
            .collect();
        let name = |w: &Window| call_name(&w.title, app, &titles);
        if let Some(id) = self.chosen {
            match windows.iter().find(|w| w.id == id) {
                Some(window) => return name(window),
                None => self.chosen = None,
            }
        }
        // The app's windows with a name, by when they were first seen.
        let mut named: Vec<(Instant, u64, String)> = windows
            .iter()
            .filter(|w| w.app == app)
            .filter_map(|w| Some((*self.seen.get(&w.id)?, w.id, name(w)?)))
            .collect();
        named.sort_by_key(|(seen, id, _)| (*seen, *id));
        let from = since.checked_sub(OPENED_BEFORE).unwrap_or(since);
        let opened = |seen: &Instant| *seen >= from && Some(*seen) != self.first;
        if let Some((_, id, name)) = named.iter().find(|(seen, _, _)| opened(seen)) {
            self.chosen = Some(*id);
            return Some(name.clone());
        }
        // The oldest is the main window: never the call's.
        named
            .iter()
            .skip(1)
            .next_back()
            .map(|(_, _, name)| name.clone())
    }

    /// The call is over: its window no longer names anything.
    fn forget(&mut self) {
        self.chosen = None;
    }
}

/// Watches for calls for as long as the app runs, on a thread of its own.
#[cfg(any(target_os = "macos", windows))]
pub fn watch(handle: tauri::AppHandle) {
    use tauri::{Emitter, Manager};

    std::thread::spawn(move || {
        let Some(probe) = probe::Probe::new() else {
            tracing::warn!("calls cannot be noticed: the system's audio sessions are out of reach");
            return;
        };
        let mut quiet_since: Option<Instant> = None;
        let mut started_at = Instant::now();
        let mut namer = Namer::default();
        loop {
            std::thread::sleep(EVERY);
            let app = handle.state::<crate::App>();
            // Its recording over (stopped by hand, or ended), the next is not the call's.
            // Nor is it once stopped, its meeting still finishing.
            if !app.recorder.recording() {
                app.calls.tied.store(false, Ordering::SeqCst);
            }
            // The windows only for a name the person may see: calls noticed.
            let look = probe.look(app.settings().calls.notice);
            let now = Instant::now();
            namer.saw(&look.windows, now);
            let going = app.calls.current().map(|call| call.app);
            match (look.app, going) {
                (Some(name), None) => {
                    quiet_since = None;
                    started_at = now;
                    let titles: Vec<&str> = look
                        .windows
                        .iter()
                        .filter(|w| w.app == name)
                        .map(|w| w.title.as_str())
                        .collect();
                    tracing::info!("{name}'s windows as the call starts: {titles:?}");
                    let title = namer.name(&look.windows, name, started_at);
                    started(&handle, &app, name, title);
                }
                (Some(name), Some(_)) => {
                    quiet_since = None;
                    let title = namer.name(&look.windows, name, started_at);
                    named(&handle, &app, title);
                }
                (None, Some(name)) => {
                    let since = *quiet_since.get_or_insert_with(Instant::now);
                    if since.elapsed() >= ENDED_AFTER {
                        quiet_since = None;
                        namer.forget();
                        *app.calls.current.lock().unwrap() = None;
                        tracing::info!("the call has ended");
                        if app.calls.tied.swap(false, Ordering::SeqCst) && app.recorder.recording()
                        {
                            tracing::info!("the call's recording stops with it");
                            app.recorder.stop(&handle);
                            let (title, body) = match crate::language::system() {
                                Language::Italian => (
                                    format!("La chiamata {name} è finita"),
                                    "Logbook ha smesso di registrarla e sta finendo la riunione.",
                                ),
                                Language::English => (
                                    format!("The {name} call has ended"),
                                    "Logbook stopped recording it and is finishing the meeting.",
                                ),
                            };
                            notify(&handle, &title, body);
                        }
                        let _ = handle.emit("call", None::<Call>);
                    }
                }
                (None, None) => {}
            }
        }
    });

    fn started(
        handle: &tauri::AppHandle,
        app: &crate::App,
        name: &'static str,
        title: Option<String>,
    ) {
        tracing::info!("a {name} call has started: {title:?}");
        let settings = app.settings();
        let mut call = Call {
            app: name,
            title,
            recording: false,
            notifications_off: false,
        };
        // Noticed even when off: turned on during the call, it is not news.
        // A meeting still finishing (minutes, after a call just before this
        // one) does not count: this one is recorded beside it.
        let busy = app.recorder.recording();
        if settings.calls.notice && !busy && settings.calls.record {
            match crate::record_call(app, handle.clone()) {
                Ok(_) => call.recording = true,
                Err(error) => tracing::warn!("the call could not be recorded: {error}"),
            }
        }
        // The recording started for it, or by hand and tied before it.
        name_recording(handle, app, call.title.as_deref());
        *app.calls.current.lock().unwrap() = Some(call.clone());
        if !settings.calls.notice || busy {
            return;
        }
        let (title, body) = match crate::language::system() {
            Language::English => started_in_english(name, &call),
            Language::Italian => started_in_italian(name, &call),
        };
        let _ = handle.emit("call", Some(call));
        notify(handle, &title, &body);
    }

    /// The notification of a call that started, in English: (title, body).
    fn started_in_english(name: &str, call: &Call) -> (String, String) {
        let what = match &call.title {
            Some(title) => format!("the {name} call \"{title}\""),
            None => format!("the {name} call"),
        };
        if call.recording {
            (
                format!("Logbook is recording {what}"),
                "Its transcript, with speakers, is in Logbook's window. \
                 It stops on its own when the call ends."
                    .to_string(),
            )
        } else {
            (
                match &call.title {
                    Some(title) => format!("{name} call started: {title}"),
                    None => format!("{name} call started"),
                },
                "Logbook can transcribe it: press Record in its window. \
                 It stops on its own when the call ends."
                    .to_string(),
            )
        }
    }

    /// The same in Italian: a translation, the interface's (language.rs).
    fn started_in_italian(name: &str, call: &Call) -> (String, String) {
        let what = match &call.title {
            Some(title) => format!("la chiamata {name} \"{title}\""),
            None => format!("la chiamata {name}"),
        };
        if call.recording {
            (
                format!("Logbook sta registrando {what}"),
                "La trascrizione, con gli interlocutori, è nella finestra di Logbook. \
             Si ferma da sola quando la chiamata finisce."
                    .to_string(),
            )
        } else {
            (
                match &call.title {
                    Some(title) => format!("Chiamata {name} iniziata: {title}"),
                    None => format!("Chiamata {name} iniziata"),
                },
                "Logbook può trascriverla: premi Registra nella sua finestra. \
             Si ferma da sola quando la chiamata finisce."
                    .to_string(),
            )
        }
    }

    /// The call's name found, or changed, after it started: the pages'
    /// notice and the tied recording follow it.
    fn named(handle: &tauri::AppHandle, app: &crate::App, title: Option<String>) {
        let Some(title) = title else { return };
        let call = {
            let mut current = app.calls.current.lock().unwrap();
            let Some(call) = current.as_mut() else { return };
            if call.title.as_deref() == Some(title.as_str()) {
                return;
            }
            call.title = Some(title.clone());
            call.clone()
        };
        tracing::info!("the {} call is \"{title}\"", call.app);
        name_recording(handle, app, Some(&title));
        if app.settings().calls.notice {
            let _ = handle.emit("call", Some(call));
        }
    }

    /// The tied recording is told the call's name: shown while it has no
    /// title, and the report's model makes the meeting's title of it
    /// unless the person gives one (client meeting.rs, `call`).
    fn name_recording(handle: &tauri::AppHandle, app: &crate::App, title: Option<&str>) {
        let Some(title) = title else { return };
        if !app.calls.tied.load(Ordering::SeqCst) {
            return;
        }
        let Some(state) = app.recorder.state() else {
            return;
        };
        app.recorder.set_call(handle, state.part, title.to_string());
    }
}

/// What the probe sees at one look: the call app holding an input, and the
/// call apps' windows (none when not asked for).
#[cfg(any(target_os = "macos", windows))]
struct Look {
    app: Option<&'static str>,
    windows: Vec<Window>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: u64, app: &'static str, title: &str) -> Window {
        Window {
            id,
            app,
            title: title.to_string(),
        }
    }

    /// Teams' titles as macOS 27 listed them, in Italian.
    const MEETING: &str = "Partecipazione alla riunione | BCService: sessione AI assisted | \
                           Relatech SpA | someone@relatech.com";
    const MAIN: &str = "Chat | Giovanni | Relatech SpA | someone@relatech.com";

    #[test]
    fn what_every_window_of_the_app_has_is_not_the_call_s_name() {
        let teams = [MEETING, MAIN, "Microsoft Teams", "Teams NRC"];
        assert_eq!(
            call_name(MEETING, "Teams", &teams).as_deref(),
            Some("Partecipazione alla riunione | BCService: sessione AI assisted")
        );
        // Alone, only the address goes.
        assert_eq!(
            call_name(MEETING, "Teams", &[MEETING]).as_deref(),
            Some("Partecipazione alla riunione | BCService: sessione AI assisted | Relatech SpA")
        );
        // The meeting's chat in the main window keeps the meeting's name.
        let chat = "Chat | BCService: sessione AI assisted | Relatech SpA | someone@relatech.com";
        assert_eq!(
            call_name(MEETING, "Teams", &[MEETING, chat, MAIN]).as_deref(),
            Some("Partecipazione alla riunione | BCService: sessione AI assisted")
        );
        assert_eq!(call_name("Zoom Meeting", "Zoom", &[]), None);
        assert_eq!(call_name("Microsoft Teams", "Teams", &teams), None);
        assert_eq!(call_name("Teams NRC", "Teams", &teams), None);
        assert_eq!(
            call_name(" | Contoso", "Teams", &[]).as_deref(),
            Some("Contoso")
        );
        assert_eq!(
            call_name("Huddle in #design", "Slack", &[]).as_deref(),
            Some("Huddle in #design")
        );
    }

    #[test]
    fn the_call_s_window_is_one_that_opened_with_it() {
        let mut namer = Namer::default();
        let start = Instant::now();
        let main = window(1, "Teams", MAIN);
        namer.saw(std::slice::from_ref(&main), start);

        // The call starts long after: the main window is not its.
        let call = start + Duration::from_secs(600);
        let windows = vec![main.clone()];
        namer.saw(&windows, call);
        assert_eq!(namer.name(&windows, "Teams", call), None);

        // Its window opens: named, and renamed with its title.
        let joining = "Join | Relatech SpA | someone@relatech.com";
        let windows = vec![main.clone(), window(2, "Teams", joining)];
        namer.saw(&windows, call + EVERY);
        assert_eq!(namer.name(&windows, "Teams", call).as_deref(), Some("Join"));
        let windows = vec![main.clone(), window(2, "Teams", MEETING)];
        let named = Some("Partecipazione alla riunione | BCService: sessione AI assisted");
        assert_eq!(namer.name(&windows, "Teams", call).as_deref(), named);

        // Another window that opens later does not take its place.
        let compact = "Compact | Weekly | Relatech SpA | someone@relatech.com";
        let windows = vec![
            main.clone(),
            window(2, "Teams", MEETING),
            window(3, "Teams", compact),
        ];
        namer.saw(&windows, call + EVERY * 2);
        assert_eq!(namer.name(&windows, "Teams", call).as_deref(), named);

        // A window of another app is never the call's.
        let mut other = Namer::default();
        let windows = vec![window(4, "Zoom", "Planning")];
        other.saw(&windows, call);
        assert_eq!(other.name(&windows, "Teams", call), None);
    }

    #[test]
    fn windows_open_before_logbook_did_not_open_with_the_call() {
        // Logbook starts a minute before the call, Teams' windows open.
        let mut namer = Namer::default();
        let start = Instant::now();
        let windows = vec![
            window(30786, "Teams", MAIN),
            window(32109, "Teams", MEETING),
            window(30787, "Teams", "Teams NRC"),
        ];
        namer.saw(&windows, start);
        let call = start + Duration::from_secs(50);
        namer.saw(&windows, call);
        assert_eq!(
            namer.name(&windows, "Teams", call).as_deref(),
            Some("Partecipazione alla riunione | BCService: sessione AI assisted")
        );
    }

    #[test]
    fn a_meeting_window_open_for_minutes_before_the_call_is_the_call_s() {
        let mut namer = Namer::default();
        let start = Instant::now();
        let windows = vec![
            window(1, "Teams", MAIN),
            window(2, "Teams", "Microsoft Teams"),
        ];
        namer.saw(&windows, start);
        // The pre-join screen, five minutes before the microphone.
        let prejoin = start + Duration::from_secs(60);
        let windows = vec![
            window(1, "Teams", MAIN),
            window(2, "Teams", "Microsoft Teams"),
            window(5, "Teams", MEETING),
        ];
        namer.saw(&windows, prejoin);
        let call = prejoin + Duration::from_secs(300);
        namer.saw(&windows, call);
        assert_eq!(
            namer.name(&windows, "Teams", call).as_deref(),
            Some("Partecipazione alla riunione | BCService: sessione AI assisted")
        );
        // The main window alone names no call.
        let windows = vec![window(1, "Teams", MAIN)];
        namer.saw(&windows, call + EVERY);
        assert_eq!(namer.name(&windows, "Teams", call), None);
    }

    #[test]
    fn a_window_opened_just_before_the_microphone_is_the_call_s() {
        let mut namer = Namer::default();
        // Logbook's first look, before the meeting.
        let start = Instant::now();
        namer.saw(&[window(1, "Teams", MAIN)], start);
        let opened = start + EVERY;
        let windows = vec![window(7, "Zoom", "Design review")];
        namer.saw(&windows, opened);
        let call = opened + Duration::from_secs(20);
        namer.saw(&windows, call);
        assert_eq!(
            namer.name(&windows, "Zoom", call).as_deref(),
            Some("Design review")
        );
        // Closed, it is forgotten.
        namer.saw(&[], call + EVERY);
        assert!(namer.seen.is_empty());
        assert_eq!(namer.name(&[], "Zoom", call), None);
    }
}

/// A notification from UserNotifications, after asking for it: macOS
/// asks the person once, the first time, and lists Logbook in the
/// settings' Notifications. NSUserNotificationCenter (Tauri's
/// notification plugin) delivered nothing and never asked: Logbook was
/// not even in that list.
/// Refused, the call going on says so to the pages (`notifications_off`).
/// Outside an `.app` (`scripts/app.sh dev` runs the bare binary) there is
/// none: UserNotifications throws an Objective-C exception for a
/// process with no bundle, which aborts the app.
#[cfg(target_os = "macos")]
fn notify(handle: &tauri::AppHandle, title: &str, body: &str) {
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSBundle, NSError, NSString, NSUUID};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest,
        UNUserNotificationCenter,
    };
    use tauri::{Emitter, Manager};

    if !NSBundle::mainBundle()
        .bundlePath()
        .to_string()
        .ends_with(".app")
    {
        tracing::warn!("no notification for the call: the app is not run from its bundle");
        return;
    }

    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(title));
    content.setBody(&NSString::from_str(body));
    let id = NSUUID::new().UUIDString();
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&id, &content, None);
    let center = UNUserNotificationCenter::currentNotificationCenter();
    presenter::install(&center);
    // Silent: a call has sounds enough of its own.
    let options = UNAuthorizationOptions::Alert;
    let handle = handle.clone();
    let asked = RcBlock::new(move |granted: Bool, error: *mut NSError| {
        if !granted.as_bool() {
            // SAFETY: the error UserNotifications passes, or null.
            let error = unsafe { error.as_ref() }
                .map(|e| e.localizedDescription().to_string())
                .unwrap_or_else(|| "turned off in the settings".into());
            tracing::warn!("no notification for the call: {error}");
            let app = handle.state::<crate::App>();
            let call = app.calls.current.lock().unwrap().as_mut().map(|call| {
                call.notifications_off = true;
                call.clone()
            });
            if let Some(call) = call {
                let _ = handle.emit("call", Some(call));
            }
            return;
        }
        let added = RcBlock::new(|error: *mut NSError| {
            // SAFETY: as above.
            if let Some(error) = unsafe { error.as_ref() } {
                tracing::warn!(
                    "could not show the call's notification: {}",
                    error.localizedDescription()
                );
            }
        });
        UNUserNotificationCenter::currentNotificationCenter()
            .addNotificationRequest_withCompletionHandler(&request, Some(&added));
    });
    center.requestAuthorizationWithOptions_completionHandler(options, &asked);
}

/// A toast, through Tauri's notification plugin (WinRT's toasts): the
/// installed app is registered under its identifier by the installer;
/// `pnpm tauri dev` shows it under PowerShell's name.
#[cfg(windows)]
fn notify(handle: &tauri::AppHandle, title: &str, body: &str) {
    use tauri_plugin_notification::NotificationExt;

    if let Err(error) = handle
        .notification()
        .builder()
        .title(title)
        .body(body)
        .show()
    {
        tracing::warn!("could not show the call's notification: {error}");
    }
}

/// macOS: the call apps by the start of their processes' bundle ids
/// (their helpers hold the microphone: `com.microsoft.teams2.modulehost`;
/// the app itself owns the windows: `com.microsoft.teams2`).
#[cfg(target_os = "macos")]
mod probe {
    use std::collections::HashMap;

    use objc2_app_kit::NSRunningApplication;

    use super::{Look, Window};

    const APPS: &[(&str, &str)] = &[
        ("com.microsoft.teams", "Teams"),
        ("us.zoom.", "Zoom"),
        ("com.cisco.webex", "Webex"),
        ("Cisco-Systems.Spark", "Webex"),
        ("com.tinyspeck.slackmacgap", "Slack"),
        ("com.hnc.Discord", "Discord"),
        ("net.whatsapp.WhatsApp", "WhatsApp"),
    ];

    fn app_of(bundle: &str) -> Option<&'static str> {
        APPS.iter()
            .find(|(id, _)| bundle.starts_with(id))
            .map(|(_, name)| *name)
    }

    pub struct Probe;

    impl Probe {
        pub fn new() -> Option<Self> {
            Some(Probe)
        }

        /// The call app holding an input, if one is, and with `windows`
        /// the call apps' windows with a title.
        pub fn look(&self, windows: bool) -> Look {
            let app = super::coreaudio::input_apps()
                .iter()
                .find_map(|bundle| app_of(bundle));
            let windows = if windows { self.windows() } else { Vec::new() };
            Look { app, windows }
        }

        /// Each window's owner made a call app by its bundle id, asked once
        /// per process at each look.
        fn windows(&self) -> Vec<Window> {
            let mut apps: HashMap<i32, Option<&'static str>> = HashMap::new();
            super::quartz::windows()
                .into_iter()
                .filter_map(|(id, pid, title)| {
                    let app = *apps.entry(pid).or_insert_with(|| {
                        let running =
                            NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?;
                        app_of(&running.bundleIdentifier()?.to_string())
                    });
                    Some(Window {
                        id: id as u64,
                        app: app?,
                        title,
                    })
                })
                .collect()
        }
    }
}

/// The windows of every app, from CoreGraphics' window list, declared
/// from `CGWindow.h`, `CFArray.h`, `CFDictionary.h`, `CFNumber.h` and
/// `CFString.h`. Their titles need the Screen Recording permission:
/// without it they are missing, and those windows are left out.
#[cfg(target_os = "macos")]
mod quartz {
    use std::ffi::{c_char, c_void};

    /// `kCGWindowListOptionAll` and `kCGWindowListExcludeDesktopElements`:
    /// a meeting's window minimized or on another Space is still listed.
    const OPTIONS: u32 = 1 << 4;
    const NULL_WINDOW: u32 = 0;
    const SINT64: isize = 4;
    const UTF8: u32 = 0x0800_0100;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> *const c_void;
        static kCGWindowNumber: *const c_void;
        static kCGWindowOwnerPID: *const c_void;
        static kCGWindowName: *const c_void;
        static kCGWindowLayer: *const c_void;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFArrayGetCount(array: *const c_void) -> isize;
        fn CFArrayGetValueAtIndex(array: *const c_void, index: isize) -> *const c_void;
        fn CFDictionaryGetValue(dictionary: *const c_void, key: *const c_void) -> *const c_void;
        fn CFNumberGetValue(number: *const c_void, kind: isize, value: *mut c_void) -> u8;
        fn CFStringGetCString(
            string: *const c_void,
            buffer: *mut c_char,
            size: isize,
            encoding: u32,
        ) -> u8;
        fn CFRelease(object: *const c_void);
    }

    /// A number of a window's dictionary; None if it has none.
    ///
    /// SAFETY: `window` is a dictionary of the window list, alive.
    unsafe fn number(window: *const c_void, key: *const c_void) -> Option<i64> {
        // SAFETY: as the caller says; the value is not owned (the Get rule).
        unsafe {
            let value = CFDictionaryGetValue(window, key);
            if value.is_null() {
                return None;
            }
            let mut out = 0i64;
            (CFNumberGetValue(value, SINT64, (&mut out as *mut i64).cast()) != 0).then_some(out)
        }
    }

    /// Every ordinary window (layer 0) with a title: its number, its
    /// owner's pid and its title.
    pub fn windows() -> Vec<(u32, i32, String)> {
        let mut out = Vec::new();
        // SAFETY: the list is owned (the Copy rule) and released here; its
        // dictionaries and their values live as long as it does.
        unsafe {
            let list = CGWindowListCopyWindowInfo(OPTIONS, NULL_WINDOW);
            if list.is_null() {
                return out;
            }
            for i in 0..CFArrayGetCount(list) {
                let window = CFArrayGetValueAtIndex(list, i);
                if number(window, kCGWindowLayer) != Some(0) {
                    continue;
                }
                let (Some(id), Some(pid)) = (
                    number(window, kCGWindowNumber),
                    number(window, kCGWindowOwnerPID),
                ) else {
                    continue;
                };
                let name = CFDictionaryGetValue(window, kCGWindowName);
                if name.is_null() {
                    continue;
                }
                let mut buffer = [0 as c_char; 1024];
                if CFStringGetCString(name, buffer.as_mut_ptr(), buffer.len() as isize, UTF8) == 0 {
                    continue;
                }
                // SAFETY: CFStringGetCString wrote a NUL-terminated string.
                let title = std::ffi::CStr::from_ptr(buffer.as_ptr())
                    .to_string_lossy()
                    .into_owned();
                if !title.trim().is_empty() {
                    out.push((id as u32, pid as i32, title));
                }
            }
            CFRelease(list);
        }
        out
    }
}

/// UserNotifications' delegate: a notification is shown as a banner even
/// while Logbook is in front. Without it macOS asks the app, gets no
/// answer, and puts the notification only in the Notification Center: the
/// app just opened during a call showed nothing.
#[cfg(target_os = "macos")]
mod presenter {
    use std::sync::Once;

    use block2::DynBlock;
    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2::{AllocAnyThread, define_class, msg_send};
    use objc2_foundation::{NSObject, NSObjectProtocol};
    use objc2_user_notifications::{
        UNNotification, UNNotificationPresentationOptions, UNUserNotificationCenter,
        UNUserNotificationCenterDelegate,
    };

    define_class!(
        #[unsafe(super = NSObject)]
        #[name = "LogbookNotificationPresenter"]
        struct Presenter;

        unsafe impl NSObjectProtocol for Presenter {}

        unsafe impl UNUserNotificationCenterDelegate for Presenter {
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present(
                &self,
                _center: &UNUserNotificationCenter,
                _notification: &UNNotification,
                handler: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
            ) {
                handler.call((UNNotificationPresentationOptions::Banner
                    | UNNotificationPresentationOptions::List,));
            }
        }
    );

    /// Once for the app's life: the center holds its delegate weakly, so
    /// it is never released.
    pub fn install(center: &UNUserNotificationCenter) {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let this = Presenter::alloc().set_ivars(());
            // SAFETY: NSObject's init on a freshly allocated object.
            let presenter: Retained<Presenter> = unsafe { msg_send![super(this), init] };
            center.setDelegate(Some(ProtocolObject::from_ref(&*presenter)));
            std::mem::forget(presenter);
        });
    }
}

/// CoreAudio's process objects (macOS 14.4), declared from
/// `AudioHardware.h`, `AudioHardwareBase.h` and `CFString.h`.
#[cfg(target_os = "macos")]
mod coreaudio {
    use std::ffi::{c_char, c_void};

    #[repr(C)]
    struct Address {
        selector: u32,
        scope: u32,
        element: u32,
    }

    const SYSTEM_OBJECT: u32 = 1;
    const SCOPE_GLOBAL: u32 = u32::from_be_bytes(*b"glob");
    const ELEMENT_MAIN: u32 = 0;
    const PROCESS_OBJECT_LIST: u32 = u32::from_be_bytes(*b"prs#");
    const PROCESS_BUNDLE_ID: u32 = u32::from_be_bytes(*b"pbid");
    const PROCESS_IS_RUNNING_INPUT: u32 = u32::from_be_bytes(*b"piri");
    const UTF8: u32 = 0x0800_0100;

    #[link(name = "CoreAudio", kind = "framework")]
    unsafe extern "C" {
        fn AudioObjectGetPropertyDataSize(
            object: u32,
            address: *const Address,
            qualifier_size: u32,
            qualifier: *const c_void,
            size: *mut u32,
        ) -> i32;
        fn AudioObjectGetPropertyData(
            object: u32,
            address: *const Address,
            qualifier_size: u32,
            qualifier: *const c_void,
            size: *mut u32,
            data: *mut c_void,
        ) -> i32;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringGetCString(
            string: *const c_void,
            buffer: *mut c_char,
            size: isize,
            encoding: u32,
        ) -> u8;
        fn CFRelease(object: *const c_void);
    }

    fn address(selector: u32) -> Address {
        Address {
            selector,
            scope: SCOPE_GLOBAL,
            element: ELEMENT_MAIN,
        }
    }

    /// One property of a fixed size; None if CoreAudio refuses it.
    fn get<T: Default>(object: u32, selector: u32) -> Option<T> {
        let mut value = T::default();
        let mut size = std::mem::size_of::<T>() as u32;
        // SAFETY: `value` is `size` bytes, the property's own size.
        let status = unsafe {
            AudioObjectGetPropertyData(
                object,
                &address(selector),
                0,
                std::ptr::null(),
                &mut size,
                (&mut value as *mut T).cast(),
            )
        };
        (status == 0 && size as usize == std::mem::size_of::<T>()).then_some(value)
    }

    /// The bundle ids of the processes with an input running; none
    /// before macOS 14.4, which has no process objects.
    pub fn input_apps() -> Vec<String> {
        let list = address(PROCESS_OBJECT_LIST);
        let mut size = 0u32;
        // SAFETY: the address is valid; `size` receives the list's bytes.
        let status = unsafe {
            AudioObjectGetPropertyDataSize(SYSTEM_OBJECT, &list, 0, std::ptr::null(), &mut size)
        };
        if status != 0 || size == 0 {
            return Vec::new();
        }
        let mut ids = vec![0u32; size as usize / 4];
        // SAFETY: `ids` holds `size` bytes; CoreAudio writes at most that.
        let status = unsafe {
            AudioObjectGetPropertyData(
                SYSTEM_OBJECT,
                &list,
                0,
                std::ptr::null(),
                &mut size,
                ids.as_mut_ptr().cast(),
            )
        };
        if status != 0 {
            return Vec::new();
        }
        ids.truncate(size as usize / 4);
        ids.into_iter()
            .filter(|&id| get::<u32>(id, PROCESS_IS_RUNNING_INPUT) == Some(1))
            .filter_map(bundle_id)
            .collect()
    }

    fn bundle_id(process: u32) -> Option<String> {
        let string: usize = get(process, PROCESS_BUNDLE_ID)?;
        let string = string as *const c_void;
        if string.is_null() {
            return None;
        }
        let mut buffer = [0 as c_char; 256];
        // SAFETY: a CFString the caller owns (the header says so), released here.
        let ok = unsafe {
            let ok = CFStringGetCString(string, buffer.as_mut_ptr(), buffer.len() as isize, UTF8);
            CFRelease(string);
            ok
        };
        if ok == 0 {
            return None;
        }
        // SAFETY: CFStringGetCString wrote a NUL-terminated string.
        let id = unsafe { std::ffi::CStr::from_ptr(buffer.as_ptr()) };
        Some(id.to_string_lossy().into_owned())
    }
}

/// Windows: the call apps by their executables' names, lowercase. The
/// process holding a capture session may be the app's child (new Teams'
/// WebView2, `msedgewebview2.exe`), so its parents are looked at too, a
/// few levels up: a browser's pages are children of the browser, never
/// of a call app. Its windows are the top-level ones of its processes.
#[cfg(windows)]
mod probe {
    use std::collections::HashMap;

    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
    use windows::Win32::Media::Audio::{
        AudioSessionStateActive, DEVICE_STATE_ACTIVE, IAudioSessionControl2, IAudioSessionManager2,
        IMMDeviceEnumerator, MMDeviceEnumerator, eCapture,
    };
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    };
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
        IsWindowVisible,
    };
    use windows::core::{BOOL, Interface};

    use super::{Look, Window};

    const APPS: &[(&str, &str)] = &[
        ("ms-teams.exe", "Teams"),
        ("teams.exe", "Teams"),
        ("zoom.exe", "Zoom"),
        ("webex.exe", "Webex"),
        ("ciscocollabhost.exe", "Webex"),
        ("atmgr.exe", "Webex"),
        ("webexmta.exe", "Webex"),
        ("slack.exe", "Slack"),
        ("discord.exe", "Discord"),
        ("whatsapp.exe", "WhatsApp"),
        ("whatsapp.root.exe", "WhatsApp"),
    ];

    /// How far up the parents of a session's process are looked at.
    const PARENTS: usize = 4;

    pub struct Probe {
        devices: IMMDeviceEnumerator,
    }

    impl Probe {
        /// COM on this thread (the watcher's own, for its whole life) and
        /// the devices' enumerator.
        pub fn new() -> Option<Self> {
            // SAFETY: COM initialised on the watcher's thread, which never
            // ends; the enumerator is used only there.
            unsafe {
                CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
                let devices = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
                Some(Probe { devices })
            }
        }

        /// The call app holding an input, if one is, and with `windows`
        /// the call apps' windows with a title: one snapshot of the
        /// processes for both, taken only when either needs it.
        pub fn look(&self, windows: bool) -> Look {
            let holders = self.input_processes();
            if holders.is_empty() && !windows {
                return Look {
                    app: None,
                    windows: Vec::new(),
                };
            }
            let processes = processes();
            Look {
                app: holders.into_iter().find_map(|pid| app_of(&processes, pid)),
                windows: if windows {
                    windows_of(&processes)
                } else {
                    Vec::new()
                },
            }
        }

        /// The processes with a capture session active, on any input
        /// device; a device that fails is skipped.
        fn input_processes(&self) -> Vec<u32> {
            let mut pids = Vec::new();
            // SAFETY: COM calls on the thread that initialised it, on
            // objects it returned; each count bounds its own items.
            unsafe {
                let Ok(devices) = self
                    .devices
                    .EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)
                else {
                    return pids;
                };
                for i in 0..devices.GetCount().unwrap_or(0) {
                    let Ok(device) = devices.Item(i) else {
                        continue;
                    };
                    let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)
                    else {
                        continue;
                    };
                    let Ok(sessions) = manager.GetSessionEnumerator() else {
                        continue;
                    };
                    for j in 0..sessions.GetCount().unwrap_or(0) {
                        let Ok(session) = sessions.GetSession(j) else {
                            continue;
                        };
                        if session.GetState().ok() != Some(AudioSessionStateActive) {
                            continue;
                        }
                        let Ok(session) = session.cast::<IAudioSessionControl2>() else {
                            continue;
                        };
                        match session.GetProcessId() {
                            Ok(pid) if pid != 0 => pids.push(pid),
                            _ => {}
                        }
                    }
                }
            }
            pids
        }
    }

    /// The visible top-level windows with a title whose process is a call
    /// app, or was started by one.
    fn windows_of(processes: &HashMap<u32, (u32, String)>) -> Vec<Window> {
        unsafe extern "system" fn each(window: HWND, all: LPARAM) -> BOOL {
            // SAFETY: `all` is the Vec EnumWindows was given, alive for its call.
            unsafe { (*(all.0 as *mut Vec<HWND>)).push(window) };
            BOOL(1)
        }
        let mut all: Vec<HWND> = Vec::new();
        let mut out = Vec::new();
        // SAFETY: EnumWindows calls `each` only during this call, with the
        // pointer to `all`; each window's text is read into a buffer of
        // its length and the NUL.
        unsafe {
            if EnumWindows(Some(each), LPARAM(&mut all as *mut Vec<HWND> as isize)).is_err() {
                return out;
            }
            for window in all {
                if !IsWindowVisible(window).as_bool() {
                    continue;
                }
                let mut pid = 0u32;
                GetWindowThreadProcessId(window, Some(&mut pid));
                let Some(app) = app_of(processes, pid) else {
                    continue;
                };
                let length = GetWindowTextLengthW(window);
                if length <= 0 {
                    continue;
                }
                let mut text = vec![0u16; length as usize + 1];
                let read = GetWindowTextW(window, &mut text).max(0) as usize;
                let title = String::from_utf16_lossy(&text[..read]);
                if !title.trim().is_empty() {
                    out.push(Window {
                        id: window.0 as usize as u64,
                        app,
                        title,
                    });
                }
            }
        }
        out
    }

    /// Every process: its parent and its executable's name, lowercase.
    fn processes() -> HashMap<u32, (u32, String)> {
        let mut all = HashMap::new();
        // SAFETY: a snapshot of the processes, read entry by entry with
        // `dwSize` set as the API asks, and closed.
        unsafe {
            let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return all;
            };
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
            while more {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..end]).to_lowercase();
                all.insert(entry.th32ProcessID, (entry.th32ParentProcessID, name));
                more = Process32NextW(snapshot, &mut entry).is_ok();
            }
            let _ = CloseHandle(snapshot);
        }
        all
    }

    /// The call app a process is, or was started by.
    fn app_of(processes: &HashMap<u32, (u32, String)>, mut pid: u32) -> Option<&'static str> {
        for _ in 0..=PARENTS {
            let (parent, name) = processes.get(&pid)?;
            if let Some((_, app)) = APPS.iter().find(|(exe, _)| exe == name) {
                return Some(app);
            }
            if *parent == pid || *parent == 0 {
                return None;
            }
            pid = *parent;
        }
        None
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_child_of_a_call_app_is_the_call_app() {
            let processes: HashMap<u32, (u32, String)> = [
                (4, (0, "system".to_string())),
                (100, (4, "explorer.exe".to_string())),
                (200, (100, "ms-teams.exe".to_string())),
                (300, (200, "msedgewebview2.exe".to_string())),
                (400, (100, "msedge.exe".to_string())),
                (500, (400, "msedge.exe".to_string())),
            ]
            .into();
            assert_eq!(app_of(&processes, 300), Some("Teams"));
            assert_eq!(app_of(&processes, 200), Some("Teams"));
            assert_eq!(app_of(&processes, 500), None);
            assert_eq!(app_of(&processes, 999), None);
        }
    }
}
