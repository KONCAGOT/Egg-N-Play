import type { ComponentChildren } from 'preact';
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'preact/hooks';
import { api, copy, ok, on, plainOf, play, route, run, setRoute, taskDone, tr, unit, useAsync, useHold } from './lib';
import { Button, Chick, Confirm, Crop, Facts, Field, Meter, Modal, Panel, Slider, Sprite, Toggle } from './ui';
import { Problem, RamFields, VersionPicker } from './wizard';
import { StateTag, usePower } from './power';
import { risksOf, useModNotice, useRisk } from './risk';
import { compareVersions, isRelease } from '../core/mcversion';
import type { ConsoleLine, Hit, ModInfo, PlayerList, ServerSettings, ServerView, SettingsPatch } from '../shared/api';

type Tab = 'console' | 'settings' | 'mods' | 'players' | 'worlds' | 'backups' | 'more';
const live = (v: ServerView) => v.state !== 'stopped' && v.state !== 'error';

const modsWord = (v: ServerView) => (v.type === 'vanilla' ? '' : v.type === 'paper' || v.type === 'purpur' ? tr.tabs.plugins : tr.tabs.mods);

export function ServerPage(p: { v: ServerView; back: () => void; open: (id: string) => void; guide: () => void }) {
  const { v } = p, [tab, setTab] = useState<Tab>(route.page.id === p.v.id && route.tab ? (route.tab as Tab) : 'console'), { act, dialogs } = usePower(), [dirty, setDirty] = useState(false), [leave, setLeave] = useState<(() => void) | null>(null), [name, setName] = useState(false);
  useHold(dirty); useEffect(() => setRoute({ page: { at: 'server', id: v.id }, tab }), [tab, v.id]);
  const guard = (f: () => void) => (dirty ? setLeave(() => f) : f());
  const modsLabel = modsWord(v), tabs: [Tab, string][] = [['console', tr.tabs.console], ['settings', tr.tabs.settings], ...(modsLabel ? [['mods', modsLabel] as [Tab, string]] : []), ['players', tr.tabs.players], ['worlds', tr.tabs.worlds], ['backups', tr.tabs.backups], ['more', tr.tabs.more]];
  return <main><div class="server">
    <Panel class="srv"><div class="srv-head"><span class="pot"><Crop state={v.state} crop={v.crop} /></span><div class="title"><div class="name"><h1 title={v.name}>{v.name}</h1><button type="button" class="pencil" title={tr.more.rename} aria-label={tr.more.rename} onClick={() => setName(true)}><Pencil /></button></div><span>{tr.typeName[v.type]} {v.mcVersion}</span></div><StateTag v={v} />
      <div class="row">{live(v) ? <><Button kind="stop" disabled={v.state === 'stopping'} onClick={() => act.stop(v)}>{tr.actions.stop}</Button><Button disabled={v.state !== 'online'} onClick={() => act.restart(v)}>{tr.actions.restart}</Button><Button small onClick={() => act.force(v)}>{tr.actions.force}</Button></> : <Button kind="go" disabled={v.busy} onClick={() => act.start(v)}>{tr.actions.start}</Button>}</div></div></Panel>
    {v.whitelistLost && <WhitelistLost v={v} />}
    <div class="tabs" role="tablist">{tabs.map(([k, n]) => <button type="button" role="tab" aria-selected={k === tab} key={k} class={`sign ${k === tab ? 'on' : ''}`} onClick={() => { if (k !== tab) { play('tab'); guard(() => { setDirty(false); setTab(k); }); } }}>{n}</button>)}</div>
    <div class="tab-body">{tab === 'console' ? <Console v={v} restart={() => act.restart(v)} guide={p.guide} /> : tab === 'settings' ? <Settings v={v} setDirty={setDirty} restart={() => act.restart(v)} /> : tab === 'mods' ? <Mods v={v} /> : tab === 'players' ? <Players v={v} /> : tab === 'worlds' ? <Worlds v={v} /> : tab === 'backups' ? <Backups v={v} /> : <More v={v} open={p.open} back={p.back} />}</div>
    {dialogs}{name && <Rename v={v} onClose={() => setName(false)} />}{leave && <Confirm title={tr.settings.unsaved} body="" action={tr.common.discard} danger onClose={() => setLeave(null)} onYes={() => { setDirty(false); leave(); }} />}
  </div></main>;
}
/** Stays until the person closes the door or says that it is fine open. */
function WhitelistLost({ v }: { v: ServerView }) {
  const t = tr.players.lost, close = () => void run(async () => { await api.updateSettings(v.id, { props: { 'white-list': 'true' } }); ok(tr.common.saved, live(v) ? tr.actions.willApply : undefined); });
  return <div class="trouble lost" role="alert"><b>{t.title}</b><p>{t.body}</p><div class="row"><Button small kind="go" onClick={close}>{t.on}</Button><Button small onClick={() => void run(() => api.leaveOpen(v.id))}>{t.keep}</Button></div></div>;
}
/** A pencil of 9 x 9 dots. */
const Pencil = () => <svg viewBox="0 0 9 9" shape-rendering="crispEdges" aria-hidden="true"><path fill="var(--ink)" d="M6 0h1v1h1v1h1v1h-1v1h-1v1h-1v1h-1v1h-1v1h-1v1h-3v-3h1v-1h1v-1h1v-1h1v-1h1v-1h1z" /><path fill="var(--gold)" d="M5 2h1v1h1v1h-1v1h-1v1h-1v1h-1v-1h-1v-1h1v-1h1v-1h1z" /><path fill="#e98f8f" d="M6 1h1v1h1v1h-1v-1h-1z" /></svg>;
function Rename({ v, onClose }: { v: ServerView; onClose: () => void }) {
  const [n, setN] = useState(v.name), same = !n.trim() || n.trim() === v.name, go = () => void run(async () => { await api.updateSettings(v.id, { name: n }); ok(tr.more.renamed); });
  return <Confirm title={tr.more.rename} body={tr.more.renameBody} action={tr.more.rename} disabled={same} onClose={onClose} onYes={go}>
    <Field label={tr.wizard.name}>{(id) => <input id={id} value={n} maxLength={48} spellcheck={false} onInput={(e) => setN(e.currentTarget.value)} onKeyDown={(e) => { if (e.key === 'Enter' && !e.isComposing && !same) { onClose(); go(); } }} />}</Field></Confirm>;
}
const RestartNote = (p: { v: ServerView; restart: () => void }) => (p.v.restartNeeded ? <div class="banner"><span>{tr.actions.willApply}</span><Button small disabled={p.v.state !== 'online'} onClick={p.restart}>{tr.actions.restartNow}</Button></div> : null);

// ---- Console ----
function Lan({ v, guide }: { v: ServerView; guide: () => void }) {
  const [fw, setFw] = useState(false), local = v.ip.startsWith('127.'), net = v.upnp ? v.door.address : v.publicAddress, a = local ? (v.port === 25565 ? 'localhost' : `localhost:${v.port}`) : v.lan;
  return <div class="lan"><span>{local ? tr.live.localOnly : tr.live.lan}</span>{a ? <><code>{a}</code><Button small quiet onClick={() => copy(a)}>{tr.common.copy}</Button></> : <b>{tr.live.noLan}</b>}{!local && <Button small onClick={() => setFw(true)}>{tr.live.firewall}</Button>}
    <span class="net">{net ? <><span>{tr.live.internet}</span><code>{net}</code><Button small quiet onClick={() => copy(net)}>{tr.common.copy}</Button></> : <Button small kind="gold" onClick={guide}>{tr.live.setInternet}</Button>}</span>
    {fw && <Confirm title={tr.live.firewallTitle} body={tr.fill(tr.live.firewallBody, { port: v.port })} action={tr.live.firewallGo} onClose={() => setFw(false)} onYes={() => void run(async () => { await api.firewall(v.id); ok(tr.live.firewallDone); })}><p>{tr.live.firewallAdmin}</p></Confirm>}</div>;
}
function Trouble({ v }: { v: ServerView }) {
  if (!v.error || live(v)) return null;
  const t = tr.error(v.error), crash = v.error.code === 'crashed' || v.error.code === 'startFailed';
  return <div class="trouble" role="alert"><span class="worry"><Chick pose="worry" scale={1.5} /></span><b>{t.what}</b>{!crash && <p>{t.why}</p>}{crash ? <><b>{tr.live.causes}</b>{v.findings.length ? <ul>{v.findings.map((f, i) => { const x = tr.finding(f); return <li key={i}><b>{x.title}</b><br />{x.fix}</li>; })}</ul> : <p>{tr.live.noCauses}</p>}{v.error.detail && <small>{tr.live.report} <code>{v.error.detail}</code></small>}</> : <p>{t.next}</p>}</div>;
}
/** Commands of this session. They travel with the place, so they survive the background. */
const history = new Map<string, string[]>(); let recalled = false;
const recall = () => { if (!recalled) { recalled = true; for (const [k, l] of Object.entries(route.history ?? {})) history.set(k, l); } };
function Console({ v, restart, guide }: { v: ServerView; restart: () => void; guide: () => void }) {
  const [lines, setLines] = useState<ConsoleLine[]>([]), [q, setQ] = useState(''), [flt, setFlt] = useState<'all' | 'warn' | 'error' | 'cmd'>('all'), [cmd, setCmd] = useState(''), [follow, setFollow] = useState(true), box = useRef<HTMLDivElement>(null), at = useRef(-1);
  useEffect(() => { let alive = true; void run(async () => { const l = await api.console(v.id); if (alive) setLines(l); }); const off = on('lines', (e) => { if (e.id === v.id) setLines((x) => { const last = x.at(-1)?.n ?? 0, fresh = e.lines[0]?.n === 1 ? e.lines : [...x, ...e.lines.filter((y) => y.n > last)]; return fresh.length > 4000 ? fresh.slice(-4000) : fresh; }); }); return () => { alive = false; off(); }; }, [v.id]);
  const needle = q.trim().toLowerCase();
  const shown = useMemo(() => lines.filter((l) => (flt === 'all' || l.level === flt) && (!needle || l.text.toLowerCase().includes(needle))).slice(-1200), [lines, flt, needle]);
  useLayoutEffect(() => { if (follow && box.current) box.current.scrollTop = box.current.scrollHeight; }, [shown, follow]);
  recall(); const past = history.get(v.id) ?? [];
  const sendIt = (e: Event) => { e.preventDefault(); const c = cmd.trim(); if (!c) return; void run(() => api.send(v.id, c)); if (past.at(-1) !== c) { history.set(v.id, [...past, c].slice(-100)); setRoute({ history: Object.fromEntries(history) }); } at.current = -1; setCmd(''); setFollow(true); };
  const keys = (e: KeyboardEvent) => { if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return; e.preventDefault(); at.current = Math.max(-1, Math.min(past.length - 1, at.current + (e.key === 'ArrowUp' ? 1 : -1))); setCmd(at.current < 0 ? '' : past[past.length - 1 - at.current]); };
  const mark = (t: string) => { if (!needle) return t; const i = t.toLowerCase().indexOf(needle); return i < 0 ? t : <>{t.slice(0, i)}<mark>{t.slice(i, i + needle.length)}</mark>{t.slice(i + needle.length)}</>; };
  return <Panel>
    {live(v) && <div class="live"><Meter label={tr.live.cpu} value={v.stats.cpu / 100} text={`${Math.round(v.stats.cpu)}%`} /><Meter label={tr.live.ram} value={v.stats.ram / (v.ramMax * 1024 ** 2 * 1.2)} text={tr.size(v.stats.ram)} /><span class="stat">{tr.live.uptime}<b>{tr.uptime(v.stats.uptime)}</b></span><span class="stat">{tr.live.players}<b>{v.stats.players.length}/{v.maxPlayers}</b></span>{v.stats.tps !== null && <span class="stat" title={tr.live.tpsHint}>{tr.live.tps}<b>{tr.tps(v.stats.tps)}</b></span>}</div>}
    <RestartNote v={v} restart={restart} /><Trouble v={v} />{v.oldLog && !live(v) && <p class="warnline">{tr.wizard.oldLog}</p>}{v.state === 'online' && <Lan v={v} guide={guide} />}
    <div class="log-tools"><input value={q} aria-label={tr.console.search} placeholder={tr.console.search} onInput={(e) => setQ(e.currentTarget.value)} /><select style={{ width: '190px', flex: 'none' }} aria-label={tr.console.all} value={flt} onChange={(e) => setFlt(e.currentTarget.value as typeof flt)}>{(['all', 'warn', 'error', 'cmd'] as const).map((k) => <option key={k} value={k}>{tr.console[k]}</option>)}</select></div>
    <div class="log-wrap"><div class="log" ref={box} tabIndex={0} aria-label={tr.tabs.console} onScroll={(e) => { const d = e.currentTarget; setFollow(d.scrollHeight - d.scrollTop - d.clientHeight < 40); }}>{shown.length ? shown.map((l) => <div key={l.n} class={l.level}>{mark(l.text) || ' '}</div>) : <span class="log-empty">{lines.length ? tr.console.noMatch : tr.console.empty}</span>}</div>{!follow && <Button small kind="gold" onClick={() => setFollow(true)}>{tr.console.follow}</Button>}</div>
    <form class="cmdline" onSubmit={sendIt}><input value={cmd} disabled={!live(v)} aria-label={tr.console.placeholder} placeholder={live(v) ? tr.console.placeholder : tr.console.offline} onInput={(e) => setCmd(e.currentTarget.value)} onKeyDown={keys} /><Button type="submit" disabled={!live(v) || !cmd.trim()} onClick={() => undefined}>{tr.console.send}</Button></form>
  </Panel>;
}

// ---- Settings ----
type Draft = Omit<ServerSettings, 'supported' | 'pendingKeys' | 'restartNeeded' | 'ruleKeys'>;
function Settings({ v, setDirty, restart }: { v: ServerView; setDirty: (d: boolean) => void; restart: () => void }) {
  const st = useAsync(() => api.settings(v.id), [v.id, v.state === 'online', v.name]), [d, setD] = useState<Draft | null>(null), [err, setErr] = useState<unknown>(null), [raw, setRaw] = useState<string | null>(null), [manual, setManual] = useState(false), [beforeRisk, riskAsk] = useRisk();
  const addr = useAsync(() => api.addresses(), [v.id]), base = st.data;
  const changed = !!d && !!base && JSON.stringify(d) !== JSON.stringify(pickDraft(base));
  useEffect(() => { if (base && !changed) setD(pickDraft(base)); }, [base]);
  // The name can also be changed with the pencil, and an old one must not come back when saving.
  useEffect(() => setD((x) => x && { ...x, name: v.name }), [v.name]);
  useEffect(() => { setDirty(changed); return () => setDirty(false); }, [changed]);
  const ip = d?.props['server-ip'] ?? '', port = +(d?.props['server-port'] ?? 25565), pc = useAsync(() => (d ? api.checkPort(v.id, ip, port) : Promise.resolve({ status: 'ok' as const })), [ip, port, v.state]);
  if (st.error) return <Panel><Problem e={st.error} retry={st.reload} /></Panel>;
  if (!d || !base) return <Panel>{tr.common.loading}</Panel>;
  const has = (k: string) => base.supported.includes(k), pend = (k: string) => base.pendingKeys.includes(k), set = (k: string, x: string) => setD({ ...d, props: { ...d.props, [k]: x } }), P = d.props;
  const bool = (k: string) => has(k) && <Toggle key={k} label={tr.prop(k)} hint={tr.hint(k)} value={P[k] === 'true'} pending={pend(k)} onChange={(x) => set(k, String(x))} />;
  const num = (k: string, min: number, max: number) => has(k) && <Slider key={k} label={tr.prop(k)} hint={tr.hint(k)} value={+P[k] || min} min={min} max={max} pending={pend(k)} onChange={(x) => set(k, String(x))} />;
  const pickOne = (k: 'difficulty' | 'gamemode') => has(k) && <Field label={tr.prop(k)} pending={pend(k)}>{(id) => <select id={id} value={P[k]} onChange={(e) => set(k, e.currentTarget.value)}>{Object.entries(tr.settings[k]).map(([a, b]) => <option value={a} key={a}>{b}</option>)}</select>}</Field>;
  const save = async () => {
    const p: SettingsPatch = { props: {} }, b = pickDraft(base);
    for (const k of ['name', 'ramMin', 'ramMax', 'jvmArgs', 'aikar', 'autoRestart'] as const) if (d[k] !== b[k]) (p as Record<string, unknown>)[k] = d[k];
    if (JSON.stringify(d.rules) !== JSON.stringify(b.rules)) p.rules = d.rules;
    for (const [k, x] of Object.entries(P)) if (x !== b.props[k]) p.props![k] = x;
    try { await api.updateSettings(v.id, p); setErr(null); setManual(false); setD(null); st.reload(); ok(tr.common.saved); } catch (e) { setErr(e); }
  };
  // Only when this very change lets strangers in, and friends come from the internet.
  const reach = v.upnp || !!v.publicAddress;
  const guarded = (next: Record<string, string>, then: () => void) => { const now = risksOf(base.props), worse = risksOf(next).some((k) => !now.includes(k)); if (reach && worse) beforeRisk(next, then); else then(); };
  const vd = +P['view-distance'] || 10, sd = has('simulation-distance') ? +P['simulation-distance'] || 10 : vd, load = ((2 * vd + 1) ** 2 + 2 * (2 * sd + 1) ** 2) * Math.max(1, Math.min(10, +P['max-players'] || 10) / 5), lv = load < 2600 ? 'light' : load < 5200 ? 'medium' : 'heavy';
  const known = ip === '' || ip === '127.0.0.1' || addr.data?.some((a) => a.address === ip), ipSel = manual || !known ? '?' : ip, e = err ? tr.error(plainOf(err)) : null;
  const rule = (k: 'pvp' | 'commandBlocks', prop: string) => base.ruleKeys.includes(k) && <Toggle label={tr.prop(prop)} hint={tr.hint(prop)} value={d.rules[k] ?? true} onChange={(x) => setD({ ...d, rules: { ...d.rules, [k]: x } })} />;
  return <Panel><RestartNote v={v} restart={restart} /><div class="scroll"><div class="set-grid">
    <section><h3>{tr.settings.general}</h3><Field label={tr.settings.name}>{(id) => <input id={id} value={d.name} maxLength={48} onInput={(x) => setD({ ...d, name: x.currentTarget.value })} />}</Field>{has('motd') && <Field label={tr.propNames.motd} hint={tr.settings.hints.motd} pending={pend('motd')}>{(id) => <input id={id} value={P.motd} onInput={(x) => set('motd', x.currentTarget.value)} />}</Field>}<Toggle label={tr.settings.autoRestart} hint={tr.settings.autoRestartHint} value={d.autoRestart} onChange={(x) => setD({ ...d, autoRestart: x })} /></section>
    <section><h3>{tr.settings.resources}</h3><RamFields min={d.ramMin} max={d.ramMax} except={v.id} onChange={(a, b) => setD({ ...d, ramMin: a, ramMax: b })} /></section>
    <section><h3>{tr.settings.network}</h3>
      <Field label={tr.propNames['server-ip']} hint={tr.settings.ipHint} pending={pend('server-ip')}>{(id) => <select id={id} value={ipSel} onChange={(x) => { const y = x.currentTarget.value; setManual(y === '?'); if (y !== '?') set('server-ip', y); }}><option value="">{tr.settings.ipAll}</option><option value="127.0.0.1">{tr.settings.ipLocal}</option>{addr.data?.map((a) => <option key={a.address} value={a.address}>{a.address} ({a.label}{a.virtual ? `, ${tr.settings.virtual}` : ''})</option>)}<option value="?">{tr.settings.ipManual}</option></select>}</Field>
      {ipSel === '?' && <Field label={tr.settings.ipManualLabel}>{(id) => <input id={id} value={ip} placeholder="192.168.1.70" onInput={(x) => set('server-ip', x.currentTarget.value.trim())} />}</Field>}
      <Field label={tr.propNames['server-port']} pending={pend('server-port')}>{(id) => <div class="row"><input id={id} class="num" inputMode="numeric" value={P['server-port']} onInput={(x) => set('server-port', x.currentTarget.value.replace(/\D/g, '').slice(0, 5))} /><Button small onClick={() => void run(async () => set('server-port', String(await api.nextPort())))}>{tr.settings.suggest}</Button></div>}</Field>
      {pc.data && pc.data.status !== 'ok' && (() => { const c = pc.data!, t = tr.error({ code: c.status === 'notMine' ? (/^\d+(\.\d+){3}$/.test(ip) ? 'ipNotMine' : 'ipFormat') : c.status === 'inUse' ? 'portInUse' : 'portOtherServer', params: { ip, port, name: ('name' in c && c.name) || '' }, detail: '' }); return <p class="warnline" role="status"><b>{t.what}</b> {t.why} {t.next}</p>; })()}</section>
    <section><h3>{tr.settings.chunks}</h3><small>{tr.settings.chunksHint}</small>{num('view-distance', 3, 32)}{has('simulation-distance') ? num('simulation-distance', 3, 32) : <small>{tr.settings.noSim}</small>}<p>{tr.settings.load} <span class={`load ${lv}`}>{tr.settings.loads[lv]}</span></p></section>
    <section><h3>{tr.settings.game}</h3><div class="two">{pickOne('gamemode')}{pickOne('difficulty')}</div>{num('max-players', 1, 100)}{num('spawn-protection', 0, 64)}{has('level-seed') && <Field label={tr.propNames['level-seed']} hint={tr.settings.hints['level-seed']} pending={pend('level-seed')}>{(id) => <input id={id} value={P['level-seed']} onInput={(x) => set('level-seed', x.currentTarget.value)} />}</Field>}</section>
    <section><h3>{tr.settings.access}</h3>{bool('white-list')}{bool('online-mode')}{bool('pvp')}{rule('pvp', 'pvp')}{bool('hardcore')}{bool('allow-flight')}{bool('enable-command-block')}{rule('commandBlocks', 'enable-command-block')}</section>
    <section class="span"><h3>{tr.settings.advanced}</h3><Toggle label={tr.settings.aikar} hint={tr.settings.aikarHint} value={d.aikar} onChange={(x) => setD({ ...d, aikar: x })} /><Field label={tr.settings.jvm} hint={tr.settings.jvmHint}>{(id) => <input id={id} style={{ fontFamily: 'Mono', fontSize: '15px' }} value={d.jvmArgs} spellcheck={false} onInput={(x) => setD({ ...d, jvmArgs: x.currentTarget.value })} />}</Field><div class="row"><Button small disabled={live(v)} onClick={() => void run(async () => setRaw(await api.rawProps(v.id)))}>{tr.settings.raw}</Button><small>{live(v) ? tr.settings.rawRunning : tr.settings.rawHint}</small></div></section>
  </div></div>
    {e && <div class="trouble" role="alert"><b>{e.what}</b><p>{e.why} {e.next}</p></div>}
    <div class="savebar"><span>{changed ? tr.settings.unsaved : ''}</span><Button disabled={!changed} onClick={() => { setD(pickDraft(base)); setErr(null); setManual(false); }}>{tr.common.discard}</Button><Button kind="go" disabled={!changed} onClick={() => guarded(P, () => void save())}>{tr.common.save}</Button></div>
    {raw !== null && <Modal wide title="server.properties" onClose={() => setRaw(null)} footer={<><Button onClick={() => setRaw(null)}>{tr.common.cancel}</Button><Button kind="go" onClick={() => guarded(Object.fromEntries([...raw.matchAll(/^\s*(white-list|online-mode)\s*[=:]\s*(\S*)/gm)].map((m) => [m[1], String(m[2].toLowerCase() === 'true')])), () => void run(async () => { await api.saveRawProps(v.id, raw); setRaw(null); setD(null); st.reload(); ok(tr.common.saved); }))}>{tr.common.save}</Button></>}><textarea rows={20} spellcheck={false} aria-label="server.properties" value={raw} onInput={(x) => setRaw(x.currentTarget.value)} /></Modal>}{riskAsk}
  </Panel>;
}
const pickDraft = (s: ServerSettings): Draft => ({ name: s.name, ramMin: s.ramMin, ramMax: s.ramMax, jvmArgs: s.jvmArgs, aikar: s.aikar, autoRestart: s.autoRestart, backup: s.backup, rules: s.rules, props: Object.fromEntries(Object.entries(s.props).filter(([k]) => s.supported.includes(k) && k in tr.propNames)) });

// ---- Mods ----
const TINTS = ['#e2553d', '#f2a13a', '#7fb23c', '#8d4fa8', '#4f8fc4', '#d96a9a', '#c9a24a'];
function Jar({ seed }: { seed: string }) { const c = TINTS[[...seed].reduce((a, x) => (a * 31 + x.charCodeAt(0)) >>> 0, 7) % TINTS.length], s = unit(3); return <span class="jar" aria-hidden="true"><Sprite sheet="frasco" index={0} count={1} w={16} h={16} scale={3} /><i style={{ position: 'absolute', left: `${4 * s}px`, width: `${8 * s}px`, top: `${11 * s}px`, height: `${2 * s}px`, background: c, mixBlendMode: 'multiply' }} /><i style={{ position: 'absolute', left: `${4 * s}px`, width: `${8 * s}px`, top: `${6 * s}px`, height: `${2 * s}px`, background: c, mixBlendMode: 'multiply' }} /></span>; }
function Mods({ v }: { v: ServerView }) {
  const word = modsWord(v), isMod = v.type !== 'paper' && v.type !== 'purpur', m = useAsync(() => api.mods(v.id), [v.id, v.busy, v.state]), [over, setOver] = useState(false), [find, setFind] = useState(false), [del, setDel] = useState<ModInfo | null>(null), running = live(v);
  const added = (l: ModInfo[]) => { if (!l.length) return; m.reload(); ok(tr.plural(tr.mods.added, l.length), running ? tr.mods.nextStart : undefined); };
  const box = useRef<HTMLDivElement>(null), latest = useRef(added); latest.current = added;
  const [beforeMod, notice] = useModNotice(), ask = useRef(beforeMod); ask.current = beforeMod;
  // The system tells where files are dragged. Their paths arrive only when they are dropped.
  useEffect(() => on('drag', (d) => {
    const r = box.current?.getBoundingClientRect(), here = !!r && d.kind !== 'leave' && d.x >= r.left && d.x <= r.right && d.y >= r.top && d.y <= r.bottom;
    setOver(here && d.kind === 'over'); if (here && d.kind === 'drop' && d.files.length) ask.current(() => void run(async () => latest.current(await api.addMods(v.id, d.files))));
  }), [v.id]);
  return <Panel title={find ? tr.mods.find : word} right={<div class="row"><Button small kind={find ? 'plain' : 'gold'} onClick={() => { setFind(!find); m.reload(); }}>{find ? tr.mods.mine : tr.mods.find}</Button></div>}>
    {find ? <ModSearch v={v} /> : <div class="scroll" ref={box}>
      <div class={`drop ${over ? 'over' : ''}`}><span>{tr.mods.drop}</span><Button small onClick={() => beforeMod(() => void run(async () => added(await api.pickMods(v.id))))}>{tr.mods.pick}</Button></div>
      <div style={{ marginBottom: '10px' }}>{isMod && <small>{tr.mods.clients}</small>}{running && <small>{tr.mods.stopped}</small>}</div>
      {m.data && !m.data.length && <p class="none">{tr.mods.none}</p>}
      <div class="slots">{m.data?.map((x) => <div class={`slot ${x.enabled ? '' : 'off'}`} key={x.file}><Jar seed={x.id || x.name} /><div class="txt"><b title={x.file}>{x.name}</b><Facts of={[x.version || tr.mods.versionUnknown, !x.enabled && tr.mods.disabled]} /></div>{x.warning && <span class="warn">{tr.mods.warnings[x.warning]}{x.warning === 'wrongVersion' && x.range ? ` (${x.range})` : ''}</span>}<div class="row"><Button small disabled={running} title={running ? tr.mods.stopped : undefined} onClick={() => void run(async () => { await api.setModEnabled(v.id, x.file, !x.enabled); m.reload(); })}>{x.enabled ? tr.mods.disable : tr.mods.enable}</Button><Button small disabled={running} title={running ? tr.mods.stopped : undefined} onClick={() => setDel(x)}>{tr.common.del}</Button></div></div>)}</div></div>}
    {notice}{del && <Confirm title={tr.fill(tr.mods.delTitle, { name: del.name })} body={tr.mods.delBody} action={tr.common.del} danger onClose={() => setDel(null)} onYes={() => void run(async () => { await api.deleteMod(v.id, del.file); m.reload(); })} />}
  </Panel>;
}
function ModSearch({ v }: { v: ServerView }) {
  const [q, setQ] = useState(''), [go, setGo] = useState(''), [hits, setHits] = useState<Hit[]>([]), [total, setTotal] = useState(-1), [inst, setInst] = useState<string[]>([]), [err, setErr] = useState<unknown>(null), [n, setN] = useState(0), turn = useRef(0), [beforeMod, notice] = useModNotice();
  useEffect(() => { const t = setTimeout(() => setGo(q), 350); return () => clearTimeout(t); }, [q]);
  const load = async (off: number) => { const my = ++turn.current; setErr(null); try { const r = await api.searchMods(v.id, go, off); if (my !== turn.current) return; setHits((h) => (off ? [...h, ...r.hits] : r.hits)); setTotal(r.total); setInst(r.installed); } catch (e) { if (my === turn.current) setErr(e); } };
  useEffect(() => { setTotal(-1); void load(0); }, [go, n]);
  const install = (h: Hit) => void run(async () => { const t = await taskDone(await api.installMod(v.id, h.id)); const l = t.result as string[]; if (l.length) ok(tr.fill(tr.mods.installedList, { list: tr.join(l) }), live(v) ? tr.mods.nextStart : undefined); setInst((await api.searchMods(v.id, go, 0)).installed); });
  return <>{notice}<input value={q} aria-label={tr.mods.search} placeholder={tr.mods.search} onInput={(e) => setQ(e.currentTarget.value)} /><small style={{ margin: '8px 0' }}>{tr.mods.english}</small>{err ? <Problem e={err} retry={() => setN(n + 1)} /> : <div class="scroll">{total < 0 && <p>{tr.common.loading}</p>}{total === 0 && <p class="none">{tr.mods.noResults}</p>}<div class="slots">{total >= 0 && hits.map((h) => <div class="slot" key={h.id}>{h.icon ? <img src={h.icon} alt="" loading="lazy" /> : <Jar seed={h.id} />}<div class="txt"><b title={h.title}>{h.title}</b><Facts of={[tr.fill(tr.mods.by, { author: h.author }), tr.fill(tr.mods.downloads, { n: tr.num(h.downloads) })]} /></div><p>{h.description}</p><div class="row">{inst.includes(h.id) ? <Button small disabled>{tr.mods.installed}</Button> : <Button small kind="go" disabled={v.busy} onClick={() => beforeMod(() => install(h))}>{tr.mods.install}</Button>}</div></div>)}</div>{hits.length < total && <div class="row" style={{ justifyContent: 'center', marginTop: '14px' }}><Button onClick={() => void load(hits.length)}>{tr.mods.more}</Button></div>}</div>}</>;
}

// ---- Players ----
function Players({ v }: { v: ServerView }) {
  const d = useAsync(() => api.players(v.id), [v.id, v.state, v.stats.players.join()]), st = useAsync(() => api.settings(v.id), [v.id]), edit = (l: PlayerList, n: string, add: boolean) => run(async () => { await api.editPlayer(v.id, l, n, add); d.reload(); });
  if (!d.data) return <Panel>{d.error ? <Problem e={d.error} retry={d.reload} /> : tr.common.loading}</Panel>;
  const x = d.data, moving = v.state === 'starting' || v.state === 'stopping';
  const block = (l: PlayerList, title: string, hint: string, extra?: ComponentChildren) => <section><h3>{title}</h3><small>{hint}</small>{extra}<AddPlayer disabled={moving} onAdd={(n) => edit(l, n, true)} />{x[l].length ? x[l].map((p) => <div class="item" key={p.uuid}><div>{p.name}</div><Button small disabled={moving} onClick={() => void edit(l, p.name, false)}>{tr.common.remove}</Button></div>) : <p class="none">{tr.players.none}</p>}</section>;
  return <Panel><div class="scroll"><div class="cols">
    <section><h3>{tr.players.online}</h3>{x.online.length ? x.online.map((n) => <div class="item" key={n}><div>{n}</div><Button small onClick={() => void run(() => api.kick(v.id, n))}>{tr.players.kick}</Button><Button small onClick={() => void edit('banned', n, true)}>{tr.players.ban}</Button></div>) : <p class="none">{tr.players.noneOnline}</p>}{x.firstPlayers.map((n) => <p class="warnline" key={n}>{tr.fill(tr.players.waiting, { name: n })}</p>)}</section>
    {block('whitelist', tr.players.whitelist, tr.players.whitelistHint, st.data?.props['white-list'] === 'false' && <p class="warnline">{tr.players.whitelistOff}</p>)}{block('ops', tr.players.ops, tr.players.opsHint)}{block('banned', tr.players.banned, tr.players.bannedHint)}</div></div></Panel>;
}
function AddPlayer(p: { onAdd: (n: string) => Promise<unknown>; disabled: boolean }) { const [n, setN] = useState(''), [b, setB] = useState(false); return <form class="row" style={{ flexWrap: 'nowrap' }} onSubmit={(e) => { e.preventDefault(); if (!n) return; setB(true); void p.onAdd(n).finally(() => { setB(false); setN(''); }); }}><input value={n} maxLength={16} aria-label={tr.players.name} placeholder={tr.players.name} onInput={(e) => setN(e.currentTarget.value.trim())} /><Button small type="submit" disabled={!n || b || p.disabled}>{tr.common.add}</Button></form>; }

// ---- Worlds ----
function Worlds({ v }: { v: ServerView }) {
  const d = useAsync(() => api.worlds(v.id), [v.id, v.busy, v.state]), [src, setSrc] = useState<string | null>(null), [reset, setReset] = useState(false), [seed, setSeed] = useState(''), off = live(v) || v.busy;
  const job = (f: () => Promise<string | null>, msg?: string) => void run(async () => { const id = await f(); if (id === null) return; await taskDone(id); d.reload(); if (msg) ok(msg); });
  const pick = (k: 'zip' | 'folder') => void run(async () => setSrc(await api.pickWorld(k)));
  return <Panel title={tr.tabs.worlds} right={<div class="row"><Button small disabled={off} onClick={() => pick('zip')}>{tr.worlds.importZip}</Button><Button small disabled={off} onClick={() => pick('folder')}>{tr.worlds.importFolder}</Button></div>}><div class="scroll list" style={{ alignContent: 'start' }}>
    {live(v) && <p class="warnline">{tr.worlds.stopped}</p>}{d.data?.length === 0 && <p class="none">{tr.worlds.none}</p>}
    {d.data?.map((w) => <div class="item" key={w.name}><div><b>{w.name}</b>{w.active && <em class="tag">{tr.worlds.active}</em>}<Facts of={[tr.size(w.size), tr.fill(tr.worlds.last, { date: tr.date(w.modified) })]} /></div>{!w.active && <Button small disabled={off} onClick={() => void run(async () => { await api.useWorld(v.id, w.name); d.reload(); })}>{tr.worlds.use}</Button>}<Button small disabled={v.busy} onClick={() => job(() => api.exportWorld(v.id, w.name), tr.worlds.exported)}>{tr.worlds.export}</Button>{w.active && <Button small disabled={off} onClick={() => { setSeed(''); setReset(true); }}>{tr.worlds.reset}</Button>}</div>)}</div>
    {src && <Modal title={tr.worlds.modeTitle} onClose={() => setSrc(null)} footer={<Button onClick={() => setSrc(null)}>{tr.common.cancel}</Button>}>{([[false, tr.worlds.modeAdd, tr.worlds.modeAddHint], [true, tr.worlds.modeReplace, tr.worlds.modeReplaceHint]] as const).map(([r, a, b]) => <button type="button" class="choice" key={a} onClick={() => { const s = src; setSrc(null); job(() => api.importWorld(v.id, s, r), tr.worlds.imported); }}><h3>{a}</h3><span>{b}</span></button>)}</Modal>}
    {reset && <Confirm title={tr.worlds.resetTitle} body={tr.worlds.resetBody} action={tr.worlds.resetGo} danger onClose={() => setReset(false)} onYes={() => job(() => api.resetWorld(v.id, seed.trim()))}><Field label={tr.worlds.seed}>{(id) => <input id={id} value={seed} onInput={(e) => setSeed(e.currentTarget.value)} />}</Field></Confirm>}
  </Panel>;
}

// ---- Backups ----
function Backups({ v }: { v: ServerView }) {
  const d = useAsync(() => api.backups(v.id), [v.id, v.busy]), st = useAsync(() => api.settings(v.id), [v.id]), [res, setRes] = useState<{ file: string; at: string } | null>(null), [del, setDel] = useState<string | null>(null), [b, setB] = useState<ServerSettings['backup'] | null>(null);
  useEffect(() => { if (st.data) setB(st.data.backup); }, [st.data]);
  const save = (x: ServerSettings['backup']) => { setB(x); void run(() => api.updateSettings(v.id, { backup: x })); }, moving = v.state === 'starting' || v.state === 'stopping';
  return <Panel title={tr.tabs.backups} right={<div class="row"><Button small onClick={() => void run(() => api.openBackups(v.id))}>{tr.backups.folder}</Button><Button kind="gold" disabled={v.busy || moving} onClick={() => void run(async () => { await taskDone(await api.backup(v.id)); d.reload(); ok(tr.backups.done); })}>{tr.backups.now}</Button></div>}><div class="scroll">
    {b && <div class="list" style={{ marginBottom: '16px' }}><Toggle label={tr.backups.auto} hint={tr.backups.autoHint} value={b.enabled} onChange={(x) => save({ ...b, enabled: x })} /><div class="two">{b.enabled && <Slider label={tr.backups.every} suffix={tr.backups.hours} value={b.everyHours} min={1} max={72} onChange={(x) => save({ ...b, everyHours: x })} />}<Slider label={tr.backups.keep} hint={tr.backups.keepHint} value={b.keep} min={1} max={30} onChange={(x) => save({ ...b, keep: x })} /></div></div>}
    {live(v) && !!d.data?.length && <p class="warnline" style={{ marginBottom: '8px' }}>{tr.backups.stopped}</p>}{d.data?.length === 0 && <p class="none">{tr.backups.none}</p>}
    <div class="list">{d.data?.map((x) => <div class="item" key={x.file}><div><b>{tr.date(x.at)}</b><Facts of={[tr.backups.kinds[x.kind], `Minecraft ${x.mc}`, tr.size(x.size)]} /></div><Button small disabled={live(v) || v.busy} onClick={() => setRes(x)}>{tr.backups.restore}</Button><Button small disabled={v.busy} onClick={() => setDel(x.file)}>{tr.common.del}</Button></div>)}</div></div>
    {res && <Confirm title={tr.backups.restoreTitle} body={tr.fill(tr.backups.restoreBody, { date: tr.date(res.at) })} action={tr.backups.restore} onClose={() => setRes(null)} onYes={() => void run(async () => { await taskDone(await api.restore(v.id, res.file)); d.reload(); ok(tr.backups.restored); })} />}
    {del && <Confirm title={tr.backups.delTitle} body={tr.backups.delBody} action={tr.common.del} danger onClose={() => setDel(null)} onYes={() => void run(async () => { await api.deleteBackup(v.id, del); d.reload(); })} />}
  </Panel>;
}

// ---- More ----
function More({ v, open, back }: { v: ServerView; open: (id: string) => void; back: () => void }) {
  const [ver, setVer] = useState(false), [mc, setMc] = useState(v.mcVersion), [build, setBuild] = useState(v.build), [dup, setDup] = useState<string | null>(null), [del, setDel] = useState(false), [withB, setWithB] = useState(false), [typed, setTyped] = useState(''), [name, setName] = useState(false), off = live(v) || v.busy;
  const down = isRelease(mc) && isRelease(v.mcVersion) && compareVersions(mc, v.mcVersion) < 0;
  const item = (t: string, b: string, btn: string, f: () => void, dis = off, danger = false) => <div class="item"><div><b>{t}</b><small>{b}</small></div><Button small kind={danger ? 'stop' : 'plain'} disabled={dis} onClick={f}>{btn}</Button></div>;
  return <Panel><div class="scroll list" style={{ alignContent: 'start' }}>{live(v) && <p class="warnline">{tr.more.stopped}</p>}
    {item(tr.more.rename, tr.more.renameBody, tr.more.rename, () => setName(true), false)}
    {item(tr.more.version, tr.fill(tr.more.current, { what: `${tr.typeName[v.type]} ${v.mcVersion}${v.type === 'vanilla' ? '' : ` (${v.build})`}` }), tr.more.version, () => { setMc(v.mcVersion); setBuild(v.build); setVer(true); })}
    {item(tr.more.duplicate, tr.more.duplicateBody, tr.more.duplicate, () => setDup(tr.fill(tr.more.duplicateName, { name: v.name }).slice(0, 48)))}
    {item(tr.more.folder, tr.more.folderBody, tr.more.folder, () => void run(() => api.openFolder(v.id)), false)}
    {item(tr.more.del, tr.more.delBody, tr.more.del, () => { setTyped(''); setWithB(false); setDel(true); }, off, true)}</div>
    {ver && <Modal wide title={tr.more.version} onClose={() => setVer(false)} footer={<><Button onClick={() => setVer(false)}>{tr.common.cancel}</Button><Button kind={down ? 'stop' : 'go'} disabled={!mc || !build} onClick={() => { setVer(false); void run(async () => { await taskDone(await api.changeVersion(v.id, mc, build)); ok(tr.more.changed); }); }}>{tr.more.change}</Button></>}><p>{tr.more.versionBody}</p><VersionPicker type={v.type} mc={mc} build={build} onChange={(a, b) => { setMc(a); setBuild(b); }} />{down && <p class="warnline bad" role="alert"><b>{tr.more.downgrade}</b></p>}{mc !== v.mcVersion && v.type !== 'vanilla' && <p class="warnline">{tr.more.modsWarn}</p>}{mc === v.mcVersion && build === v.build && <small>{tr.more.same}</small>}</Modal>}
    {name && <Rename v={v} onClose={() => setName(false)} />}
    {dup !== null && <Confirm title={tr.more.duplicate} body={tr.more.duplicateBody} action={tr.more.duplicate} disabled={!dup.trim()} onClose={() => setDup(null)} onYes={() => void run(async () => { const t = await taskDone(await api.duplicate(v.id, dup)); ok(tr.more.duplicated); open(t.result as string); })}><Field label={tr.wizard.name}>{(id) => <input id={id} value={dup} maxLength={48} onInput={(e) => setDup(e.currentTarget.value)} />}</Field></Confirm>}
    {del && <Confirm title={tr.fill(tr.more.delTitle, { name: v.name })} body={tr.more.delBody} action={tr.more.del} danger disabled={typed.trim() !== v.name} onClose={() => setDel(false)} onYes={() => void run(async () => { await api.remove(v.id, withB); ok(tr.more.deleted); back(); })}><Field label={tr.fill(tr.more.delType, { name: v.name })}>{(id) => <input id={id} value={typed} onInput={(e) => setTyped(e.currentTarget.value)} />}</Field><label class="check"><input type="checkbox" checked={withB} onChange={(e) => setWithB(e.currentTarget.checked)} />{tr.more.delBackups}</label></Confirm>}
  </Panel>;
}
