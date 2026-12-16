// The app's commands (src-tauri/src/lib.rs) and events, typed.
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

export type Transcription = 'local' | 'server';

/** Alone on a call, several people in the room, or both. */
export type Mode = 'call' | 'room' | 'roomCall';

export interface Settings {
  transcription: Transcription;
  serverUrl: string;
  me: string;
  audio: {
    mode: Mode;
    micDevice: string | null;
    systemDevice: string | null;
    headphones: boolean;
    micGainAuto: boolean;
  };
  /** Calls noticed as they start (macOS, Windows): told, and recorded at once with `record`. */
  calls: { notice: boolean; record: boolean };
  brainy: { enabled: boolean; url: string; parent: string };
  model: { report: boolean; provider: LlmProvider; url: string; name: string };
  /** After how many months a meeting on a brainy page keeps only its report here; 0: never. */
  meetings: { keepMonths: number; keepAudioDays: number };
}

export interface SettingsView {
  settings: Settings;
  secrets: {
    brainyToken: boolean;
    /** Signed in to the brainy at the settings' address, in the browser. */
    brainySignedIn: boolean;
    modelKey: boolean;
    serverToken: boolean;
  };
  data: string;
}

/**
 * brainy is set up: on, with its address, and signed in to (or a token).
 * Without it the pages offer nothing of brainy's (Open in brainy, Send to
 * brainy, Ask).
 */
export function brainyConfigured(view: SettingsView): boolean {
  const b = view.settings.brainy;
  return (
    b.enabled && b.url.trim() !== '' && (view.secrets.brainySignedIn || view.secrets.brainyToken)
  );
}

/** A page an answer cites as `[n]`: a meeting's page in brainy, or another of its pages. */
export interface AnswerSource {
  n: number;
  page_id: string;
  title: string;
  url: string;
  /** The meeting's date (`YYYY-MM-DD`), from its row; none for a page the search found. */
  date: string | null;
}

/** Where an answer is (client ask.rs, `Progress`): one over many meetings takes minutes. */
export type AskProgress =
  | { step: 'planning' }
  | { step: 'reading'; done: number; total: number }
  | { step: 'notes'; done: number; total: number }
  | { step: 'answering' };

/** A question about past meetings, answered by the settings' model from brainy's pages. */
export interface MeetingsAnswer {
  markdown: string;
  /** The pages it cites, by their number. */
  sources: AnswerSource[];
  /** What was looked at: "8 meetings where Progetto is BCservice, by Data, newest first: 3 read". */
  looked: string;
  /** The query it was answered from, sent back with the next question. */
  query: unknown;
}

export interface Devices {
  inputs: string[];
  outputs: string[];
}

/** A call app holding the microphone (src-tauri calls.rs). */
export interface Call {
  /** "Teams". */
  app: string;
  /** The meeting's name, from its window's title, once known. */
  title: string | null;
  /** Recorded since it started (`calls.record`). */
  recording: boolean;
  /** macOS refused its notification: off for Logbook in the system's settings. */
  notificationsOff: boolean;
}

export type Phase = 'preparing' | 'recording' | 'finishing';

export interface RecorderState {
  /** Which recording since the app started: one may start while the last is finishing. */
  id: number;
  phase: Phase;
  /** The models are loaded: until then the audio is kept and waits. */
  ready: boolean;
  title: string;
  /** The call recorded, as its window names it: shown while there is no title. */
  call: string | null;
  started: number | null;
  channels: string[];
  me: string;
  notes: string;
  /** Which meeting of the recording, from 0: a recording left running is cut into meetings. */
  part: number;
  /** Once it has stopped: where finishing its meeting is. */
  step: Step | null;
}

/** Where a meeting being finished is (client meeting.rs, `Step`); `done` from 0 to 1. */
export type Step =
  | { stage: 'sending'; done: number; audioS: number }
  | { stage: 'queued' }
  | { stage: 'reading'; done: number; audioS: number }
  | { stage: 'transcribing'; done: number | null; audioS: number }
  | { stage: 'publishing' }
  | { stage: 'report' };

/** Why finishing a meeting stopped (client finishing.rs, `Problem`). */
export type ProblemKind = 'unreachable' | 'busy' | 'token' | 'refused' | 'failed';

/** A pending meeting being finished, or stopped (src-tauri finisher.rs). */
export interface Finishing {
  id: string;
  active: boolean;
  /** Being recorded, or finished by `logbook finish`. */
  busy: boolean;
  step: Step | null;
  /** When the step started, ms since the epoch. */
  since: number;
  problem: {
    kind: ProblemKind;
    who: 'server' | 'brainy';
    message: string;
    /** Tried again on its own. */
    retried: boolean;
  } | null;
  /** When it is tried again, ms since the epoch. */
  retryAt: number | null;
}

/** A newer version of the app, found on GitHub (desktop only). */
export type UpdateInfo = { version: string; current: string; notes: string | null };

/** The download of a new version being installed; `total` null when unknown. */
export type UpdateProgress = { done: number; total: number | null };

/** What writes the report: an OpenAI-compatible API, or a CLI on this computer. */
export type LlmProvider = 'api' | 'claude' | 'codex';

/** How the models of a local backend get ready; null with a server. */
export type ModelsStatus =
  | { state: 'fetching'; done: number; total: number }
  | { state: 'loading' }
  | { state: 'ready' }
  | { state: 'failed'; error: string };

export interface LiveUtterance {
  channel: string;
  speaker: number | null;
  start: number;
  end: number;
  text: string;
}

export interface LogLine {
  warning: boolean;
  message: string;
  at: number;
}

export interface MeetingSummary {
  id: string;
  title: string;
  started: string;
  duration_s: number;
  speakers: string[];
  page: string | null;
  /** Its transcript removed from this computer: its report is on its page. */
  expired: boolean;
}

export interface MeetingView {
  id: string;
  title: string;
  started: string;
  durationS: number;
  page: string | null;
  notes: string;
  report: string | null;
  reportError: string | null;
  warnings: string[];
  speakers: { label: string; nameable: boolean }[];
  turns: {
    label: string;
    /** Its phrases have no speaker's voice ("Unknown speaker", or given one by hand): named phrase by phrase (`assignPhrases`). */
    byHand: boolean;
    start: number;
    /** `index`: the phrase's among the meeting's, for `assignPhrases`. */
    phrases: { start: number; end: number; text: string; channel: string; index: number }[];
  }[];
  /** When its transcript and screenshots were removed from this computer (RFC 3339). */
  expired: string | null;
  /** Names the meeting itself gives to speakers without one: suggestions, with the words that show it. */
  nameHints: { label: string; name: string; quote: string }[];
  /** Its audio is still kept on this computer: its phrases can be heard (`phraseAudio`). */
  audio: boolean;
}

export interface Outcome {
  id: string;
  page: { id: string; url: string } | null;
  report: string | null;
  report_error: string | null;
}

export interface Renamed {
  enrolled: { name: string; seconds: number; prints: number } | null;
  voice_error: string | null;
  /** Not saved because it may not be theirs; `saveVoice` saves it anyway. */
  voice_doubt: string | null;
  /** The name was another speaker's: the two are one speaker now. */
  merged: boolean;
  page_blocks: number;
}

/** A person known by voice; their voiceprints never leave the Rust side. */
export interface Voice {
  name: string;
  /** Seconds of their voice, all meetings together. */
  seconds: number;
  /** The meetings it comes from (the latest 5 at most). */
  meetings: number;
  /** The latest meeting they were heard in, recognized or named: `YYYYMMDD-HHMMSS`. */
  heard: string;
  /** No meeting gave 30 s of their voice: they may not be recognized every time. */
  weak: boolean;
}

export interface PendingMeeting {
  id: string;
  started: string;
  title: string | null;
  /** Seconds of its audio. */
  audioS: number;
  finishing: Finishing | null;
}

/** A screenshot taken: its file, and the caption of its line in the notes. */
export interface Shot {
  name: string;
  caption: string;
}

export const api = {
  getSettings: () => invoke<SettingsView>('get_settings'),
  /** A secret left undefined stays as it is; an empty one is removed. */
  saveSettings: (
    settings: Settings,
    brainyToken?: string,
    modelKey?: string,
    serverToken?: string,
  ) => invoke<SettingsView>('save_settings', { settings, brainyToken, modelKey, serverToken }),
  modelsState: () => invoke<ModelsStatus | null>('models_state'),
  /** Fetches and loads the models again, after they failed to. */
  loadModels: () => invoke<void>('load_models'),
  listDevices: () => invoke<Devices>('list_devices'),
  checkServer: (url: string, token?: string) => invoke<void>('check_server', { url, token }),
  checkBrainy: () => invoke<void>('check_brainy'),
  /**
   * Signs in to brainy at the saved address in the browser; resolves once
   * the browser comes back (or fails, or is cancelled).
   */
  brainySignIn: () => invoke<SettingsView>('brainy_sign_in'),
  brainySignInCancel: () => invoke<void>('brainy_sign_in_cancel'),
  brainySignOut: () => invoke<SettingsView>('brainy_sign_out'),
  /**
   * The text models of an OpenAI-compatible API; `key` undefined: the one kept.
   * For a CLI, the names it takes, or an error if it is missing or not signed in.
   */
  listModels: (provider: LlmProvider, url: string, key?: string) =>
    invoke<string[]>('list_models', { provider, url, key }),
  /** `mode` is kept in the settings for the next meeting. */
  /** `expected`: the voices known by name the speakers are named from; none, every one. */
  startMeeting: (title: string, mode: Mode, expected: string[]) =>
    invoke<RecorderState>('start_meeting', { title, mode, expected }),
  stopMeeting: () => invoke<void>('stop_meeting'),
  /** The call going on, if one was noticed (macOS). */
  callState: () => invoke<Call | null>('call_state'),
  /** The system's Notifications settings at Logbook's page (macOS). */
  openNotificationSettings: () => invoke<void>('open_notification_settings'),
  /** Records the call going on; it stops when the call ends. */
  startCallMeeting: () => invoke<RecorderState>('start_call_meeting'),
  /** The notes of meeting `part` of a recording (`RecorderState.id`, `.part`). */
  setNotes: (recording: number, part: number, notes: string) =>
    invoke<void>('set_notes', { recording, part, notes }),
  /** A recording's title from meeting `part` on; empty, the default one. */
  setTitle: (recording: number, part: number, title: string) =>
    invoke<void>('set_title', { recording, part, title }),
  /** The screen under the pointer, or an area (macOS), for the notes; null if given up. */
  takeScreenshot: (kind: 'screen' | 'area') => invoke<Shot | null>('take_screenshot', { kind }),
  meetingState: () => invoke<RecorderState | null>('meeting_state'),
  /** The newer version found by the last look, if any. */
  updateState: () => invoke<UpdateInfo | null>('update_state'),
  /** Looks for a newer version now. */
  checkUpdate: () => invoke<UpdateInfo | null>('check_update'),
  /** Installs the newer version and restarts the app; refused while recording. */
  installUpdate: () => invoke<void>('install_update'),
  getLogs: () => invoke<LogLine[]>('get_logs'),
  listMeetings: () => invoke<MeetingSummary[]>('list_meetings'),
  getMeeting: (id: string) => invoke<MeetingView>('get_meeting', { id }),
  /** A phrase's audio, with a moment around it: 16 kHz mono f32 samples. */
  phraseAudio: async (id: string, channel: string, start: number, end: number) =>
    samples(await invoke<unknown>('phrase_audio', { id, channel, start, end })),
  renameSpeaker: (id: string, from: string, to: string) =>
    invoke<{ renamed: Renamed; meeting: MeetingView }>('rename_speaker', { id, from, to }),
  /** Phrases no speaker covers given the speaker `to` (another speaker's label, a name, or "Unknown speaker"). */
  assignPhrases: (id: string, phrases: number[], to: string) =>
    invoke<MeetingView>('assign_phrases', { id, phrases, to }),
  /** The voice of speaker `name` saved under that name although it was doubted. */
  dismissNameHint: (id: string, label: string) =>
    invoke<MeetingView>('dismiss_name_hint', { id, label }),
  saveVoice: (id: string, name: string) =>
    invoke<{ name: string; seconds: number; prints: number }>('save_voice', { id, name }),
  /** The names a speaker could be, likeliest first, from the voices known by name. */
  speakerCandidates: (id: string, label: string) =>
    invoke<string[]>('speaker_candidates', { id, label }),
  writeReport: (id: string) => invoke<MeetingView>('write_report', { id }),
  /** A meeting published without brainy, written to a new page. */
  sendToBrainy: (id: string) => invoke<MeetingView>('send_to_brainy', { id }),
  /**
   * A question about past meetings, after the conversation's `earlier` turns: the
   * settings' language model answers from the pages brainy finds for it under the
   * meetings' page (and nowhere else).
   */
  askMeetings: (
    question: string,
    earlier: { question: string; answer: string; query: unknown }[],
  ) => invoke<MeetingsAnswer>('ask_meetings', { question, earlier }),
  /** A new title, here and on the brainy page; empty: "Meeting <start>". */
  renameMeeting: (id: string, title: string) =>
    invoke<MeetingView>('rename_meeting', { id, title }),
  saveMeetingNotes: (id: string, notes: string) =>
    invoke<void>('save_meeting_notes', { id, notes }),
  /** Into the trash: `restoreMeeting` undoes it, `purgeMeeting` makes it final. */
  deleteMeeting: (id: string) => invoke<void>('delete_meeting', { id }),
  restoreMeeting: (id: string) => invoke<void>('restore_meeting', { id }),
  purgeMeeting: (id: string) => invoke<void>('purge_meeting', { id }),
  listPending: () => invoke<PendingMeeting[]>('list_pending'),
  finishPending: () => invoke<void>('finish_pending'),
  listVoices: () => invoke<Voice[]>('list_voices'),
  /** Refused when someone else already has the name. */
  renameVoice: (from: string, to: string) => invoke<void>('rename_voice', { from, to }),
  forgetVoice: (name: string) => invoke<void>('forget_voice', { name }),
  /** Android: whether battery optimization leaves the app alone (true elsewhere). */
  backgroundState: () => invoke<boolean>('background_state'),
  /** Android: the system's dialog that exempts the app from battery optimization. */
  askBackground: () => invoke<boolean>('ask_background'),
};

export const events = {
  state: (f: (s: RecorderState | null) => void) =>
    listen<RecorderState | null>('meeting-state', (e) => f(e.payload)),
  utterance: (f: (u: LiveUtterance) => void) =>
    listen<LiveUtterance>('utterance', (e) => f(e.payload)),
  models: (f: (s: ModelsStatus | null) => void) =>
    listen<ModelsStatus | null>('models', (e) => f(e.payload)),
  levels: (f: (l: number[]) => void) => listen<number[]>('levels', (e) => f(e.payload)),
  log: (f: (l: LogLine) => void) => listen<LogLine>('log', (e) => f(e.payload)),
  done: (f: (o: Outcome | null) => void) =>
    listen<Outcome | null>('meeting-done', (e) => f(e.payload)),
  failed: (f: (m: string) => void) => listen<string>('meeting-failed', (e) => f(e.payload)),
  meetingsChanged: (f: () => void) => listen('meetings-changed', () => f()),
  /** Each look for a newer version: the one found, or null. */
  update: (f: (u: UpdateInfo | null) => void) =>
    listen<UpdateInfo | null>('update', (e) => f(e.payload)),
  updateProgress: (f: (p: UpdateProgress) => void) =>
    listen<UpdateProgress>('update-progress', (e) => f(e.payload)),
  /** A call noticed as it starts, or null at its end (only when the settings ask). */
  call: (f: (c: Call | null) => void) => listen<Call | null>('call', (e) => f(e.payload)),
  /** A pending meeting's state as it is finished. */
  finishing: (f: (m: Finishing) => void) => listen<Finishing>('finishing', (e) => f(e.payload)),
  /** Where the answer to a question about past meetings is. */
  askProgress: (f: (p: AskProgress) => void) =>
    listen<AskProgress>('ask-progress', (e) => f(e.payload)),
  /** A screenshot taken by the shortcut while a meeting is recorded. */
  screenshot: (f: (s: Shot) => void) => listen<Shot>('screenshot', (e) => f(e.payload)),
  screenshotFailed: (f: (m: string) => void) =>
    listen<string>('screenshot-failed', (e) => f(e.payload)),
};

/** Subscribes in an effect: the returned function unsubscribes, even before `listen` resolved. */
export function subscribe(...subscriptions: Promise<UnlistenFn>[]): () => void {
  return () => {
    for (const s of subscriptions) void s.then((off) => off());
  };
}

/** "12:04", "1:02:04". */
export function clock(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s / 60) % 60);
  const pad = (n: number) => String(n).padStart(2, '0');
  return h > 0 ? `${h}:${pad(m)}:${pad(s % 60)}` : `${pad(m)}:${pad(s % 60)}`;
}

/** "680 MB", "1.2 GB". */
export function size(bytes: number): string {
  const mb = bytes / 1e6;
  return mb < 1000 ? `${Math.round(mb)} MB` : `${(mb / 1000).toFixed(1)} GB`;
}

/** "42 min", "1 h 5 min". */
export function duration(seconds: number): string {
  const minutes = Math.round(seconds / 60);
  if (minutes < 1) return `${Math.round(seconds)} s`;
  if (minutes < 60) return `${minutes} min`;
  return `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
}

/** The label of a live utterance's speaker, as the page will have it until named. */
export function liveLabel(u: LiveUtterance, me: string): string {
  if (u.channel === 'mic') return u.speaker === null ? me : `Room ${u.speaker + 1}`;
  return u.speaker === null ? 'Call' : `Speaker ${u.speaker + 1}`;
}

/**
 * f32 LE samples from a binary answer (`tauri::ipc::Response`). Tauri gives
 * an ArrayBuffer over its IPC protocol, but the bytes as a list of numbers
 * when it falls back to messages: read as samples, those are values up to
 * 255, heard as loud noise.
 */
function samples(answer: unknown): Float32Array<ArrayBuffer> {
  let bytes: Uint8Array;
  if (answer instanceof ArrayBuffer) bytes = new Uint8Array(answer);
  else if (ArrayBuffer.isView(answer))
    bytes = new Uint8Array(answer.buffer, answer.byteOffset, answer.byteLength);
  else if (Array.isArray(answer)) bytes = Uint8Array.from(answer as number[]);
  else throw new Error('the audio came back in a form the page does not read');
  // A copy: a Float32Array needs its start aligned to 4 bytes.
  const aligned = new Uint8Array(bytes.byteLength - (bytes.byteLength % 4));
  aligned.set(bytes.subarray(0, aligned.length));
  return new Float32Array(aligned.buffer);
}
