/**
 * Languages. Every text lives in locales/*.json, with the same keys in each file.
 * A file with "base" only says what changes from that other language.
 * To add a language: copy en.json, translate it, and add it to the list below.
 */
import en from '../../locales/en.json';
import es from '../../locales/es.json';
import esPE from '../../locales/es-PE.json';
import fr from '../../locales/fr.json';
import it from '../../locales/it.json';
import ja from '../../locales/ja.json';
import pt from '../../locales/pt.json';
import zhCN from '../../locales/zh-CN.json';

type Plural = { one?: string; other: string };
type Raw = typeof es;
const FILES = { en, es, 'es-PE': { ...es, ...esPE }, fr, pt, ja, it, 'zh-CN': zhCN } as const;
export type Lang = keyof typeof FILES;
export const LANGS = Object.keys(FILES) as Lang[];
export const langName = (l: Lang) => FILES[l].name;

type P = Record<string, string | number>;
const fill = (s: string, p: P) => s.replace(/\{(\w+)\}/g, (m, k: string) => (p[k] === undefined ? m : String(p[k])));

function make(lang: Lang) {
  const r = FILES[lang] as unknown as Raw, loc = r.locale;
  const rules = new Intl.PluralRules(loc), whole = new Intl.NumberFormat(loc), one = new Intl.NumberFormat(loc, { maximumFractionDigits: 1 });
  const list = new Intl.ListFormat(loc, { type: 'conjunction' }), when = new Intl.DateTimeFormat(loc, { day: 'numeric', month: 'short', year: 'numeric', hour: 'numeric', minute: '2-digit' });
  const plural = (x: Plural, n: number) => fill((rules.select(n) === 'one' && x.one) || x.other, { n: whole.format(n) });
  const errs = r.errors as Record<string, string[]>, finds = r.findings as Record<string, string[]>, names = r.propNames as Record<string, string>;
  const size = (b: number) => (b >= 1024 ** 3 ? `${one.format(b / 1024 ** 3)} ${r.units.gb}` : b >= 1024 ** 2 ? `${whole.format(Math.round(b / 1024 ** 2))} ${r.units.mb}` : b > 0 ? `${whole.format(Math.max(1, Math.round(b / 1024)))} ${r.units.kb}` : `0 ${r.units.gb}`);
  return {
    ...r, lang, size, plural,
    num: (n: number) => whole.format(n), tps: (n: number) => new Intl.NumberFormat(loc, { minimumFractionDigits: 1, maximumFractionDigits: 1 }).format(n),
    date: (iso: string) => when.format(new Date(iso)),
    join: (x: string[]) => list.format(x),
    of: (a: string, b: string) => fill(r.common.of, { a, b }),
    uptime: (s: number) => { const u = r.units, cjk = lang === 'ja' || lang === 'zh-CN' ? '' : ' '; return s >= 3600 ? `${Math.floor(s / 3600)}${cjk}${u.h} ${Math.floor((s % 3600) / 60)}${cjk}${u.min}` : s >= 60 ? `${Math.floor(s / 60)}${cjk}${u.min}` : `${s}${cjk}${u.s}`; },
    error: (e: { code: string; params: P; detail: string }) => {
      const p: P = { ...(e.params ?? {}) };
      // Long paths become file names, and setting keys become the names that the person sees.
      if (typeof p.file === 'string') p.file = p.file.split(/[\\/]/).pop()!;
      if (e.code !== 'unsupportedKey' && typeof p.key === 'string') p.key = names[p.key] ?? p.key;
      const t = errs[e.code] ?? errs.unexpected;
      let [what, why, next] = t.map((s) => fill(s, p));
      if (e.code === 'fileBusy' && p.path) what += ` (${String(p.path).split(/[\\/]/).pop()})`;
      if ((!errs[e.code] || e.code === 'unexpected') && e.detail) next += ` ${fill(r.detail, { detail: e.detail.slice(0, 200) })}`;
      return { what, why, next };
    },
    finding: (f: { code: string; params: Record<string, string> }) => {
      const p = f.params ?? {};
      const code = f.code === 'wrongJava' && p.need === '?' ? 'wrongJavaUnknown' : f.code === 'badJvmArg' && !p.arg ? 'badJvmArgUnknown' : f.code === 'clientOnlyMod' && p.mod ? 'clientOnlyModNamed' : f.code;
      const [title, fix] = (finds[code] ?? [f.code, '']).map((s) => fill(s, p));
      return { title, fix };
    },
    notice: (code: keyof Raw['notices'], name: string) => { const [title, body] = r.notices[code].map((s) => fill(s, { name })); return { title, body }; },
    prop: (k: string) => names[k] ?? k, hint: (k: string) => (r.settings.hints as Record<string, string>)[k],
    typeName: { vanilla: 'Vanilla', forge: 'Forge', neoforge: 'NeoForge', fabric: 'Fabric', paper: 'Paper', purpur: 'Purpur' },
    fill,
  };
}
export type Texts = ReturnType<typeof make>;
const cache = new Map<Lang, Texts>();
/** The texts of the current language. It changes when setLang is called, so always read it when drawing. */
export let t: Texts = make('en');
export function setLang(l: Lang) { if (!cache.has(l)) cache.set(l, make(l)); t = cache.get(l)!; return t; }

/** Picks the closest language to what the computer uses. English when none matches. "es-PE" is a wink that only a person chooses, so "es" comes first. */
export function detectLang(wanted: readonly string[]): Lang {
  for (const w of wanted) {
    const low = w.toLowerCase();
    if (low.startsWith('zh')) return 'zh-CN';
    const hit = LANGS.find((l) => low === l || low.startsWith(`${l}-`));
    if (hit) return hit;
  }
  return 'en';
}
export const isLang = (x: unknown): x is Lang => typeof x === 'string' && (LANGS as string[]).includes(x);
