/** Paints the sky and hills in very few big pixels. The hour of the farm picks the colors: 6 is sunrise and 19 sunset. */
import { isNight, NIGHT, RISE, SET, type SkyNow } from '../core/sky';
type RGB = [number, number, number];
type Ctx = CanvasRenderingContext2D;
const h = (s: string): RGB => [0, 2, 4].map((i) => parseInt(s.slice(i, i + 2), 16)) as RGB;
/** hour, then: top of the sky, middle, horizon, far hills, near hills */
const KEYS: [number, ...RGB[]][] = ([
  [0, '0f1538 1b2452 2f3a72 1f2c54 1b3829'], [4.4, '1a2150 3a3a78 6a5590 2b3563 234630'], [5.5, '3b4a8e a0689a ff9a80 5a5a8a 35603a'], [6.6, '5f86cc f0a890 ffd98a 7d8fa6 559048'], [8, '67b2e8 a9dcf5 fdeec0 86b69c 66a845'], [12.5, '4fa6e6 8fd0f5 d4f1fb 8cc49a 70b548'],
  [16, '5caae4 a4d8f2 e6f0dc 8abd92 69aa44'], [17.6, '5f8cd0 f0b878 ffd27a 8a9a90 6b9a40'], [18.8, '5a4f98 d8607a ffa050 6c5a80 4c7038'], [19.6, '332f6c 7a4a8c d87a80 44406f 335639'], [20.7, '161c48 2a2f66 54508c 283463 213f2e'], [24, '0f1538 1b2452 2f3a72 1f2c54 1b3829'],
] as [number, string][]).map(([t, c]) => [t, ...c.split(' ').map(h)]);
const mix = (a: RGB, b: RGB, t: number): RGB => a.map((v, i) => Math.round(v + (b[i] - v) * t)) as RGB;
const css = (c: RGB) => `rgb(${c.join(',')})`;
const noise = (i: number) => { const x = Math.sin(i * 127.1) * 43758.5453; return x - Math.floor(x); };
const box = (c: Ctx, col: string, x: number, y: number, w: number, hh: number) => { c.fillStyle = col; c.fillRect(x, y, w, hh); };
const clamp = (x: number) => Math.min(1, Math.max(0, x));
/** From 0 to 1 while `x` goes from `a` to `b`. */
const ramp = (x: number, a: number, b: number) => clamp((x - a) / (b - a));

type Look = { sky: [RGB, RGB, RGB]; far: RGB; near: RGB; dark: number; stars: number; shade: number };
function look(s: SkyNow): Look {
  let k = 0; while (k < KEYS.length - 2 && s.hour >= KEYS[k + 1][0]) k++;
  const a = KEYS[k], b = KEYS[k + 1], t = ramp(s.hour, a[0], b[0]); let [top, mid, low, far, near] = [1, 2, 3, 4, 5].map((i) => mix(a[i] as RGB, b[i] as RGB, t));
  let dark = Math.max(ramp(s.hour, 17.4, 20.5), 1 - ramp(s.hour, 4.4, 6.8)), stars = Math.max(ramp(s.hour, 19, 20.4), 1 - ramp(s.hour, 4.6, 5.9)), shade = 0;
  if (s.eclipse) {
    // The day turns into a short evening. The night only gets a little redder.
    shade = clamp(1 - Math.abs(s.eclipse.at)) ** 1.5;
    const c = (s.eclipse.of === 'sun' ? ['141a44', '3b2f66', 'e08a5a', '3a3f66', '2b4a34'] : ['120d2c', '2a1a42', '5a3058', '241f46', '1b3229']).map(h), n = s.eclipse.of === 'sun' ? ramp(shade, 0, 0.75) : shade * 0.8;
    [top, mid, low, far, near] = [top, mid, low, far, near].map((v, i) => mix(v, c[i], n));
    if (s.eclipse.of === 'sun') { dark = Math.max(dark, n * 0.75); stars = Math.max(stars, ramp(shade, 0.45, 0.8)); }
  }
  return { sky: [top, mid, low], far, near, dark, stars, shade };
}

// ---- What only changes with the hour is kept as two pictures: the sky, and the hills in front of it ----
type Still = { id: string; back: HTMLCanvasElement; front: HTMLCanvasElement; look: Look; mill: [number, number] };
function still(W: number, H: number, s: SkyNow, millX: number): Still {
  const l = look(s), make = () => { const c = document.createElement('canvas'); c.width = W; c.height = H; return c; }, back = make(), front = make(), b = back.getContext('2d')!, f = front.getContext('2d')!;
  const land = Math.min(H, Math.round(H * 0.78)), bands = 14, tint = (c: string) => css(mix(h(c), [22, 24, 66], l.dark * 0.6));
  const at = (i: number) => css(i / (bands - 1) < 0.5 ? mix(l.sky[0], l.sky[1], (i / (bands - 1)) * 2) : mix(l.sky[1], l.sky[2], (i / (bands - 1)) * 2 - 1));
  for (let i = 0; i < bands; i++) {
    const y = Math.floor((i * land) / bands), n = Math.ceil(land / bands) + 1; box(b, at(i), 0, y, W, i === bands - 1 ? H - y : n);
    // Loose dots join each stripe with the next one.
    if (i > 0) { b.fillStyle = at(i); for (let x = i % 2; x < W; x += 2) b.fillRect(x, y - 1, 1, 1); }
  }
  for (let i = 0; i < W; i++) { const y = Math.round(H * 0.66 + Math.sin(i / 23) * 5 + Math.sin(i / 9 + 2) * 2); box(f, css(l.far), i, y, 1, H - y); box(f, css(mix(l.far, l.sky[2], 0.35)), i, y, 1, 1); }
  const ground = (x: number) => Math.round(H * 0.77 + Math.sin(x / 31 + 1) * 3), my = ground(millX + 3), hx = millX - 17, hy = ground(hx + 6);
  // A mill and a little barn. Their windows light up in the dark.
  const lit = l.dark > 0.45, glass = lit ? '#ffd86a' : tint('5b6f8c');
  box(f, tint('4a2c1d'), millX, my - 13, 7, 15); box(f, tint('efe0c0'), millX + 1, my - 12, 5, 14); box(f, tint('cdb68b'), millX + 4, my - 12, 2, 14); box(f, tint('4a2c1d'), millX + 1, my - 15, 5, 2); box(f, tint('b23a2e'), millX + 1, my - 14, 5, 2); box(f, glass, millX + 3, my - 6, 1, 2);
  box(f, tint('4a2c1d'), hx, hy - 6, 13, 8); box(f, tint('b23a2e'), hx + 1, hy - 5, 11, 7); for (let i = 0; i < 4; i++) box(f, tint(i ? '7c4a2c' : '4a2c1d'), hx - 1 + i * 2, hy - 6 - i, 15 - i * 4, 1); box(f, glass, hx + 3, hy - 3, 2, 2); box(f, tint('5c371f'), hx + 8, hy - 3, 3, 5);
  const edge = css(mix(l.near, [255, 255, 200], 0.18 * (1 - l.dark * 0.6))), deep = css(mix(l.near, [10, 30, 20], 0.25));
  for (let i = 0; i < W; i++) { const y = ground(i); box(f, css(l.near), i, y, 1, H - y); box(f, edge, i, y, 1, 1); if (noise(i + 500) > 0.86) box(f, deep, i, y + 2 + Math.floor(noise(i) * 5), 1, 2); }
  // Fence along the bottom edge.
  for (let i = 4; i < W; i += 14) { box(f, tint('4a2c1d'), i - 1, H - 13, 5, 13); box(f, tint('b57a45'), i, H - 12, 3, 12); box(f, tint('d39a5c'), i, H - 12, 1, 12); }
  for (const y of [H - 9, H - 4]) { box(f, tint('4a2c1d'), 0, y - 1, W, 4); box(f, tint('a56c3b'), 0, y, W, 2); box(f, tint('c98d52'), 0, y, W, 1); }
  return { id: '', back, front, look: l, mill: [millX + 3, my - 12] };
}
let kept: Still | undefined;

/** `tick` grows 8 times a second. With 0 the picture is still. */
export function paintScene(ctx: Ctx, W: number, H: number, s: SkyNow, tick: number, lane: [number, number]) {
  const millX = Math.round(lane[0] + (lane[1] - lane[0]) * 0.72), id = [W, H, s.hour.toFixed(2), s.eclipse?.of, s.eclipse?.at.toFixed(2), millX].join();
  if (kept?.id !== id) kept = { ...still(W, H, s, millX), id };
  const { look: l, back, front, mill } = kept, night = isNight(s.hour), low = H * 0.6;
  ctx.globalAlpha = 1; ctx.drawImage(back, 0, 0);

  if (l.stars > 0) for (let i = 0; i < W / 6; i++) {
    const blink = noise(i + 300) > 0.6 && Math.sin(tick / (5 + noise(i) * 9) + i) > 0.55, big = noise(i) > 0.93, x = Math.floor(noise(i + 9) * W), y = Math.floor(noise(i + 77) * H * 0.62);
    ctx.globalAlpha = l.stars * (blink ? 0.35 : 1); box(ctx, noise(i) > 0.7 ? '#fff6dc' : '#aeb7e6', x, y, 1, 1);
    if (big && !blink) { ctx.globalAlpha = l.stars * 0.45; box(ctx, '#fff6dc', x - 1, y, 3, 1); box(ctx, '#fff6dc', x, y - 1, 1, 3); }
  }
  // A shooting star now and then.
  const turn = Math.floor(tick / 130), fall = tick % 130;
  if (tick > 0 && l.stars > 0.8 && fall < 9) for (let i = 0; i < 9; i++) { ctx.globalAlpha = (1 - i / 9) * l.stars; box(ctx, i ? '#cfd8ff' : '#ffffff', Math.floor(noise(turn) * W * 0.8 + W * 0.1) + fall * 4 - i, Math.floor(noise(turn + 5) * H * 0.2) + fall * 2 - (i >> 1), 1, 1); }
  ctx.globalAlpha = 1;

  // Both cross the free sky from left to right, and come up and go down behind the hills.
  const room = Math.max(0, lane[1] - lane[0] - 24), path = (p: number): [number, number] => [Math.round((lane[0] + lane[1]) / 2 + room * (p - 0.5)), Math.round(H * 0.8 - Math.min(H * 0.56, H * 0.8 - 14) * Math.sin(Math.PI * clamp(p)) ** 0.7)];
  const day = (s.hour - RISE + 0.45) / (SET - RISE + 0.9); if (day > 0 && day < 1) sun(ctx, ...path(day), H, tick, s, l);
  const dusk = NIGHT[1] - 0.5, dark = ((s.hour - dusk + 24) % 24) / (24 - dusk + NIGHT[0] + 0.3); if (dark < 1) moon(ctx, ...path(dark), s, l);

  if (!night && s.hour > 6.6 && s.hour < 18.6 && l.shade < 0.3) birds(ctx, W, H, tick);
  const white = mix(mix([255, 255, 255], l.sky[1], 0.12 + l.dark * 0.5), l.sky[2], ramp(l.dark, 0.05, 0.4) * 0.45), under = mix(white, l.sky[0], 0.22);
  for (let i = 0; i < 7; i++) { ctx.globalAlpha = 0.92 - l.dark * 0.5; const w = 18 + Math.floor(noise(i + 3) * 18), x = Math.floor((noise(i + 21) * (W + 60) + (tick / 8) * (0.5 + noise(i) * 1.2)) % (W + 60)) - 40; cloud(ctx, x, Math.floor(H * (0.08 + noise(i + 40) * 0.36)), w, css(white), css(under)); }
  ctx.globalAlpha = 1; ctx.drawImage(front, 0, 0);

  // The sails take four steps to look the same again.
  const step = (Math.floor(tick / 3) % 4) * (Math.PI / 8), sail = css(mix(h('fff6dc'), [40, 44, 96], l.dark * 0.55)), pole = css(mix(h('5c371f'), [22, 24, 66], l.dark * 0.6));
  for (let q = 0; q < 4; q++) for (let r = 1; r < 9; r++) { const a = step + (q * Math.PI) / 2 + Math.PI / 8, x = mill[0] + Math.round(Math.cos(a) * r), y = mill[1] + Math.round(Math.sin(a) * r); box(ctx, r < 3 ? pole : sail, x, y, 1, 1); if (r > 3) box(ctx, pole, x + Math.round(Math.cos(a + 1.57)), y + Math.round(Math.sin(a + 1.57)), 1, 1); }
  box(ctx, pole, mill[0], mill[1], 1, 1);

  // Mist over the fields when the day begins.
  const mist = ramp(s.hour, 4.8, 5.8) * (1 - ramp(s.hour, 7, 8.2));
  if (mist > 0) for (let i = 0; i < 5; i++) { ctx.globalAlpha = mist * 0.3; const w = Math.floor(W * (0.2 + noise(i + 60) * 0.2)); box(ctx, '#fff0e6', Math.floor((noise(i + 70) * (W + w) + (tick / 8) * (0.4 + noise(i))) % (W + w)) - w, Math.floor(H * 0.7) + i * 2, w, 1 + (i % 2)); }
  // Fireflies.
  if (l.dark > 0.75 && tick > 0) for (let i = 0; i < W / 26; i++) { const g = Math.sin(tick / (6 + noise(i + 90) * 8) + i * 2); if (g < 0.1) continue; ctx.globalAlpha = Math.min(1, g * 1.3) * ramp(l.dark, 0.75, 1); box(ctx, '#ffe97a', Math.floor(noise(i + 91) * W + Math.sin(tick / 21 + i) * 6), Math.floor(low + noise(i + 92) * H * 0.2 + Math.sin(tick / 13 + i * 3) * 2), 1, 1); }
  ctx.globalAlpha = 1;
}

function sun(c: Ctx, x: number, y: number, H: number, tick: number, s: SkyNow, l: Look) {
  const down = ramp(y, H * 0.32, H * 0.68), gold = mix(h('ffe26a'), h('ff8a3c'), down), core = mix(h('fff6c4'), h('ffd070'), down), r = down > 0.5 ? 8 : 7, e = s.eclipse?.of === 'sun' ? s.eclipse.at : undefined, full = e !== undefined && Math.abs(e) < 0.12;
  c.globalAlpha = 0.16 * (1 - l.shade * 0.7); disc(c, x, y, r + 7, css(gold)); c.globalAlpha *= 1.7; disc(c, x, y, r + 4, css(gold)); c.globalAlpha = 1;
  // Rays that turn, or the white crown of the eclipse.
  const turn = Math.floor(tick / 5) % 2; c.globalAlpha = full ? 0.95 : 1 - l.shade;
  for (let q = 0; q < 8; q++) { const a = (q + turn / 2) * (Math.PI / 4), long = full ? 5 + ((q + turn) % 2) * 3 : 3; for (let i = 2; i < 2 + long; i++) box(c, full ? '#fff6e6' : css(gold), x + Math.round(Math.cos(a) * (r + i)), y + Math.round(Math.sin(a) * (r + i)), 1, 1); }
  c.globalAlpha = 1; if (full) disc(c, x, y, r + 1, '#fff6e6'); disc(c, x, y, r, css(gold)); disc(c, x - 1, y - 1, r - 3, css(core));
  // The moon passes in front. Outside the sun it cannot be seen.
  if (e !== undefined) { const mx = x + Math.round(e * r * 2.2); each(r, (dx, dy) => { const ix = mx + dx - x; if (ix * ix + dy * dy <= r * r + r) box(c, '#10142e', mx + dx, y + dy, 1, 1); }); if (e > 0.06 && e < 0.2 || e < -0.06 && e > -0.2) { const g = x - Math.sign(e) * r; box(c, '#ffffff', g - 1, y - 1, 3, 3); box(c, '#ffffff', g - 3, y, 7, 1); box(c, '#ffffff', g, y - 3, 1, 7); } }
}
const SPOTS = new Set(['-3,-2', '-2,-2', '-3,-1', '2,-4', '1,2', '2,2', '1,3', '-1,5', '4,1']);
function moon(c: Ctx, x: number, y: number, s: SkyNow, l: Look) {
  const r = 7, e = s.eclipse?.of === 'moon' ? s.eclipse.at : undefined, side = (s.moon < 0.5 ? 1 : -1) * (s.south ? -1 : 1), edge = Math.cos(2 * Math.PI * s.moon), dull = css(mix(l.sky[0], [150, 160, 210], 0.22));
  c.globalAlpha = 0.1; disc(c, x, y, r + 5, '#f4efd2'); c.globalAlpha = 1;
  each(r, (dx, dy, w) => {
    const lit = dx * side >= edge * w - 0.01, spot = SPOTS.has(`${dx},${dy}`); let col = lit ? (spot ? '#d6cfae' : dx + dy < -5 ? '#fffbe8' : '#f4efd2') : dull;
    // The round shadow of the Earth comes from one side and leaves by the other, with a copper light inside.
    if (lit && e !== undefined) { const ix = dx - e * 26; if (ix * ix + dy * dy < 17 * 17) col = spot ? '#8c2f26' : ix * ix + dy * dy < 11 * 11 ? '#b8452f' : '#d9694a'; }
    box(c, col, x + dx, y + dy, 1, 1);
  });
}
/** A small flock that crosses the sky, rests, and comes back. */
function birds(c: Ctx, W: number, H: number, tick: number) {
  if (!tick) return;
  const round = W + 260, n = Math.floor(tick / round), x0 = (tick % round) - 30, y0 = H * (0.2 + noise(n + 11) * 0.18), dir = n % 2 ? -1 : 1;
  for (let i = 0; i < 5; i++) { const d = Math.abs(i - 2), x = Math.round(dir > 0 ? x0 - d * 6 : W - x0 + d * 6), y = Math.round(y0 + (i - 2) * 3 + Math.sin(tick / 9 + i) * 1.4), up = Math.floor(tick / 2 + i) % 4 < 2; box(c, '#3d3552', x, y, 1, 1); box(c, '#3d3552', x - 1, y - (up ? 1 : 0), 1, 1); box(c, '#3d3552', x + 1, y - (up ? 1 : 0), 1, 1); box(c, '#3d3552', x - 2, y + (up ? -1 : 1), 1, 1); box(c, '#3d3552', x + 2, y + (up ? -1 : 1), 1, 1); }
}
function each(r: number, f: (dx: number, dy: number, w: number) => void) { for (let j = -r; j <= r; j++) { const w = Math.floor(Math.sqrt(r * r + r - j * j)); if (w > 0) for (let i = -w; i <= w; i++) f(i, j, w); } }
function disc(c: Ctx, x: number, y: number, r: number, col: string) { c.fillStyle = col; for (let j = -r; j <= r; j++) { const w = Math.floor(Math.sqrt(r * r + r - j * j)); if (w > 0) c.fillRect(x - w, y + j, w * 2 + 1, 1); } }
function cloud(c: Ctx, x: number, y: number, w: number, col: string, sh: string) { c.fillStyle = col; c.fillRect(x + 4, y, Math.floor(w * 0.4), 2); c.fillRect(x + 2, y + 2, w - 6, 2); c.fillRect(x, y + 4, w, 3); c.fillStyle = sh; c.fillRect(x + 1, y + 7, w - 3, 1); }
