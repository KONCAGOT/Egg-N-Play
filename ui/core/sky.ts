/** What the sky of the farm shows: it follows the clock and the time zone of this PC. Nothing is asked to anybody and nothing is sent. */
import { ZONES } from './zones';
export type Place = { lat: number; lon: number };
/** `hour`: 6 is always sunrise and 19 sunset. `moon`: 0 new, 0.5 full. `eclipse`: from -1 to 1, and 0 is its middle. */
export type SkyNow = { hour: number; moon: number; south: boolean; eclipse?: { of: 'sun' | 'moon'; at: number } };
const DAY = 86_400_000, RAD = Math.PI / 180;
export const RISE = 6, SET = 19, NIGHT: [number, number] = [5.4, 19.6];
export const isNight = (hour: number) => hour < NIGHT[0] || hour >= NIGHT[1];

/** The city that gives its name to the zone. Without one, a mild place at the right longitude. */
export function placeOf(zone: string | undefined, offsetMinutes: number): Place {
  const i = zone?.indexOf('/') ?? -1, city = i > 0 ? ZONES[zone!.slice(0, i)]?.split(',').map((c) => c.split(' ')).find((c) => c[0] === zone!.slice(i + 1)) : undefined;
  return city ? { lat: +city[1], lon: +city[2] } : { lat: 30, lon: -offsetMinutes / 4 };
}
/** Sunrise and sunset as local hours. Near the poles there is always at least one hour of each. */
export function sunTimes(d: Date, p: Place): [number, number] {
  const day = (Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()) - Date.UTC(d.getFullYear(), 0, 0)) / DAY, g = (2 * Math.PI * (day - 1)) / 365;
  const eq = 229.18 * (0.000075 + 0.001868 * Math.cos(g) - 0.032077 * Math.sin(g) - 0.014615 * Math.cos(2 * g) - 0.040849 * Math.sin(2 * g));
  const tilt = 0.006918 - 0.399912 * Math.cos(g) + 0.070257 * Math.sin(g) - 0.006758 * Math.cos(2 * g) + 0.000907 * Math.sin(2 * g) - 0.002697 * Math.cos(3 * g) + 0.00148 * Math.sin(3 * g);
  const c = Math.cos(90.833 * RAD) / (Math.cos(p.lat * RAD) * Math.cos(tilt)) - Math.tan(p.lat * RAD) * Math.tan(tilt);
  const half = Math.min(11.5, Math.max(0.5, Math.acos(Math.min(1, Math.max(-1, c))) / RAD / 15)), noon = (720 - 4 * p.lon - eq - d.getTimezoneOffset()) / 60;
  return [noon - half, noon + half];
}
/** The time of new moon number k (0 was in January 2000), or of the full moon with k + 0.5. Right to about half an hour. */
export function moonTime(k: number): number {
  const m = (2.5534 + 29.1053567 * k) * RAD, n = (201.5643 + 385.81693528 * k) * RAD, f = (160.7108 + 390.67050284 * k) * RAD, full = Math.abs(k % 1) === 0.5;
  const fix = (full ? -0.40614 : -0.4072) * Math.sin(n) + (full ? 0.17302 : 0.17241) * Math.sin(m) + 0.016 * Math.sin(2 * n) + 0.0104 * Math.sin(2 * f) + 0.0074 * Math.sin(n - m) - 0.0051 * Math.sin(n + m);
  return (2451550.09766 + 29.530588861 * k + fix - 2440587.5) * DAY - 70_000;
}
const moonNumber = (t: number) => Math.round((t / DAY + 2440587.5 - 2451550.09766) / 29.530588861);
const sameDay = (a: number, b: Date) => new Date(a).toDateString() === b.toDateString();

export function skyAt(d: Date, p: Place): SkyNow {
  const clock = d.getHours() + d.getMinutes() / 60 + d.getSeconds() / 3600, [rise, set] = sunTimes(d, p), long = set - rise, wrap = (x: number) => ((x % 24) + 24) % 24;
  const since = wrap(clock - rise), hour = since < long ? RISE + (since / long) * (SET - RISE) : wrap(SET + ((since - long) / (24 - long)) * (24 - SET + RISE));
  let k = moonNumber(d.getTime()); if (moonTime(k) > d.getTime()) k--;
  const a = moonTime(k), b = moonTime(k + 1), out: SkyNow = { hour, moon: (d.getTime() - a) / (b - a), south: p.lat < 0 };
  // As in the real sky, the sun is only covered at new moon and the moon at full moon. On the farm it happens every time.
  const sun = (hour - 12.5) / 0.9, moon = (hour - 22) / 0.9;
  if (Math.abs(sun) < 1 && [a, b].some((t) => sameDay(t, d))) out.eclipse = { of: 'sun', at: sun };
  if (Math.abs(moon) < 1 && [k - 0.5, k + 0.5].some((n) => sameDay(moonTime(n), d))) out.eclipse = { of: 'moon', at: moon };
  return out;
}
