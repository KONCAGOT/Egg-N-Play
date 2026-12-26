/** Writes ui/core/zones.ts: where each time zone is, in whole degrees. Only needed when zones change. Usage: node scripts/zones.mjs [/usr/share/zoneinfo] */
import { readFileSync, writeFileSync } from 'node:fs';
const from = process.argv[2] ?? '/usr/share/zoneinfo', at = {};
const deg = (s) => { const n = s.slice(1), d = n.length % 2 ? 3 : 2; return Math.round((s[0] === '-' ? -1 : 1) * (+n.slice(0, d) + +n.slice(d, d + 2) / 60)); };
for (const l of readFileSync(`${from}/zone.tab`, 'utf8').split('\n')) { if (!l || l[0] === '#') continue; const [, c, name] = l.split('\t'), m = c.match(/^([+-]\d+)([+-]\d+)$/); at[name] = `${deg(m[1])} ${deg(m[2])}`; }
// Browsers still use some old names, such as Asia/Calcutta.
for (const l of readFileSync(`${from}/tzdata.zi`, 'utf8').split('\n')) { const [k, to, name] = l.split(' '); if (k === 'L' && at[to] && name.includes('/')) at[name] ??= at[to]; }
const by = {}; for (const n of Object.keys(at).sort()) { const i = n.indexOf('/'); (by[n.slice(0, i)] ??= []).push(`${n.slice(i + 1)} ${at[n]}`); }
writeFileSync('ui/core/zones.ts', `/** Made by scripts/zones.mjs from the public domain tz database: city, latitude, longitude. */\nexport const ZONES: Record<string, string> = {\n${Object.entries(by).map(([k, v]) => `  ${k}: '${v.join(',')}',`).join('\n')}\n};\n`);
console.log(Object.keys(at).length, 'zones');
