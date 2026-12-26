/** The sky of the farm against known sunrises and moons, in several time zones. Usage: node tests/sky.mjs */
import { build } from 'esbuild';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
const zone = process.argv[2];
if (!zone) {
  const file = join(mkdtempSync(join(tmpdir(), 'sky-')), 'sky.mjs'); await build({ entryPoints: ['ui/core/sky.ts'], bundle: true, format: 'esm', outfile: file, logLevel: 'error' });
  for (const z of ['America/Mexico_City', 'Europe/Madrid', 'America/Lima', 'Asia/Calcutta', 'Europe/Oslo', 'Arctic/Longyearbyen', 'Pacific/Kiritimati', 'UTC']) execFileSync(process.execPath, [process.argv[1], z, file], { env: { ...process.env, TZ: z }, stdio: 'inherit' });
  process.exit(0);
}
const { isNight, moonTime, placeOf, skyAt, sunTimes } = await import(process.argv[3]);
const near = (a, b, by, what) => assert.ok(Math.abs(a - b) <= by, `${zone}, ${what}: ${a}, not ${b}`), offset = new Date().getTimezoneOffset(), p = placeOf(zone, offset);
// From published tables: new moon, full moon.
near(moonTime(303), Date.UTC(2024, 6, 5, 22, 57), 3_600_000, 'new moon'); near(moonTime(303.5), Date.UTC(2024, 6, 21, 10, 17), 3_600_000, 'full moon'); near(moonTime(334), Date.UTC(2027, 0, 7, 20, 24), 3_600_000, 'new moon');
const known = { 'America/Mexico_City': [[2026, 11, 25], 7.12, 18.07], 'Europe/Madrid': [[2026, 5, 21], 6.75, 21.8], 'America/Lima': [[2026, 11, 25], 5.7, 18.52] }[zone];
if (known) { const [a, b] = sunTimes(new Date(...known[0], 12), p); near(a, known[1], 0.15, 'sunrise'); near(b, known[2], 0.15, 'sunset'); }
assert.deepEqual(placeOf('No/Such', 360), { lat: 30, lon: -90 }); assert.deepEqual(placeOf(undefined, 0).lat, 30);
// A whole year, every ten minutes: the clock of the farm never stops or jumps (near the poles sunset can move past midnight), and each kind of eclipse comes once in every month.
let last = skyAt(new Date(2026, 0, 1), p).hour; const seen = { sun: new Set(), moon: new Set() }; let nights = 0, all = 0;
for (let t = +new Date(2026, 0, 1); t < +new Date(2027, 0, 1); t += 600_000) {
  const d = new Date(t), s = skyAt(d, p), step = (s.hour - last + 24) % 24; assert.ok(s.hour >= 0 && s.hour < 24 && s.moon >= 0 && s.moon <= 1, `${zone} ${d}: ${JSON.stringify(s)}`); assert.ok(step < 5 || step > (Math.abs(p.lat) > 60 ? 22.9 : 23.5), `${zone} ${d}: ${last} to ${s.hour}`); last = s.hour;
  if (s.eclipse) { seen[s.eclipse.of].add(d.toDateString()); assert.ok(s.eclipse.of === 'sun' ? !isNight(s.hour) && (s.moon < 0.06 || s.moon > 0.94) : isNight(s.hour) && Math.abs(s.moon - 0.5) < 0.06, `${zone} ${d}: ${JSON.stringify(s)}`); }
  all++; nights += isNight(s.hour);
}
for (const k of ['sun', 'moon']) assert.ok(seen[k].size >= 11 && seen[k].size <= 14, `${zone}, eclipses of the ${k}: ${seen[k].size}`);
console.log(`${zone.padEnd(22)} ok, eclipses ${seen.sun.size} and ${seen.moon.size}, night ${Math.round((nights / all) * 100)} %`);
