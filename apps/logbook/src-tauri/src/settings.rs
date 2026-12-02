//! What the app remembers: where meetings are transcribed, what is
//! recorded, where they go and which language model reads them, in
//! `settings.json` in the app's config folder. The tokens and the
//! language model's key are not there: they are in `secrets.json`, beside
//! it and readable by this user only (`Secret`), and never go back to the
//! pages.
//!
//! On Android meetings always go to a server (the app links no model
//! code), and the secrets file is the only place the secrets are: no
//! keychain to move them from (docs/decisions/2026-10-29-android-app.md).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use logbook_client::aec::Gain;
use logbook_client::audio::{Echo, Source};
#[cfg(not(target_os = "android"))]
use logbook_client::local;
use logbook_client::meeting::{Backend, Credentials, Publish};
use logbook_client::remote::Server;
use logbook_client::signin::{self, Auth, Grant, Keeper};
use logbook_engine::llm;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Where meetings are transcribed: here, or on a logbook-server.
    pub transcription: Transcription,
    /// logbook-server's address, used with `Transcription::Server`.
    pub server_url: String,
    /// The person behind the microphone.
    pub me: String,
    pub audio: AudioSettings,
    /// Calls noticed as they start (calls.rs, macOS and Windows).
    pub calls: CallSettings,
    pub brainy: BrainySettings,
    pub model: ModelSettings,
    /// The meetings kept on this computer (client history.rs).
    pub meetings: MeetingSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MeetingSettings {
    /// After how many months a meeting on a brainy page loses its
    /// transcript and screenshots here (`history::expire`); 0: never.
    pub keep_months: u32,
    /// For how many days a meeting keeps its audio here, compressed, for
    /// its phrases to be heard again (client clips.rs,
    /// `history::expire_audio`); 0: none is kept.
    pub keep_audio_days: u32,
}

impl Default for MeetingSettings {
    fn default() -> Self {
        Self {
            keep_months: 12,
            keep_audio_days: 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Transcription {
    Local,
    Server,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AudioSettings {
    /// What the meetings are: chosen on the home page at each start, kept
    /// for the next.
    pub mode: Mode,
    /// By name; None for the system's default.
    pub mic_device: Option<String>,
    pub system_device: Option<String>,
    /// The microphone does not hear the speakers: nothing cancelled.
    pub headphones: bool,
    /// Raise a quiet microphone's level (AGC2); on Android at its most
    /// (`Gain::Max`), and on by default there.
    pub mic_gain_auto: bool,
}

/// A meeting's kind, which decides its channels: the call (what the
/// computer plays) as a second channel, and the people in the room told
/// apart on the microphone. The microphone is diarized only when others
/// are in the room: with one voice it may split it in two, and it costs
/// the diarization contexts every session shares.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    /// Alone at the computer, on a call.
    #[default]
    Call,
    /// Several people around the computer, no call.
    Room,
    /// Several people around the computer, on a call.
    RoomCall,
}

impl Mode {
    pub fn call(self) -> bool {
        self != Mode::Room
    }

    pub fn room(self) -> bool {
        self != Mode::Call
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CallSettings {
    /// Tell the person when a call app opens the microphone.
    pub notice: bool,
    /// And record it at once, until the call ends.
    pub record: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BrainySettings {
    /// Write each meeting as a page in brainy.
    pub enabled: bool,
    pub url: String,
    /// The page the meetings go under: address, id or path of titles.
    pub parent: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ModelSettings {
    /// Write the report at the end (summary, notes, decisions, actions).
    pub report: bool,
    /// The model used without a server (with one, the server's is): an
    /// OpenAI-compatible API up to `/v1`, or the claude or codex CLI on
    /// this computer, signed in with the person's account.
    pub provider: llm::Provider,
    /// The API's address; not used by a CLI.
    pub url: String,
    /// The model's name; for a CLI, empty for its default.
    pub name: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            // Android has no local backend.
            transcription: if cfg!(target_os = "android") {
                Transcription::Server
            } else {
                Transcription::Local
            },
            server_url: "http://127.0.0.1:3300".into(),
            me: "Me".into(),
            audio: AudioSettings::default(),
            calls: CallSettings::default(),
            brainy: BrainySettings::default(),
            model: ModelSettings::default(),
            meetings: MeetingSettings::default(),
        }
    }
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            mode: Mode::Call,
            mic_device: None,
            system_device: None,
            headphones: false,
            // A phone on the table hears the far side of the room faintly.
            mic_gain_auto: cfg!(target_os = "android"),
        }
    }
}

impl Default for ModelSettings {
    fn default() -> Self {
        Self {
            report: true,
            provider: llm::Provider::Api,
            url: "https://api.groq.com/openai/v1".into(),
            name: "qwen/qwen3.8-27b".into(),
        }
    }
}

fn file(dir: &Path) -> PathBuf {
    dir.join("settings.json")
}

impl Settings {
    pub fn load(dir: &Path) -> Settings {
        std::fs::read(file(dir))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        std::fs::create_dir_all(dir)?;
        let path = file(dir);
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, &path).with_context(|| format!("could not write {}", path.display()))
    }

    /// The language model of the settings, whichever transcribes: it
    /// answers the questions about past meetings (client ask.rs). None
    /// until set (an API needs its address and a model).
    pub fn llm(&self) -> Option<llm::Options> {
        let provider = self.model.provider;
        let set = |s: &str| Some(s.trim().to_string()).filter(|s| !s.is_empty());
        let (url, model) = match provider {
            llm::Provider::Api => (set(&self.model.url)?, set(&self.model.name)?),
            _ => (String::new(), set(&self.model.name).unwrap_or_default()),
        };
        Some(llm::Options {
            provider,
            url,
            model,
            key: Secret::ModelKey
                .get()
                .filter(|_| provider == llm::Provider::Api),
            timeout: provider.timeout(),
        })
    }

    /// The language model here: only without a server, and only once set.
    #[cfg(not(target_os = "android"))]
    pub fn local_config(&self) -> local::Config {
        let set = |s: &str| Some(s.trim().to_string()).filter(|s| !s.is_empty());
        local::Config {
            models: None,
            llm_provider: self.model.provider,
            llm_url: set(&self.model.url),
            llm_model: set(&self.model.name),
            llm_key: Secret::ModelKey.get(),
        }
    }

    /// On Android whatever `transcription` says: there is no other.
    pub fn server(&self) -> Option<Server> {
        let server = self.transcription == Transcription::Server || cfg!(target_os = "android");
        (server && !self.server_url.trim().is_empty())
            .then(|| Server::new(self.server_url.trim()).with_token(Secret::ServerToken.get()))
    }

    /// brainy's address, and the grant signed in to there or else the
    /// personal token.
    pub fn credentials(&self) -> Credentials {
        let url = Some(self.brainy.url.trim().to_string()).filter(|u| !u.is_empty());
        let auth = url
            .as_deref()
            .and_then(signed_in)
            .or_else(|| Secret::BrainyToken.get().map(Auth::Token));
        Credentials { url, auth }
    }

    /// What happens to a meeting started now, titled `title`.
    pub fn publish(&self, title: Option<String>, expected: Vec<String>) -> Publish {
        let credentials = self.credentials();
        Publish {
            final_pass: true,
            report: self.model.report,
            keep: true,
            keep_audio: self.meetings.keep_audio_days > 0,
            brainy: self.brainy.enabled,
            brainy_url: credentials.url,
            brainy_auth: credentials.auth,
            parent: Some(self.brainy.parent.trim().to_string()).filter(|p| !p.is_empty()),
            title,
            me: Some(self.me.trim().to_string())
                .filter(|m| !m.is_empty())
                .unwrap_or_else(|| "Me".into()),
            expected,
        }
    }

    /// The channels to record: the microphone, and the call. On Android
    /// the microphone only: there is no call to take.
    pub fn sources(&self) -> Vec<(Source, Option<String>, bool)> {
        let mut sources = vec![(
            Source::Microphone,
            self.audio.mic_device.clone(),
            self.audio.mode.room(),
        )];
        if self.audio.mode.call() && !cfg!(target_os = "android") {
            sources.push((Source::System, self.audio.system_device.clone(), true));
        }
        sources
    }

    pub fn echo(&self) -> Echo {
        if self.audio.mode.call() && !self.audio.headphones && !cfg!(target_os = "android") {
            Echo::Cancel
        } else {
            Echo::None
        }
    }

    pub fn gain(&self) -> Gain {
        if self.audio.mic_gain_auto && cfg!(target_os = "android") {
            Gain::Max
        } else if self.audio.mic_gain_auto {
            Gain::Auto
        } else {
            Gain::Off
        }
    }
}

/// What the pages are told of the secrets: whether they are set.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Secrets {
    pub brainy_token: bool,
    /// Signed in to the brainy the settings name (`signed_in`).
    pub brainy_signed_in: bool,
    pub model_key: bool,
    pub server_token: bool,
}

impl Secrets {
    pub fn read(settings: &Settings) -> Self {
        Self {
            brainy_token: Secret::BrainyToken.get().is_some(),
            brainy_signed_in: signed_in(&settings.brainy.url).is_some(),
            model_key: Secret::ModelKey.get().is_some(),
            server_token: Secret::ServerToken.get().is_some(),
        }
    }
}

/// A secret: in `secrets.json` in the app's config folder, readable by
/// this user only, never in `settings.json` nor sent to the pages.
///
/// Not the keychain: macOS ties a keychain item to the binary that may
/// read it by its cdhash when the app has no Apple Team ID (a self-signed
/// certificate has none), so it asked again after every build, "Always"
/// or not (docs/decisions/2026-10-27-desktop-app.md). A secret the
/// keychain still holds from an earlier version is moved here at its
/// first read, the last time macOS asks.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Secret {
    BrainyToken,
    /// The grant signed in to in the browser, as JSON (client signin.rs):
    /// written again each time it is renewed.
    BrainyGrant,
    ModelKey,
    /// The person's token on logbook-server.
    ServerToken,
}

struct Store {
    path: PathBuf,
    values: HashMap<String, String>,
    /// Secrets looked for in the keychain this run (found or not).
    migrated: Vec<Secret>,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

impl Secret {
    /// Where the secrets are kept: called once, at the app's start.
    pub fn open(dir: &Path) {
        let path = dir.join("secrets.json");
        let values = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        *STORE.lock().unwrap() = Some(Store {
            path,
            values,
            migrated: Vec::new(),
        });
    }

    fn name(self) -> &'static str {
        match self {
            Secret::BrainyToken => "brainy-token",
            Secret::BrainyGrant => "brainy-grant",
            Secret::ModelKey => "model-key",
            Secret::ServerToken => "server-token",
        }
    }

    pub fn get(self) -> Option<String> {
        let mut guard = STORE.lock().unwrap();
        let store = guard.as_mut()?;
        if let Some(value) = store.values.get(self.name()) {
            return Some(value.clone());
        }
        // Never in the keychain: newer than the move out of it.
        if store.migrated.contains(&self) || self == Secret::BrainyGrant {
            return None;
        }
        store.migrated.push(self);
        Self::moved_from_keychain(self, store)
    }

    /// Android has no keychain: nothing was ever kept anywhere else.
    #[cfg(target_os = "android")]
    fn moved_from_keychain(self, _store: &mut Store) -> Option<String> {
        None
    }

    /// One the keychain still holds from an earlier version, moved here.
    #[cfg(not(target_os = "android"))]
    fn moved_from_keychain(self, store: &mut Store) -> Option<String> {
        let entry = keyring::Entry::new("logbook", self.name()).ok()?;
        let value = entry.get_password().ok().filter(|v| !v.is_empty())?;
        store.values.insert(self.name().into(), value.clone());
        match store.save() {
            Ok(()) => {
                let _ = entry.delete_credential();
            }
            Err(error) => tracing::warn!("could not keep a secret: {error:#}"),
        }
        Some(value)
    }

    /// Sets it, or removes it when `value` is empty.
    pub fn set(self, value: &str) -> Result<()> {
        let mut guard = STORE.lock().unwrap();
        let store = guard.as_mut().context("the secrets are not open")?;
        let value = value.trim();
        if value.is_empty() {
            store.values.remove(self.name());
        } else {
            store.values.insert(self.name().into(), value.to_string());
        }
        // Set here, it no longer comes from the keychain.
        if !store.migrated.contains(&self) {
            store.migrated.push(self);
            #[cfg(not(target_os = "android"))]
            if let Ok(entry) = keyring::Entry::new("logbook", self.name()) {
                let _ = entry.delete_credential();
            }
        }
        store.save()
    }
}

impl Store {
    fn save(&self) -> Result<()> {
        use std::io::Write;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        // Windows: the profile folder is the user's alone already.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options
            .open(&tmp)
            .with_context(|| format!("could not write {}", tmp.display()))?;
        file.write_all(&serde_json::to_vec_pretty(&self.values)?)?;
        file.sync_all()?;
        std::fs::rename(&tmp, &self.path)
            .with_context(|| format!("could not write {}", self.path.display()))
    }
}

/// The grant in use, one for the whole app: every page written asks it for
/// the access token, so it is renewed once at a time; two keepers renewing
/// one refresh token would end the grant (client signin.rs). With it, the
/// generation it was made in: a keeper of an earlier sign-in, still held by
/// a meeting being finished, never writes its grant over the new one.
static KEEPER: Mutex<Option<(u64, String, Arc<Keeper>)>> = Mutex::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// The grant signed in to at `url` (brainy's address as the settings name
/// it), if any: one signed in to another brainy is not used.
pub fn signed_in(url: &str) -> Option<Auth> {
    let brainy = logbook_client::brainy::base_url(url);
    if brainy.is_empty() {
        return None;
    }
    let mut guard = KEEPER.lock().unwrap();
    if guard.is_none() {
        let grant: Grant = serde_json::from_str(&Secret::BrainyGrant.get()?).ok()?;
        *guard = keeper(grant, GENERATION.load(Ordering::SeqCst));
    }
    let (_, signed, keeper) = guard.as_ref()?;
    (*signed == brainy).then(|| Auth::Grant(keeper.clone()))
}

fn keeper(grant: Grant, generation: u64) -> Option<(u64, String, Arc<Keeper>)> {
    let brainy = grant.brainy.clone();
    let on_renew: signin::OnRenew = Arc::new(move |grant: &Grant| {
        if GENERATION.load(Ordering::SeqCst) != generation {
            return;
        }
        let kept = serde_json::to_string(grant)
            .map_err(anyhow::Error::from)
            .and_then(|json| Secret::BrainyGrant.set(&json));
        if let Err(error) = kept {
            tracing::warn!("could not keep brainy's sign-in: {error:#}");
        }
    });
    match Keeper::new(grant, on_renew) {
        Ok(keeper) => Some((generation, brainy, keeper)),
        Err(error) => {
            tracing::warn!("brainy's sign-in cannot be used: {error:#}");
            None
        }
    }
}

/// Keeps a new grant, in place of the earlier one (ended in brainy) and of
/// the personal token: one way into brainy at a time.
pub async fn sign_in(grant: Grant) -> Result<()> {
    let earlier = replace(Some(grant))?;
    if let Some(earlier) = earlier {
        earlier.revoke().await;
    }
    Ok(())
}

/// Forgets the grant, and ends it in brainy.
pub async fn sign_out() -> Result<()> {
    if let Some(earlier) = replace(None)? {
        earlier.revoke().await;
    }
    Ok(())
}

/// Puts `grant` in place of the one in use, under the lock `signed_in`
/// takes (or it could load the old one again in between); the old one
/// comes back to be ended: its keeper's, which holds its latest tokens,
/// or the one kept when none was made this run.
fn replace(grant: Option<Grant>) -> Result<Option<Arc<Keeper>>> {
    let mut guard = KEEPER.lock().unwrap();
    let earlier = match guard.take() {
        Some((_, _, keeper)) => Some(keeper),
        None => Secret::BrainyGrant
            .get()
            .and_then(|json| serde_json::from_str::<Grant>(&json).ok())
            .and_then(|grant| Keeper::new(grant, Arc::new(|_: &Grant| {})).ok()),
    };
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    match grant {
        Some(grant) => {
            Secret::BrainyGrant.set(&serde_json::to_string(&grant)?)?;
            Secret::BrainyToken.set("")?;
            *guard = keeper(grant, generation);
        }
        None => Secret::BrainyGrant.set("")?,
    }
    Ok(earlier)
}

/// The backend the settings name: the same `Local` while its model
/// settings stay the same, so the models are loaded once. `on_status`
/// hears how its models get ready.
#[cfg(not(target_os = "android"))]
pub struct Backends {
    local: Option<(String, Backend)>,
    on_status: local::OnStatus,
}

#[cfg(not(target_os = "android"))]
impl Backends {
    pub fn new(on_status: local::OnStatus) -> Self {
        Self {
            local: None,
            on_status,
        }
    }

    pub fn get(&mut self, settings: &Settings) -> Result<Backend> {
        if let Some(server) = settings.server() {
            return Ok(Backend::Server(server));
        }
        let config = settings.local_config();
        let key = format!(
            "{:?}|{:?}|{:?}|{}",
            config.llm_provider,
            config.llm_url,
            config.llm_model,
            config.llm_key.is_some()
        );
        match &self.local {
            Some((k, backend)) if *k == key => Ok(backend.clone()),
            _ => {
                let local = local::Local::new(config).with_status(self.on_status.clone());
                let backend = Backend::Local(std::sync::Arc::new(local));
                self.local = Some((key, backend.clone()));
                Ok(backend)
            }
        }
    }
}

/// The server the settings name: on Android there is no other backend.
#[cfg(target_os = "android")]
#[derive(Default)]
pub struct Backends;

#[cfg(target_os = "android")]
impl Backends {
    pub fn get(&mut self, settings: &Settings) -> Result<Backend> {
        settings
            .server()
            .map(Backend::Server)
            .context("no logbook server is set: Settings, Transcription")
    }
}
