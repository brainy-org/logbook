// The interface's language: the system's (src-tauri language.rs), Italian
// when the system speaks Italian, English otherwise. The English text is
// the key: `t('Settings')` is that text in English, its translation in
// src/i18n/it.ts in Italian, and the English again for a text not
// translated yet (`pnpm i18n:check` lists those). Only the interface
// follows it: transcripts, reports, speaker labels ("Speaker 2") and the
// errors the app sends stay as they are.

import { it } from '../i18n/it.js';

export type Language = 'en' | 'it';

let language: Language = 'en';

/** Set once, before the first page is drawn (main.tsx). */
export function setLanguage(code: string) {
  language = code.toLowerCase().split(/[-_]/)[0] === 'it' ? 'it' : 'en';
  document.documentElement.lang = language;
}

export function currentLanguage(): Language {
  return language;
}

/** The locale dates and numbers are written in: the interface's language, in the system's region. */
export function locale(): string {
  return language === 'it' ? 'it-IT' : 'en-US';
}

/**
 * `text` in the interface's language, its `{name}`s replaced by `vars`.
 * `text` is always a literal: `pnpm i18n:check` reads them from the sources.
 * A word that translates two ways takes a context before `::`, never shown
 * in English: `t('sort::Name')` (Nome) beside `t('Name')` (Assegna, the
 * naming button).
 */
export function t(text: string, vars?: Record<string, string | number>): string {
  const out = (language === 'it' && it[text]) || text.replace(/^[\w-]+::/, '');
  if (!vars) return out;
  return out.replace(/\{(\w+)\}/g, (all, name: string) =>
    name in vars ? String(vars[name]) : all,
  );
}
