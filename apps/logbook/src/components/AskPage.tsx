// Questions about past meetings, as a conversation: "what do we have to do on
// the release next time?". The answer is written by the language model of the
// settings, never brainy's, from the pages brainy finds for the question
// (src-tauri `ask_meetings`, client ask.rs); only when brainy is set up. Each
// answer lists the pages it cites: a meeting kept here opens here, any other
// page in brainy. The conversation lives in App.tsx, so it survives moving
// between pages and an answer still on its way lands in it; it is not saved.
import { useEffect, useMemo, useRef, useState, type Dispatch, type SetStateAction } from 'react';
import { ArrowUp, ExternalLink, FileText, SquarePen } from 'lucide-react';
import { openUrl } from '@tauri-apps/plugin-opener';
import { android } from '../lib/platform.js';
import { locale, t } from '../lib/i18n.js';
import {
  api,
  events,
  subscribe,
  type AnswerSource,
  type AskProgress,
  type MeetingSummary,
  type MeetingsAnswer,
} from '../lib/api.js';
import { Markdown } from './Markdown.js';
import { mutedTextClass, secondaryButtonSmClass } from './form-styles.js';
import { Notice } from './Notice.js';

/** A question and, once back, its answer or why there is none. */
export interface AskTurn {
  question: string;
  answer: MeetingsAnswer | null;
  error: string | null;
}

/** "25 Nov 2026", from a row's `YYYY-MM-DD` (local, not UTC midnight) or a meeting's start. */
function shortDate(date: string): string {
  const day = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
  const d = day ? new Date(Number(day[1]), Number(day[2]) - 1, Number(day[3])) : new Date(date);
  return d.toLocaleDateString(locale(), { day: 'numeric', month: 'short', year: 'numeric' });
}

/** Where the answer is, in words. */
function progressText(p: AskProgress | null): string {
  switch (p?.step) {
    case 'reading':
      return t('Reading the meetings: {done} of {total}', { done: p.done, total: p.total });
    case 'notes':
      return t('Many meetings: taking notes, part {part} of {total}', {
        part: Math.min(p.done + 1, p.total),
        total: p.total,
      });
    case 'answering':
      return t('Writing the answer…');
    default:
      return t('Looking for the meetings…');
  }
}

/** The page id at the end of a brainy address, `…/w/<workspace>/<page>`. */
function pageId(url: string): string {
  return url.split(/[?#]/)[0]!.replace(/\/+$/, '').split('/').pop() ?? '';
}

interface Props {
  meetings: MeetingSummary[];
  turns: AskTurn[];
  setTurns: Dispatch<SetStateAction<AskTurn[]>>;
  onOpenMeeting: (id: string) => void;
}

export function AskPage({ meetings, turns, setTurns, onOpenMeeting }: Props) {
  const [draft, setDraft] = useState('');
  const end = useRef<HTMLDivElement>(null);
  const waiting = turns.some((t) => !t.answer && !t.error);
  const [progress, setProgress] = useState<AskProgress | null>(null);
  useEffect(() => subscribe(events.askProgress(setProgress)), []);

  const byPage = useMemo(() => {
    const map = new Map<string, MeetingSummary>();
    for (const m of meetings) if (m.page) map.set(pageId(m.page), m);
    return map;
  }, [meetings]);

  // A block, not an expression: WebView2's scrollIntoView returns a promise,
  // which React would take for the effect's cleanup and call, unmounting the
  // whole window (white) at the next answer or on leaving the page.
  useEffect(() => {
    end.current?.scrollIntoView({ block: 'end' });
  }, [turns.length, waiting]);

  const send = async () => {
    const question = draft.trim();
    if (!question || waiting) return;
    // The turns answered before it: the model reads them with the question.
    const earlier = turns.flatMap((t) =>
      t.answer ? [{ question: t.question, answer: t.answer.markdown, query: t.answer.query }] : [],
    );
    setDraft('');
    setProgress(null);
    const i = turns.length;
    setTurns((all) => [...all, { question, answer: null, error: null }]);
    const settle = (change: Partial<AskTurn>) =>
      setTurns((all) => all.map((t, j) => (j === i ? { ...t, ...change } : t)));
    try {
      settle({ answer: await api.askMeetings(question, earlier) });
    } catch (e) {
      settle({ error: String(e) });
    }
  };

  const open = (source: AnswerSource) => {
    const meeting = byPage.get(source.page_id);
    if (meeting) onOpenMeeting(meeting.id);
    else void openUrl(source.url);
  };

  return (
    <div className="flex h-full flex-col">
      <header data-tauri-drag-region className="flex h-11 shrink-0 items-center justify-end px-4">
        {turns.length > 0 && (
          <button
            type="button"
            disabled={waiting}
            className={secondaryButtonSmClass}
            onClick={() => setTurns([])}
          >
            <span className="flex items-center gap-1.5">
              <SquarePen className="size-3.5" />
              {t('New conversation')}
            </span>
          </button>
        )}
      </header>
      <div className="flex-1 overflow-y-auto">
        <div className="mx-auto max-w-2xl px-10 pb-6 max-sm:px-4">
          {turns.length === 0 && (
            <div className="pt-[18vh]">
              <h1 className="text-2xl font-semibold tracking-tight">{t('Ask your meetings')}</h1>
              <p className={`mt-2 text-sm ${mutedTextClass}`}>
                {t(
                  "Ask about what was said, decided or left to do. The answer comes from the meetings' reports in brainy, written by the language model in your settings.",
                )}
              </p>
            </div>
          )}
          {turns.map((turn, i) => (
            <div key={i} className="mt-6">
              <div className="flex justify-end">
                <p className="max-w-[85%] rounded-2xl bg-neutral-100 px-3.5 py-2 text-sm whitespace-pre-wrap dark:bg-neutral-800">
                  {turn.question}
                </p>
              </div>
              <div className="mt-3">
                {!turn.answer && !turn.error && (
                  <p className="animate-pulse text-sm text-neutral-500">{progressText(progress)}</p>
                )}
                {turn.error && <Notice tone="error">{turn.error}</Notice>}
                {turn.answer && (
                  <>
                    <Markdown text={turn.answer.markdown} />
                    {turn.answer.sources.length > 0 && (
                      <ul className="mt-2 flex flex-col gap-0.5">
                        {turn.answer.sources.map((s) => {
                          const meeting = byPage.get(s.page_id);
                          const Icon = meeting ? FileText : ExternalLink;
                          return (
                            <li key={s.n}>
                              <button
                                type="button"
                                onClick={() => open(s)}
                                title={meeting ? t('Open the meeting') : t('Open in brainy')}
                                className="flex max-w-full items-center gap-2 rounded-md px-1.5 py-1 text-left text-xs text-neutral-600 hover:bg-neutral-100 dark:text-neutral-400 dark:hover:bg-neutral-900"
                              >
                                <span className="tabular-nums text-neutral-500">[{s.n}]</span>
                                <Icon className="size-3.5 shrink-0 text-neutral-400" />
                                <span className="truncate">{meeting?.title ?? s.title}</span>
                                {(s.date ?? meeting?.started) && (
                                  <span className="shrink-0 text-neutral-500">
                                    {shortDate(s.date ?? meeting!.started)}
                                  </span>
                                )}
                              </button>
                            </li>
                          );
                        })}
                      </ul>
                    )}
                    {turn.answer.looked && (
                      <p className="mt-2 px-1.5 text-xs text-neutral-500">
                        {t('Looked at {what}', { what: turn.answer.looked })}
                      </p>
                    )}
                  </>
                )}
              </div>
            </div>
          ))}
          <div ref={end} />
        </div>
      </div>
      <div className="shrink-0 px-10 pb-5 max-sm:px-4 max-sm:pb-3">
        <div className="mx-auto flex max-w-2xl items-end gap-2 rounded-xl border border-neutral-300 bg-white p-2 focus-within:border-accent focus-within:ring-2 focus-within:ring-accent/20 dark:border-neutral-600 dark:bg-neutral-900">
          <textarea
            value={draft}
            autoFocus={!android}
            rows={1}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
                e.preventDefault();
                void send();
              }
            }}
            placeholder={t('What do we have to do on the release next time?')}
            aria-label={t('Your question')}
            className="field-sizing-content max-h-40 min-h-7 flex-1 resize-none bg-transparent px-1.5 py-1 text-sm outline-none"
          />
          <button
            type="button"
            aria-label={t('Ask')}
            title={t('Ask')}
            disabled={!draft.trim() || waiting}
            onClick={() => void send()}
            className="flex size-8 shrink-0 items-center justify-center rounded-lg bg-accent-fill text-accent-fg hover:opacity-90 disabled:opacity-40"
          >
            <ArrowUp className="size-4" />
          </button>
        </div>
      </div>
    </div>
  );
}
