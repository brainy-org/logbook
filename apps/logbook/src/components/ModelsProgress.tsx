// The transcription getting ready on this computer: downloaded once,
// then loaded. Nothing once it is ready, or with a server.
import { Download } from 'lucide-react';
import { api, size, type ModelsStatus } from '../lib/api.js';
import { t } from '../lib/i18n.js';
import { mutedTextClass, secondaryButtonSmClass } from './form-styles.js';
import { Notice } from './Notice.js';

export function ModelsProgress({ status }: { status: ModelsStatus | null }) {
  if (!status || status.state === 'ready') return null;

  if (status.state === 'failed') {
    return (
      <Notice
        tone="error"
        action={
          <button
            type="button"
            className={`${secondaryButtonSmClass} whitespace-nowrap`}
            onClick={() => void api.loadModels()}
          >
            {t('Try again')}
          </button>
        }
      >
        {t('The download did not finish. Check the connection and try again.')}
      </Notice>
    );
  }

  const share =
    status.state === 'fetching' && status.total > 0
      ? Math.min(1, status.done / status.total)
      : null;
  return (
    <div className="rounded-lg border border-neutral-200 px-4 py-3 text-sm dark:border-neutral-700">
      <div className="flex items-center gap-2">
        <Download className="size-4 shrink-0 text-accent" />
        <span className="font-medium">
          {share !== null ? t('Getting the transcription ready') : t('Almost ready…')}
        </span>
        {share !== null && (
          <span className="ml-auto font-mono text-xs tabular-nums">{Math.floor(share * 100)}%</span>
        )}
      </div>
      <div className="mt-2 h-1.5 overflow-hidden rounded-full bg-neutral-200 dark:bg-neutral-700">
        <div
          className={`h-full rounded-full bg-accent ${share === null ? 'w-full animate-pulse' : 'transition-[width] duration-300'}`}
          style={share === null ? undefined : { width: `${share * 100}%` }}
        />
      </div>
      {status.state === 'fetching' && (
        // The words stay put and the numbers keep their width: only the
        // digits change as the bytes arrive.
        <p className={`mt-1.5 flex justify-between gap-3 text-xs ${mutedTextClass}`}>
          <span>{t('Only the first time')}</span>
          <span className="tabular-nums">
            {t('{done} of {total}', { done: size(status.done), total: size(status.total) })}
          </span>
        </p>
      )}
    </div>
  );
}
