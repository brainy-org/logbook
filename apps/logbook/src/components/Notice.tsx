// A notice in a page and something folded away, as the family has them
// (bosun/web/app/src/components/ui.tsx, "Shared patterns" in bosun/web/CLAUDE.md).
import type { ReactNode } from 'react';
import { ChevronRight, CircleX, Info, TriangleAlert } from 'lucide-react';

export type NoticeTone = 'info' | 'warn' | 'error';

const tones: Record<NoticeTone, { box: string; icon: string; Icon: typeof Info }> = {
  info: {
    box: 'border-blue-600/25 bg-blue-50 dark:bg-blue-950',
    icon: 'text-blue-600',
    Icon: Info,
  },
  warn: {
    box: 'border-amber-600/30 bg-amber-50 dark:bg-amber-950',
    icon: 'text-amber-600',
    Icon: TriangleAlert,
  },
  error: {
    box: 'border-red-600/30 bg-red-50 dark:bg-red-950',
    icon: 'text-red-600',
    Icon: CircleX,
  },
};

/**
 * A notice in a page. Its tone is its meaning: `error` only when something
 * failed, `warn` for what will fail or needs a look, `info` for a step to
 * take or news. The text stays body text on the tint; the icon carries the
 * colour. Its action is a button passed as `action`, never a link inside
 * the sentence.
 */
export function Notice({
  tone,
  children,
  action,
  icon,
  className = '',
}: {
  tone: NoticeTone;
  children: ReactNode;
  action?: ReactNode;
  icon?: ReactNode;
  className?: string;
}) {
  const { box, icon: iconClass, Icon } = tones[tone];
  return (
    <div
      role={tone === 'info' ? 'status' : 'alert'}
      className={`flex flex-wrap items-start gap-x-3 gap-y-2 rounded-md border px-3 py-2 text-sm ${box} ${className}`}
    >
      <span className={`mt-0.5 shrink-0 ${iconClass}`} aria-hidden>
        {icon ?? <Icon className="size-4" />}
      </span>
      <div className="min-w-0 flex-1 basis-56 break-words">{children}</div>
      {action && (
        <div className="flex shrink-0 flex-wrap items-center gap-2 max-sm:w-full max-sm:pl-7">
          {action}
        </div>
      )}
    </div>
  );
}

/**
 * Something folded away (an error's details): one chevron that turns, the
 * same everywhere, instead of a "Show"/"Hide" link or the browser's triangle.
 */
export function Disclosure({
  summary,
  children,
  className = '',
}: {
  summary: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <details className={`group/disclosure ${className}`}>
      <summary className="inline-flex cursor-pointer list-none items-center gap-1.5 rounded-md text-xs font-medium text-neutral-500 select-none hover:text-neutral-800 dark:hover:text-neutral-200 [&::-webkit-details-marker]:hidden">
        <ChevronRight
          className="size-3.5 shrink-0 transition-transform group-open/disclosure:rotate-90"
          aria-hidden
        />
        {summary}
      </summary>
      {children}
    </details>
  );
}
