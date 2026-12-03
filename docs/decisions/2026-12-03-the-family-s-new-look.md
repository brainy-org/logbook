# The app takes the family's new look from Bosun

The app's text is Inter (with its `cv11` and `ss01` forms) instead of
Geist, and its colours are Bosun's: greys of one cool hue, a teal
(#0b7b71; in the dark theme a bright #34d1bf for text and #2cc0ae as a
fill under dark text), vivid status colours on their tints and a solid red
for an irreversible action. Its notices, folded details and icon-only
buttons follow the patterns the family's UI review proposed
(`apps/logbook/src/index.css`, `src/components/Notice.tsx`,
`form-styles.ts`; docs/app.md).

## Why

Bosun made the change first (its commit 8000246, "One family" and
"Shared patterns" in `bosun/web/CLAUDE.md`): Geist and brainy's greys
read dull to its users, the status colours were muddy and the greys of
three temperatures. The owner asked for the same in brainy, Galley and
logbook, at the same time.

- **From Bosun, not from brainy.** The app copies brainy's tokens, but
  brainy was being changed in the same hour: the values come from Bosun,
  as brainy's own do, so the products land on the same ones.
- **On Tailwind's names.** The pages use `neutral-*`, `red-*`, `amber-*`
  directly, as brainy's do; the values are redefined by role in
  `index.css` rather than the pages rewritten to Bosun's semantic names
  (`surface`, `muted`, `bad`...). A page that copies a class from brainy
  keeps working.
- **Dark text on the dark theme's teal.** White on a teal bright enough
  to read as text on the dark page is 2.3:1; the fill takes `accent-fg`
  (#04201d, 7.5:1). A switch's knob stays white: the track carries the
  state.
- **Left out.** The deletes confirm in the system's own dialog (Tauri's
  `ask`), which cannot take a red button; the app has no dialog of its
  own whose body could be empty. The server's admin page (Rust, its
  typeface served from `crates/server/src/assets`) keeps Geist and its
  colours.
