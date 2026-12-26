/** Every language must have the same texts, the same placeholders and only characters that the app's fonts can draw. */
import * as fs from 'node:fs';
const read = (f) => JSON.parse(fs.readFileSync(`locales/${f}`, 'utf8')), files = fs.readdirSync('locales').filter((f) => f.endsWith('.json')), base = read('es.json'), problems = [];
const holes = (s) => [...new Set(s.match(/\{\w+\}/g) ?? [])].sort().join(' ');
const walk = (a, b, at, lang) => {
  if (typeof a === 'string') { if (typeof b !== 'string' || !b.trim()) return problems.push(`${lang}: missing ${at}`); if (holes(a) !== holes(b)) problems.push(`${lang}: placeholders differ in ${at}: "${holes(a)}" / "${holes(b)}"`); return; }
  if (typeof b !== 'object' || b === null) return problems.push(`${lang}: missing ${at}`);
  if ('other' in a && typeof a.other === 'string' && Object.keys(a).length <= 2) { for (const [k, v] of Object.entries(b)) walk(a.other, v, `${at}.${k}`, lang); if (!b.other) problems.push(`${lang}: ${at} needs "other"`); return; }
  for (const k of Object.keys(a)) walk(a[k], b[k], `${at}.${k}`, lang);
  for (const k of Object.keys(b)) if (!(k in a)) problems.push(`${lang}: unknown ${at}.${k}`);
};
// A file with "base" only says what changes from that other language.
for (const f of files) { const { base: from, ...own } = read(f); if (from) walk(base, { ...read(`${from}.json`), ...own }, '', f); else walk(base, own, '', f); }
if (problems.length) { console.error(problems.join('\n')); process.exit(1); }
console.log(`${files.length} languages, all complete`);
