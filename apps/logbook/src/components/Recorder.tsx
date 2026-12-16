// The meeting being recorded, as Granola has it: a page for your notes,
// the live transcript beside it, and a pill at the bottom with the levels,
// the time and the stop button. The notes go to the app as they are typed
// (`set_notes`), and to the report when the meeting ends; so does the
// title, edited in place (`set_title`). At phone width
// the live transcript is a panel over the notes, closed at first. On the
// desktop a screenshot (the buttons, or the shortcuts from any app: the
// screen under the pointer, or on macOS an area to select) goes in
// the notes as a line of its own where the cursor is, shown under them.
import { useEffect, useRef, useState } from 'react';
import { Camera, Info, PanelRightClose, PanelRightOpen, Scan, Square } from 'lucide-react';
import {
  api,
  clock,
  events,
  liveLabel,
  subscribe,
  type LiveUtterance,
  type LogLine,
  type ModelsStatus,
  type RecorderState,
  type Shot,
  type Step,
} from '../lib/api.js';
import { percent, stepDone, stepLabel } from '../lib/finishing.js';
import { locale, t } from '../lib/i18n.js';
import { android } from '../lib/platform.js';
import { AREA, AREA_KEYS, SCREEN_KEYS } from '../lib/shots.js';
import { NotesEditor, type NotesHandle } from './NotesEditor.js';
import { iconButtonClass, mutedTextClass } from './form-styles.js';
import { ModelsProgress } from './ModelsProgress.js';

interface Props {
  state: RecorderState;
  utterances: LiveUtterance[];
  levels: number[];
  logs: LogLine[];
  models: ModelsStatus | null;
}

/** How long typing pauses before the notes are sent to the app. */
const NOTES_DELAY_MS = 400;

export function Recorder({ state, utterances, levels, logs, models }: Props) {
  // The models' state is known only for a local backend.
  const local = models !== null;
  const [showTranscript, setShowTranscript] = useState(
    () => !window.matchMedia('(max-width: 639px)').matches,
  );
  const [now, setNow] = useState(Date.now());
  const [shotError, setShotError] = useState<string | null>(null);
  const [shooting, setShooting] = useState(false);
  // "Screenshot added", in the pill for a moment.
  const [notice, setNotice] = useState<string | null>(null);
  const noticeTimer = useRef<number | undefined>(undefined);
  const editor = useRef<NotesHandle>(null);
  const timer = useRef<number | undefined>(undefined);
  // Notes typed and not sent yet: sent with this meeting's number, so that
  // a cut between typing and sending leaves them with this meeting.
  const unsent = useRef<string | undefined>(undefined);
  const { id, part } = state;
  // The title as typed: sent as the notes are, with this meeting's number.
  const [title, setTitle] = useState(state.title);
  // Until the person types, an empty title shows the call's name, as text
  // to edit, not a placeholder: it is theirs once changed.
  const [typed, setTyped] = useState(state.title !== '');
  const shownTitle = typed || title ? title : (state.call ?? '');
  const titleTimer = useRef<number | undefined>(undefined);
  const unsentTitle = useRef<string | undefined>(undefined);
  // The notes as the app has them: the state's events do not carry them
  // (they change with every key), so a page drawn again, back from
  // another meeting's, would start empty, and the first key would send
  // the empty page over them. Null until the app has answered.
  const [notes, setNotes] = useState<string | null>(null);
  useEffect(() => {
    api.meetingState().then(
      (s) => setNotes(s?.id === id && s.part === part ? s.notes : ''),
      () => setNotes(''),
    );
  }, []);

  useEffect(() => {
    const tick = window.setInterval(() => setNow(Date.now()), 500);
    return () => window.clearInterval(tick);
  }, []);
  const send = () => {
    window.clearTimeout(timer.current);
    const text = unsent.current;
    unsent.current = undefined;
    return text === undefined ? Promise.resolve() : api.setNotes(id, part, text);
  };
  const sendTitle = () => {
    window.clearTimeout(titleTimer.current);
    const text = unsentTitle.current;
    unsentTitle.current = undefined;
    return text === undefined ? Promise.resolve() : api.setTitle(id, part, text);
  };
  // A new meeting, of this recording or of the next, draws this again with empty notes (its
  // `key`): what this one had not sent yet goes to its own meeting now.
  useEffect(
    () => () => {
      void send();
      void sendTitle();
    },
    [],
  );
  const editTitle = (text: string) => {
    setTyped(true);
    setTitle(text);
    unsentTitle.current = text;
    window.clearTimeout(titleTimer.current);
    titleTimer.current = window.setTimeout(() => void sendTitle(), NOTES_DELAY_MS);
  };

  const edit = (text: string) => {
    unsent.current = text;
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => void send(), NOTES_DELAY_MS);
  };
  // The screenshot where the cursor is, or was last.
  const insert = (shot: Shot) => {
    editor.current?.insertShot(shot);
    setShotError(null);
    setNotice(t('Screenshot added'));
    window.clearTimeout(noticeTimer.current);
    noticeTimer.current = window.setTimeout(() => setNotice(null), 3000);
  };
  const failed = (message: string) => {
    setShotError(message);
    window.setTimeout(() => setShotError(null), 8000);
  };
  useEffect(() => {
    if (android) return;
    return subscribe(events.screenshot(insert), events.screenshotFailed(failed));
  }, []);
  const screenshot = async (kind: 'screen' | 'area') => {
    setShooting(true);
    try {
      const shot = await api.takeScreenshot(kind);
      if (shot) insert(shot);
    } catch (e) {
      failed(String(e));
    } finally {
      setShooting(false);
    }
  };

  // The last keystrokes are not lost when the meeting stops.
  const stop = async () => {
    await Promise.all([send(), sendTitle()]);
    await api.stopMeeting();
  };

  const elapsed = state.started ? (now - state.started) / 1000 : 0;
  const recording = state.phase === 'recording';

  return (
    <div className="relative flex h-full">
      <div className="relative flex min-w-0 flex-1 flex-col">
        <header
          data-tauri-drag-region
          className="flex h-11 shrink-0 items-center justify-end gap-2 px-4"
        >
          {!android && recording && (
            <button
              type="button"
              disabled={shooting}
              title={t('The screen under the pointer, into the notes — {keys}, from any app', {
                keys: SCREEN_KEYS,
              })}
              onClick={() => void screenshot('screen')}
              className={shotButtonClass}
            >
              <Camera className="size-4" />
              {t('Screen')}
            </button>
          )}
          {!android && AREA && recording && (
            <button
              type="button"
              disabled={shooting}
              title={t(
                'An area of the screen, into the notes — {keys}, from any app; Esc to give up',
                { keys: AREA_KEYS },
              )}
              onClick={() => void screenshot('area')}
              className={shotButtonClass}
            >
              <Scan className="size-4" />
              {t('Area')}
            </button>
          )}
          <button
            type="button"
            title={showTranscript ? t('Hide the transcript') : t('Show the transcript')}
            aria-label={showTranscript ? t('Hide the transcript') : t('Show the transcript')}
            onClick={() => setShowTranscript((v) => !v)}
            className={iconButtonClass}
          >
            {showTranscript ? (
              <PanelRightClose className="size-4" />
            ) : (
              <PanelRightOpen className="size-4" />
            )}
          </button>
        </header>
        <div className="mx-auto flex w-full max-w-2xl flex-1 flex-col overflow-y-auto px-10 pb-28 max-sm:px-4">
          <input
            value={shownTitle}
            onChange={(e) => editTitle(e.target.value)}
            onBlur={() => void sendTitle()}
            onKeyDown={(e) => {
              if (e.key === 'Enter' || e.key === 'Escape') e.currentTarget.blur();
            }}
            disabled={state.phase === 'finishing'}
            placeholder={t('Untitled meeting')}
            aria-label={t('Title')}
            title={
              state.call && !typed && !title
                ? t(
                    "The call's name, from its window: unless you change it, the report makes the meeting's title of it",
                  )
                : t("The meeting's title: the page in brainy takes it")
            }
            className="w-full bg-transparent text-3xl font-semibold tracking-tight outline-none placeholder:text-neutral-400 disabled:opacity-100"
          />
          <p className={`mt-1 mb-6 text-sm ${mutedTextClass}`}>
            {state.started
              ? new Date(state.started).toLocaleString(locale(), {
                  weekday: 'long',
                  hour: '2-digit',
                  minute: '2-digit',
                })
              : t('Getting ready…')}
          </p>
          {shotError && <p className="mb-3 text-sm text-red-600">{shotError}</p>}
          {notes !== null && (
            <NotesEditor
              ref={editor}
              initial={notes}
              folder="screenshots"
              onChange={edit}
              autoFocus={!android}
              editable={state.phase !== 'finishing'}
              placeholder={t(
                'Write what matters, one line per point. The report fills in each one from what was said.',
              )}
              hints={!android}
            />
          )}
        </div>

        <Pill
          phase={state.phase}
          channels={state.channels}
          levels={levels}
          elapsed={elapsed}
          lastLog={logs[logs.length - 1]}
          step={state.step}
          local={local}
          notice={notice}
          onStop={() => void stop()}
          canStop={recording || state.phase === 'preparing'}
        />
      </div>

      {showTranscript && (
        <LiveTranscript
          utterances={utterances}
          me={state.me}
          phase={state.phase}
          ready={state.ready}
          models={models}
        />
      )}
    </div>
  );
}

/** " 61%": how far finishing is, when it can be told. */
function finishingShare(step: Step): string {
  const done = stepDone(step);
  return done === null ? '' : ` ${percent(done)}`;
}

function Pill({
  phase,
  channels,
  levels,
  elapsed,
  lastLog,
  step,
  local,
  notice,
  onStop,
  canStop,
}: {
  phase: RecorderState['phase'];
  channels: string[];
  levels: number[];
  elapsed: number;
  lastLog: LogLine | undefined;
  step: Step | null;
  local: boolean;
  notice: string | null;
  onStop: () => void;
  canStop: boolean;
}) {
  return (
    <div className="pointer-events-none absolute inset-x-0 bottom-6 z-20 flex justify-center px-6 max-sm:bottom-3 max-sm:px-3">
      <div className="pointer-events-auto flex max-w-full items-center gap-4 rounded-full border border-neutral-200 bg-white/95 py-2 pr-2 pl-5 shadow-xl backdrop-blur dark:border-neutral-700 dark:bg-neutral-900/95">
        {phase === 'recording' ? (
          <>
            {channels.map((c, i) => (
              <Meter key={c} label={c === 'mic' ? t('You') : t('Call')} level={levels[i] ?? 0} />
            ))}
            <span className="font-mono text-sm tabular-nums">{clock(elapsed)}</span>
            {notice && <span className="text-sm text-accent">{notice}</span>}
          </>
        ) : (
          <span className="max-w-md truncate text-sm text-neutral-600 dark:text-neutral-300">
            {phase === 'preparing' ? t('Getting ready') : t('Finishing')}
            {phase === 'finishing' && step
              ? ` · ${stepLabel(step, local)}${finishingShare(step)}`
              : lastLog
                ? ` · ${lastLog.message}`
                : '…'}
          </span>
        )}
        {canStop ? (
          <button
            type="button"
            onClick={onStop}
            className="flex h-9 items-center gap-2 rounded-full bg-red-700 px-4 text-sm font-medium text-white hover:bg-red-800"
          >
            <Square className="size-3.5 fill-current" />
            {t('Stop')}
          </button>
        ) : (
          <span className="mr-3 size-4 animate-spin rounded-full border-2 border-neutral-300 border-t-accent" />
        )}
      </div>
    </div>
  );
}

const shotButtonClass =
  'flex items-center gap-1.5 rounded-md px-2 py-1.5 text-sm text-neutral-500 hover:bg-neutral-100 disabled:opacity-50 dark:hover:bg-neutral-800';

/** Five bars that follow a channel's level. */
function Meter({ label, level }: { label: string; level: number }) {
  // Speech peaks are far below full scale: a log scale shows a voice.
  const db = 20 * Math.log10(Math.max(level, 1e-4));
  const lit = Math.max(0, Math.min(1, (db + 50) / 44));
  const shape = [0.45, 0.75, 1, 0.75, 0.45];
  return (
    <span className="flex items-center gap-1.5" title={label}>
      <span className="flex h-5 items-center gap-[3px]">
        {shape.map((s, i) => (
          <span
            key={i}
            className="meter-bar w-[3px] rounded-full bg-accent"
            style={{ height: `${Math.max(3, lit * s * 20)}px` }}
          />
        ))}
      </span>
      <span className="text-xs text-neutral-500">{label}</span>
    </span>
  );
}

function LiveTranscript({
  utterances,
  me,
  phase,
  ready,
  models,
}: {
  utterances: LiveUtterance[];
  me: string;
  phase: RecorderState['phase'];
  ready: boolean;
  models: ModelsStatus | null;
}) {
  const end = useRef<HTMLDivElement>(null);
  // On every phrase, not on the count: the list keeps the last
  // LIVE_PHRASES (App.tsx), so once full its length no longer changes.
  useEffect(() => {
    end.current?.scrollIntoView({ block: 'end' });
  }, [utterances]);

  return (
    <aside className="flex w-80 shrink-0 flex-col border-l border-neutral-200 bg-sidebar max-sm:absolute max-sm:inset-x-0 max-sm:top-11 max-sm:bottom-0 max-sm:z-10 max-sm:w-auto max-sm:border-l-0 max-sm:border-t dark:border-neutral-800">
      <div
        data-tauri-drag-region
        className="flex h-11 shrink-0 items-center px-4 text-xs font-medium text-neutral-500"
      >
        {t('Live transcript')}
      </div>
      <div className="flex-1 space-y-3 overflow-y-auto px-4 pb-6 max-sm:pb-24">
        {!ready && phase !== 'finishing' && (
          <div className="pt-4">
            <ModelsProgress status={models} />
          </div>
        )}
        {utterances.length === 0 && (
          <p className="pt-8 text-center text-sm text-neutral-500">
            {phase === 'preparing'
              ? t('Loading…')
              : phase === 'finishing'
                ? t('Nothing was heard.')
                : ready
                  ? t('Listening…')
                  : t(
                      'Recording has started: what is said now appears once the transcription is ready.',
                    )}
          </p>
        )}
        {utterances.map((u) => {
          const mine = u.channel === 'mic' && u.speaker === null;
          return (
            <div
              key={`${u.channel}:${u.start}`}
              className={`flex flex-col ${mine ? 'items-end' : 'items-start'}`}
            >
              <span className="mb-0.5 text-xs text-neutral-500">
                {liveLabel(u, me)} · {clock(u.start)}
              </span>
              <p
                className={`max-w-[90%] rounded-2xl px-3 py-1.5 text-sm ${
                  mine
                    ? 'rounded-br-sm bg-accent-fill text-accent-fg'
                    : 'rounded-bl-sm bg-white text-neutral-800 shadow-sm dark:bg-neutral-800 dark:text-neutral-200'
                }`}
              >
                {u.text}
              </p>
            </div>
          );
        })}
        <div ref={end} />
      </div>
      <p className="flex items-start gap-1.5 border-t border-neutral-200 px-4 py-2 text-xs text-neutral-500 max-sm:hidden dark:border-neutral-800">
        <Info size={12} className="mt-0.5 shrink-0" aria-hidden />
        {t(
          'Speakers are numbered as heard live; the final transcript names them once for the whole meeting.',
        )}
      </p>
    </aside>
  );
}
