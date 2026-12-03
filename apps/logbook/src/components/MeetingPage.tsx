// A past meeting: its report, your notes and the final transcript, and its
// speakers, each of which can be given a name ("Speaker 2" → "Luca"):
// here, on the brainy page, and in the voices known by name, so that the
// next meetings name them by themselves. The names a speaker could be are
// offered, and the report is written again with the new names a few
// seconds after the last rename (or on leaving the meeting).
import { useEffect, useRef, useState, type FormEvent } from 'react';
import { ExternalLink, Play, RefreshCw, Send, Square, Trash2, UserRound, X } from 'lucide-react';
import { openUrl } from '@tauri-apps/plugin-opener';
import { api, clock, duration, type MeetingView } from '../lib/api.js';
import { locale, t } from '../lib/i18n.js';
import { Markdown } from './Markdown.js';
import { NotesEditor } from './NotesEditor.js';
import {
  compactFieldClass,
  iconButtonClass,
  mutedTextClass,
  primaryButtonSmClass,
  quietDangerIconButtonClass,
  secondaryButtonSmClass,
} from './form-styles.js';
import { Notice } from './Notice.js';

type Tab = 'report' | 'notes' | 'transcript';

interface Props {
  id: string;
  /** Deleted at once: the app offers to undo it. */
  onDelete: () => void;
  onChanged: () => void;
  /** Its title in the list: renamed there, this page follows. */
  listedTitle?: string;
  /** brainy is set up (`brainyConfigured`): without it, nothing of brainy's is offered. */
  brainy: boolean;
}

export function MeetingPage({ id, onDelete, onChanged, listedTitle, brainy }: Props) {
  const [meeting, setMeeting] = useState<MeetingView | null>(null);
  const [tab, setTab] = useState<Tab>('report');
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  // The speaker just renamed whose voice was not saved, as it may not be
  // theirs: the notice offers to save it anyway.
  const [doubted, setDoubted] = useState<string | null>(null);
  const [writing, setWriting] = useState(false);
  const [sending, setSending] = useState(false);
  // Read by the rename's timer: no report written while the page is.
  const sendingNow = useRef(false);
  // A rename waiting for the report to be written again with it.
  const due = useRef<{ id: string; timer: number } | null>(null);
  const naming = useRef(false);
  // The speaker being named, from the chips or from a turn.
  const [namingNow, setNamingNow] = useState<Naming>(null);
  naming.current = namingNow !== null;
  // A title being saved: no report written meanwhile, nor the other way.
  const renaming = useRef(false);

  useEffect(() => {
    setNamingNow(null);
    api.getMeeting(id).then(
      (m) => {
        setMeeting(m);
        if (!m.report && !m.reportError) setTab(m.notes ? 'notes' : 'transcript');
      },
      (e) => setError(String(e)),
    );
  }, [id]);

  // Renamed from the list's menu.
  useEffect(() => {
    if (listedTitle !== undefined)
      setMeeting((m) => (m && m.title !== listedTitle ? { ...m, title: listedTitle } : m));
  }, [listedTitle]);

  // Leaving the meeting writes its report now, not never.
  useEffect(
    () => () => {
      if (!due.current) return;
      window.clearTimeout(due.current.timer);
      void api.writeReport(due.current.id).catch(() => undefined);
      due.current = null;
    },
    [id],
  );

  if (!meeting) {
    return (
      <div className="flex h-full flex-col">
        <div data-tauri-drag-region className="h-11 shrink-0" />
        <p className="p-10 text-sm text-red-600">{error}</p>
      </div>
    );
  }

  const rewrite = async () => {
    setWriting(true);
    setError(null);
    try {
      const m = await api.writeReport(meeting.id);
      setMeeting(m);
      setTab('report');
      if (m.reportError) setError(m.reportError);
      // The rename's notice offered this: it is done.
      else {
        setNotice(null);
        setDoubted(null);
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setWriting(false);
    }
  };

  // After a rename, once no other follows for a while: one report for
  // several names, never one written while a name is being typed.
  const rewriteSoon = (meetingId: string) => {
    if (due.current) window.clearTimeout(due.current.timer);
    const fire = () => {
      if (naming.current || sendingNow.current || renaming.current) {
        due.current = { id: meetingId, timer: window.setTimeout(fire, REWRITE_DELAY_MS) };
        return;
      }
      due.current = null;
      void rewrite();
    };
    due.current = { id: meetingId, timer: window.setTimeout(fire, REWRITE_DELAY_MS) };
  };

  // A meeting published without brainy, to a new page. A report due
  // after a rename is written first: both load and save the meeting.
  const send = async () => {
    if (due.current) {
      window.clearTimeout(due.current.timer);
      due.current = null;
      await rewrite();
    }
    setSending(true);
    sendingNow.current = true;
    setError(null);
    try {
      const m = await api.sendToBrainy(meeting.id);
      setMeeting(m);
      onChanged();
      if (m.reportError)
        setError(t('On brainy, without the report: {error}', { error: m.reportError }));
    } catch (e) {
      setError(String(e));
    } finally {
      sendingNow.current = false;
      setSending(false);
    }
  };

  const started = new Date(meeting.started);

  // A speaker named, from the chips, a turn or a name the meeting gave.
  const renamed = (m: MeetingView, message: string, doubtedName: string | null) => {
    setNamingNow(null);
    setMeeting(m);
    setNotice(message);
    setDoubted(doubtedName);
    onChanged();
    if (m.report) rewriteSoon(m.id);
  };

  return (
    <div className="flex h-full flex-col">
      <header
        data-tauri-drag-region
        className="flex h-11 shrink-0 items-center justify-end gap-1 px-4"
      >
        {brainy && !meeting.page && (
          <button
            type="button"
            disabled={writing || sending}
            className={secondaryButtonSmClass}
            onClick={() => void send()}
          >
            <span className="flex items-center gap-1.5">
              <Send className="size-3.5" />
              {sending ? t('Sending…') : t('Send to brainy')}
            </span>
          </button>
        )}
        {brainy && meeting.page && (
          <button
            type="button"
            className={secondaryButtonSmClass}
            onClick={() => openUrl(meeting.page!).catch((e) => setError(String(e)))}
          >
            <span className="flex items-center gap-1.5">
              <ExternalLink className="size-3.5" />
              {t('Open in brainy')}
            </span>
          </button>
        )}
        <button
          type="button"
          title={t('Delete (⌘⌫)')}
          aria-label={t('Delete')}
          className={quietDangerIconButtonClass}
          onClick={onDelete}
        >
          <Trash2 className="size-4" />
        </button>
      </header>
      <div className="flex-1 overflow-y-auto">
        <div className="mx-auto max-w-2xl px-10 pb-16 max-sm:px-4">
          <Title
            key={meeting.id}
            meeting={meeting}
            busy={writing || sending}
            onRenaming={(on) => (renaming.current = on)}
            onRenamed={(m) => {
              setMeeting(m);
              onChanged();
            }}
            onError={setError}
          />
          <p className={`mt-1 text-sm ${mutedTextClass}`}>
            {started.toLocaleString(locale(), {
              weekday: 'long',
              day: 'numeric',
              month: 'long',
              hour: '2-digit',
              minute: '2-digit',
            })}{' '}
            · {duration(meeting.durationS)}
          </p>

          <Speakers
            meeting={meeting}
            busy={writing || sending}
            naming={namingNow}
            onNaming={setNamingNow}
            onRenamed={renamed}
            onError={setError}
          />

          <NameHints
            meeting={meeting}
            busy={writing || sending}
            onRenamed={renamed}
            onChanged={setMeeting}
            onError={setError}
          />

          {notice && (
            <Notice
              tone="info"
              className="mt-3"
              action={
                doubted && (
                  <button
                    type="button"
                    className={secondaryButtonSmClass}
                    onClick={() => {
                      const name = doubted;
                      api.saveVoice(meeting.id, name).then(
                        () => {
                          setDoubted(null);
                          setNotice(
                            t(
                              "{name}'s voice is saved: the next meetings name them by themselves.",
                              {
                                name,
                              },
                            ),
                          );
                        },
                        (e) => setError(String(e)),
                      );
                    }}
                  >
                    {t('It is {name}: save the voice', { name: doubted })}
                  </button>
                )
              }
            >
              {notice}{' '}
              {meeting.report &&
                (writing
                  ? t('Writing the report again with the new names…')
                  : t('The report will be written again with the new names.'))}
            </Notice>
          )}
          {error && (
            <Notice tone="error" className="mt-3">
              {error}
            </Notice>
          )}
          {meeting.warnings.map((w) => (
            <Notice key={w} tone="warn" className="mt-3">
              {w}
            </Notice>
          ))}

          <nav className="mt-8 mb-5 flex gap-1 border-b border-neutral-200 dark:border-neutral-800">
            {(['report', 'notes', 'transcript'] as const).map((name) => (
              <button
                key={name}
                type="button"
                onClick={() => setTab(name)}
                className={`-mb-px border-b-2 px-3 pb-2 text-sm ${
                  tab === name
                    ? 'border-accent font-medium text-neutral-900 dark:text-neutral-100'
                    : 'border-transparent text-neutral-500 hover:text-neutral-800 dark:hover:text-neutral-200'
                }`}
              >
                {name === 'report' ? t('Report') : name === 'notes' ? t('Notes') : t('Transcript')}
              </button>
            ))}
          </nav>

          {meeting.expired && (
            <Notice tone="info" className="mt-3">
              {t(
                'Its transcript and screenshots were removed from this computer on {date}, as the settings ask. The report and the screenshots are on its brainy page.',
                {
                  date: new Date(meeting.expired).toLocaleDateString(locale(), {
                    dateStyle: 'long',
                  }),
                },
              )}
            </Notice>
          )}

          {tab === 'report' && (
            <section>
              {meeting.report ? (
                <Markdown
                  text={meeting.report}
                  shots={meeting.expired ? undefined : `meetings/${meeting.id}`}
                />
              ) : meeting.reportError ? (
                <Notice tone="error">
                  {t('The report could not be written: {error}', { error: meeting.reportError })}
                </Notice>
              ) : (
                <p className={`text-sm ${mutedTextClass}`}>
                  {t('No report was asked for this meeting.')}
                </p>
              )}
              {!meeting.expired && (
                <button
                  type="button"
                  disabled={writing || sending}
                  onClick={() => void rewrite()}
                  className={`${secondaryButtonSmClass} mt-6`}
                >
                  <span className="flex items-center gap-1.5">
                    <RefreshCw className={`size-3.5 ${writing ? 'animate-spin' : ''}`} />
                    {writing
                      ? t('Writing…')
                      : meeting.report
                        ? t('Write it again')
                        : t('Write the report')}
                  </span>
                </button>
              )}
            </section>
          )}
          {tab === 'notes' && (
            <Notes meeting={meeting} onSaved={(notes) => setMeeting({ ...meeting, notes })} />
          )}
          {tab === 'transcript' && (
            <Transcript
              meeting={meeting}
              busy={writing || sending}
              naming={namingNow}
              onNaming={setNamingNow}
              onRenamed={renamed}
              onError={setError}
            />
          )}
        </div>
      </div>
    </div>
  );
}

/** How long after the last rename the report is written again. */
const REWRITE_DELAY_MS = 8000;

/** Who is named, and where the field is: the chips (`chips`) or a turn of the transcript (`turn-<n>`). */
type Naming = { label: string; at: string } | null;

/** The label of the call's words no speaker covers (client transcript.rs). */
const UNKNOWN = 'Unknown speaker';

/**
 * Speaker `label` being named: the voices it could be first, then the
 * others that match what is typed. The same field for the chips and for a
 * turn of the transcript. With `phrases`, a turn with no speaker's voice
 * ("Unknown speaker"): only those phrases are given the name, often a
 * speaker of the meeting, and no voice is saved.
 */
function NameForm({
  meeting,
  label,
  phrases,
  busy,
  onRenamed,
  onCancel,
  onError,
}: {
  meeting: MeetingView;
  label: string;
  phrases?: number[];
  /** The report is being written: a rename now would race it. */
  busy: boolean;
  /** `doubted`: the new name, when its voice was not saved as it may not be theirs. */
  onRenamed: (m: MeetingView, message: string, doubted: string | null) => void;
  onCancel: () => void;
  onError: (e: string | null) => void;
}) {
  // "Speaker 3 (Luca?)" offers Luca.
  const [name, setName] = useState(() => /\((.+)\?\)$/.exec(label)?.[1] ?? '');
  const [saving, setSaving] = useState(false);
  // The names the speaker could be, likeliest first.
  const [candidates, setCandidates] = useState<string[]>([]);
  // Every voice known by name, searched as the name is typed.
  const [known, setKnown] = useState<string[]>([]);
  const [open, setOpen] = useState(true);
  // The suggestion the arrows are on; -1: none, Enter names what is typed.
  const [active, setActive] = useState(-1);

  useEffect(() => {
    if (!phrases) api.speakerCandidates(meeting.id, label).then(setCandidates, () => undefined);
    api.listVoices().then(
      (v) => setKnown(v.map((x) => x.name)),
      () => undefined,
    );
  }, [meeting.id, label]);

  // Another speaker here is offered as the same person: diarization may
  // split one in two, and naming one with the other's name joins them.
  // For phrases with no voice, the meeting's speakers come first: most
  // often one of them said it.
  const others = meeting.speakers.map((s) => s.label).filter((l) => l !== label && l !== UNKNOWN);
  const query = name.trim().toLowerCase();
  const suggestions = [
    ...candidates.map((n) => ({ name: n, note: t('voice close') })),
    ...known
      .filter((n) => !candidates.includes(n) && !others.includes(n))
      .map((n) => ({ name: n, note: null })),
    ...others.map((n) => ({
      name: n,
      note: phrases ? t('in this meeting') : t('same speaker'),
    })),
  ]
    .sort((a, b) => (phrases ? Number(b.note !== null) - Number(a.note !== null) : 0))
    .filter((v) => v.name.toLowerCase().includes(query));

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return;
    setSaving(true);
    onError(null);
    try {
      if (phrases) {
        const m = await api.assignPhrases(meeting.id, phrases, name.trim());
        const to = name.trim();
        onRenamed(
          m,
          phrases.length === 1
            ? t("This phrase is now {name}'s.", { name: to })
            : t("These phrases are now {name}'s.", { name: to }),
          null,
        );
        return;
      }
      const done = await renameSpeaker(meeting.id, label, name.trim());
      onRenamed(done.meeting, done.message, done.doubted);
    } catch (err) {
      onError(String(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <form onSubmit={submit} className="flex items-center gap-1.5">
      <div className="relative">
        <input
          autoFocus
          value={name}
          onChange={(e) => {
            setName(e.target.value);
            setActive(-1);
            setOpen(true);
          }}
          onFocus={() => setOpen(true)}
          onBlur={() => setOpen(false)}
          onKeyDown={(e) => {
            if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
              e.preventDefault();
              setOpen(true);
              const n = suggestions.length;
              if (n === 0) return;
              setActive((i) => (e.key === 'ArrowDown' ? (i + 1) % n : i <= 0 ? n - 1 : i - 1));
            } else if (e.key === 'Enter' && open && suggestions[active]) {
              // The suggestion goes in the field; Enter again names.
              e.preventDefault();
              setName(suggestions[active].name);
              setOpen(false);
              setActive(-1);
            } else if (e.key === 'Escape') {
              if (open && suggestions.length > 0) setOpen(false);
              else onCancel();
            }
          }}
          placeholder={phrases ? t('Who said this?') : t('Who is {label}?', { label })}
          className={`${compactFieldClass} w-52`}
        />
        {open && suggestions.length > 0 && (
          <ul className="absolute top-full left-0 z-10 mt-1 max-h-64 w-64 overflow-y-auto rounded-md border border-neutral-200 bg-white py-1 text-sm shadow-lg dark:border-neutral-700 dark:bg-neutral-900">
            {suggestions.map((v, i) => (
              <li key={v.name}>
                <button
                  type="button"
                  // Before the field's blur closes the list.
                  onMouseDown={(e) => {
                    e.preventDefault();
                    setName(v.name);
                    setOpen(false);
                    setActive(-1);
                  }}
                  onMouseEnter={() => setActive(i)}
                  className={`flex w-full items-center justify-between gap-2 px-3 py-1.5 text-left ${
                    i === active ? 'bg-neutral-100 dark:bg-neutral-800' : ''
                  }`}
                >
                  {v.name}
                  {v.note && <span className={`text-xs ${mutedTextClass}`}>{v.note}</span>}
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
      <button
        type="submit"
        disabled={saving || busy || !name.trim()}
        className={primaryButtonSmClass}
      >
        {saving ? t('Saving…') : t('Name')}
      </button>
      <button type="button" className={secondaryButtonSmClass} onClick={onCancel}>
        {t('Cancel')}
      </button>
    </form>
  );
}

/** Whether speaker `label` can be given a name now. */
function nameable(meeting: MeetingView, label: string) {
  return meeting.expired === null && meeting.speakers.some((s) => s.label === label && s.nameable);
}

function Speakers({
  meeting,
  busy,
  naming,
  onNaming,
  onRenamed,
  onError,
}: {
  meeting: MeetingView;
  busy: boolean;
  naming: Naming;
  onNaming: (naming: Naming) => void;
  onRenamed: (m: MeetingView, message: string, doubted: string | null) => void;
  onError: (e: string | null) => void;
}) {
  return (
    <div className="mt-4 flex flex-wrap items-center gap-2">
      {meeting.speakers.map((s) =>
        naming?.at === 'chips' && naming.label === s.label ? (
          <NameForm
            key={s.label}
            meeting={meeting}
            label={s.label}
            busy={busy}
            onRenamed={onRenamed}
            onCancel={() => onNaming(null)}
            onError={onError}
          />
        ) : (
          <button
            key={s.label}
            type="button"
            disabled={!nameable(meeting, s.label)}
            title={
              nameable(meeting, s.label) ? t('Give {label} a name', { label: s.label }) : undefined
            }
            onClick={() => onNaming({ label: s.label, at: 'chips' })}
            className="flex items-center gap-1.5 rounded-full border border-neutral-200 px-3 py-1 text-sm enabled:hover:border-accent enabled:hover:text-accent disabled:cursor-default dark:border-neutral-700"
          >
            <UserRound className="size-3.5" />
            {s.label}
          </button>
        ),
      )}
    </div>
  );
}

/**
 * Names speaker `from` of meeting `id` `to`, and what to tell of it: whether
 * their voice was saved for the next meetings, and the name whose voice was
 * not saved because it may not be theirs.
 */
async function renameSpeaker(id: string, from: string, to: string) {
  const { renamed, meeting } = await api.renameSpeaker(id, from, to);
  if (renamed.merged && !renamed.enrolled && !renamed.voice_doubt && !renamed.voice_error) {
    // Joined to a speaker still to name: no person's voice to save.
    return {
      meeting,
      message: t('{from} and {to} are one speaker now.', { from, to }),
      doubted: null,
    };
  }
  const voice = renamed.enrolled
    ? renamed.enrolled.seconds < 30
      ? t(
          'Their voice is saved: the next meetings name {name} by themselves (from little speech: naming them again in another meeting helps).',
          { name: renamed.enrolled.name },
        )
      : t('Their voice is saved: the next meetings name {name} by themselves.', {
          name: renamed.enrolled.name,
        })
    : renamed.voice_doubt
      ? t('Their voice is not saved: {reason}.', { reason: renamed.voice_doubt })
      : t('Their voice is not saved ({error}).', { error: renamed.voice_error ?? '' });
  const done = renamed.merged
    ? t('{from} and {to} are one speaker now.', { from, to })
    : t('{from} is now {to}.', { from, to });
  return {
    meeting,
    message: `${done} ${voice}`,
    doubted: renamed.voice_doubt ? to : null,
  };
}

/**
 * The names the meeting itself gives to speakers without one, each with the
 * words that show it: a suggestion, never applied alone. Yes names the
 * speaker as a rename does (their voice saved too); No drops it.
 */
function NameHints({
  meeting,
  busy,
  onRenamed,
  onChanged,
  onError,
}: {
  meeting: MeetingView;
  busy: boolean;
  onRenamed: (m: MeetingView, message: string, doubted: string | null) => void;
  onChanged: (m: MeetingView) => void;
  onError: (e: string | null) => void;
}) {
  const [saving, setSaving] = useState<string | null>(null);
  if (meeting.expired || meeting.nameHints.length === 0) return null;
  const answer = async (label: string, yes: () => Promise<void>) => {
    setSaving(label);
    onError(null);
    try {
      await yes();
    } catch (err) {
      onError(String(err));
    } finally {
      setSaving(null);
    }
  };
  return (
    <div className="mt-3 space-y-2">
      {meeting.nameHints.map((h) => (
        <div
          key={h.label}
          className="flex items-start gap-3 rounded-md border border-neutral-200 px-3 py-2 text-sm dark:border-neutral-800"
        >
          <p className="min-w-0 flex-1">
            <span className="font-medium">{h.label}</span> {t('may be')}{' '}
            <span className="font-medium">{h.name}</span>
            <span className={`block text-xs ${mutedTextClass}`}>“{h.quote}”</span>
          </p>
          <button
            type="button"
            disabled={busy || saving !== null}
            onClick={() =>
              void answer(h.label, async () => {
                const done = await renameSpeaker(meeting.id, h.label, h.name);
                onRenamed(done.meeting, done.message, done.doubted);
              })
            }
            className={secondaryButtonSmClass}
          >
            {t('Name them {name}', { name: h.name })}
          </button>
          <button
            type="button"
            title={t('Not them')}
            aria-label={t('Not them')}
            disabled={busy || saving !== null}
            onClick={() =>
              void answer(h.label, async () =>
                onChanged(await api.dismissNameHint(meeting.id, h.label)),
              )
            }
            className={iconButtonClass}
          >
            <X className="size-4" />
          </button>
        </div>
      ))}
    </div>
  );
}

/** How long typing pauses before a kept meeting's notes are saved. */
const SAVE_DELAY_MS = 400;

/**
 * The title, edited in place: saved on Enter or on leaving the field, here
 * and on the brainy page; Escape gives the change up. Not while the report
 * is written or the page sent: each loads and saves the meeting, and would
 * undo the title.
 */
function Title({
  meeting,
  busy,
  onRenaming,
  onRenamed,
  onError,
}: {
  meeting: MeetingView;
  busy: boolean;
  onRenaming: (on: boolean) => void;
  onRenamed: (m: MeetingView) => void;
  onError: (e: string | null) => void;
}) {
  const [title, setTitle] = useState(meeting.title);
  const [saving, setSaving] = useState(false);
  useEffect(() => setTitle(meeting.title), [meeting.title]);
  const save = async () => {
    if (title.trim() === meeting.title) {
      setTitle(meeting.title);
      return;
    }
    setSaving(true);
    onRenaming(true);
    onError(null);
    try {
      const m = await api.renameMeeting(meeting.id, title);
      setTitle(m.title);
      onRenamed(m);
    } catch (e) {
      setTitle(meeting.title);
      onError(String(e));
    } finally {
      onRenaming(false);
      setSaving(false);
    }
  };
  return (
    <input
      value={title}
      onChange={(e) => setTitle(e.target.value)}
      onBlur={() => void save()}
      onKeyDown={(e) => {
        if (e.key === 'Escape') setTitle(meeting.title);
        if (e.key === 'Enter' || e.key === 'Escape') {
          // Escape's reset lands before the blur that saves.
          const field = e.currentTarget;
          window.setTimeout(() => field.blur());
        }
      }}
      disabled={busy || saving}
      // The title a meeting given none gets from the client (meeting.rs),
      // in English like the transcript's labels: data, not interface.
      placeholder={`Meeting ${meeting.started.slice(0, 16).replace('T', ' ')}`}
      aria-label={t('Title')}
      title={
        meeting.page
          ? t("The meeting's title: the page in brainy takes it")
          : t("The meeting's title")
      }
      className="w-full bg-transparent text-3xl font-semibold tracking-tight outline-none placeholder:text-neutral-400 disabled:opacity-100"
    />
  );
}

function Notes({ meeting, onSaved }: { meeting: MeetingView; onSaved: (notes: string) => void }) {
  const text = useRef(meeting.notes);
  const saved = useRef(meeting.notes);
  const timer = useRef<number | undefined>(undefined);
  const save = () => {
    window.clearTimeout(timer.current);
    const notes = text.current;
    if (notes === saved.current) return;
    saved.current = notes;
    void api.saveMeetingNotes(meeting.id, notes).then(() => onSaved(notes));
  };
  // Leaving the tab or the meeting saves what was typed last.
  useEffect(() => save, []);
  return (
    <>
      <p className={`mb-4 text-xs ${mutedTextClass}`}>
        {t('Edits are saved on this computer. The report and the brainy page are not rewritten.')}
      </p>
      <NotesEditor
        key={meeting.id}
        initial={meeting.notes}
        folder={`meetings/${meeting.id}`}
        onChange={(markdown) => {
          text.current = markdown;
          window.clearTimeout(timer.current);
          timer.current = window.setTimeout(save, SAVE_DELAY_MS);
        }}
        onBlur={save}
        placeholder={t('No notes were taken during this meeting. You can add some here.')}
      />
    </>
  );
}

/** Seconds of silence inside a turn after which its next phrase shows its time. */
const PAUSE_S = 30;

/**
 * The turns, each under its speaker and start. A phrase after a long pause
 * shows its own time, so a quiet minute is not hidden inside one turn; any
 * phrase shows its time beside it on hover. The brainy page keeps one time
 * per turn: renaming speakers there reads its turn headings as they are.
 * While the meeting's audio is kept (a few days, the settings say), each
 * phrase can be heard, to tell by ear who said it before naming them.
 */
function Transcript({
  meeting,
  busy,
  naming,
  onNaming,
  onRenamed,
  onError,
}: {
  meeting: MeetingView;
  busy: boolean;
  naming: Naming;
  onNaming: (naming: Naming) => void;
  onRenamed: (m: MeetingView, message: string, doubted: string | null) => void;
  onError: (error: string | null) => void;
}) {
  const player = usePhrasePlayer(meeting.id, onError);
  if (meeting.expired) {
    return <p className={`text-sm ${mutedTextClass}`}>{t('Removed from this computer.')}</p>;
  }
  if (meeting.turns.length === 0) {
    return <p className={`text-sm ${mutedTextClass}`}>{t('Nothing was said.')}</p>;
  }
  return (
    <div className="space-y-4">
      {meeting.turns.map((turn, i) => (
        <div key={i}>
          {naming?.at === `turn-${i}` ? (
            <NameForm
              meeting={meeting}
              label={turn.label}
              phrases={turn.byHand ? turn.phrases.map((p) => p.index) : undefined}
              busy={busy}
              onRenamed={onRenamed}
              onCancel={() => onNaming(null)}
              onError={onError}
            />
          ) : (
            <p className="text-sm">
              {(turn.byHand ? meeting.expired === null : nameable(meeting, turn.label)) ? (
                <button
                  type="button"
                  title={
                    turn.byHand
                      ? t('Say who said this')
                      : t('Give {label} a name', { label: turn.label })
                  }
                  onClick={() => onNaming({ label: turn.label, at: `turn-${i}` })}
                  className="font-semibold decoration-dotted underline-offset-4 hover:text-accent hover:underline"
                >
                  {turn.label}
                </button>
              ) : (
                <span className="font-semibold">{turn.label}</span>
              )}{' '}
              <span className="font-mono text-xs text-neutral-500">{clock(turn.start)}</span>
            </p>
          )}
          {turn.phrases.map((p, j) => {
            const previous = turn.phrases[j - 1];
            const pause = previous !== undefined && p.start - previous.end > PAUSE_S;
            const key = `${i}-${j}`;
            const playing = player.playing === key;
            return (
              <div key={j} className={`group relative ${pause ? 'mt-4' : 'mt-1'}`}>
                {pause && <p className="font-mono text-xs text-neutral-500">{clock(p.start)}</p>}
                <p className="text-[15px] leading-relaxed">
                  <span className="absolute top-0.5 -left-10 hidden w-9 text-right font-mono text-xs leading-6 text-neutral-500 group-hover:block">
                    {clock(p.start)}
                  </span>
                  {p.text}
                  {meeting.audio && (
                    <button
                      type="button"
                      onClick={() => (playing ? player.stop() : player.play(key, p))}
                      aria-label={playing ? t('Stop') : t('Listen')}
                      title={playing ? t('Stop') : t('Listen')}
                      className={`ml-1.5 inline-flex h-5 w-5 items-center justify-center rounded align-[-3px] text-neutral-500 hover:bg-neutral-200 hover:text-neutral-900 focus:opacity-100 dark:hover:bg-neutral-800 dark:hover:text-neutral-100 ${playing ? 'opacity-100' : 'opacity-0 group-hover:opacity-100'}`}
                    >
                      {playing ? <Square size={11} /> : <Play size={12} />}
                    </button>
                  )}
                </p>
              </div>
            );
          })}
        </div>
      ))}
    </div>
  );
}

/** The rate of `phraseAudio`'s samples. */
const AUDIO_RATE = 16000;

/**
 * One phrase heard at a time: another started, or the page left, stops it.
 * `playing` is the key of the one heard.
 */
function usePhrasePlayer(id: string, onError: (error: string) => void) {
  const context = useRef<AudioContext | null>(null);
  const source = useRef<AudioBufferSourceNode | null>(null);
  // Counts the clicks: only the last one asked for is heard.
  const asked = useRef(0);
  const [playing, setPlaying] = useState<string | null>(null);

  const stop = () => {
    asked.current += 1;
    const s = source.current;
    source.current = null;
    if (s) {
      s.onended = null;
      s.stop();
    }
    setPlaying(null);
  };

  const play = async (key: string, phrase: { channel: string; start: number; end: number }) => {
    stop();
    const n = asked.current;
    setPlaying(key);
    try {
      const samples = await api.phraseAudio(id, phrase.channel, phrase.start, phrase.end);
      const ctx = (context.current ??= new AudioContext());
      await ctx.resume();
      const buffer = ctx.createBuffer(1, Math.max(samples.length, 1), AUDIO_RATE);
      buffer.copyToChannel(samples, 0);
      const s = ctx.createBufferSource();
      s.buffer = buffer;
      s.connect(ctx.destination);
      s.onended = () => {
        if (source.current === s) {
          source.current = null;
          setPlaying(null);
        }
      };
      // Another phrase asked for meanwhile, or stopped: this one is not heard.
      if (n !== asked.current) return;
      source.current = s;
      s.start();
    } catch (e) {
      if (n !== asked.current) return;
      setPlaying(null);
      onError(String(e));
    }
  };

  useEffect(
    () => () => {
      asked.current += 1;
      source.current?.stop();
      source.current = null;
      void context.current?.close();
      context.current = null;
    },
    [id],
  );

  return { playing, play, stop };
}
