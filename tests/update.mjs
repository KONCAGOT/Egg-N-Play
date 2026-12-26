/** The notice of new versions, with a pretend GitHub: what it tells, what it sends, and that it stays quiet when it should.
 *  Usage: EGG_BIN=… xvfb-run node tests/update.mjs */
import { spawn } from 'node:child_process'; import http from 'node:http'; import * as fs from 'node:fs'; import * as path from 'node:path'; import * as os from 'node:os'; import assert from 'node:assert/strict';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms)), latest = '/api.github.com/repos/farmer/some-app/releases/latest';
let answer, asked = []; const site = http.createServer((q, r) => { asked.push({ url: q.url, agent: q.headers['user-agent'], all: JSON.stringify(q.headers) }); answer(r); }); await new Promise((r) => site.listen(0, '127.0.0.1', r));
const json = (o, s = 200) => (r) => { r.writeHead(s, { 'content-type': 'application/json' }); r.end(JSON.stringify(o)); };
let kid; process.on('exit', () => { try { process.kill(-kid.pid, 'SIGKILL'); } catch { /* gone */ } });
/** Opens the program with a farm that already exists, and says what the page would show. */
async function open(settings = {}, repo = 'https://github.com/farmer/some-app', home = fs.mkdtempSync(path.join(os.tmpdir(), 'egg-upd-'))) {
  const root = path.join(home, 'farm'), conf = path.join(home, 'data', 'Egg-N-Play'); fs.mkdirSync(root, { recursive: true }); fs.mkdirSync(conf, { recursive: true });
  fs.writeFileSync(path.join(conf, 'configuracion.json'), JSON.stringify({ v: 1, root, lang: 'en', sounds: false, contact: 'someone@example.test', ...settings }));
  const port = 20000 + Math.floor(Math.random() * 20000); asked = [];
  kid = spawn(process.env.EGG_BIN, [], { env: { ...process.env, HOME: home, XDG_DATA_HOME: path.join(home, 'data'), XDG_CONFIG_HOME: path.join(home, 'config'), EGG_TEST_PORT: String(port), EGG_HTTP: `http://127.0.0.1:${site.address().port}`, EGG_REPO: repo }, stdio: 'ignore', detached: true });
  const call = async (name, ...args) => (await (await fetch(`http://127.0.0.1:${port}`, { method: 'POST', body: JSON.stringify({ name, args }) })).json()).value;
  for (let i = 0; ; i++) { try { await call('info'); break; } catch (e) { if (i > 100) throw e; await sleep(100); } }
  return { call, home, info: () => call('info'), close: async () => { const gone = new Promise((r) => kid.on('exit', r)); try { process.kill(-kid.pid, 'SIGKILL'); } catch { /* gone */ } await gone; } };
}
const mine = JSON.parse(fs.readFileSync('package.json', 'utf8')).version;
for (const [what, a, want] of [['newer', json({ tag_name: 'v99.1.0', html_url: 'https://evil.test/', body: '<script>' }), '99.1.0'], ['the same', json({ tag_name: `v${mine}` }), null], ['older', json({ tag_name: 'v0.9.0' }), null], ['a trial', json({ tag_name: 'v99.0.0-beta' }), null], ['nothing published', json({ message: 'Not Found' }, 404), null], ['too many questions', json({ message: 'rate limit' }, 403), null], ['nonsense', (r) => r.end('<html>'), null], ['odd types', json({ tag_name: { a: 1 } }), null], ['a list', json([1, 2]), null], ['code in the tag', json({ tag_name: 'v99.0.0"><img src=x>' }), null], ['cut', (r) => r.destroy(), null]]) {
  answer = a; const p = await open(); await sleep(2500); const i = await p.info(); assert.equal(i.update, want, what); assert.equal(i.canUpdate, true); assert.ok(asked.length > 0 && asked.every((q) => q.url === latest), JSON.stringify(asked)); assert.ok(asked.every((q) => !q.all.includes('someone@')), 'the contact is not sent');
  assert.equal((await p.call('versions', 'vanilla', false))?.offline ?? null, null, 'the lists of versions are something else'); await p.close(); console.log('ok:', what);
}
answer = json({ tag_name: 'v99.1.0' }); let p = await open(); await sleep(2500); assert.equal((await p.info()).update, '99.1.0');
await p.call('saveSettings', { updateCheck: false }); assert.equal((await p.info()).update, null, 'off'); await p.call('saveSettings', { updateCheck: true }); assert.equal((await p.info()).update, '99.1.0', 'on again');
await p.call('saveSettings', { skipVersion: '99.1.0' }); assert.equal((await p.info()).update, null, 'skipped'); const n = asked.filter((q) => q.url === latest).length; assert.equal(n, 1, 'one question a day'); await p.close();
p = await open({ skipVersion: '99.1.0' }, undefined, p.home); await sleep(2500); assert.equal((await p.info()).update, null, 'still skipped'); assert.equal(asked.length, 0, 'not even after opening again'); await p.close();
p = await open({ skipVersion: '99.0.0' }); await sleep(2500); assert.equal((await p.info()).update, '99.1.0', 'a later one is told'); await p.close();
p = await open({ updateCheck: false }); await sleep(2500); assert.equal(asked.length, 0, 'off means no question'); await p.close();
p = await open({}, ''); await sleep(2500); assert.deepEqual([(await p.info()).canUpdate, asked.length], [false, 0], 'without an address it is off'); await p.close(); console.log('update OK'); process.exit(0);
