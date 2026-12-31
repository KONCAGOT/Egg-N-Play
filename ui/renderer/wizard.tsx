import { useEffect, useMemo, useState } from 'preact/hooks';
import { api, fail, ok, play, plainOf, run, store, taskDone, tr, useAsync, useStore, CallError } from './lib';
import { Button, Chick, Crop, Facts, Field, Modal, Slider, Toggle } from './ui';
import { Progress } from './progress';
import { compareVersions, isRelease } from '../core/mcversion';
import { SERVER_TYPES, type ServerType } from '../core/types';
import type { FoundServer } from '../shared/api';

/** Version and build lists, shared by the wizard and the change-version dialog. */
export function VersionPicker(p: { type: ServerType; mc: string; build: string; onChange: (mc: string, build: string) => void }) {
  const [snap, setSnap] = useState(false), [q, setQ] = useState('');
  const canSnap = p.type === 'vanilla' || p.type === 'fabric';
  const list = useAsync(() => api.versions(p.type, snap && canSnap), [p.type, snap]);
  const builds = useAsync(() => (p.mc ? api.builds(p.type, p.mc) : Promise.resolve([])), [p.type, p.mc]);
  const [beta, setBeta] = useState(false);
  useEffect(() => { const b = builds.data; if (b?.length && !b.some((x) => x.id === p.build)) p.onChange(p.mc, (b.find((x) => x.recommended) ?? b.find((x) => x.stable) ?? b[0]).id); }, [builds.data]);
  useEffect(() => { const l = list.data?.list; if (l?.length && !p.mc) p.onChange((l.find((x) => x.stable) ?? l[0]).id, ''); }, [list.data]);
  if (list.error) return <Problem e={list.error} retry={list.reload} />;
  const shown = (list.data?.list ?? []).filter((v) => v.id.includes(q.trim()));
  const hasStable = builds.data?.some((b) => b.stable), opts = (builds.data ?? []).filter((b) => b.stable || beta || !hasStable || b.id === p.build).slice(0, 200);
  return <>
    {list.data?.offline && <p class="warnline">{tr.common.offline}</p>}
    <div class="row"><input class="grow" style={{ maxWidth: '260px' }} aria-label={tr.wizard.search} placeholder={tr.wizard.search} value={q} onInput={(e) => setQ(e.currentTarget.value)} />{canSnap && <Toggle label={tr.wizard.snapshots} value={snap} onChange={setSnap} />}</div>
    {!list.data ? <p>{tr.common.loading}</p> : <div class="versions" role="listbox" aria-label={tr.wizard.versionQ}>{shown.slice(0, 400).map((v) => <button type="button" role="option" aria-selected={v.id === p.mc} key={v.id} title={v.id} class={`ver ${v.id === p.mc ? 'on' : ''}`} onClick={() => { if (v.id !== p.mc) { play('tab'); p.onChange(v.id, ''); } }}>{v.id}</button>)}</div>}
    {p.type !== 'vanilla' && p.mc && (builds.error ? <Problem e={builds.error} retry={builds.reload} /> : builds.data && !builds.data.length ? <p class="warnline bad">{tr.wizard.noBuilds}</p> : <div class="row"><div class="grow" style={{ maxWidth: '340px' }}><Field label={p.type === 'paper' || p.type === 'purpur' ? tr.wizard.buildPaper : tr.wizard.build}>{(id) => <select id={id} value={p.build} disabled={!builds.data} onChange={(e) => p.onChange(p.mc, e.currentTarget.value)}>{opts.map((b) => <option key={b.id} value={b.id}>{b.id}{b.recommended ? ` (${tr.wizard.recommended})` : b.stable ? '' : ` (${tr.wizard.beta})`}</option>)}</select>}</Field></div>
      {hasStable && builds.data?.some((b) => !b.stable) && <Toggle label={tr.wizard.showBeta} value={beta} onChange={setBeta} />}</div>)}
    {builds.data?.find((b) => b.id === p.build)?.oldLog && <p class="warnline" role="status">{tr.wizard.oldLog}</p>}
  </>;
}
export function Problem(p: { e: unknown; retry: () => void }) {
  const t = tr.error(plainOf(p.e));
  return <div class="trouble" role="alert"><b>{t.what}</b><p>{t.why} {t.next}</p><div class="row"><Button small onClick={p.retry}>{tr.common.retry}</Button></div></div>;
}
export function RamFields(p: { min: number; max: number; except?: string; onChange: (min: number, max: number) => void; pending?: boolean }) {
  const s = useStore(), MB = 1024 ** 2, total = Math.floor(s.mem.total / MB / 512) * 512;
  const others = s.servers.filter((x) => x.id !== p.except && x.state !== 'stopped' && x.state !== 'error').reduce((a, x) => a + x.ramMax, 0);
  const left = total - others - p.max;
  return <>
    <Slider label={tr.ram.max} pending={p.pending} value={p.max} min={512} max={total} step={256} scale={1024} suffix={tr.units.gb} onChange={(v) => p.onChange(Math.min(p.min, v), v)} />
    <Slider label={tr.ram.min} value={p.min} min={256} max={total} step={256} scale={1024} suffix={tr.units.gb} onChange={(v) => p.onChange(v, Math.max(v, p.max))} />
    <Facts of={[tr.fill(tr.ram.total, { size: tr.size(s.mem.total) }), tr.fill(tr.ram.free, { size: tr.size(s.mem.free) }), tr.fill(tr.ram.assigned, { size: tr.size(s.mem.assigned) })]} />
    {left < 6 * 1024 && <p class="warnline" role="status">{tr.fill(tr.ram.low, { size: tr.size(Math.max(0, left) * MB) })}</p>}
  </>;
}

export function Wizard(p: { onClose: () => void; onOpen: (id: string) => void }) {
  const s = useStore(), [step, setStep] = useState(0), [type, setType] = useState<ServerType>('vanilla'), [mc, setMc] = useState(''), [build, setBuild] = useState('');
  const free = useMemo(() => { let n = tr.wizard.nameDefault; for (let i = 2; store.servers.some((x) => x.name.toLowerCase() === n.toLowerCase()); i++) n = `${tr.wizard.nameDefault} ${i}`; return n; }, []);
  const [name, setName] = useState(free), [ram, setRam] = useState<[number, number]>([1024, Math.min(4096, Math.max(1024, Math.floor(s.mem.total / 1024 ** 2 / 2 / 512) * 512))]), [port, setPort] = useState(25565), [player, setPlayer] = useState(s.info?.settings.lastPlayer ?? '');
  const [g, setG] = useState({ gamemode: 'survival', difficulty: 'normal', 'max-players': '10', motd: '', 'level-seed': '', 'online-mode': 'true', 'white-list': 'true', pvp: 'true', hardcore: 'false' });
  const [eula, setEula] = useState(false), [task, setTask] = useState<string | null>(null), [end, setEnd] = useState<{ id?: string; error?: unknown } | null>(null);
  useEffect(() => { void run(async () => setPort(await api.nextPort())); }, []);
  const portState = useAsync(() => api.checkPort(null, '', port), [port]);
  const set = (k: keyof typeof g, v: string) => setG({ ...g, [k]: v });
  const valid = [true, !!mc && !!build, !!name.trim() && port > 0 && port < 65536 && (!player || /^\w{1,16}$/.test(player)), +g['max-players'] >= 1 && +g['max-players'] <= 500, eula][step];
  const go = async () => {
    setEnd(null);
    try {
      const id = await api.create({ name, type, mcVersion: mc, build, ramMin: ram[0], ramMax: ram[1], port, ip: '', props: { ...g, motd: g.motd || name }, rules: { pvp: g.pvp === 'true' }, player, eula });
      setTask(id);
      const t = await taskDone(id); play('plant'); setEnd({ id: t.result as string });
    } catch (e) { setEnd({ error: e }); }
  };
  if (task || end) {
    const t = task ? s.tasks[task] : undefined, cancelled = end?.error instanceof CallError && end.error.plain.code === 'cancelled', err = end?.error && !cancelled ? tr.error(plainOf(end.error)) : null;
    const close = () => { if (end) p.onClose(); };
    return <Modal title={end?.id ? tr.wizard.done : end ? tr.wizard.failed : `${tr.wizard.creating} ${name}`} onClose={close} footer={end?.id ? <><Button onClick={p.onClose}>{tr.common.close}</Button><Button kind="go" onClick={() => p.onOpen(end.id!)}>{tr.wizard.goServer}</Button></> : end ? <><Button onClick={p.onClose}>{tr.common.close}</Button><Button kind="go" onClick={() => void go()}>{tr.common.retry}</Button></> : <Button onClick={() => task && void api.cancelTask(task)}>{tr.common.cancel}</Button>}>
      <div class="row" style={{ justifyContent: 'center' }}><Chick pose={end?.id ? 'jump' : end ? 'worry' : 'sack'} scale={3} />{end?.id && <Crop state="online" crop={s.servers.find((x) => x.id === end.id)?.crop ?? 0} scale={6} />}</div>
      {!end && t && <Progress t={t} />}{cancelled && <p>{tr.wizard.cancelled}</p>}{err && <><h3>{err.what}</h3><p>{err.why}</p><p><b>{err.next}</b></p></>}
    </Modal>;
  }
  const last = step === 4;
  return <Modal wide title={tr.wizard.title} onClose={p.onClose} footer={<>{step > 0 && <Button onClick={() => setStep(step - 1)}>{tr.common.back}</Button>}<Button kind={last ? 'gold' : 'go'} disabled={!valid} onClick={() => (last ? void go() : setStep(step + 1))}>{last ? tr.wizard.create : tr.common.next}</Button></>}>
    <ol class="steps">{tr.wizard.steps.map((x, i) => <li key={x} class={i === step ? 'now' : i < step ? 'was' : ''} aria-current={i === step ? 'step' : undefined}>{x}</li>)}</ol>
    <div class="wiz">
      {step === 0 && <><h3>{tr.wizard.typeQ}</h3><div class="choices" role="radiogroup">{SERVER_TYPES.map((t) => <button type="button" role="radio" aria-checked={t === type} key={t} class={`choice ${t === type ? 'on' : ''}`} onClick={() => { if (t !== type) { play('tab'); setType(t); setMc(''); setBuild(''); } }}><h3>{tr.typeName[t]}</h3><span>{tr.typeInfo[t]}</span></button>)}</div></>}
      {step === 1 && <><div><h3>{tr.wizard.versionQ}</h3><small>{tr.wizard.versionHint}</small></div><VersionPicker type={type} mc={mc} build={build} onChange={(a, b) => { setMc(a); setBuild(b); }} /></>}
      {step === 2 && <div class="set-grid"><section><Field label={tr.wizard.name}>{(id) => <input id={id} value={name} maxLength={48} onInput={(e) => setName(e.currentTarget.value)} />}</Field><Field label={tr.wizard.player} hint={tr.wizard.playerHint}>{(id) => <input id={id} value={player} maxLength={16} onInput={(e) => setPlayer(e.currentTarget.value.trim())} />}</Field><Field label={tr.wizard.port} hint={tr.wizard.portHint}>{(id) => <input id={id} class="num" inputMode="numeric" value={port || ''} onInput={(e) => setPort(+e.currentTarget.value.replace(/\D/g, '').slice(0, 5))} />}</Field>{portState.data?.status === 'otherServer' && <p class="warnline">{tr.fill(tr.wizard.portOther, { name: portState.data.name! })}</p>}{portState.data?.status === 'inUse' && <p class="warnline">{tr.wizard.portBusy}</p>}</section><section><RamFields min={ram[0]} max={ram[1]} onChange={(a, b) => setRam([a, b])} /></section></div>}
      {step === 3 && <div class="set-grid"><section>
        <div class="two"><Field label={tr.propNames.gamemode}>{(id) => <select id={id} value={g.gamemode} onChange={(e) => set('gamemode', e.currentTarget.value)}>{Object.entries(tr.settings.gamemode).map(([k, n]) => <option value={k} key={k}>{n}</option>)}</select>}</Field><Field label={tr.propNames.difficulty}>{(id) => <select id={id} value={g.difficulty} onChange={(e) => set('difficulty', e.currentTarget.value)}>{Object.entries(tr.settings.difficulty).map(([k, n]) => <option value={k} key={k}>{n}</option>)}</select>}</Field></div>
        <Slider label={tr.propNames['max-players']} value={+g['max-players']} min={1} max={100} onChange={(v) => set('max-players', String(v))} />
        <Field label={tr.propNames.motd} hint={tr.settings.hints.motd}>{(id) => <input id={id} value={g.motd} placeholder={name} maxLength={59} onInput={(e) => set('motd', e.currentTarget.value)} />}</Field>
        <Field label={tr.worlds.seed}>{(id) => <input id={id} value={g['level-seed']} onInput={(e) => set('level-seed', e.currentTarget.value)} />}</Field></section>
        <section>{(['white-list', 'online-mode', 'pvp', 'hardcore'] as const).map((k) => <Toggle key={k} label={tr.propNames[k]} hint={tr.settings.hints[k]} value={g[k] === 'true'} onChange={(v) => set(k, String(v))} />)}{g['white-list'] === 'true' && !player && <p class="warnline">{tr.wizard.whitelistNoName}</p>}</section></div>}
      {last && <><div class="row"><Crop state="online" crop={s.servers.length % 7} scale={5} /><div><small>{tr.wizard.summary}</small><h2>{name}</h2><p>{tr.typeName[type]} {mc}{type !== 'vanilla' && ` (${build})`}</p><p>{tr.fill(tr.wizard.summaryLine, { ram: tr.size(ram[1] * 1024 ** 2), port })}</p><small>{tr.wizard.java}</small></div></div><p>{tr.wizard.eulaBody}</p><div class="row"><Button small onClick={() => void run(() => api.openEula())}>{tr.wizard.eulaLink}</Button><code class="path">https://www.minecraft.net/eula</code></div><label class="check"><input type="checkbox" checked={eula} onChange={(e) => setEula(e.currentTarget.checked)} />{tr.wizard.eulaCheck}</label></>}
    </div></Modal>;
}

export function ImportServer(p: { onClose: () => void; onOpen: (id: string) => void }) {
  const s = useStore(), [f, setF] = useState<FoundServer | null>(null), [eula, setEula] = useState(false), [trust, setTrust] = useState(false), [keep, setKeep] = useState(false), [task, setTask] = useState<string | null>(null);
  const pick = () => run(async () => { const r = await api.pickServerFolder(); if (r) { setF(r); setTrust(false); setKeep(false); } });
  const go = async () => { try { const id = await api.importFolder(f!.path, { name: f!.name, type: f!.type!, mcVersion: f!.mcVersion, build: f!.build, eula, trust, keepArguments: keep }); setTask(id); const t = await taskDone(id); ok(tr.import.done); p.onOpen(t.result as string); } catch (e) { setTask(null); fail(e); } };
  const t = task ? s.tasks[task] : undefined, okVersion = !!f && (isRelease(f.mcVersion) ? compareVersions(f.mcVersion, f.type === 'vanilla' ? '1.2.5' : '1.7.10') >= 0 : /\w/.test(f.mcVersion));
  return <Modal title={tr.import.title} onClose={() => !task && p.onClose()} footer={task ? <Button onClick={() => void api.cancelTask(task)}>{tr.common.cancel}</Button> : <><Button onClick={p.onClose}>{tr.common.cancel}</Button><Button kind="go" disabled={!f?.type || !okVersion || !eula || !trust || !f.name.trim()} onClick={() => void go()}>{tr.import.go}</Button></>}>
    <p>{tr.import.body}</p>{task ? t && <Progress t={t} /> : <>
      <div class="row"><Button kind={f ? 'plain' : 'gold'} onClick={() => void pick()}>{tr.import.pick}</Button><small>{tr.import.closeFirst}</small></div>
      {f && <><code class="path">{f.path}</code>{!f.type && <p class="warnline">{tr.import.unknown}</p>}
        <Field label={tr.wizard.name}>{(id) => <input id={id} value={f.name} maxLength={48} onInput={(e) => setF({ ...f, name: e.currentTarget.value })} />}</Field>
        <div class="two"><Field label={tr.import.type}>{(id) => <select id={id} value={f.type ?? ''} onChange={(e) => setF({ ...f, type: e.currentTarget.value as ServerType })}><option value="" disabled>{tr.common.choose}</option>{SERVER_TYPES.map((x) => <option key={x} value={x}>{tr.typeName[x]}</option>)}</select>}</Field><Field label={tr.import.version}>{(id) => <input id={id} value={f.mcVersion} onInput={(e) => setF({ ...f, mcVersion: e.currentTarget.value.trim() })} />}</Field></div>
        {!!f.arguments.length && <><div class="warnline bad" role="alert"><p>{tr.import.odd}</p>{f.arguments.map((a) => <code class="path" key={a}>{a}</code>)}</div>
          <label class="check"><input type="checkbox" checked={keep} onChange={(e) => setKeep(e.currentTarget.checked)} />{tr.import.keep}</label></>}
        <label class="check"><input type="checkbox" checked={trust} onChange={(e) => setTrust(e.currentTarget.checked)} />{tr.import.trust}</label>
        <label class="check"><input type="checkbox" checked={eula} onChange={(e) => setEula(e.currentTarget.checked)} />{tr.import.eula}</label><div class="row"><Button small onClick={() => void run(() => api.openEula())}>{tr.wizard.eulaLink}</Button></div></>}</>}
  </Modal>;
}
