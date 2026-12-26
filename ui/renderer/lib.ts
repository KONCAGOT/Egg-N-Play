import { useEffect, useRef, useState } from 'preact/hooks';
import type { Api, AppInfo, AppSettings, Events, PlainError, Reply, Route, ServerView, TaskInfo } from '../shared/api';
import { setLang, t as tr } from '../shared/i18n';
import { placeOf, skyAt, type SkyNow } from '../core/sky';
import { play, setSound } from './sound';

declare global { interface Window { egg: { call(n: string, a: unknown[]): Promise<Reply>; on(n: string, f: (v: never) => void): () => void} } }

export class CallError extends Error { constructor(public plain: PlainError) { super(plain.code); } }
export const api = new Proxy({}, { get: (_t, name: string) => async (...args: unknown[]) => { const r = await window.egg.call(name, args); if (!r.ok) throw new CallError(r.error); return r.value; } }) as { [K in keyof Api]: (...a: Parameters<Api[K]>) => Promise<Awaited<ReturnType<Api[K]>>> };
export const on = <K extends keyof Events>(n: K, f: (v: Events[K]) => void) => window.egg.on(n, f as (v: never) => void);

// ---- Shared state ----
export interface Toast { id: number; kind: 'ok' | 'error'; title: string; body?: string; next?: string }
interface Store { info: AppInfo | null; servers: ServerView[]; tasks: Record<string, TaskInfo>; toasts: Toast[]; mem: { total: number; free: number; assigned: number } }
export const store: Store = { info: null, servers: [], tasks: {}, toasts: [], mem: { total: 1, free: 1, assigned: 0 } };
const subs = new Set<() => void>();
export const bump = () => subs.forEach((f) => f());
export function useStore(): Store { const [, set] = useState(0); useEffect(() => { const f = () => set((n) => n + 1); subs.add(f); return () => { subs.delete(f); }; }, []); return store; }

let tid = 0;
export function toast(t: Omit<Toast, 'id'> & { quiet?: boolean }) {
  const x = { ...t, id: ++tid };
  store.toasts = [...store.toasts.slice(-3), x]; bump();
  if (!t.quiet) play(t.kind === 'ok' ? 'ok' : 'error');
  setTimeout(() => closeToast(x.id), t.kind === 'ok' ? 4500 : 14000);
}
export const closeToast = (id: number) => { store.toasts = store.toasts.filter((t) => t.id !== id); bump(); };
export const ok = (title: string, body?: string) => toast({ kind: 'ok', title, body });
export function copy(text: string, title = tr.common.copied) { void run(() => api.copy(text)); play('copy'); toast({ kind: 'ok', title, quiet: true }); }
export const plainOf = (e: unknown): PlainError => (e instanceof CallError ? e.plain : { code: 'unexpected', params: {}, detail: String((e as Error)?.message ?? e) });
export function fail(e: unknown) {
  const p = plainOf(e);
  if (p.code === 'cancelled') return;
  const t = tr.error(p); toast({ kind: 'error', title: t.what, body: t.why, next: t.next });
}
/** Runs an action and shows its error, if any, in plain words. */
export async function run<T>(f: () => Promise<T>): Promise<T | undefined> { try { return await f(); } catch (e) { fail(e); return undefined; } }

let loaded = false;
/** What changed on the farm since the last look, as sounds. */
function soundsFor(old: ServerView[], now: ServerView[]) {
  for (const v of now) {
    const b = old.find((x) => x.id === v.id); if (!b) continue;
    if (b.state !== v.state) { if (v.state === 'starting') play('start'); else if (v.state === 'online') play('online'); else if (v.state === 'error') play('crash'); else if (v.state === 'stopping' || b.state !== 'stopping') play('stop'); }
    else if (v.state === 'online') { const x = b.stats.players.length, y = v.stats.players.length; if (y > x) play('join'); else if (y < x) play('leave'); }
  }
}
let pending = false;
export async function refresh() {
  if (pending) return; pending = true;
  setTimeout(async () => { pending = false; try { const old = store.servers; [store.servers, store.mem] = await Promise.all([api.list(), api.memory()]); if (loaded) soundsFor(old, store.servers); loaded = true; bump(); } catch { /* the window is closing */ } }, 60);
}
const waiters = new Map<string, (t: TaskInfo) => void>(), finished = new Map<string, TaskInfo>();
export async function boot() {
  on('changed', () => void refresh());
  on('task', (t) => {
    if (t.kind === 'start' && t.progress.stage === 'preparing' && t.state === 'running') return;
    if (t.state === 'running') store.tasks = { ...store.tasks, [t.id]: t };
    else { const { [t.id]: _, ...rest } = store.tasks; store.tasks = rest; const w = waiters.get(t.id); if (w) { waiters.delete(t.id); w(t); } else { finished.set(t.id, t); setTimeout(() => finished.delete(t.id), 10_000); } }
    bump();
  });
  on('root', () => void loadInfo());
  on('window', (w) => { if (store.info) { store.info = { ...store.info, window: w }; bump(); } });
  on('update', (v) => { if (store.info) { store.info = { ...store.info, update: v }; bump(); } });
  on('notice', (c) => { if (c === 'backupDone') play('ok'); if (c === 'backupFailed') play('error'); });
  await loadInfo();
  for (const t of await api.tasks()) store.tasks[t.id] = t;
  await refresh();
  setInterval(() => { if (!document.hidden) void api.memory().then((m) => { store.mem = m; bump(); }); }, 5000);
}
/** Puts the language and the sound settings to work. */
function apply() { const s = store.info!.settings; setLang(s.lang); document.documentElement.lang = tr.locale; document.title = tr.app; setSound(s.sounds, s.volume); }
export async function loadInfo() { store.info = await api.info(); if (!restored && store.info.resume) route = store.info.resume; apply(); bump(); void refresh(); }
export async function saveSettings(p: Partial<AppSettings>) { const s = await run(() => api.saveSettings(p)); if (s && store.info) { store.info = { ...store.info, settings: { ...s, root: store.info.settings.root } }; apply(); bump(); } }
/** Waits for a background task. Throws its error so the caller can show it. */
/** The page stays while somebody waits for a task, to tell how it ended. */
export function taskDone(id: string): Promise<TaskInfo> {
  const k = {}; holds.add(k); tell();
  return new Promise<TaskInfo>((res, rej) => {
    const f = (t: TaskInfo) => (t.state === 'done' ? res(t) : rej(new CallError(t.state === 'cancelled' ? { code: 'cancelled', params: {}, detail: '' } : t.error!)));
    const d = finished.get(id); if (d) { finished.delete(id); f(d); } else waiters.set(id, f);
  }).finally(() => { holds.delete(k); tell(); });
}

export function useAsync<T>(f: () => Promise<T>, deps: unknown[]): { data: T | undefined; error: unknown; reload: () => void } {
  const [s, set] = useState<{ data?: T; error?: unknown }>({}); const [n, setN] = useState(0); const run_ = useRef(0);
  useEffect(() => { const my = ++run_.current; f().then((data) => my === run_.current && set({ data }), (error) => my === run_.current && set({ error })); return () => { run_.current++; }; }, [...deps, n]);
  return { data: s.data, error: s.error, reload: () => setN((x) => x + 1) };
}

export const motionOk = () => !store.info?.reducedMotion;

// ---- Sprites: always whole device pixels, at any Windows scale ----
export const dpr = () => window.devicePixelRatio || 1;
/** CSS size of one sprite pixel drawn at about `scale`, rounded to whole screen pixels. */
export const unit = (scale: number) => Math.max(1, Math.round(scale * dpr())) / dpr();
export function setUnits() { const r = document.documentElement.style; r.setProperty('--u', `${unit(3)}px`); r.setProperty('--v', `${unit(2)}px`); }

export { tr, play };

/** The local time as a number, such as 18.5. Tests can choose another one to take pictures. */
export const hourNow = () => { const d = new Date(); return (window as unknown as { __hour?: number }).__hour ?? d.getHours() + d.getMinutes() / 60; };

/** The sky over the city of this PC's time zone, kept for a few seconds. Tests can choose what to see. */
let seen: { t: number; sky: SkyNow } | undefined;
export function skyNow(): SkyNow {
  const test = window as unknown as { __hour?: number; __sky?: Partial<SkyNow> }, d = new Date();
  if (!seen || Math.abs(d.getTime() - seen.t) > 5000) seen = { t: d.getTime(), sky: skyAt(d, placeOf(Intl.DateTimeFormat().resolvedOptions().timeZone, d.getTimezoneOffset())) };
  return test.__hour === undefined && !test.__sky ? seen.sky : { ...seen.sky, eclipse: undefined, hour: test.__hour ?? seen.sky.hour, ...test.__sky };
}

// ---- Place and unsaved work, kept by the program while the page rests in the background ----
export let route: Route = { page: { at: 'farm' } };
const holds = new Set<unknown>(); let told = '';
let telling: Promise<unknown> = Promise.resolve();
const tell = () => { if (!restored) return; const now = JSON.stringify([route, holds.size > 0]); if (now !== told) { told = now; telling = api.keepPage(route, holds.size > 0).catch(() => undefined); } };
/** Nothing is told until the saved place has been read, or it would be overwritten. */
let restored = false; export function routeRestored() { restored = true; tell(); }
export function setRoute(r: Partial<Route>) { if (!restored) return; route = { ...route, ...r }; tell(); }
/** Waits until the program knows the last place, so that it does not arrive after the answer that closes the page. */
export const placeTold = () => telling;
/** While this is on, closing the window hides the page instead of removing it. */
export function useHold(on: boolean) { useEffect(() => { if (!on) return undefined; const k = {}; holds.add(k); tell(); return () => { holds.delete(k); tell(); }; }, [on]); }
