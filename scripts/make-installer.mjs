/** Builds the installer with NSIS. Usage: node scripts/make-installer.mjs [folder of the compiled program] */
import * as fs from 'node:fs'; import * as path from 'node:path'; import { execFileSync } from 'node:child_process';
const version = JSON.parse(fs.readFileSync('package.json', 'utf8')).version, program = path.resolve(process.argv[2] ?? 'target/release');
const LCID = { en: 1033, es: 3082, fr: 1036, pt: 1046, ja: 1041, it: 1040, 'zh-CN': 2052 };
const KEYS = { DONE_TITLE: 'doneTitle', DONE_TEXT: 'doneText', DONE_RUN: 'doneRun', UN_TITLE: 'unTitle', UN_TEXT: 'unText', UN_DONE_TITLE: 'unDoneTitle', UN_DONE_TEXT: 'unDoneText', ASK: 'ask', SURE: 'sure', RUNNING: 'running', NEEDS_WEBVIEW: 'needsWebview' };
const quote = (s) => s.replaceAll('$', '$$').replaceAll('"', '$\\"').replaceAll('\n', '$\\r$\\n');
const texts = Object.entries(LCID).flatMap(([l, id]) => { const t = JSON.parse(fs.readFileSync(`locales/${l}.json`, 'utf8')).installer; return Object.entries(KEYS).map(([k, from]) => `LangString egg_${k} ${id} "${quote(t[from])}${k === 'ASK' ? '$\\r$\\n' : ''}"`); });
fs.mkdirSync('dist', { recursive: true }); fs.mkdirSync('release', { recursive: true }); fs.writeFileSync('dist/installer-texts.nsh', `\ufeff${texts.join('\n')}\n`);
const out = path.resolve(`release/Egg-N-Play-Setup-${version}.exe`), flag = process.platform === 'win32' ? '/' : '-';
execFileSync(process.env.MAKENSIS ?? 'makensis', [`${flag}V2`, `${flag}INPUTCHARSET`, 'UTF8', `${flag}DVERSION=${version}`, `${flag}DPROGRAM=${program}`, `${flag}DOUT=${out}`, 'installer/egg-n-play.nsi'], { stdio: 'inherit' });
console.log(out, (fs.statSync(out).size / 1e6).toFixed(1), 'MB');
