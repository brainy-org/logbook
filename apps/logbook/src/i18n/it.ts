// The interface in Italian, by its English text (src/lib/i18n.ts). These
// strings are Italian on purpose: they are the translation, data the
// interface shows, not the repository's prose (.claude/rules/language.md).
// One JSON file per group of pages, merged here.

import meeting from './it/meeting.json';
import recording from './it/recording.json';
import settings from './it/settings.json';
import shell from './it/shell.json';

export const it: Record<string, string> = {
  ...shell,
  ...recording,
  ...settings,
  ...meeting,
};
