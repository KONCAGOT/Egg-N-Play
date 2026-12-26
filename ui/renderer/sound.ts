/**
 * Every sound is made on the spot from simple waves, like in old game consoles. There are no audio files.
 */
export type Sound = 'tap' | 'tab' | 'on' | 'off' | 'open' | 'close' | 'ok' | 'error' | 'plant' | 'start' | 'online' | 'stop' | 'crash' | 'join' | 'leave' | 'copy';
/** wave, frequency, start, length, loudness, and the frequency to slide to */
type Note = [OscillatorType | 'noise', number, number, number, number, number?];
const C5 = 523.25, D5 = 587.33, E5 = 659.26, G5 = 783.99, A5 = 880, C6 = 1046.5, E6 = 1318.5, G4 = 392, E4 = 329.63, C4 = 261.63, A4 = 440;
export const SOUNDS: Record<Sound, Note[]> = {
  tap: [['square', 620, 0, 0.035, 0.16, 520], ['noise', 2400, 0, 0.012, 0.1]],
  tab: [['triangle', 440, 0, 0.05, 0.34, 600]],
  on: [['square', C5, 0, 0.05, 0.14], ['square', G5, 0.05, 0.08, 0.14]],
  off: [['square', G5, 0, 0.05, 0.14], ['square', C5, 0.05, 0.08, 0.14]],
  open: [['triangle', 330, 0, 0.09, 0.36, 660], ['noise', 900, 0, 0.06, 0.07]],
  close: [['triangle', 600, 0, 0.09, 0.3, 300]],
  copy: [['square', A5, 0, 0.04, 0.12], ['square', E6, 0.045, 0.06, 0.12]],
  ok: [['square', E5, 0, 0.07, 0.14], ['square', A5, 0.075, 0.13, 0.14], ['triangle', A4, 0.075, 0.18, 0.3]],
  error: [['square', 196, 0, 0.12, 0.17], ['square', 147, 0.13, 0.22, 0.17], ['triangle', 98, 0.13, 0.24, 0.35]],
  // Shovel, seeds, then a little sprout.
  plant: [['noise', 700, 0, 0.09, 0.3], ['noise', 500, 0.13, 0.09, 0.26], ['square', 1200, 0.3, 0.03, 0.1], ['square', 1400, 0.36, 0.03, 0.1], ['square', 1100, 0.42, 0.03, 0.1], ['triangle', 300, 0.52, 0.2, 0.4, 900]],
  start: [['triangle', C4, 0, 0.09, 0.4], ['triangle', E4, 0.09, 0.09, 0.4], ['triangle', G4, 0.18, 0.09, 0.4], ['triangle', C5, 0.27, 0.16, 0.4]],
  // A small harvest tune, and the chick says hello.
  online: [['square', G5, 0, 0.09, 0.13], ['square', C6, 0.1, 0.09, 0.13], ['square', D5 * 2, 0.2, 0.09, 0.13], ['square', E6, 0.3, 0.26, 0.13], ['triangle', C5, 0, 0.28, 0.32], ['triangle', G4, 0.3, 0.3, 0.32], ['sine', 2300, 0.66, 0.05, 0.22, 3100], ['sine', 2500, 0.75, 0.07, 0.22, 3400]],
  stop: [['triangle', G4, 0, 0.1, 0.36], ['triangle', E4, 0.1, 0.1, 0.36], ['triangle', C4, 0.2, 0.22, 0.36]],
  crash: [['noise', 420, 0, 0.3, 0.36], ['square', 220, 0.02, 0.14, 0.15, 160], ['square', 165, 0.18, 0.3, 0.15, 90]],
  join: [['square', C5, 0, 0.06, 0.13], ['square', E5, 0.07, 0.06, 0.13], ['square', G5, 0.14, 0.12, 0.13]],
  leave: [['square', G5, 0, 0.06, 0.11], ['square', E5, 0.07, 0.06, 0.11], ['square', C5, 0.14, 0.12, 0.11]],
};

let noise: AudioBuffer | null = null;
export function schedule(ctx: BaseAudioContext, out: AudioNode, name: Sound, at: number) {
  for (const [wave, freq, start, len, loud, to] of SOUNDS[name]) {
    const t0 = at + start, g = ctx.createGain();
    g.gain.setValueAtTime(0.0001, t0); g.gain.linearRampToValueAtTime(loud, t0 + 0.004); g.gain.setValueAtTime(loud, t0 + len * 0.55); g.gain.exponentialRampToValueAtTime(0.0001, t0 + len);
    g.connect(out);
    if (wave === 'noise') {
      if (!noise || noise.sampleRate !== ctx.sampleRate) { noise = ctx.createBuffer(1, ctx.sampleRate / 2, ctx.sampleRate); const d = noise.getChannelData(0); let x = 1; for (let i = 0; i < d.length; i++) { x = (x * 16807) % 2147483647; d[i] = (x / 2147483647) * 2 - 1; } }
      const s = ctx.createBufferSource(), f = ctx.createBiquadFilter(); s.buffer = noise; f.type = 'bandpass'; f.frequency.value = freq; f.Q.value = 0.8; s.connect(f).connect(g); s.start(t0); s.stop(t0 + len);
    } else {
      const o = ctx.createOscillator(); o.type = wave; o.frequency.setValueAtTime(freq, t0); if (to) o.frequency.exponentialRampToValueAtTime(to, t0 + len); o.connect(g); o.start(t0); o.stop(t0 + len + 0.01);
    }
  }
}

let ctx: AudioContext | null = null, master: GainNode | null = null, rest = 0;
let enabled = false, volume = 0.6;
const last: Partial<Record<Sound, number>> = {};
export function setSound(on: boolean, vol: number) { enabled = on; volume = Math.min(1, Math.max(0, vol)); if (master) master.gain.value = volume; }
export function play(name: Sound) {
  if (!enabled || volume === 0) return;
  // The same sound twice in the same instant would only be louder.
  const now = performance.now(); if (now - (last[name] ?? -1e9) < 60) return; last[name] = now;
  if (!ctx) { ctx = new AudioContext(); master = ctx.createGain(); master.gain.value = volume; master.connect(ctx.destination); }
  void ctx.resume();
  schedule(ctx, master!, name, ctx.currentTime + 0.01);
  // The audio device goes back to sleep when nothing plays, so it uses no CPU.
  clearTimeout(rest); rest = window.setTimeout(() => void ctx?.suspend(), 2500);
}

/** Draws every sound in memory and measures it. Used by the automatic tests. */
export async function measure() {
  const r: Record<string, { peak: number; rms: number }> = {};
  for (const k of Object.keys(SOUNDS) as Sound[]) {
    const c = new OfflineAudioContext(1, 48000, 48000); noise = null; schedule(c, c.destination, k, 0);
    const d = (await c.startRendering()).getChannelData(0); let peak = 0, sum = 0; for (const x of d) { peak = Math.max(peak, Math.abs(x)); sum += x * x; } r[k] = { peak: +peak.toFixed(3), rms: +Math.sqrt(sum / d.length).toFixed(4) };
  }
  noise = null; return r;
}
