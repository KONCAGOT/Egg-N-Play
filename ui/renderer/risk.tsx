import { useState } from 'preact/hooks';
import { saveSettings, store, tr } from './lib';
import { Confirm } from './ui';

/** Tells once, before the first one, that a mod is a program. What was asked goes on after the answer. */
export function useModNotice() {
  const [go, setGo] = useState<(() => void) | null>(null), t = tr.mods.notice;
  const before = (then: () => void) => { if (store.info!.settings.modsNotice) then(); else setGo(() => then); };
  return [before, go && <Confirm title={t.title} body={t.body} action={t.go} onClose={() => setGo(null)} onYes={() => { void saveSettings({ modsNotice: true }); go(); }}><p class="warnline">{t.tip}</p></Confirm>] as const;
}

/** What lets strangers in, if anything. */
export const risksOf = (p: Record<string, string>) => (['white-list', 'online-mode'] as const).filter((k) => p[k] === 'false');
/** Asks only when the server can be reached from the internet and strangers could get in. */
export function useRisk() {
  const [ask, setAsk] = useState<{ of: ReturnType<typeof risksOf>; go: () => void } | null>(null), t = tr.guide.risk;
  const before = (props: Record<string, string>, then: () => void) => { const of = risksOf(props); if (of.length) setAsk({ of, go: then }); else then(); };
  return [before, ask && <Confirm title={t.title} body={[ask.of.includes('white-list') && t.open, ask.of.includes('online-mode') && t.fake].filter(Boolean).join(' ')} action={t.go} danger onClose={() => setAsk(null)} onYes={ask.go}><p class="warnline">{tr.fill(t.fix, { list: tr.join(ask.of.map((k) => tr.propNames[k])) })}</p></Confirm>] as const;
}
