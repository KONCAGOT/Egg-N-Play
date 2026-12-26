import { useState } from 'preact/hooks';
import { api, play, run, saveSettings, tr, useStore } from './lib';
import { Button, Field, Panel, Pick, Slider, Toggle } from './ui';
import { LANGS, langName, type Lang } from '../shared/i18n';

/** Each language is written in its own words, so anyone can find theirs. */
export const LangPick = (p: { bare?: boolean }) => { const s = useStore(); return <Pick bare={p.bare} label={tr.config.language} hint={tr.config.languageHint} value={s.info!.settings.lang} options={LANGS.map((l) => [l, langName(l)] as const)} onChange={(lang: Lang) => void saveSettings({ lang })} />; };

export function Config() {
  const s = useStore(), i = s.info!, c = i.settings, w = i.window, k = tr.config, [contact, setContact] = useState(c.contact);
  const named: Record<string, string> = { maximized: k.maximized, fullscreen: k.fullscreen }, sizes = ['maximized', 'fullscreen', ...w.sizes], pct = (n: number) => `${Math.round(n * 100)}%`;
  return <main><div class="prose">
    <Panel title={k.language}><LangPick bare /></Panel>
    <Panel title={k.window}><div class="list wide-gap">
      <Field label={k.size} hint={k.fullscreenHint}>{(id) => <select id={id} value={sizes.includes(w.current) ? w.current : '?'} onChange={(e) => { play('tab'); void run(() => api.setWindow(e.currentTarget.value)); }}>{!sizes.includes(w.current) && <option value="?" disabled>{k.custom} ({w.current.replace('x', ' × ')})</option>}{sizes.map((x) => <option key={x} value={x}>{named[x] ?? x.replace('x', ' × ')}</option>)}</select>}</Field>
      <Pick label={k.scale} hint={k.scaleHint} value={String(w.scale)} options={w.scales.map((x) => [String(x), pct(x)] as const)} onChange={(x) => void saveSettings({ scale: Number(x) })} /></div></Panel>
    <Panel><div class="list wide-gap"><Toggle label={k.sounds} hint={k.soundsHint} value={c.sounds} onChange={(v) => void saveSettings({ sounds: v }).then(() => v && play('ok'))} />
      {c.sounds && <Slider label={k.volume} suffix="%" value={Math.round(c.volume * 100)} min={0} max={100} step={5} onChange={(v) => void saveSettings({ volume: v / 100 }).then(() => play('on'))} />}</div></Panel>
    <Panel title={k.background}><div class="list wide-gap"><Pick label={k.onClose} hint={k.onCloseHint} value={c.askClose ? 'ask' : c.onClose} options={[['ask', k.closeAsk], ['background', k.closeBackground], ['quit', k.closeQuit]] as const} onChange={(v) => void saveSettings(v === 'ask' ? { askClose: true } : { askClose: false, onClose: v })} />
      <div class="row"><Button small onClick={() => void run(() => api.toBackground())}>{k.hideNow}</Button></div></div></Panel>
    <Panel title={k.look}><div class="list wide-gap"><Toggle label={k.animateLogo} hint={k.animateLogoHint} value={c.animateLogo} onChange={(v) => void saveSettings({ animateLogo: v })} /><Toggle label={k.animations} hint={k.animationsHint} value={c.animations} onChange={(v) => void saveSettings({ animations: v })} />{i.reducedMotion && <p class="warnline">{k.reduced}</p>}</div></Panel>
    {i.canUpdate && <Panel title={tr.update.section}><div class="list wide-gap"><Toggle label={tr.update.setting} hint={tr.update.settingHint} value={c.updateCheck} onChange={(v) => void saveSettings({ updateCheck: v })} /></div></Panel>}
    <Panel title={k.data}><div class="list wide-gap"><Field label={k.folder}>{(id) => <div class="row"><code class="path grow" id={id}>{c.root}</code><Button small onClick={() => void run(() => api.openRoot())}>{k.openFolder}</Button></div>}</Field>
      <p><b>{k.java}</b><br /> {i.javas.length ? tr.join(i.javas.map((j) => `Java ${j}`)) : k.javaNone}</p>
      <Field label={k.contact} hint={k.contactHint}>{(id) => <input id={id} value={contact} maxLength={120} onInput={(e) => setContact(e.currentTarget.value)} onBlur={() => contact !== c.contact && void saveSettings({ contact })} />}</Field></div></Panel>
  </div></main>;
}
