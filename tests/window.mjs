/** Checks the real window with its own page: how soon it shows, the background, coming back to the same place, and closing.
 *  Usage: EGG_BIN=… xvfb-run node tests/window.mjs */
import { execFileSync, spawn } from 'node:child_process'; import * as fs from 'node:fs'; import * as path from 'node:path'; import * as os from 'node:os'; import assert from 'node:assert/strict';
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'egg-win-')), port = 20000 + Math.floor(Math.random() * 20000), env = { ...process.env, HOME: home, XDG_DATA_HOME: path.join(home, 'data'), XDG_CONFIG_HOME: path.join(home, 'config'), EGG_TEST_PORT: String(port) };
const start = () => { const p = spawn(process.env.EGG_BIN, [], { env, stdio: 'ignore', detached: true }); p.on('exit', (c) => { p.code = c; }); return p; }; let p = start(); process.on('exit', () => { try { process.kill(-p.pid, 'SIGKILL'); } catch { /* gone */ } });
const call = async (name, ...args) => (await fetch(`http://127.0.0.1:${port}`, { method: 'POST', body: JSON.stringify({ name, args }) })).json(), sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const until = async (f, limit, what) => { const t = Date.now(); for (;;) { let s = null; try { s = await call('test:state'); } catch { /* not yet */ } if (s && f(s)) return Date.now() - t; if (Date.now() - t > limit) throw new Error(`${what}: ${JSON.stringify(s)}`); await sleep(30); } };
const title = () => execFileSync('xdotool', ['search', '--onlyvisible', '--name', '.+', 'getwindowname', '%@']).toString();
console.log('first start', await until((s) => s.visible && s.ready, 8000, 'first start'), 'ms'); await call('useRoot', (await call('info')).value.suggestedRoot); await sleep(800);
for (const [lang, name] of [['es-PE', 'Registra y ahuevate pe'], ['ja', 'Egg-N-Play'], ['es', 'Egg-N-Play']]) { await call('saveSettings', { lang }); await sleep(400); assert.ok(title().includes(name), `${lang}: ${title()}`); }
for (const page of ['config', 'guide', 'farm', 'config']) {
  await call('keepPage', { page: { at: page } }, false); await call('toBackground'); await until((s) => !s.page, 2000, 'the page goes away');
  await call('test:show'); const t = await until((s) => s.visible && s.ready, 5000, 'back'); await sleep(500); const s = await call('test:state'); console.log('back to', page, t, 'ms'); assert.equal(s.route.page.at, page);
}
await call('keepPage', { page: { at: 'config' } }, true); await call('toBackground'); await sleep(300); let s = await call('test:state'); assert.deepEqual([s.page, s.visible], [true, false], 'unsaved work keeps the page');
await call('keepPage', { page: { at: 'config' } }, false); await until((x) => !x.page, 7000, 'then it goes'); await call('test:show'); await until((x) => x.visible, 5000, 'back again'); await sleep(500);
await call('test:close'); await sleep(2500); s = await call('test:state'); assert.ok(s.visible, 'the X asks'); // A real click on "keep in the background", found by its place in the 1320x840 window.
const id = execFileSync('xdotool', ['search', '--onlyvisible', '--name', 'Egg-N-Play']).toString().trim().split('\n').pop(); execFileSync('import', ['-window', 'root', '/tmp/shots/x-dialog.png']);
const [cx, cy] = (process.env.CLICK ?? '800,520').split(','); execFileSync('xdotool', ['mousemove', '--window', id, cx, cy, 'click', '1']); await until((x) => !x.page, 2500, 'the page goes at once'); await call('closeAnswer', 'background', true);
await call('test:show'); await until((x) => x.visible && x.ready, 5000, 'back'); await call('test:close'); await until((x) => !x.page, 3000, 'remembered, no question'); await call('closeAnswer', 'quit', false); await sleep(1500); assert.equal(p.code, 0, 'quits with no servers');
p = start(); const t = await until((x) => x.visible && x.ready, 8000, 'second start'); console.log('second start', t, 'ms'); try { fs.rmSync(home, { recursive: true, force: true, maxRetries: 10 }); } catch { /* the browser engine still writes its cache */ } console.log('window OK'); process.exit(0);
