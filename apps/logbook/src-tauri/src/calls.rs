//! Calls noticed as they start, on macOS and Windows: a call app (Teams,
//! Zoom…) that opens the microphone is a call starting, and one that lets
//! it go for `ENDED_AFTER` is its end. The system says which process has
//! an input running: on macOS CoreAudio's process objects
//! (`kAudioHardwarePropertyProcessObjectList`, macOS 14.4), the same family
//! as the call's tap, so no other permission; on Windows the active
//! sessions of every capture device (WASAPI) and the process holding each,
//! or the call app it was started by (Teams' audio runs in a child).
//!
//! With the settings' `calls.notice` the person is told (a notification,
//! and `call` to the pages, whose notice has Record); with `calls.record`
//! too the recording starts at once. A recording tied to the call stops
//! when the call ends, and the meeting is finished as by Stop: one started
//! for the call, or by hand in the Call mode (`tie`, lib.rs
//! `start_meeting`), before the call or during it. One in another mode
//! never does: the room goes on after the call.
//!
//! A call in a browser (Meet, Teams on the web) is not noticed: its
//! microphone is the browser's, as for any page.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;

/// How often the system is asked: a few dozen property reads.
#[cfg(any(target_os = "macos", windows))]
const EVERY: std::time::Duration = std::time::Duration::from_secs(2);

/// How long the microphone stays free before the call is over: an app
/// opens it again when a device changes.
#[cfg(any(target_os = "macos", windows))]
const ENDED_AFTER: std::time::Duration = std::time::Duration::from_secs(10);

/// What the pages are told of the call going on. Elsewhere than macOS
/// and Windows no call is ever noticed.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Call {
    /// "Teams".
    pub app: &'static str,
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

/// Watches for calls for as long as the app runs, on a thread of its own.
#[cfg(any(target_os = "macos", windows))]
pub fn watch(handle: tauri::AppHandle) {
    use std::time::Instant;
    use tauri::{Emitter, Manager};

    std::thread::spawn(move || {
        let Some(probe) = probe::Probe::new() else {
            tracing::warn!("calls cannot be noticed: the system's audio sessions are out of reach");
            return;
        };
        let mut quiet_since: Option<Instant> = None;
        loop {
            std::thread::sleep(EVERY);
            let app = handle.state::<crate::App>();
            // Its recording over (stopped by hand, or ended), the next is not the call's.
            if app.recorder.state().is_none() {
                app.calls.tied.store(false, Ordering::SeqCst);
            }
            let holding = probe.call_app();
            let going = app.calls.current().map(|call| call.app);
            match (holding, going) {
                (Some(name), going) => {
                    quiet_since = None;
                    if going.is_none() {
                        started(&handle, &app, name);
                    }
                }
                (None, Some(name)) => {
                    let since = *quiet_since.get_or_insert_with(Instant::now);
                    if since.elapsed() >= ENDED_AFTER {
                        quiet_since = None;
                        *app.calls.current.lock().unwrap() = None;
                        tracing::info!("the call has ended");
                        if app.calls.tied.swap(false, Ordering::SeqCst)
                            && app.recorder.state().is_some()
                        {
                            tracing::info!("the call's recording stops with it");
                            app.recorder.stop(&handle);
                            notify(
                                &handle,
                                &format!("The {name} call has ended"),
                                "Logbook stopped recording it and is finishing the meeting.",
                            );
                        }
                        let _ = handle.emit("call", None::<Call>);
                    }
                }
                (None, None) => {}
            }
        }
    });

    fn started(handle: &tauri::AppHandle, app: &crate::App, name: &'static str) {
        tracing::info!("a {name} call has started");
        let settings = app.settings();
        let mut call = Call {
            app: name,
            recording: false,
            notifications_off: false,
        };
        // Noticed even when off: turned on during the call, it is not news.
        let busy = app.recorder.state().is_some();
        if settings.calls.notice && !busy && settings.calls.record {
            match crate::record_call(app, handle.clone()) {
                Ok(_) => call.recording = true,
                Err(error) => tracing::warn!("the call could not be recorded: {error}"),
            }
        }
        *app.calls.current.lock().unwrap() = Some(call.clone());
        if !settings.calls.notice || busy {
            return;
        }
        let (title, body) = if call.recording {
            (
                format!("Logbook is recording the {name} call"),
                "Its transcript, with speakers, is in Logbook's window. \
                 It stops on its own when the call ends."
                    .to_string(),
            )
        } else {
            (
                format!("{name} call started"),
                "Logbook can transcribe it: press Record in its window. \
                 It stops on its own when the call ends."
                    .to_string(),
            )
        };
        let _ = handle.emit("call", Some(call));
        notify(handle, &title, &body);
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
/// (their helpers hold the microphone: `com.microsoft.teams2.modulehost`).
#[cfg(target_os = "macos")]
mod probe {
    const APPS: &[(&str, &str)] = &[
        ("com.microsoft.teams", "Teams"),
        ("us.zoom.", "Zoom"),
        ("com.cisco.webex", "Webex"),
        ("Cisco-Systems.Spark", "Webex"),
        ("com.tinyspeck.slackmacgap", "Slack"),
        ("com.hnc.Discord", "Discord"),
        ("net.whatsapp.WhatsApp", "WhatsApp"),
    ];

    pub struct Probe;

    impl Probe {
        pub fn new() -> Option<Self> {
            Some(Probe)
        }

        /// The call app holding an input, if one is.
        pub fn call_app(&self) -> Option<&'static str> {
            super::coreaudio::input_apps()
                .into_iter()
                .find_map(|bundle| APPS.iter().find(|(id, _)| bundle.starts_with(id)))
                .map(|(_, name)| *name)
        }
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
/// of a call app.
#[cfg(windows)]
mod probe {
    use std::collections::HashMap;

    use windows::Win32::Foundation::CloseHandle;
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
    use windows::core::Interface;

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

        /// The call app holding an input, if one is.
        pub fn call_app(&self) -> Option<&'static str> {
            let holders = self.input_processes();
            if holders.is_empty() {
                return None;
            }
            let processes = processes();
            holders.into_iter().find_map(|pid| app_of(&processes, pid))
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
