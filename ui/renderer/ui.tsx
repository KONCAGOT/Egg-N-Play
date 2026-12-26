import type { ComponentChildren } from 'preact';
import { createPortal } from 'preact/compat';
import { useEffect, useRef, useState } from 'preact/hooks';
import huevo from '../../assets/huevo.json';
import inicio from '../../assets/inicio.json';
import pollo from '../../assets/pollo.json';
import { closeToast, dpr, motionOk, play, skyNow, tr, unit, useHold, useStore } from './lib';
import { paintScene } from './scene';
import type { ServerState } from '../core/types';

type Kids = { children?: ComponentChildren };
export function Button(p: Kids & { quiet?: boolean; onClick?: () => void; kind?: 'go' | 'stop' | 'plain' | 'gold'; disabled?: boolean; small?: boolean; title?: string; type?: 'button' | 'submit' }) {
  return <button type={p.type ?? 'button'} class={`btn ${p.kind ?? 'plain'} ${p.small ? 'small' : ''}`} disabled={p.disabled} title={p.title} onClick={(e) => { e.stopPropagation(); if (!p.quiet) play('tap'); p.onClick?.(); }}>{p.children}</button>;
}
export const Panel = (p: Kids & { title?: string; class?: string; right?: ComponentChildren }) => <section class={`panel ${p.class ?? ''}`}>{p.title && <header class="panel-head"><h2>{p.title}</h2>{p.right}</header>}{p.children}</section>;

/** `light`: nothing in it would be lost, so the page may go while it is open. */
export function Modal(p: Kids & { title: string; onClose: () => void; wide?: boolean; light?: boolean; footer?: ComponentChildren }) {
  const box = useRef<HTMLDivElement>(null);
  useHold(!p.light);
  useEffect(() => {
    play('open');
    const before = document.activeElement as HTMLElement | null;
    (box.current?.querySelector<HTMLElement>('[autofocus],input,select,textarea') ?? box.current)?.focus();
    const k = (e: KeyboardEvent) => {
      if (e.key === 'Escape') { e.stopPropagation(); p.onClose(); }
      if (e.key !== 'Tab' || !box.current) return;
      const f = [...box.current.querySelectorAll<HTMLElement>('button,input,select,textarea,a[href]')].filter((x) => !x.hasAttribute('disabled'));
      if (!f.length) return;
      if (e.shiftKey && document.activeElement === f[0]) { e.preventDefault(); f.at(-1)!.focus(); } else if (!e.shiftKey && document.activeElement === f.at(-1)) { e.preventDefault(); f[0].focus(); }
    };
    window.addEventListener('keydown', k, true);
    return () => { window.removeEventListener('keydown', k, true); before?.focus?.(); play('close'); };
  }, []);
  // Drawn on the page itself, so the notched frame of another panel can never cut it.
  return createPortal(<div class="veil" onMouseDown={(e) => e.target === e.currentTarget && p.onClose()}><div class={`panel modal ${p.wide ? 'wide' : ''}`} role="dialog" aria-modal="true" aria-label={p.title} tabIndex={-1} ref={box}><header class="panel-head"><h2>{p.title}</h2></header><div class="modal-body">{p.children}</div>{p.footer && <footer class="modal-foot">{p.footer}</footer>}</div></div>, document.body);
}
export function Confirm(p: Kids & { title: string; body: string; action: string; danger?: boolean; cancel?: string; onYes: () => void; onClose: () => void; disabled?: boolean }) {
  return <Modal title={p.title} onClose={p.onClose} footer={<><Button onClick={p.onClose}>{p.cancel ?? tr.common.cancel}</Button><Button kind={p.danger ? 'stop' : 'go'} disabled={p.disabled} onClick={() => { p.onClose(); p.onYes(); }}>{p.action}</Button></>}><p>{p.body}</p>{p.children}</Modal>;
}

let ids = 0;
const useId = () => useState(() => `c${++ids}`)[0];
export function Field(p: { label: string; hint?: string; pending?: boolean; children: (id: string) => ComponentChildren }) {
  const id = useId();
  return <div class="field"><label for={id}>{p.label}{p.pending && <em class="tag">{tr.actions.willApply}</em>}</label>{p.children(id)}{p.hint && <small>{p.hint}</small>}</div>;
}
export function Toggle(p: { label: string; hint?: string; value: boolean; onChange: (v: boolean) => void; disabled?: boolean; pending?: boolean }) {
  const flip = () => { if (p.disabled) return; play(p.value ? 'off' : 'on'); p.onChange(!p.value); };
  return <div class="toggle"><button type="button" role="switch" aria-checked={p.value} aria-label={p.label} class={`switch ${p.value ? 'on' : ''}`} disabled={p.disabled} onClick={flip}><i /></button><div onClick={flip}><b>{p.label}{p.pending && <em class="tag">{tr.actions.willApply}</em>}</b>{p.hint && <small>{p.hint}</small>}</div></div>;
}
/** Slider plus a number box. The box accepts free typing and corrects itself when the person leaves it. */
export function Slider(p: { label: string; value: number; min: number; max: number; step?: number; onChange: (v: number) => void; show?: (v: number) => string; scale?: number; suffix?: string; pending?: boolean; hint?: string }) {
  const id = useId(), k = p.scale ?? 1, [text, setText] = useState<string | null>(null);
  const clamp = (v: number) => Math.min(p.max, Math.max(p.min, v));
  return <div class="field slider"><label for={id}>{p.label}{p.pending && <em class="tag">{tr.actions.willApply}</em>}</label><div class="row">
    <input type="range" aria-label={p.label} min={p.min} max={p.max} step={p.step ?? 1} value={p.value} style={{ '--fill': `${((p.value - p.min) / Math.max(1, p.max - p.min)) * 100}%` }} onInput={(e) => p.onChange(clamp(+e.currentTarget.value))} />
    <input id={id} class="num" inputMode="decimal" value={text ?? String(+(p.value / k).toFixed(2))} onInput={(e) => { const s = e.currentTarget.value; setText(s); const v = parseFloat(s.replace(',', '.')); if (!isNaN(v) && v * k >= p.min && v * k <= p.max) p.onChange(Math.round(v * k)); }} onBlur={() => { const v = parseFloat((text ?? '').replace(',', '.')); if (!isNaN(v)) p.onChange(clamp(Math.round(v * k))); setText(null); }} />
    {p.suffix && <span>{p.suffix}</span>}</div>{p.hint && <small>{p.hint}</small>}</div>;
}
/** Short facts side by side. Each one stands alone, so no language needs its words glued together. */
export const Facts = (p: { of: (string | false | undefined)[] }) => <small class="facts">{p.of.filter(Boolean).map((x) => <span key={x as string}>{x}</span>)}</small>;
/** One choice out of a few, all in view. */
export function Pick<T extends string>(p: { label: string; bare?: boolean; hint?: string; value: T; options: readonly (readonly [T, string])[]; onChange: (v: T) => void }) {
  return <div class="field" role="radiogroup" aria-label={p.label}>{!p.bare && <b>{p.label}</b>}<div class="picks">{p.options.map(([k, n]) => <button type="button" role="radio" aria-checked={k === p.value} key={k} class={`ver ${k === p.value ? 'on' : ''}`} onClick={() => { if (k !== p.value) { play('tab'); p.onChange(k); } }}>{n}</button>)}</div>{p.hint && <small>{p.hint}</small>}</div>;
}
export const Meter = (p: { label: string; value: number; text: string; marks?: number }) => { const v = Math.max(0, Math.min(1, p.value)), n = p.marks ?? 14, lit = Math.ceil(v * n - 0.001); return <div class="meter" role="meter" aria-label={p.label} aria-valuenow={Math.round(v * 100)} aria-valuemin={0} aria-valuemax={100} aria-valuetext={p.text}><span>{p.label}</span><div class="bar">{Array.from({ length: n }, (_, i) => <i class={i < lit ? (v > 0.85 ? 'hot' : v > 0.6 ? 'warm' : 'cool') : ''} />)}</div><b>{p.text}</b></div>; };

/** One picture from a sprite sheet, always at a whole number of screen pixels. */
export function Sprite(p: { sheet: string; index: number; count: number; w: number; h: number; scale: number; class?: string }) {
  const s = unit(p.scale);
  return <i class={`sprite ${p.class ?? ''}`} aria-hidden="true" style={{ width: `${p.w * s}px`, height: `${p.h * s}px`, backgroundImage: `url(assets/${p.sheet}.png)`, backgroundSize: `${p.w * p.count * s}px ${p.h * s}px`, backgroundPosition: `${-p.index * p.w * s}px 0` }} />;
}
const CROPS = 10;
export const cropIndex = (state: ServerState, crop: number) => (state === 'stopped' ? 0 : state === 'starting' || state === 'stopping' ? 1 : state === 'error' ? 2 : 3 + (crop % 7));
export const Crop = (p: { state: ServerState; crop: number; scale?: number }) => <Sprite sheet="cultivos" index={cropIndex(p.state, p.crop)} count={CROPS} w={16} h={18} scale={p.scale ?? 3} />;

/** The hatching egg. One timer moves every egg on screen, and it rests while the window is hidden. */
const eggs = new Set<(f: number) => void>();
let eggStep = 0, eggTimer = 0;
function eggTick() { const [f, ms] = huevo.sequence[eggStep]; eggs.forEach((s) => s(f)); eggStep = (eggStep + 1) % huevo.sequence.length; eggTimer = window.setTimeout(eggTick, ms); }
function eggCheck() { const go = eggs.size > 0 && !document.hidden; if (go && !eggTimer) eggTick(); if (!go && eggTimer) { clearTimeout(eggTimer); eggTimer = 0; } }
document.addEventListener('visibilitychange', eggCheck);
export function Egg(p: { scale: number; force?: boolean }) {
  const [f, set] = useState(0), s = useStore(), move = p.force ?? (!!s.info?.settings.animateLogo && motionOk());
  useEffect(() => { if (!move) { set(0); return; } eggs.add(set); eggCheck(); return () => { eggs.delete(set); eggCheck(); }; }, [move]);
  return <Sprite sheet="huevo-32" index={f} count={huevo.frames.length} w={32} h={32} scale={p.scale} class="egg" />;
}

/** Plays its own little loop, and stops on one good picture when animations are off or the window is hidden. */
function usePose(steps: number[][], still: number) {
  const [f, set] = useState(steps[0][0]), s = useStore(), move = !!s.info?.settings.animateLogo && motionOk();
  useEffect(() => { if (!move) { set(still); return undefined; } let i = 0, t = 0; const next = () => { if (!document.hidden) { set(steps[i][0]); i = (i + 1) % steps.length; } t = window.setTimeout(next, document.hidden ? 1000 : steps[i][1]); }; next(); return () => clearTimeout(t); }, [move, steps]);
  return f;
}
export type Pose = keyof typeof pollo.poses;
/** The chick, doing what fits the moment. */
export const Chick = (p: { pose: Pose; scale?: number }) => <Sprite sheet="pollo" index={usePose(pollo.poses[p.pose].sequence, pollo.poses[p.pose].still)} count={pollo.frames.length} w={48} h={48} scale={p.scale ?? 2} class="chick" />;
/** Its dance on the shell. */
export const Dance = (p: { scale: number }) => <Sprite sheet="inicio" index={usePose(inicio.dance, inicio.dance[0][0])} count={inicio.frames.length} w={96} h={96} scale={p.scale} class="chick" />;

export function Sky(p: { height: number }) {
  const ref = useRef<HTMLCanvasElement>(null), s = useStore(), move = !!s.info?.settings.animations && motionOk();
  useEffect(() => {
    const c = ref.current!, ctx = c.getContext('2d')!; let tick = 0, last = '';
    const draw = () => {
      if (document.hidden) return;
      const u = unit(3), W = Math.ceil(c.parentElement!.clientWidth / u), H = Math.round(p.height / u);
      if (c.width !== W || c.height !== H) { c.width = W; c.height = H; c.style.width = `${W * u}px`; c.style.height = `${H * u}px`; last = ''; }
      const now = skyNow(), key = `${now.hour.toFixed(2)}|${now.eclipse?.at.toFixed(2)}|${tick}`;
      const top = c.parentElement!, a = top.querySelector('.brand')?.getBoundingClientRect(), b = top.querySelector('nav.signs')?.getBoundingClientRect();
      // The sun and moon travel through the free sky between the name and the buttons.
      const lane: [number, number] = a && b ? [a.right / u, b.left / u] : [W * 0.2, W * 0.8], id = `${key}|${lane.map(Math.round).join()}`;
      if (id !== last) { last = id; paintScene(ctx, W, H, now, tick, lane); }
    };
    draw();
    const t = setInterval(() => { if (move && !document.hidden) tick++; draw(); }, move ? 125 : 30_000), ro = new ResizeObserver(draw); ro.observe(c.parentElement!); document.addEventListener('visibilitychange', draw);
    return () => { clearInterval(t); ro.disconnect(); document.removeEventListener('visibilitychange', draw); };
  }, [move, p.height, dpr()]);
  return <canvas class="sky" ref={ref} aria-hidden="true" />;
}

export function Toasts() {
  const s = useStore();
  return <div class="toasts" aria-live="polite">{s.toasts.map((t) => <div key={t.id} class={`toast ${t.kind}`} role={t.kind === 'error' ? 'alert' : 'status'}><div><b>{t.title}</b>{t.body && <p>{t.body}</p>}{t.next && <p class="next">{t.next}</p>}</div><button type="button" class="x" aria-label={tr.common.close} onClick={() => closeToast(t.id)}>×</button></div>)}</div>;
}
