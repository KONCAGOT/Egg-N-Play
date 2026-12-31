import { useEffect, useState } from 'preact/hooks';
import { api, copy, plainOf, play, run, tr, useAsync, useStore } from './lib';
import { Button, Field, Panel, Toggle } from './ui';
import { useRisk } from './risk';
import type { AddressCheck } from '../shared/api';

/** The name playit.gg inside a text opens its page. */
const Linked = ({ text }: { text: string }) => <>{text.split(/(playit\.gg)/).map((x, i) => (i % 2 ? <button type="button" class="link" key={i} onClick={() => void run(() => api.openPlayit())}>{x}</button> : x))}</>;

/** How to play with friends from anywhere: the steps, this server's details, and a real check of the address. */
export function Guide(p: { start?: string; open: (id: string) => void }) {
  const s = useStore(), [id, setId] = useState(p.start ?? ''), v = s.servers.find((x) => x.id === id) ?? s.servers[0], g = tr.guide;
  const [text, setText] = useState(''), [busy, setBusy] = useState(false), [res, setRes] = useState<AddressCheck | null>(null), [bad, setBad] = useState<unknown>(null);
  const st = useAsync(() => (v ? api.settings(v.id) : Promise.resolve(null)), [v?.id, v?.state === 'online']);
  useEffect(() => { setText(v?.publicAddress ?? ''); setRes(null); setBad(null); }, [v?.id]);
  const [way, setWay] = useState<'playit' | 'upnp'>('playit'), upnp = way === 'upnp';
  useEffect(() => { setWay(v?.upnp ? 'upnp' : 'playit'); }, [v?.id]);
  const [asking, setAsking] = useState(false), turn = (on: boolean) => { if (!v) return; setAsking(true); void run(() => api.setUpnp(v.id, on)).finally(() => setAsking(false)); };
  const [beforeRisk, riskAsk] = useRisk();
  const save = async () => { if (v && text.trim() !== v.publicAddress) await api.updateSettings(v.id, { publicAddress: text }); };
  const check = async () => { setBusy(true); setRes(null); setBad(null); try { await save(); const r = await api.checkAddress(v.id, text.trim()); setRes(r); play(r.ok ? 'online' : 'error'); } catch (e) { setBad(e); play('error'); } finally { setBusy(false); } };
  const invite = async () => {
    try {
      if (!upnp) await save();
      setBad(null);
      const mods = v.type === 'forge' || v.type === 'neoforge' || v.type === 'fabric';
      const loader = mods ? tr.fill(g.inviteLoader, { type: tr.typeName[v.type], build: v.build }) : '';
      copy(tr.fill(g.inviteText, { name: v.name, version: v.mcVersion, loader, address: upnp ? v.door.address : text.trim() }) + (mods ? `\n${g.inviteMods}` : ''), g.inviteCopied);
    } catch (e) { setBad(e); }
  };
  const local = !v?.ip ? '127.0.0.1' : v.ip, err = bad ? tr.error(plainOf(bad)) : null, props = st.data?.props;
  return <main><div class="prose guide">{riskAsk}
    <Panel title={g.title} right={!upnp && <Button small onClick={() => void run(() => api.openPlayit())}>{g.open}</Button>}>
      <div class="choices ways" role="radiogroup" aria-label={g.title}>{(['playit', 'upnp'] as const).map((w) => <button key={w} type="button" role="radio" aria-checked={way === w} class={`choice ${way === w ? 'on' : ''}`} onClick={() => setWay(w)}><b>{g.ways[w][0]}</b><small>{g.ways[w][1]}</small></button>)}</div>
      <p><Linked text={upnp ? g.upnp.intro : g.intro} /></p>
      <ol class="path-steps">{(upnp ? g.upnp.steps : g.steps).map(([a, b], i) => <li key={i}><i aria-hidden="true">{i + 1}</i><div><h3><Linked text={a} /></h3><p><Linked text={b} /></p></div></li>)}</ol></Panel>
    <Panel title={g.yours}>{!v ? <p class="none">{g.noServers}</p> : <div class="list">
      {s.servers.length > 1 && <Field label={g.server}>{(x) => <select id={x} value={v.id} onChange={(e) => setId(e.currentTarget.value)}>{s.servers.map((y) => <option key={y.id} value={y.id}>{y.name}</option>)}</select>}</Field>}
      {upnp ? <><Toggle label={g.upnp.turn} hint={g.upnp.turnHint} value={v.upnp} disabled={asking || (!v.upnp && !props)} onChange={(on) => (on ? beforeRisk(props!, () => turn(true)) : turn(false))} />
        {v.upnp && <div role="status">{v.door.state === 'open' ? <p class="warnline good"><b>{g.upnp.open}</b> <code>{v.door.address}</code> <Button small quiet onClick={() => copy(v.door.address)}>{tr.common.copy}</Button></p>
          : v.door.state === 'failed' ? <p class="warnline bad"><span><Linked text={g.upnp.failed[v.door.reason ?? 'refused']} /></span> <Button small disabled={asking} onClick={() => turn(true)}>{tr.common.retry}</Button></p>
          : <p class="warnline">{v.door.state === 'opening' ? g.upnp.opening : g.upnp.waiting}</p>}</div>}</> : <>
      <div class="two"><Field label={g.localAddress}>{(x) => <div class="row nowrap"><code class="path grow" id={x}>{local}</code><Button small quiet onClick={() => copy(local)}>{tr.common.copy}</Button></div>}</Field>
        <Field label={g.localPort}>{(x) => <div class="row nowrap"><code class="path grow" id={x}>{v.port}</code><Button small quiet onClick={() => copy(String(v.port))}>{tr.common.copy}</Button></div>}</Field></div>
      <Field label={g.address} hint={g.addressHint}>{(x) => <div class="row nowrap"><input id={x} class="grow" value={text} maxLength={260} spellcheck={false} placeholder="survival.joinmc.link" onInput={(e) => { setText(e.currentTarget.value); setRes(null); setBad(null); }} onBlur={() => { if (text.trim() !== v.publicAddress) void save().catch(setBad); }} />
        <Button kind="go" quiet disabled={!text.trim() || busy} onClick={() => void check()}>{busy ? g.checking : g.check}</Button></div>}</Field>
      {err && <p class="warnline bad" role="alert"><b>{err.what}</b> {err.why} {err.next}</p>}
      {res && (res.ok ? <p class="warnline good" role="status">{tr.fill(g.ok, { version: res.version, n: tr.num(res.players), max: tr.num(res.max) })}</p> : <p class="warnline bad" role="alert">{tr.fill(g.results[res.reason], { port: v.port })}</p>)}</>}
      {props?.['white-list'] === 'false' && <p class="warnline">{g.warnWhitelist}</p>}{props?.['online-mode'] === 'false' && <p class="warnline">{g.warnOnline}</p>}
      <div class="row end"><Button onClick={() => p.open(v.id)}>{tr.home.manage}</Button><Button kind="gold" quiet disabled={upnp ? !v.door.address : !text.trim()} onClick={() => beforeRisk(props ?? {}, () => void invite())}>{g.invite}</Button></div></div>}</Panel>
    <Panel title={g.troubleTitle}><dl class="faq">{g.trouble.map(([q, a]) => <div key={q}><dt>{q}</dt><dd>{a}</dd></div>)}</dl></Panel>
    <Panel title={g.other}><p>{g.otherBody}</p><p class="warnline">{g.safety}</p></Panel>
  </div></main>;
}
