//! Logbook's desktop app: meetings recorded, transcribed and written up,
//! as Granola does, on crates/client (the CLI's engine). The pages
//! (React, `../src`) call the commands here; the meeting being recorded is
//! `recorder.rs`, the settings and their secrets `settings.rs`, the
//! library's messages `logs.rs`. The data folder is the CLI's (`logbook`
//! in the user's data folder): the two share the pending meetings and the
//! voices known by name.
//!
//! On Android (`android.rs`) the app records the microphone and sends it
//! to a server: no local models, its data in the app's own folder, the
//! recording kept alive by a foreground service, pending meetings finished
//! again until the server answers (docs/decisions/2026-10-29-android-app.md).

#[cfg(target_os = "android")]
mod android;
mod calls;
mod finisher;
mod language;
mod logs;
mod recorder;
#[cfg(not(target_os = "android"))]
mod screenshot;
mod settings;
mod updater;

use std::path::PathBuf;
#[cfg(not(target_os = "android"))]
use std::sync::Arc;
use std::sync::Mutex;

#[cfg(not(target_os = "android"))]
use logbook_client::local;
use logbook_client::meeting::{self, Backend, Renamed};
use logbook_client::pending::Pending;
use logbook_client::{ask, audio, clips, history, remote, transcript, voices};
use logbook_engine::{answer, llm};
use serde::Serialize;
#[cfg(not(target_os = "android"))]
use tauri::Emitter;
use tauri::{AppHandle, Manager, State};

use crate::calls::{Call, Calls};
use crate::finisher::{Finisher, Finishing};
use crate::logs::Logs;
use crate::recorder::Recorder;
use crate::settings::{Backends, Mode, Secret, Secrets, Settings};

struct App {
    data: PathBuf,
    config: PathBuf,
    recorder: Recorder,
    backends: Mutex<Backends>,
    /// How the models of the local backend get ready (`models`); none
    /// with a server.
    #[cfg(not(target_os = "android"))]
    models: Arc<Mutex<Option<local::Status>>>,
    /// Pending meetings finished again until the server and brainy answer.
    finisher: Finisher,
    /// The call going on, noticed on macOS and Windows (calls.rs).
    calls: Calls,
    handle: AppHandle,
    logs: Logs,
    /// Where `ask_meetings` looks, for the address and parent page it
    /// was found for (`Scope`): resolved once, not at every question.
    scope: Mutex<Option<Scope>>,
}

/// The meetings' parent page, the only place `ask_meetings` searches:
/// its id, for the address and the reference in the settings (`key`).
#[derive(Clone)]
struct Scope {
    key: String,
    space: String,
}

impl App {
    fn settings(&self) -> Settings {
        Settings::load(&self.config)
    }

    /// The backend the settings name.
    fn backend(&self, settings: &Settings) -> Answer<Backend> {
        self.backends.lock().unwrap().get(settings).map_err(text)
    }

    /// Android has no models to load.
    #[cfg(target_os = "android")]
    fn preload(&self) {}

    /// The models loaded now, in the background, for the backend the
    /// settings name: a meeting started later does not wait for them.
    #[cfg(not(target_os = "android"))]
    fn preload(&self) {
        let Ok(backend) = self.backends.lock().unwrap().get(&self.settings()) else {
            return;
        };
        match backend {
            Backend::Local(local) => {
                tauri::async_runtime::spawn(async move {
                    if let Err(error) = local.load(1).await {
                        tracing::warn!("the models could not be loaded: {error:#}");
                    }
                });
            }
            Backend::Server(_) => {
                *self.models.lock().unwrap() = None;
                let _ = self.handle.emit("models", None::<local::Status>);
            }
        }
    }
}

/// A command's error, as the pages show it.
type Answer<T> = Result<T, String>;

fn text(error: anyhow::Error) -> String {
    format!("{error:#}")
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SettingsView {
    settings: Settings,
    secrets: Secrets,
    /// Where meetings wait and voices are kept.
    data: String,
}

#[tauri::command]
fn get_settings(app: State<App>) -> SettingsView {
    let settings = app.settings();
    SettingsView {
        secrets: Secrets::read(&settings),
        settings,
        data: app.data.display().to_string(),
    }
}

/// Saves the settings; a secret given replaces the one kept
/// (empty removes it), one not given stays.
#[tauri::command]
fn save_settings(
    app: State<App>,
    settings: Settings,
    brainy_token: Option<String>,
    model_key: Option<String>,
    server_token: Option<String>,
) -> Answer<SettingsView> {
    if let Some(token) = server_token {
        Secret::ServerToken.set(&token).map_err(text)?;
    }
    if let Some(token) = brainy_token {
        Secret::BrainyToken.set(&token).map_err(text)?;
    }
    if let Some(key) = model_key {
        Secret::ModelKey.set(&key).map_err(text)?;
    }
    settings.save(&app.config).map_err(text)?;
    app.preload();
    // A meeting stopped by a token or an address is tried with the new ones.
    app.finisher.start(&app.handle);
    Ok(get_settings(app))
}

#[cfg(not(target_os = "android"))]
#[tauri::command]
fn models_state(app: State<App>) -> Option<local::Status> {
    app.models.lock().unwrap().clone()
}

/// No models on Android.
#[cfg(target_os = "android")]
#[tauri::command]
fn models_state() -> Option<()> {
    None
}

/// The models fetched and loaded again, after they failed to.
#[tauri::command]
fn load_models(app: State<App>) {
    app.preload();
}

#[tauri::command]
async fn list_devices() -> Answer<audio::Devices> {
    tokio::task::spawn_blocking(audio::device_names)
        .await
        .map_err(|e| e.to_string())?
        .map_err(text)
}

/// Whether logbook-server answers at `url` and takes the token: `token`
/// as typed and not saved yet, else the one kept.
#[tauri::command]
async fn check_server(url: String, token: Option<String>) -> Answer<()> {
    let token = token.or_else(|| Secret::ServerToken.get());
    remote::check(&remote::Server::new(url.trim()).with_token(token))
        .await
        .map_err(text)
}

/// The text models the API at `url` offers: `key` as typed and not saved
/// yet, else the one kept. For a CLI, the names it takes once it is found
/// signed in, or the error saying how to sign it in.
#[tauri::command]
async fn list_models(
    provider: Option<llm::Provider>,
    url: String,
    key: Option<String>,
) -> Answer<Vec<String>> {
    let options = llm::Options {
        provider: provider.unwrap_or_default(),
        url: url.trim().to_string(),
        model: String::new(),
        key: key.or_else(|| Secret::ModelKey.get()),
        timeout: std::time::Duration::from_secs(15),
    };
    tokio::task::spawn_blocking(move || llm::models(&options))
        .await
        .map_err(|e| e.to_string())?
        .map_err(text)
}

/// The newer version found, if any (updater.rs); none on Android.
#[tauri::command]
fn update_state(handle: AppHandle) -> Option<updater::Available> {
    #[cfg(not(target_os = "android"))]
    return handle.state::<updater::Updates>().found();
    #[cfg(target_os = "android")]
    {
        let _ = handle;
        None
    }
}

/// Looks for a newer version now.
#[tauri::command]
async fn check_update(handle: AppHandle) -> Answer<Option<updater::Available>> {
    #[cfg(not(target_os = "android"))]
    return updater::check(&handle).await.map_err(text);
    #[cfg(target_os = "android")]
    {
        let _ = handle;
        Ok(None)
    }
}

/// Installs the newer version and restarts with it: refused while a
/// meeting is recorded.
#[tauri::command]
async fn install_update(handle: AppHandle) -> Answer<()> {
    #[cfg(not(target_os = "android"))]
    return updater::install(&handle).await.map_err(text);
    #[cfg(target_os = "android")]
    {
        let _ = handle;
        Err("the Android app is updated by installing its APK".into())
    }
}

/// The sign-in to brainy under way, if any: dropping it ends the wait.
static SIGNING_IN: Mutex<Option<tokio::sync::oneshot::Sender<()>>> = Mutex::new(None);

/// How long the browser has to come back: brainy's code lasts 5 minutes,
/// signing in to brainy first may take a few more.
const SIGN_IN_WAIT: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// Signs in to brainy at the saved settings' address: its page opened in
/// the browser, the answer back on a loopback port, the grant kept in the
/// secrets in place of the token (client signin.rs). Ends an earlier
/// sign-in still waiting.
#[tauri::command]
async fn brainy_sign_in(app: State<'_, App>) -> Answer<SettingsView> {
    use tauri_plugin_opener::OpenerExt;
    let url = app.settings().brainy.url.trim().to_string();
    if url.is_empty() {
        return Err("Set brainy's address first".into());
    }
    let (cancel, cancelled) = tokio::sync::oneshot::channel();
    *SIGNING_IN.lock().unwrap() = Some(cancel);
    let sign_in = logbook_client::signin::SignIn::start(&url, "logbook")
        .await
        .map_err(text)?;
    app.handle
        .opener()
        .open_url(&sign_in.address, None::<&str>)
        .map_err(|e| format!("could not open the browser: {e}"))?;
    let grant = tokio::select! {
        grant = sign_in.finish() => grant.map_err(text)?,
        _ = cancelled => return Err("Signing in was cancelled".into()),
        _ = tokio::time::sleep(SIGN_IN_WAIT) => return Err("brainy did not answer: try again".into()),
    };
    settings::sign_in(grant).await.map_err(text)?;
    if let Some(window) = app.handle.get_webview_window("main") {
        let _ = window.set_focus();
    }
    // A meeting stopped by a token refused is tried with the grant.
    app.finisher.start(&app.handle);
    Ok(get_settings(app))
}

/// Ends the sign-in waiting for the browser.
#[tauri::command]
fn brainy_sign_in_cancel() {
    SIGNING_IN.lock().unwrap().take();
}

/// Forgets the grant, and ends it in brainy.
#[tauri::command]
async fn brainy_sign_out(app: State<'_, App>) -> Answer<SettingsView> {
    settings::sign_out().await.map_err(text)?;
    Ok(get_settings(app))
}

/// Whether brainy answers with the token (or the grant), and the parent page exists.
#[tauri::command]
async fn check_brainy(app: State<'_, App>) -> Answer<()> {
    let settings = app.settings();
    let brainy = settings.credentials().any(None).map_err(text)?;
    brainy.check().await.map_err(text)?;
    let parent = settings.brainy.parent.trim();
    if !parent.is_empty() {
        brainy.resolve_page(parent).await.map_err(text)?;
    }
    Ok(())
}

/// An earlier question of the conversation, and its answer.
#[derive(serde::Deserialize)]
struct EarlierTurn {
    question: String,
    answer: String,
    /// The query it was answered from: a follow-up keeps it.
    #[serde(default)]
    query: Option<serde_json::Value>,
}

/// A question about past meetings, after the `earlier` turns of the
/// conversation (the pages keep it): answered by the settings' language
/// model from the meetings under the meetings' parent page, and nowhere
/// else (none set is an error): their collections (one per year) queried on their fields,
/// their text searched (client ask.rs). The pages match the sources to the
/// kept meetings by page.
#[tauri::command]
async fn ask_meetings(
    app: State<'_, App>,
    question: String,
    earlier: Vec<EarlierTurn>,
) -> Answer<ask::Answer> {
    let settings = app.settings();
    if !settings.brainy.enabled {
        return Err("brainy is off: turn it on in Settings".into());
    }
    let brainy = settings
        .credentials()
        .any(None)
        .map_err(|_| "brainy needs its address, and to be signed in to: Settings".to_string())?;
    let options = settings
        .llm()
        .ok_or("Set a language model in Settings, under the report: it answers the questions")?;
    let parent = settings.brainy.parent.trim().to_string();
    if parent.is_empty() {
        return Err(
            "Set the page meetings go under in Settings (brainy): Ask searches only there".into(),
        );
    }
    let key = format!("{}\n{parent}", settings.brainy.url.trim());
    let known = app.scope.lock().unwrap().clone().filter(|s| s.key == key);
    let space = match known {
        Some(scope) => scope.space,
        None => {
            let space = brainy.resolve_page(&parent).await.map_err(text)?;
            *app.scope.lock().unwrap() = Some(Scope {
                key,
                space: space.clone(),
            });
            space
        }
    };
    let earlier = earlier
        .into_iter()
        .map(|t| answer::Turn {
            question: t.question,
            answer: t.answer,
            query: t.query,
        })
        .collect();
    // Where the answer is, to the page: one over many meetings takes minutes.
    let handle = app.handle.clone();
    let progress = move |p: ask::Progress| {
        let _ = tauri::Emitter::emit(&handle, "ask-progress", p);
    };
    ask::ask(&brainy, &space, options, earlier, &question, &progress)
        .await
        .map_err(text)
}

#[tauri::command]
fn start_meeting(
    app: State<App>,
    handle: AppHandle,
    title: Option<String>,
    mode: Mode,
    expected: Vec<String>,
) -> Answer<recorder::State> {
    let mut settings = app.settings();
    if settings.audio.mode != mode {
        settings.audio.mode = mode;
        settings.save(&app.config).map_err(text)?;
    }
    let title = title
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());
    let state = start(&app, handle, &settings, title, expected)?;
    // A meeting that is only the call ends with it, whether the call is
    // going on or starts later (calls.rs); in the room it goes on after.
    if mode == Mode::Call && settings.calls.notice {
        app.calls.tie();
    }
    Ok(state)
}

fn start(
    app: &App,
    handle: AppHandle,
    settings: &Settings,
    title: Option<String>,
    expected: Vec<String>,
) -> Answer<recorder::State> {
    let backend = app.backend(settings)?;
    app.recorder
        .start(
            handle,
            backend,
            app.data.clone(),
            settings.publish(title, expected),
            settings.sources(),
            settings.echo(),
            settings.gain(),
        )
        .map_err(text)
}

/// Records the call going on until it ends (calls.rs): in the mode last
/// chosen if it takes the call, else Call; every voice known by name; no
/// title of its own: the call's name is given to it as it is known.
fn record_call(app: &App, handle: AppHandle) -> Answer<recorder::State> {
    let mut settings = app.settings();
    if !settings.audio.mode.call() {
        settings.audio.mode = Mode::Call;
    }
    let state = start(app, handle, &settings, None, Vec::new())?;
    app.calls.tie();
    Ok(state)
}

/// The call going on, if one was noticed and the settings ask to be told.
#[tauri::command]
fn call_state(app: State<App>) -> Option<Call> {
    app.calls.current().filter(|_| app.settings().calls.notice)
}

/// The system's Notifications settings at Logbook's page: the call's
/// notice offers it when macOS refused its notification (calls.rs).
#[tauri::command]
fn open_notification_settings(handle: AppHandle) -> Answer<()> {
    #[cfg(target_os = "macos")]
    {
        let url = format!(
            "x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={}",
            handle.config().identifier
        );
        std::process::Command::new("open")
            .arg(url)
            .status()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(not(target_os = "macos"))]
    let _ = handle;
    Ok(())
}

/// The call's notice's Record.
#[tauri::command]
fn start_call_meeting(app: State<App>, handle: AppHandle) -> Answer<recorder::State> {
    let Some(call) = app.calls.current() else {
        return Err("the call has ended".into());
    };
    let state = record_call(&app, handle.clone())?;
    if let Some(name) = call.title {
        app.recorder.set_call(&handle, state.part, name);
    }
    Ok(app.recorder.state().unwrap_or(state))
}

#[tauri::command]
fn stop_meeting(app: State<App>, handle: AppHandle) {
    app.recorder.stop(&handle);
}

#[tauri::command]
fn set_notes(app: State<App>, recording: u64, part: usize, notes: String) {
    app.recorder.set_notes(recording, part, notes);
}

#[tauri::command]
fn set_title(app: State<App>, handle: AppHandle, recording: u64, part: usize, title: String) {
    app.recorder.set_title(&handle, recording, part, title);
}

/// A screenshot for the notes of the meeting being recorded.
#[cfg(not(target_os = "android"))]
#[tauri::command]
async fn take_screenshot(
    app: State<'_, App>,
    handle: AppHandle,
    kind: screenshot::Kind,
) -> Answer<Option<screenshot::Shot>> {
    let data = app.data.clone();
    tauri::async_runtime::spawn_blocking(move || screenshot::take(&handle, &data, kind))
        .await
        .map_err(|e| e.to_string())?
        .map_err(text)
}

/// Android takes no screenshots.
#[cfg(target_os = "android")]
#[tauri::command]
fn take_screenshot() -> Answer<()> {
    Err("no screenshots on Android".into())
}

#[tauri::command]
fn meeting_state(app: State<App>) -> Option<recorder::State> {
    app.recorder.state()
}

#[tauri::command]
fn get_logs(app: State<App>) -> Vec<logs::Line> {
    app.logs.lines()
}

#[tauri::command]
fn list_meetings(app: State<App>) -> Answer<Vec<history::Summary>> {
    history::list(&app.data).map_err(text)
}

/// A kept meeting as the pages show it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MeetingView {
    id: String,
    title: String,
    started: String,
    duration_s: f64,
    page: Option<String>,
    notes: String,
    report: Option<String>,
    report_error: Option<String>,
    warnings: Vec<String>,
    speakers: Vec<Speaker>,
    turns: Vec<Turn>,
    /// When its transcript was removed (`history::expire`).
    expired: Option<String>,
    /// Names the meeting gives to speakers without one (engine report.rs).
    name_hints: Vec<logbook_engine::protocol::NameHint>,
    /// Its audio is still kept: its phrases can be heard (`phrase_audio`).
    audio: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Speaker {
    label: String,
    /// The call's or the room's: a voice that can be named.
    nameable: bool,
}

/// One speaker's consecutive segments.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Turn {
    label: String,
    /// Its phrases have no speaker's voice ("Unknown speaker", or given one
    /// here): named phrase by phrase (`assign_phrases`), not as a speaker.
    by_hand: bool,
    start: f64,
    phrases: Vec<Phrase>,
}

/// A segment of a turn, with its times: the page shows one where a long
/// pause falls inside a turn.
#[derive(Serialize)]
struct Phrase {
    start: f64,
    end: f64,
    text: String,
    /// Where it was heard: the audio to play (`phrase_audio`).
    channel: String,
    /// Its index among the meeting's segments (`assign_phrases`).
    index: usize,
}

/// The times go out on the displayed clock, as the page
/// has them: 00:00 at the first word (`Writer::shown`).
fn view(kept: history::Kept, audio: bool) -> MeetingView {
    let mut turns: Vec<Turn> = Vec::new();
    let shown = |t: f64| kept.writer.shown(t);
    for (index, u) in kept.utterances.iter().enumerate() {
        let label = kept
            .writer
            .label_of(u)
            .unwrap_or(transcript::UNKNOWN)
            .to_string();
        let by_hand = kept.writer.by_hand(u);
        let phrase = Phrase {
            start: shown(u.start),
            end: shown(u.end),
            text: u.text.clone(),
            channel: u.channel.clone(),
            index,
        };
        match turns.last_mut() {
            Some(t) if t.label == label && t.by_hand == by_hand => t.phrases.push(phrase),
            _ => turns.push(Turn {
                label,
                by_hand,
                start: shown(u.start),
                phrases: vec![phrase],
            }),
        }
    }
    // Two speakers made one (a rename to the other's name) show once;
    // "Unknown speaker" only while some phrase is still theirs.
    let mut speakers = kept.writer.speakers().into_iter().fold(
        Vec::<Speaker>::new(),
        |mut all, (_, speaker, label)| {
            match all.iter_mut().find(|s| s.label == label) {
                Some(s) => s.nameable |= speaker.is_some(),
                None => all.push(Speaker {
                    label,
                    nameable: speaker.is_some(),
                }),
            }
            all
        },
    );
    if !kept.utterances.is_empty() {
        speakers
            .retain(|s| s.label != transcript::UNKNOWN || turns.iter().any(|t| t.label == s.label));
    }
    MeetingView {
        speakers,
        turns,
        id: kept.id,
        title: kept.title,
        started: kept.started,
        duration_s: kept.duration_s,
        page: kept.page.map(|p| p.url),
        notes: kept.notes,
        report: kept.report,
        report_error: kept.report_error,
        warnings: kept.warnings,
        expired: kept.expired,
        name_hints: kept.name_hints,
        audio,
    }
}

/// `view`, saying whether its audio is still kept.
fn view_in(data: &std::path::Path, kept: history::Kept) -> MeetingView {
    let audio = history::audio(data, &kept.id).is_ok_and(|a| a.is_dir());
    view(kept, audio)
}

#[tauri::command]
fn get_meeting(app: State<App>, id: String) -> Answer<MeetingView> {
    history::load(&app.data, &id)
        .map(|kept| view_in(&app.data, kept))
        .map_err(text)
}

/// A phrase of kept meeting `id`, heard on `channel` from `start` to
/// `end` on the displayed clock, as the page has them: its audio with a
/// moment around it, raw 16 kHz f32 LE samples for the page's Web Audio
/// (client clips.rs). An error once the audio is no longer kept.
#[tauri::command]
fn phrase_audio(
    app: State<App>,
    id: String,
    channel: String,
    start: f64,
    end: f64,
) -> Answer<tauri::ipc::Response> {
    const AROUND: f64 = 0.3;
    const LONGEST: f64 = 120.0;
    let kept = history::load(&app.data, &id).map_err(text)?;
    let dir = history::audio(&app.data, &id).map_err(text)?;
    let offset = kept.writer.offset();
    let from = start + offset - AROUND;
    let to = (end + offset + AROUND).min(from + LONGEST);
    let samples = clips::read(&dir, &channel, from, to)
        .map_err(text)?
        .ok_or("this meeting's audio is no longer kept")?;
    let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    Ok(tauri::ipc::Response::new(bytes))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RenameView {
    renamed: Renamed,
    meeting: MeetingView,
}

/// Renames a speaker of a kept meeting: there, on its page, and in the
/// voices known by name.
#[tauri::command]
async fn rename_speaker(
    app: State<'_, App>,
    id: String,
    from: String,
    to: String,
) -> Answer<RenameView> {
    let settings = app.settings();
    let kept = history::load(&app.data, &id).map_err(text)?;
    let brainy = match &kept.page {
        Some(_) => Some(settings.credentials().any(None).map_err(text)?),
        None => None,
    };
    let renamed = meeting::rename_speaker(&app.data, &id, &from, &to, brainy.as_ref())
        .await
        .map_err(text)?;
    let meeting = history::load(&app.data, &id)
        .map(|kept| view_in(&app.data, kept))
        .map_err(text)?;
    Ok(RenameView { renamed, meeting })
}

/// Gives phrases `phrases` of kept meeting `id`, which no speaker covers,
/// the speaker `to` (`meeting::assign_phrases`).
#[tauri::command]
async fn assign_phrases(
    app: State<'_, App>,
    id: String,
    phrases: Vec<usize>,
    to: String,
) -> Answer<MeetingView> {
    let settings = app.settings();
    let kept = history::load(&app.data, &id).map_err(text)?;
    let brainy = match &kept.page {
        Some(_) => Some(settings.credentials().any(None).map_err(text)?),
        None => None,
    };
    meeting::assign_phrases(&app.data, &id, &phrases, &to, brainy.as_ref())
        .await
        .map(|kept| view_in(&app.data, kept))
        .map_err(text)
}

/// The interface's language, the system's: "it" or "en" (language.rs).
#[tauri::command]
fn system_language() -> &'static str {
    language::system().code()
}

/// Drops the name the meeting suggested for speaker `label`: not theirs.
#[tauri::command]
fn dismiss_name_hint(app: State<App>, id: String, label: String) -> Answer<MeetingView> {
    meeting::dismiss_name_hint(&app.data, &id, &label)
        .map(|kept| view_in(&app.data, kept))
        .map_err(text)
}

/// Saves the voice of speaker `name` of kept meeting `id` under its name
/// although it may not be theirs (a rename's `voice_doubt`): the person
/// said it is.
#[tauri::command]
fn save_voice(app: State<App>, id: String, name: String) -> Answer<voices::Enrolled> {
    voices::name(&app.data, &id, &name, &name, true).map_err(text)
}

/// The names offered for speaker `label` of kept meeting `id`, likeliest
/// first: none once its voice is no longer kept (the last meetings').
#[tauri::command]
fn speaker_candidates(app: State<App>, id: String, label: String) -> Answer<Vec<String>> {
    let kept = history::load(&app.data, &id).map_err(text)?;
    let taken: Vec<String> = kept.writer.speakers().into_iter().map(|s| s.2).collect();
    voices::candidates(&app.data, &id, &label, &taken).map_err(text)
}

/// Writes the report again (after a rename, or a failure), in place of
/// the last one on the page.
#[tauri::command]
async fn write_report(app: State<'_, App>, id: String) -> Answer<MeetingView> {
    let settings = app.settings();
    let backend = app.backend(&settings)?;
    let mut kept = history::load(&app.data, &id).map_err(text)?;
    kept.ensure_transcript().map_err(text)?;
    let brainy = match &kept.page {
        Some(_) => Some(settings.credentials().any(None).map_err(text)?),
        None => None,
    };
    let images = history::images(&app.data, &id).map_err(text)?;
    meeting::write_report(&backend, brainy.as_ref(), &mut kept, &images).await;
    // Renamed from the list while the report was written: that title stays.
    if let Ok(now) = history::load(&app.data, &id) {
        kept.title = now.title;
    }
    history::save(&app.data, &kept).map_err(text)?;
    Ok(view_in(&app.data, kept))
}

/// Writes a kept meeting published without brainy to a new page, under
/// the parent page of the settings.
#[tauri::command]
async fn send_to_brainy(app: State<'_, App>, id: String) -> Answer<MeetingView> {
    let settings = app.settings();
    let brainy = settings
        .credentials()
        .any(None)
        .map_err(|_| "brainy needs its address, and to be signed in to: Settings".to_string())?;
    let parent = Some(settings.brainy.parent.trim()).filter(|p| !p.is_empty());
    let backend = app.backend(&settings)?;
    let kept = meeting::send_to_brainy(&backend, &app.data, &id, &brainy, parent)
        .await
        .map_err(text)?;
    Ok(view_in(&app.data, kept))
}

/// Gives a kept meeting a new title: there and on its page.
#[tauri::command]
async fn rename_meeting(app: State<'_, App>, id: String, title: String) -> Answer<MeetingView> {
    let settings = app.settings();
    let kept = history::load(&app.data, &id).map_err(text)?;
    let brainy = match &kept.page {
        Some(_) => Some(settings.credentials().any(None).map_err(text)?),
        None => None,
    };
    meeting::rename_meeting(&app.data, &id, &title, brainy.as_ref())
        .await
        .map(|kept| view_in(&app.data, kept))
        .map_err(text)
}

/// The notes of a kept meeting, edited after it.
#[tauri::command]
fn save_meeting_notes(app: State<App>, id: String, notes: String) -> Answer<()> {
    let mut kept = history::load(&app.data, &id).map_err(text)?;
    kept.notes = notes;
    history::save(&app.data, &kept).map_err(text)
}

/// Takes a meeting out of the list, into the trash until `purge_meeting`
/// (the undo's time is over) or the app's next start.
#[tauri::command]
fn delete_meeting(app: State<App>, id: String) -> Answer<()> {
    history::trash(&app.data, &id).map_err(text)
}

#[tauri::command]
fn restore_meeting(app: State<App>, id: String) -> Answer<()> {
    history::restore(&app.data, &id).map_err(text)
}

#[tauri::command]
fn purge_meeting(app: State<App>, id: String) -> Answer<()> {
    history::purge(&app.data, &id).map_err(text)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PendingView {
    id: String,
    started: String,
    title: Option<String>,
    /// Seconds of the meeting's audio, every channel's longest.
    audio_s: f64,
    /// Where finishing it is, once a run has seen it.
    finishing: Option<Finishing>,
}

#[tauri::command]
fn list_pending(app: State<App>) -> Answer<Vec<PendingView>> {
    let mut out = Vec::new();
    for dir in Pending::list(&app.data).map_err(text)? {
        if let Ok(p) = Pending::open(&dir) {
            let samples = (0..p.meeting.channels.len())
                .map(|i| p.samples(i))
                .max()
                .unwrap_or(0);
            out.push(PendingView {
                finishing: app.finisher.state(&p.id()),
                id: p.id(),
                started: p.meeting.shown_started(),
                title: p.meeting.publish.title.clone(),
                audio_s: samples as f64 / logbook_engine::protocol::SAMPLE_RATE as f64,
            });
        }
    }
    Ok(out)
}

/// The meetings left pending finished, tried again until the server and
/// brainy answer (finisher.rs): Finish now, or Try again after a problem.
#[tauri::command]
fn finish_pending(app: State<'_, App>) {
    app.finisher.start(&app.handle);
}

/// A person known by voice as the voices page shows them: never their
/// prints, which stay in this process (a voiceprint is personal data).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Voice {
    name: String,
    /// Seconds of their voice, all prints together.
    seconds: f64,
    /// The meetings their prints come from (at most the latest 5).
    meetings: usize,
    /// The latest meeting they were heard in, recognized or named (its
    /// id, `YYYYMMDD-HHMMSS`; `Person::last_heard`).
    heard: String,
    /// No print has `GOOD_ENROLL` seconds: they may not be recognized
    /// every time (a person is matched by their best print).
    weak: bool,
}

#[tauri::command]
fn list_voices(app: State<App>) -> Answer<Vec<Voice>> {
    let lib = voices::Library::load(&app.data).map_err(text)?;
    Ok(lib
        .people
        .into_iter()
        .map(|p| {
            let mut meetings: Vec<&str> = p.prints.iter().map(|q| q.meeting.as_str()).collect();
            meetings.sort_unstable();
            meetings.dedup();
            Voice {
                seconds: p.prints.iter().map(|q| q.seconds).sum(),
                meetings: meetings.len(),
                heard: p.last_heard().to_string(),
                weak: p.prints.iter().all(|q| q.seconds < voices::GOOD_ENROLL),
                name: p.name,
            }
        })
        .collect())
}

/// Gives a person known by voice another name; refused when someone else
/// has it (`Library::rename`).
#[tauri::command]
fn rename_voice(app: State<App>, from: String, to: String) -> Answer<()> {
    voices::rename(&app.data, &from, &to).map_err(text)
}

#[tauri::command]
fn forget_voice(app: State<App>, name: String) -> Answer<()> {
    voices::forget(&app.data, &name).map_err(text)
}

/// Whether Android's battery optimization leaves the app alone (always on
/// the desktop).
#[tauri::command]
async fn background_state(handle: AppHandle) -> Answer<bool> {
    #[cfg(target_os = "android")]
    return android::unrestricted(&handle).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = handle;
        Ok(true)
    }
}

/// Android's dialog that exempts the app from battery optimization.
#[tauri::command]
async fn ask_background(handle: AppHandle) -> Answer<bool> {
    #[cfg(target_os = "android")]
    return android::ask_unrestricted(&handle, false).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = handle;
        Ok(true)
    }
}

/// Where meetings wait and voices are kept: the CLI's folder on the
/// desktop; the app's own on Android, where `dirs` has none.
fn data_folder(app: &tauri::App) -> Result<PathBuf, Box<dyn std::error::Error>> {
    #[cfg(target_os = "android")]
    return Ok(app.path().app_data_dir()?);
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(dirs::data_dir()
            .ok_or("no data folder for this user")?
            .join("logbook"))
    }
}

/// Removes the transcripts of the meetings past the settings' time
/// (`history::expire`), and their audio past its days
/// (`history::expire_audio`): at start, then every few hours for an app left
/// running for weeks, on a thread of its own. It reads the summaries only.
fn expire_meetings(handle: AppHandle) {
    const EVERY: std::time::Duration = std::time::Duration::from_secs(6 * 3600);
    std::thread::spawn(move || {
        loop {
            let app = handle.state::<App>();
            let months = app.settings().meetings.keep_months;
            match history::expire_now(&app.data, months) {
                Ok(ids) if !ids.is_empty() => {
                    tracing::info!(
                        "{} meetings older than {months} months kept their report only here",
                        ids.len()
                    );
                    let _ = handle.emit("meetings-changed", ());
                }
                Ok(_) => {}
                Err(error) => tracing::warn!("could not expire old meetings: {error:#}"),
            }
            let days = app.settings().meetings.keep_audio_days;
            match history::expire_audio_now(&app.data, days) {
                Ok(ids) if !ids.is_empty() => {
                    tracing::info!("the audio of {} meetings was removed", ids.len());
                }
                Ok(_) => {}
                Err(error) => tracing::warn!("could not remove old meetings' audio: {error:#}"),
            }
            std::thread::sleep(EVERY);
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let logs = Logs::install();
    let builder = tauri::Builder::default();
    #[cfg(not(target_os = "android"))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.show();
            let _ = window.set_focus();
        }
    }));
    #[cfg(not(target_os = "android"))]
    let builder = builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(screenshot::plugin(|app| app.state::<App>().data.clone()))
        .register_uri_scheme_protocol("shot", |ctx, request| {
            screenshot::serve(&ctx.app_handle().state::<App>().data, &request)
        });
    #[cfg(target_os = "android")]
    let builder = builder.plugin(tauri_plugin_recording::init());
    // The toasts of the calls noticed (calls.rs); macOS has its own.
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_notification::init());
    builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(move |tauri_app| {
            logs.attach(tauri_app.handle().clone());
            let data = data_folder(tauri_app)?;
            // Meetings deleted at the last run, their undo not waited for.
            history::empty_trash(&data);
            let config = tauri_app.path().app_config_dir()?;
            Secret::open(&config);
            let handle = tauri_app.handle().clone();
            #[cfg(not(target_os = "android"))]
            let models = Arc::new(Mutex::new(None));
            #[cfg(not(target_os = "android"))]
            let backends = {
                let on_status: local::OnStatus = {
                    let models = models.clone();
                    let handle = handle.clone();
                    Arc::new(move |status: local::Status| {
                        *models.lock().unwrap() = Some(status.clone());
                        let _ = handle.emit("models", Some(status));
                    })
                };
                Backends::new(on_status)
            };
            #[cfg(target_os = "android")]
            let backends = Backends;
            tauri_app.manage(App {
                data,
                config,
                recorder: Recorder::default(),
                backends: Mutex::new(backends),
                #[cfg(not(target_os = "android"))]
                models,
                finisher: Finisher::default(),
                calls: Calls::default(),
                handle,
                logs: logs.clone(),
                scope: Mutex::new(None),
            });
            let app = tauri_app.state::<App>();
            app.preload();
            // What a meeting left pending at the last run needs: the
            // server, or the models here, and brainy.
            app.finisher.start(&app.handle);
            expire_meetings(app.handle.clone());
            #[cfg(any(target_os = "macos", windows))]
            calls::watch(app.handle.clone());
            #[cfg(not(target_os = "android"))]
            {
                tauri_app.manage(updater::Updates::default());
                updater::watch(app.handle.clone());
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            system_language,
            phrase_audio,
            get_settings,
            save_settings,
            models_state,
            load_models,
            list_devices,
            check_server,
            check_brainy,
            brainy_sign_in,
            brainy_sign_in_cancel,
            brainy_sign_out,
            list_models,
            update_state,
            check_update,
            install_update,
            start_meeting,
            stop_meeting,
            call_state,
            start_call_meeting,
            open_notification_settings,
            set_notes,
            set_title,
            take_screenshot,
            meeting_state,
            get_logs,
            list_meetings,
            get_meeting,
            rename_speaker,
            assign_phrases,
            dismiss_name_hint,
            rename_meeting,
            save_voice,
            speaker_candidates,
            write_report,
            send_to_brainy,
            ask_meetings,
            save_meeting_notes,
            delete_meeting,
            restore_meeting,
            purge_meeting,
            list_pending,
            finish_pending,
            list_voices,
            rename_voice,
            forget_voice,
            background_state,
            ask_background,
        ])
        // On macOS the red button hides the window, as a Mac app does: the
        // app goes on recording and noticing calls; ⌘Q quits it, the Dock
        // shows it again.
        .on_window_event(|_window, _event| {
            #[cfg(target_os = "macos")]
            if let tauri::WindowEvent::CloseRequested { api, .. } = _event {
                api.prevent_close();
                let _ = _window.hide();
            }
        })
        .build(tauri::generate_context!())
        .expect("the app could not start")
        .run(|_app, _event| match _event {
            // Tauri would call `process::exit`, which runs libparakeet's
            // teardown under a session still running (`parakeet::exit`).
            #[cfg(not(target_os = "android"))]
            tauri::RunEvent::Exit => logbook_engine::parakeet::exit(0),
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => {
                if let Some(window) = _app.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
            _ => {}
        });
}
