import { render } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { api, boot, bump, fail, on, placeTold, play, route, routeRestored, run, hourNow, setRoute, saveSettings, setUnits, skyNow, store, tr, useStore } from './lib';
import { Button, Chick, Crop, Dance, Egg, Facts, Meter, Modal, Panel, Sky, Toasts, Toggle, Field } from './ui';
import { Wizard, ImportServer } from './wizard';
import { ServerPage } from './server';
import { StateTag, usePower } from './power';
import { Progress } from './progress';
import { Config, LangPick } from './config';
import { Guide } from './guide';
import { isNight } from '../core/sky';
import { measure } from './sound';
import type { FolderCheck, Route } from '../shared/api';

type Page = { at: 'farm' } | { at: 'server'; id: string } | { at: 'config' } | { at: 'guide'; id?: string };

function First() {
  const s = useStore(), [f, setF] = useState<FolderCheck | null>(null), [busy, setBusy] = useState(false);
  useEffect(() => { if (s.info) void run(async () => setF(await api.checkRoot(s.info!.suggestedRoot))); }, [!!s.info]);
  return <div class="first"><Sky height={1400} /><Panel>
    <div class="row"><Chick pose="wave" /><div class="grow"><h1>{tr.first.title}</h1></div></div>
    <LangPick /><p>{tr.first.body}</p>
    <Field label={tr.first.label} hint={tr.first.note}>{() => <code class="path">{f?.path}</code>}</Field>
    {f && f.free > 0 && <small>{tr.fill(tr.first.space, { size: tr.size(f.free) })}</small>}
    {f?.cloud && <p class="warnline" role="alert">{tr.first.cloud}</p>}
    <div class="row end"><Button onClick={() => void run(async () => { const p = await api.pickRoot(); if (p) setF(p); })}>{tr.first.change}</Button>
      <Button kind="go" disabled={!f || busy} onClick={() => { setBusy(true); void run(() => api.useRoot(f!.path)).finally(() => setBusy(false)); }}>{tr.first.go}</Button></div>
  </Panel><Toasts /></div>;
}

function Farm(p: { go: (x: Page) => void }) {
  const s = useStore(), { act, dialogs } = usePower(), [wiz, setWiz] = useState(false), [imp, setImp] = useState(false);
  const i = s.info!;
  return <main>
    {i.update && <Panel class="news"><Chick pose="wave" scale={1} /><div class="grow" role="status"><h2>{tr.fill(tr.update.title, { v: i.update })}</h2><p>{tr.fill(tr.update.body, { now: i.version })}</p></div>
      <Button small onClick={() => void saveSettings({ skipVersion: i.update! })}>{tr.update.skip}</Button><Button small kind="go" onClick={() => void run(() => api.openUpdate())}>{tr.update.see}</Button></Panel>}
    {s.servers.length > 0 && <div class="farm-bar"><Button kind="gold" onClick={() => setWiz(true)}>{tr.home.plant}</Button><Button onClick={() => setImp(true)}>{tr.home.import}</Button><span class="grow" /><Meter label={tr.home.ram} value={s.mem.assigned / s.mem.total} text={tr.of(tr.size(s.mem.assigned || 0), tr.size(s.mem.total))} /></div>}
    {s.servers.length === 0 ? <Panel class="empty"><Chick pose="nest" scale={3} /><h1>{tr.home.empty}</h1><p>{tr.home.emptyBody}</p><div class="row"><Button kind="gold" onClick={() => setWiz(true)}>{tr.home.plant}</Button><Button onClick={() => setImp(true)}>{tr.home.import}</Button></div></Panel>
      : <div class="field-grid">{s.servers.map((v) => <article class="plot" key={v.id}>
        <div class="bed" title={tr.crop[v.state]}>{[0, 1, 2, 3, 4].map((i) => <Crop key={i} state={v.state} crop={v.crop} />)}</div>
        <div class="plot-sign">
          <div class="plot-top"><h3 title={v.name}>{v.name}</h3><StateTag v={v} /></div>
          <div>{tr.typeName[v.type]} {v.mcVersion}<Facts of={[v.state === 'online' ? tr.fill(tr.home.players, { n: v.stats.players.length, max: v.maxPlayers }) : tr.crop[v.state], tr.fill(tr.home.portLine, { port: v.port })]} /></div>
          {v.whitelistLost && <p class="warnline bad">{tr.players.lost.title}</p>}
          <div class="row">{v.state === 'stopped' || v.state === 'error' ? <Button kind="go" disabled={v.busy} onClick={() => act.start(v)}>{tr.actions.start}</Button> : <Button kind="stop" disabled={v.state === 'stopping'} onClick={() => act.stop(v)}>{tr.actions.stop}</Button>}<Button onClick={() => p.go({ at: 'server', id: v.id })}>{tr.home.manage}</Button></div>
        </div></article>)}
        <button type="button" class="plot free" onClick={() => setWiz(true)}><Crop state="stopped" crop={0} scale={4} /><span>{tr.home.emptyPlot}</span></button>
      </div>}
    {wiz && <Wizard onClose={() => setWiz(false)} onOpen={(id) => { setWiz(false); p.go({ at: 'server', id }); }} />}
    {imp && <ImportServer onClose={() => setImp(false)} onOpen={(id) => { setImp(false); p.go({ at: 'server', id }); }} />}
    {dialogs}
  </main>;
}

function Tasks() {
  const s = useStore();
  const list = Object.values(s.tasks).filter((t) => t.kind !== 'create' && t.kind !== 'importServer');
  return <div class="tasks">{list.map((t) => <div class="task" key={t.id} role="status"><b>{(tr.taskNames as Record<string, string>)[t.kind]}</b><span>{t.name}</span><Progress t={t} />{t.cancellable && <div class="row end"><Button small onClick={() => void api.cancelTask(t.id)}>{tr.common.cancel}</Button></div>}</div>)}</div>;
}

/** Shown when the window is closed, until the person chooses once and for all. */
function Closing(p: { onClose: () => void }) {
  const [keep, setKeep] = useState(false), n = useStore().servers.filter((x) => x.state !== 'stopped' && x.state !== 'error').length;
  const go = (mode: 'background' | 'quit') => { p.onClose(); setTimeout(() => void run(async () => { await placeTold(); await api.closeAnswer(mode, keep); }), 0); };
  return <Modal light title={tr.closing.title} onClose={p.onClose} footer={<><Button onClick={() => go('quit')}>{tr.closing.quit}</Button><Button kind="go" onClick={() => go('background')}>{tr.closing.background}</Button></>}>
    <div class="row nowrap"><Chick pose="sleep" /><p class="grow">{tr.closing.body}</p></div>{n > 0 && <p class="warnline">{tr.plural(tr.quit.message, n)}</p>}<Toggle label={tr.closing.remember} hint={tr.closing.rememberHint} value={keep} onChange={setKeep} /></Modal>;
}

function App() {
  const s = useStore(), [page, go] = useState<Page>(route.page as Page), [about, setAbout] = useState(false), [closing, setClosing] = useState(false), [night, setNight] = useState(false);
  useEffect(() => { const f = () => setNight(isNight(skyNow().hour)); f(); window.addEventListener('resize', f); const t = setInterval(f, 60_000); return () => { clearInterval(t); window.removeEventListener('resize', f); }; }, []);
  useEffect(() => { if (page.at === 'server' && s.servers.length >= 0 && s.info?.settings.root && !s.servers.some((x) => x.id === page.id)) { const t = setTimeout(() => { if (!store.servers.some((x) => x.id === page.id)) go({ at: 'farm' }); }, 1500); return () => clearTimeout(t); } return undefined; }, [s.servers, page]);
  useEffect(() => on('closing', () => { void api.closing(); setClosing(true); }), []);
  useEffect(() => { if (page.at !== 'server') setRoute({ page: page as Route['page'], tab: undefined }); }, [page]);
  const known = !!s.info, bye = closing && <Closing onClose={() => setClosing(false)} />;
  // The program shows the window once something is painted.
  useEffect(() => {
    if (!known) return;
    go(route.page as Page); routeRestored();
    // A hidden window may get no frames, so the timer makes sure.
    let told = false; const show = () => { if (!told) { told = true; void api.ready(); } };
    requestAnimationFrame(() => setTimeout(show, 0)); setTimeout(show, 120);
  }, [known]);
  if (!s.info) return <div class="splash"><Egg scale={4} force={false} /></div>;
  if (!s.info.settings.root) return <><First />{bye}</>;
  const v = page.at === 'server' ? s.servers.find((x) => x.id === page.id) : undefined, h = hourNow(), farm = page.at === 'farm', n = s.servers.length;
  const tab = (at: 'farm' | 'config' | 'guide', label: string) => <button type="button" class={`sign ${page.at === at ? 'on' : ''}`} aria-current={page.at === at ? 'page' : undefined} onClick={() => { if (page.at !== at) { play('tab'); go({ at }); } }}>{label}</button>;
  return <div class={`shell ${night ? 'night' : ''}`}><div class={`top ${farm ? '' : 'low'}`}><Sky height={farm ? 168 : 108} /><span class="by">by KONCAGOT</span><div class="top-in">
    <button type="button" class="brand" onClick={() => go({ at: 'farm' })}><Egg scale={farm ? 3 : 2} /><div><h1>{tr.app}</h1>{farm && <span class="facts"><span>{h < 5 || h >= 19 ? tr.home.greetNight : h < 12 ? tr.home.greetMorning : tr.home.greetDay}</span>{n > 0 && <span>{tr.plural(tr.home.servers, n)}</span>}{n > 0 && <span>{tr.fill(tr.home.onlineCount, { n: s.servers.filter((x) => x.state === 'online').length })}</span>}</span>}</div></button>
    <nav class="signs">{tab('farm', tr.nav.farm)}{tab('guide', tr.nav.guide)}{tab('config', tr.nav.settings)}<button type="button" class="sign" onClick={() => setAbout(true)}>{tr.nav.about}</button></nav></div></div>
    {page.at === 'server' ? (v ? <ServerPage key={v.id} v={v} back={() => go({ at: 'farm' })} open={(id) => go({ at: 'server', id })} guide={() => go({ at: 'guide', id: v.id })} /> : <main />) : page.at === 'config' ? <Config /> : page.at === 'guide' ? <Guide start={page.id} open={(id) => go({ at: 'server', id })} /> : <Farm go={go} />}
    <Tasks /><Toasts />{bye}
    {about && <Modal title={tr.about.title} onClose={() => setAbout(false)} footer={<Button kind="go" onClick={() => setAbout(false)}>{tr.common.close}</Button>}><div class="row dance"><Dance scale={2} /><div class="grow"><h1>{tr.app}</h1><p>{tr.fill(tr.about.version, { v: s.info.version })}</p></div></div><p>{tr.about.body}</p><p>{tr.about.free}</p><p>{tr.about.privacy}</p><small>{tr.about.legal}</small><small>{tr.about.credits}</small></Modal>}
  </div>;
}

(window as unknown as { __soundCheck: typeof measure }).__soundCheck = measure;
setUnits();
window.addEventListener('resize', () => { setUnits(); bump(); });
const root = document.getElementById('app')!;
render(<App />, root); void boot().catch(fail);
