//! The meeting being recorded: one at a time (those stopped before it may
//! still be finishing: `Recordings`), run by crates/client
//! (`series::meetings`) as the CLI's `live` is, and told to the pages as
//! events: `meeting-state` (its phase), `utterance` (the live
//! transcript), `levels` (how loud each channel is, for the meter) and,
//! at its end, `meeting-done` or `meeting-failed`. A recording left
//! running is cut into meetings (a long pause, eight hours): each one
//! that ends while the next records is `meetings-changed` (or
//! `meeting-failed`), and the state's `part` counts them. The title given
//! while it records goes to the meeting it was given in and the later
//! ones (`series::Notebook`).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use logbook_client::audio::{Recording, Stop};
use logbook_client::meeting::{self, Backend, Publish};
use logbook_client::remote::{self, Audio};
use logbook_client::series::{self, Limits, Notebook};
use logbook_engine::protocol::{ChannelConfig, Utterance};
use serde::Serialize;
#[cfg(not(target_os = "android"))]
use tauri::Manager;
use tauri::{AppHandle, Emitter};

/// How often the meter is updated.
const LEVELS_EVERY: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    /// The microphone and the call being opened.
    Preparing,
    Recording,
    /// The audio has stopped: the final pass, the page and the report.
    Finishing,
}

/// What the pages are told of the meeting being recorded.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    /// Which recording since the app started: what the pages send for a
    /// meeting (its notes, its title) names it, with `part`.
    pub id: u64,
    pub phase: Phase,
    /// The models are loaded (or a server is used): the live transcript
    /// follows. Before, the audio is recorded and waits for them.
    pub ready: bool,
    pub title: String,
    /// The name of the call it records, from its window (calls.rs): shown
    /// while it has no title.
    pub call: Option<String>,
    /// Milliseconds since the Unix epoch; set once recording starts.
    pub started: Option<u64>,
    /// The channels, as the utterances name them.
    pub channels: Vec<String>,
    /// The person behind the microphone.
    pub me: String,
    /// The notes of meeting `part`, as `meeting_state` tells them; the
    /// `meeting-state` events leave them empty (they are in `Notebook`,
    /// and change with every key): a page drawn again asks for them.
    pub notes: String,
    /// Which meeting of the recording this is, from 0: the notes start
    /// empty in each.
    pub part: usize,
    /// Once the recording has stopped: where finishing its meeting is.
    pub step: Option<meeting::Step>,
}

struct Running {
    state: State,
    notes: Notebook,
    stop: Option<Stop>,
}

/// The recordings not over yet, the latest last: at most that one takes
/// audio, the others are finishing (the final pass, the report, the page:
/// minutes). The next call often starts in those minutes, and a recording
/// that waited for them would miss its start. The pages are shown the
/// latest only.
#[derive(Default)]
struct Recordings {
    all: Vec<Running>,
    /// How many have started: the next one's id.
    started: u64,
}

impl Recordings {
    /// The one the pages are shown.
    fn shown(&self) -> Option<&Running> {
        self.all.last()
    }

    fn shown_mut(&mut self) -> Option<&mut Running> {
        self.all.last_mut()
    }

    fn get_mut(&mut self, id: u64) -> Option<&mut Running> {
        self.all.iter_mut().find(|r| r.state.id == id)
    }

    fn is_shown(&self, id: u64) -> bool {
        self.shown().is_some_and(|r| r.state.id == id)
    }

    /// Whether another may start. On Android never beside one finishing:
    /// the service that keeps the process alive is one, and ends with it.
    fn free(&self) -> bool {
        if cfg!(target_os = "android") {
            self.all.is_empty()
        } else {
            self.all.iter().all(|r| r.state.phase == Phase::Finishing)
        }
    }

    /// Recording `id` is over: whether it was the one shown.
    fn remove(&mut self, id: u64) -> bool {
        let shown = self.is_shown(id);
        self.all.retain(|r| r.state.id != id);
        shown
    }

    /// Recording `id` changes, and the pages are told if it is the one
    /// they show. False if it is over.
    fn update(&mut self, app: &AppHandle, id: u64, change: impl FnOnce(&mut Running)) -> bool {
        let shown = self.is_shown(id);
        let Some(r) = self.get_mut(id) else {
            return false;
        };
        change(r);
        if shown {
            let _ = app.emit("meeting-state", Some(&r.state));
        }
        true
    }
}

#[derive(Default)]
pub struct Recorder {
    running: Arc<Mutex<Recordings>>,
}

impl Recorder {
    pub fn state(&self) -> Option<State> {
        self.running.lock().unwrap().shown().map(|r| {
            let mut state = r.state.clone();
            state.notes = r.notes.get(state.part);
            state
        })
    }

    /// Audio is being recorded, or about to be: not a meeting finishing.
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    pub fn recording(&self) -> bool {
        self.running
            .lock()
            .unwrap()
            .shown()
            .is_some_and(|r| r.state.phase != Phase::Finishing)
    }

    /// The notes typed in meeting `part` of recording `id`: an earlier
    /// one's, sent just after it closed, still go to it.
    pub fn set_notes(&self, id: u64, part: usize, text: String) {
        if let Some(r) = self.running.lock().unwrap().get_mut(id) {
            r.notes.set(part, text);
        }
    }

    /// Recording `id`'s title from meeting `part` on (series.rs): the
    /// pages are told.
    pub fn set_title(&self, app: &AppHandle, id: u64, part: usize, title: String) {
        self.running.lock().unwrap().update(app, id, |r| {
            r.notes.set_title(part, &title);
            r.state.title = title.trim().to_string();
        });
    }

    /// The name of the call recorded, from meeting `part` on: the pages
    /// are told.
    pub fn set_call(&self, app: &AppHandle, part: usize, name: String) {
        if let Some(r) = self.running.lock().unwrap().shown_mut() {
            if r.state.call.as_deref() == Some(name.as_str()) {
                return;
            }
            r.notes.set_call(part, &name);
            r.state.call = Some(name);
            let _ = app.emit("meeting-state", Some(&r.state));
        }
    }

    /// Ends the recording; the meeting goes on to its end.
    pub fn stop(&self, app: &AppHandle) {
        stop(&self.running, app);
    }

    /// Starts a meeting; an error if one is being recorded. One finishing
    /// goes on to its end behind it.
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        &self,
        app: AppHandle,
        backend: Backend,
        data: PathBuf,
        publish: Publish,
        sources: Vec<(logbook_client::audio::Source, Option<String>, bool)>,
        echo: logbook_client::audio::Echo,
        gain: logbook_client::aec::Gain,
    ) -> Result<State> {
        let notes = Notebook::default();
        let (state, alone) = {
            let mut running = self.running.lock().unwrap();
            if !running.free() {
                bail!("a meeting is already being recorded");
            }
            let alone = running.all.is_empty();
            running.started += 1;
            let state = State {
                id: running.started,
                phase: Phase::Preparing,
                ready: false,
                title: publish.title.clone().unwrap_or_default(),
                call: None,
                started: None,
                channels: Vec::new(),
                me: publish.me.clone(),
                notes: String::new(),
                part: 0,
                step: None,
            };
            running.all.push(Running {
                state: state.clone(),
                notes: notes.clone(),
                stop: None,
            });
            (state, alone)
        };
        // Beside a meeting finishing, its screenshots are still to be
        // copied, and the shortcuts are taken already.
        if alone {
            // The screenshots of the last recording no meeting took.
            logbook_client::shots::clear(&data);
            #[cfg(not(target_os = "android"))]
            crate::screenshot::listen(&app);
        }
        let recordings = self.running.clone();
        let id = state.id;
        tauri::async_runtime::spawn(async move {
            let result = run(
                &app,
                &recordings,
                id,
                backend,
                &data,
                publish,
                sources,
                echo,
                gain,
                notes,
            )
            .await;
            // The service kept the recording and its meetings' ends going.
            #[cfg(target_os = "android")]
            crate::android::end(&app);
            let shown = {
                let mut running = recordings.lock().unwrap();
                let shown = running.remove(id);
                if shown {
                    // None, or an earlier one still finishing.
                    let _ = app.emit("meeting-state", running.shown().map(|r| &r.state));
                }
                shown
            };
            // Out of the lock: the shortcuts are let go on the main thread,
            // which may be waiting for it in a command.
            #[cfg(not(target_os = "android"))]
            {
                let idle = || recordings.lock().unwrap().all.is_empty();
                if idle() {
                    crate::screenshot::unlisten(&app);
                    // The meetings left pending are tried again
                    // (finisher.rs), once none is recorded.
                    app.state::<crate::App>().finisher.start(&app);
                    // One started meanwhile: it keeps its shortcuts.
                    if !idle() {
                        crate::screenshot::listen(&app);
                    }
                }
            }
            match result {
                // Finished behind a later recording, which stays in view.
                Ok(_) if !shown => {
                    let _ = app.emit("meetings-changed", ());
                }
                Ok(outcome) => {
                    // Nothing said: nothing kept to show.
                    let outcome = outcome.filter(|o| !o.silent);
                    let _ = app.emit("meeting-done", outcome);
                }
                Err(error) => {
                    tracing::warn!("{error:#}");
                    let _ = app.emit("meeting-failed", format!("{error:#}"));
                }
            }
        });
        Ok(state)
    }
}

/// Ends the recording going on, if any.
fn stop(running: &Mutex<Recordings>, app: &AppHandle) {
    let mut running = running.lock().unwrap();
    if let Some(r) = running.shown_mut() {
        r.stop.take();
        r.state.phase = Phase::Finishing;
        let _ = app.emit("meeting-state", Some(&r.state));
        #[cfg(target_os = "android")]
        crate::android::finishing(app);
    }
}

#[allow(clippy::too_many_arguments)]
async fn run(
    app: &AppHandle,
    running: &Arc<Mutex<Recordings>>,
    id: u64,
    backend: Backend,
    data: &std::path::Path,
    publish: Publish,
    sources: Vec<(logbook_client::audio::Source, Option<String>, bool)>,
    echo: logbook_client::audio::Echo,
    gain: logbook_client::aec::Gain,
    notes: Notebook,
) -> Result<Option<meeting::Outcome>> {
    running.lock().unwrap().update(app, id, |_| {});
    backend.check(publish.model())?;
    // Android: the permissions, and the service that keeps the process
    // recording with the screen off, started before the microphone opens.
    #[cfg(target_os = "android")]
    {
        let (handle, running) = (app.clone(), running.clone());
        let title = publish.title.clone().unwrap_or_default();
        crate::android::begin(app, &title, move || stop(&running, &handle)).await?;
    }
    // Recording starts at once, the models loading or not: what is said
    // meanwhile waits in the audio's channel (about 64 KB a second for
    // two channels) and is transcribed once they are ready.
    let recording = Recording::start(sources, echo, gain)?;
    for (channel, device) in &recording.devices {
        tracing::info!("{channel}: {device}");
    }
    let channels: Vec<ChannelConfig> = recording.channels.clone();
    let stop = recording.stop;
    let found = running.lock().unwrap().update(app, id, |r| {
        r.stop = Some(stop);
        // Stopped before the microphone opened: ends as soon as it starts.
        if r.state.phase == Phase::Finishing {
            r.stop.take();
        } else {
            r.state.phase = Phase::Recording;
        }
        r.state.started = Some(now_ms());
        r.state.channels = channels.iter().map(|c| c.name.clone()).collect();
    });
    if !found {
        return Ok(None);
    }
    let audio = meter(app.clone(), recording.audio, channels.len());
    // Usually done at the app's start (`lib.rs`, `preload`).
    backend.prepare(publish.model(), 1).await?;
    running
        .lock()
        .unwrap()
        .update(app, id, |r| r.state.ready = true);
    let mut events = Events {
        id,
        app: app.clone(),
        running: running.clone(),
    };
    series::meetings(
        &backend,
        data,
        channels,
        &publish,
        audio,
        &notes,
        Limits::default(),
        &mut events,
    )
    .await
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

/// The live session's events, to the pages.
struct Events {
    /// The recording they are of.
    id: u64,
    app: AppHandle,
    running: Arc<Mutex<Recordings>>,
}

impl series::Series for Events {
    fn meeting_started(&mut self, n: usize, at: f64) {
        tracing::info!("a new meeting starts at {:.0} s of the recording", at);
        self.running
            .lock()
            .unwrap()
            .update(&self.app, self.id, |r| {
                // The meeting that closed keeps its notes; this one's start empty.
                r.state.part = n;
                r.state.notes = String::new();
            });
    }

    fn meeting_step(&mut self, _n: usize, step: &meeting::Step) {
        let mut running = self.running.lock().unwrap();
        if running
            .get_mut(self.id)
            .is_some_and(|r| r.state.phase == Phase::Finishing)
        {
            running.update(&self.app, self.id, |r| r.state.step = Some(step.clone()));
        }
    }

    fn meeting_ended(&mut self, _n: usize, outcome: &Result<Option<meeting::Outcome>>) {
        match outcome {
            Ok(_) => {
                let _ = self.app.emit("meetings-changed", ());
            }
            Err(error) => {
                tracing::warn!("{error:#}");
                let _ = self.app.emit("meeting-failed", format!("{error:#}"));
            }
        }
    }
}

impl remote::Events for Events {
    fn utterance(&mut self, u: Utterance) {
        // The last phrases of a meeting finishing are not the next one's.
        if !self.running.lock().unwrap().is_shown(self.id) {
            return;
        }
        #[derive(Clone, Serialize)]
        struct Live<'a> {
            channel: &'a str,
            speaker: Option<u32>,
            start: f64,
            end: f64,
            text: &'a str,
        }
        let _ = self.app.emit(
            "utterance",
            Live {
                channel: &u.channel,
                speaker: u.speaker,
                start: u.start,
                end: u.end,
                text: &u.text,
            },
        );
    }

    fn finalizing(&mut self, audio_s: f64, _id: &str) {
        tracing::info!("finishing the final pass ({:.0} s of audio)…", audio_s);
    }
}

/// The audio passed on unchanged, each channel's loudest sample in the
/// last `LEVELS_EVERY` sent to the pages as `levels`, 0 to 1.
fn meter(app: AppHandle, mut audio: Audio, channels: usize) -> Audio {
    let (tx, out) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        let mut peaks = vec![0u16; channels];
        let mut last = Instant::now();
        while let Some((channel, samples)) = audio.recv().await {
            if let Some(peak) = peaks.get_mut(channel as usize) {
                let frame = samples.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
                *peak = (*peak).max(frame);
            }
            if last.elapsed() >= LEVELS_EVERY {
                let levels: Vec<f32> = peaks.iter().map(|&p| p as f32 / 32768.0).collect();
                let _ = app.emit("levels", levels);
                peaks.iter_mut().for_each(|p| *p = 0);
                last = Instant::now();
            }
            if tx.send((channel, samples)).is_err() {
                break;
            }
        }
        let _ = app.emit("levels", vec![0.0f32; channels]);
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(recordings: &mut Recordings) -> u64 {
        recordings.started += 1;
        let id = recordings.started;
        recordings.all.push(Running {
            state: State {
                id,
                phase: Phase::Recording,
                ready: true,
                title: String::new(),
                call: None,
                started: None,
                channels: Vec::new(),
                me: String::new(),
                notes: String::new(),
                part: 0,
                step: None,
            },
            notes: Notebook::default(),
            stop: None,
        });
        id
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn a_meeting_finishing_does_not_keep_the_next_from_starting() {
        let mut recordings = Recordings::default();
        assert!(recordings.free());
        let first = start(&mut recordings);
        assert!(!recordings.free());
        recordings.get_mut(first).unwrap().state.phase = Phase::Finishing;
        assert!(recordings.free());

        // The next is the one shown, and one at a time takes audio.
        let second = start(&mut recordings);
        assert!(!recordings.free());
        assert!(recordings.is_shown(second));

        // The first ends behind it: the second goes on, in view.
        assert!(!recordings.remove(first));
        assert!(recordings.is_shown(second));
        assert!(recordings.remove(second));
        assert!(recordings.shown().is_none());
    }

    #[test]
    fn one_still_finishing_is_shown_again_when_the_later_one_ends() {
        let mut recordings = Recordings::default();
        let first = start(&mut recordings);
        recordings.get_mut(first).unwrap().state.phase = Phase::Finishing;
        let second = start(&mut recordings);
        assert!(recordings.remove(second));
        assert!(recordings.is_shown(first));
    }
}
