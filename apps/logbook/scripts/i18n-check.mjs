// Every text the pages pass to `t()` against the Italian (src/i18n/it/*.json):
// those not translated, those translated but no longer used, and `t()`
// given something other than a literal, which this cannot read.
// `pnpm i18n:check`; exits 1 on any.
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';

const root = new URL('..', import.meta.url).pathname;
const files = (dir) =>
  readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? files(path) : /\.tsx?$/.test(name) ? [path] : [];
  });

const it = {};
const dir = join(root, 'src/i18n/it');
for (const name of readdirSync(dir).filter((n) => n.endsWith('.json'))) {
  Object.assign(it, JSON.parse(readFileSync(join(dir, name), 'utf8')));
}

const used = new Set();
const problems = [];
// `t(` not preceded by a word character or a dot: not `split(`, `x.t(`.
const call = /(?<![\w.$])t\(\s*/g;
// i18n.ts defines `t()`: its comments are not texts.
for (const file of files(join(root, 'src')).filter((f) => !f.endsWith('lib/i18n.ts'))) {
  const source = readFileSync(file, 'utf8');
  for (const m of source.matchAll(call)) {
    const rest = source.slice(m.index + m[0].length);
    const literal = /^(['"])((?:\\.|(?!\1).)*)\1/s.exec(rest);
    const line = source.slice(0, m.index).split('\n').length;
    if (!literal) {
      problems.push(`${file}:${line}: t() without a string literal`);
      continue;
    }
    const text = JSON.parse(
      '"' + literal[2].replace(/\\'/g, "'").replace(/(?<!\\)"/g, '\\"') + '"',
    );
    used.add(text);
    if (!(text in it)) problems.push(`${file}:${line}: not translated: ${JSON.stringify(text)}`);
  }
}
for (const key of Object.keys(it)) {
  if (!used.has(key)) problems.push(`translated but unused: ${JSON.stringify(key)}`);
}
for (const [key, value] of Object.entries(it)) {
  const vars = (s) =>
    [...s.matchAll(/\{(\w+)\}/g)]
      .map((m) => m[1])
      .sort()
      .join(',');
  if (vars(key) !== vars(value)) problems.push(`placeholders differ: ${JSON.stringify(key)}`);
}
for (const p of problems) console.log(p);
console.log(
  `${used.size} texts, ${Object.keys(it).length} translated, ${problems.length} problems`,
);
process.exit(problems.length ? 1 : 0);
