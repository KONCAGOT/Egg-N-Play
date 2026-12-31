/**
 * Drives the real app window in one language, from first launch to several servers online, and saves a picture of every screen.
 * Every text that it looks for comes from the language file, so the same walk proves that each language works.
 * Usage: tests/ui.sh ja
 */
import { _electron } from 'playwright-core';
import { spawn } from 'node:child_process'; import * as fs from 'node:fs'; import * as path from 'node:path'; import * as os from 'node:os'; import assert from 'node:assert/strict';
const L = process.env.LANGUAGE ?? 'en', read = (l) => { const { base: from, ...own } = JSON.parse(fs.readFileSync(`locales/${l}.json`, 'utf8')); return from ? { ...read(from), ...own } : own; }, T = read(L), EN = JSON.parse(fs.readFileSync('locales/en.json', 'utf8'));
const fill = (s, p) => s.replace(/\{(\w+)\}/g, (_, k) => p[k]);
const out = process.env.SHOTS ?? `/tmp/shots/${L}`, scale = process.env.SCALE ?? '1'; fs.rmSync(out, { recursive: true, force: true }); fs.mkdirSync(out, { recursive: true });
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'egg-ui-')), port = 20000 + Math.floor(Math.random() * 20000), mock = port + 1;
// The real program, with a fake internet, and a browser that shows its page.
const base = { ...process.env, HOME: tmp, XDG_DATA_HOME: path.join(tmp, 'data'), XDG_CONFIG_HOME: path.join(tmp, 'config'), LANGUAGE: 'en', LANG: 'en_US.UTF-8', EGG_TEST_PORT: String(port), EGG_HTTP: `http://127.0.0.1:${mock}`, EGG_ANSWER: path.join(tmp, 'answer'), EGG_REPO: 'https://github.com/farmer/some-app', EGG_FAKE_FORGE: path.join(process.env.EGG_FX, 'forge') };
// A pretend router, for UPnP.
const router = spawn('node', ['tests/router.mjs'], { stdio: ['ignore', 'pipe', 'inherit'] }), [udp, routerAt] = String(await new Promise((r) => router.stdout.once('data', r))).trim().split(' '), ask = async (x) => (await fetch(`${routerAt}/__/${x}`)).json(); base.EGG_UPNP = udp; for (const k of ['ELECTRON_RUN_AS_NODE', 'NODE_OPTIONS', 'JAVA_TOOL_OPTIONS', '_JAVA_OPTIONS']) delete base[k];
const kids = [router, spawn('node', ['tests/mock-server.mjs', String(mock)], { env: base, stdio: 'ignore' })];
let program, log = ''; const launch = () => { program = spawn(process.env.EGG_BIN ?? 'target/debug/egg-n-play', [], { env: base, stdio: ['ignore', 'ignore', 'pipe'], detached: true }); program.stderr.on('data', (d) => { log += d; }); kids.push(program); }; launch();
process.on('uncaughtException', async (e) => { console.error(L, e.stack ?? e, log.slice(-1500)); try { await w.screenshot({ path: `${out}/zz-failure.png`, timeout: 5000 }); } catch { /* no window */ } process.exit(1); });
process.on('exit', () => { for (const k of kids) try { process.kill(k.spawnfile === program.spawnfile ? -k.pid : k.pid, 'SIGKILL'); } catch { /* already gone */ } });
const host = async (name, ...args) => (await fetch(`http://127.0.0.1:${port}`, { method: 'POST', body: JSON.stringify({ name, args }) })).json();
const awake = async () => { for (let i = 0; ; i++) { try { await host('info'); break; } catch (e) { if (i > 150) { console.error(log); throw e; } await new Promise((r) => setTimeout(r, 200)); } } }; await awake();
const app = await _electron.launch({ executablePath: process.env.ELECTRON, args: [path.resolve('tests/shell.cjs'), '--no-sandbox', `--force-device-scale-factor=${scale}`], env: { ...base, EGG_PAGE: path.resolve('dist/app/index.html') } });
const w = await app.firstWindow(); const errs = []; w.on('pageerror', (e) => errs.push(String(e))); w.on('console', (m) => m.type() === 'error' && errs.push(m.text()));
const wide = [];
/** Text that does not fit in its box, buttons outside of the window, and texts without a translation. */
const fits = async (at) => wide.push(...(await w.evaluate(() => {
  const r = [];
  for (const e of document.querySelectorAll('button,h1,h2,h3,label,b,small,p,dt,dd,code,span,li')) {
    const c = getComputedStyle(e), b = e.getBoundingClientRect(); if (!b.width || c.display === 'inline') continue;
    if (e.scrollWidth > e.clientWidth + 2 && c.overflow !== 'hidden' && c.overflowX !== 'auto') r.push(`cut: ${e.textContent.slice(0, 40)}`);
    if (b.right > innerWidth + 1 || b.left < -1) r.push(`outside: ${e.textContent.slice(0, 40)}`);
  }
  const signs = [...document.querySelectorAll('.top button')].map((e) => e.getBoundingClientRect()); for (let i = 1; i < signs.length; i++) if (signs[i].left < signs[i - 1].right - 1 && signs[i].top < signs[i - 1].bottom - 1) r.push('header buttons overlap');
  const bad = document.body.innerText.match(/\{\w+\}|undefined|\[object|NaN/g); if (bad) r.push(`text: ${bad.join()}`);
  return r;
})).map((x) => `${at}: ${x}`));
/** The window itself takes the picture, so it is right at any page size. */
const take = async (file) => fs.writeFileSync(file, Buffer.from(await app.evaluate(async ({ BrowserWindow }) => (await BrowserWindow.getAllWindows()[0].webContents.capturePage()).toPNG().toString('base64')), 'base64'));
/** The name of who makes it stays in the corner, and never touches the buttons. */
const corner = async (at) => { const by = w.locator('.by'); if (!(await by.count())) return; assert.equal(await by.innerText(), 'by KONCAGOT'); const a = await by.boundingBox(), b = await w.locator('nav.signs').boundingBox(), W = await w.evaluate(() => innerWidth); assert.ok(a.y >= 0 && a.x + a.width > W - 40 && a.y + a.height <= b.y, `${at}: the corner ${JSON.stringify([a, b])}`); };
let n = 0; const shot = async (name) => { await w.waitForTimeout(250); await fits(name); await corner(name); await take(`${out}/${String(++n).padStart(2, '0')}-${name}.png`); };
const btn = (name, o = {}) => w.getByRole('button', { name, exact: true, ...o }), tab = (name) => w.getByRole('tab', { name, exact: true }), text = (s) => w.getByText(s, { exact: true });
const plot = (name) => w.locator('.plot', { hasText: name });
const hour = (h) => w.evaluate((x) => { window.__hour = x; window.dispatchEvent(new Event('resize')); }, h);
await hour(10);

// First launch follows the computer's language (English here). Then the person picks another one.
await text(EN.first.title).waitFor(); await w.getByRole('radio', { name: T.name, exact: true }).click(); await text(T.first.title).waitFor();
assert.equal(await w.evaluate(() => document.documentElement.lang), T.locale); await shot('welcome'); await btn(T.first.go).click();
await text(T.home.empty).waitFor(); await shot('empty');
const plant = async (type, name, snap) => {
  await btn(T.home.plant).first().click(); if (snap) await shot('wizard-type');
  await w.locator('.choice', { has: w.locator('h3', { hasText: new RegExp(`^${type}$`) }) }).click(); await btn(T.common.next).click();
  await w.getByRole('option', { name: '26.3', exact: true }).click(); await w.waitForTimeout(700); if (snap) await shot('wizard-version'); await btn(T.common.next).click();
  await w.getByLabel(T.wizard.name, { exact: true }).fill(name); await w.getByLabel(T.wizard.player, { exact: true }).fill('Farmer_01');
  await w.getByRole('slider', { name: T.ram.max, exact: true }).fill('1536'); await w.waitForTimeout(400); if (snap) await shot('wizard-server'); await btn(T.common.next).click(); if (snap) await shot('wizard-rules'); await btn(T.common.next).click();
  assert.ok(await btn(T.wizard.create).isDisabled(), 'the contract must be accepted first'); await w.getByRole('checkbox').check(); if (snap) await shot('wizard-contract'); await btn(T.wizard.create).click(); await w.waitForTimeout(900); if (snap) await shot('planting');
  await w.getByRole('heading', { name: T.wizard.done, exact: true }).waitFor({ timeout: 240000 }); if (snap) await shot('planted');
};
await plant('Vanilla', 'Quiet Valley', true); await btn(T.wizard.goServer).click(); await w.waitForTimeout(400); await shot('server-stopped');
await btn(T.actions.start).click(); await w.locator('.srv-head .state.online').waitFor({ timeout: 240000 }); await w.waitForTimeout(3500); await shot('console');
// Every language must reach the server's console without broken letters.
const hello = `say ${T.home.greetMorning} ¡ñ!`; await w.getByLabel(T.console.placeholder, { exact: true }).fill(hello); await w.keyboard.press('Enter'); await w.waitForTimeout(600); assert.ok((await w.locator('.log').innerText()).includes(`[Server] ${hello.slice(4)}`), 'the console must keep every letter');
await w.locator('.log-tools select').click(); await shot('filter-open'); await w.keyboard.press('Escape');

// The guide, with a real check against the running server.
await w.locator('.lan .btn.gold').click(); await text(T.guide.title).first().waitFor(); await shot('guide');
const addr = w.getByLabel(T.guide.address, { exact: true });
await addr.fill('not an address'); await btn(T.guide.check).click(); await w.getByText(T.errors.badAddress[0]).first().waitFor();
await addr.fill('127.0.0.1:1'); await btn(T.guide.check).click(); await text(fill(T.guide.results.refused, { port: 25565 })).waitFor();
await addr.fill('127.0.0.1:25565'); await btn(T.guide.check).click(); await text(fill(T.guide.ok, { version: '26.3', n: 0, max: 10 })).waitFor(); await w.locator('main').evaluate((e) => e.scrollTo(0, 400)); await shot('guide-ok');
await btn(T.guide.invite).click(); await w.waitForTimeout(300); const clip = await w.evaluate((x) => x, await app.evaluate(({ clipboard }) => clipboard.readText())); if (process.env.CHECK_CLIPBOARD) assert.equal(clip, fill(T.guide.inviteText, { name: 'Quiet Valley', version: '26.3', loader: '', address: '127.0.0.1:25565' }));
// playit.gg opens from its own name. The other way asks the router, and only while the server is online.
await w.locator('main').evaluate((e) => e.scrollTo(0, 0)); assert.ok(await w.locator('.guide .link').count() >= 3 && (await w.locator('.guide .link').allTextContents()).every((x) => x === 'playit.gg')); await w.locator('.guide .link').first().click();
await w.getByRole('radio', { name: /^UPnP/ }).click(); const way = w.getByRole('switch', { name: T.guide.upnp.turn }); await shot('upnp'); await way.click(); await text('203.0.113.7').waitFor(); assert.equal((await ask('doors')).doors['25565'].lease, 3600); await w.locator('main').evaluate((e) => e.scrollTo(0, 400)); await shot('upnp-open');
await btn(T.guide.invite).click(); await ask('set?ip=100.64.1.1'); await way.click(); await w.locator('[role=switch][aria-checked=false]').first().waitFor(); await way.click(); const said = (k) => w.locator('.warnline.bad span').filter({ hasText: T.guide.upnp.failed[k] }); await said('shared').waitFor(); await shot('upnp-shared');
for (const [m, why] of [['mode=no&ip=203.0.113.7', 'refused'], ['mode=silent', 'noRouter']]) { await ask(`set?${m}`); await btn(T.common.retry).click(); await said(why).waitFor({ timeout: 15000 }); }
await ask('set?mode=ok'); await btn(T.common.retry).click(); await text('203.0.113.7').waitFor();
await w.locator('main').evaluate((e) => e.scrollTo(0, 4000)); await shot('guide-end'); await btn(T.home.manage).click(); await text(T.live.internet).waitFor(); await w.locator('.lan .net code').filter({ hasText: '203.0.113.7' }).waitFor();

await tab(T.tabs.settings).click(); await w.getByText(T.settings.load).waitFor(); await w.waitForTimeout(400); await shot('settings');
await w.locator('.scroll').evaluate((e) => e.scrollTo(0, 420)); await shot('settings-2'); await w.locator('.scroll').evaluate((e) => e.scrollTo(0, 4000)); await shot('settings-3');
await w.getByRole('slider', { name: T.propNames['view-distance'], exact: true }).fill('24'); await btn(T.common.save).click(); await btn(T.actions.restartNow).waitFor(); await shot('settings-pending');
// Its door is open to the internet: letting strangers in needs a yes. Turning it back on does not.
const only = w.getByRole('switch', { name: T.propNames['white-list'], exact: true }), risk = text(T.guide.risk.title); await only.click(); await btn(T.common.save).click(); await risk.waitFor(); await shot('risk'); await btn(T.common.cancel).click(); await btn(T.common.save).click(); await btn(T.guide.risk.go).click(); await text(T.common.saved).first().waitFor(); assert.equal(await risk.count(), 0);
await only.click(); await btn(T.common.save).click(); await w.waitForTimeout(500); assert.equal(await risk.count(), 0);
await tab(T.tabs.players).click(); await w.waitForTimeout(700); await shot('players'); await tab(T.tabs.worlds).click(); await w.waitForTimeout(500); await shot('worlds');
await tab(T.tabs.backups).click(); await btn(T.backups.now).click(); await text(T.backups.done).waitFor({ timeout: 60000 }); await w.waitForTimeout(400); await shot('backups'); await tab(T.tabs.more).click(); await shot('more');
await btn(T.actions.stop).click(); await w.locator('.srv-head .state.stopped').waitFor({ timeout: 60000 }); await w.waitForTimeout(500); assert.deepEqual((await ask('doors')).doors, {});
// A newer version is told on the farm. It can be skipped, and turned off.
await btn(T.nav.farm).click(); const news = w.locator('.news'); await news.waitFor(); assert.ok((await news.textContent()).includes('99.12.10') && (await news.textContent()).includes((await host('info')).value.version)); await shot('news'); await news.getByRole('button', { name: T.update.skip, exact: true }).click(); await news.waitFor({ state: 'detached' });
await btn(T.nav.settings).click(); const told = w.getByRole('switch', { name: T.update.setting }); await told.scrollIntoViewIfNeeded(); await shot('news-setting'); await told.click(); await w.waitForTimeout(300); assert.equal((await host('info')).value.settings.updateCheck, false); await told.click();
await btn(T.nav.farm).click(); await plot('Quiet Valley').getByRole('button', { name: T.home.manage, exact: true }).click();
// The name of the app follows the language, and each server can be renamed from the pencil or from "More".
assert.equal(await w.title(), T.app); await w.getByRole('heading', { name: T.app, exact: true }).waitFor();
const named = async (open, from, to) => { await open.click(); const box = w.locator('.modal input'); assert.equal(await box.inputValue(), from); assert.ok(await w.locator('.modal').getByRole('button', { name: T.more.rename, exact: true }).isDisabled()); await box.fill(to); if (to === 'Ñandú 農場') await shot('rename'); await box.press('Enter'); await w.locator('.srv-head').getByRole('heading', { name: to, exact: true }).waitFor(); };
await named(w.locator('.srv-head .pencil'), 'Quiet Valley', 'Ñandú 農場'); await tab(T.tabs.settings).click(); await w.waitForTimeout(500); assert.equal(await w.getByLabel(T.settings.name, { exact: true }).inputValue(), 'Ñandú 農場');
await tab(T.tabs.more).click(); await named(w.locator('.item').filter({ hasText: T.more.renameBody }).getByRole('button'), 'Ñandú 農場', 'Quiet Valley');
await tab(T.tabs.worlds).click(); await btn(T.worlds.reset).click(); await shot('reset-world'); await btn(T.common.cancel).click(); await tab(T.tabs.more).click();
await btn(T.more.version).first().click(); await w.getByRole('option', { name: '1.21.11', exact: true }).click(); await w.waitForTimeout(500); await shot('downgrade'); await btn(T.common.cancel).click();
await btn(T.more.del).click(); await w.waitForTimeout(200); await shot('delete'); await btn(T.common.cancel).click();
await btn(T.nav.farm).click(); await plant('Forge', 'Mod Forest', false); await btn(T.wizard.goServer).click(); await tab(T.tabs.mods).click(); await btn(T.mods.find).click(); await w.locator('.slot').first().waitFor(); await shot('modrinth');
// Once, before the first one: a mod is a program.
await btn(T.mods.install).first().click(); await text(T.mods.notice.title).waitFor(); await shot('mod-notice'); await btn(T.common.cancel).click(); assert.equal((await host('info')).value.settings.modsNotice, false);
await btn(T.mods.install).first().click(); await btn(T.mods.notice.go).click(); assert.equal(await text(T.mods.notice.title).count(), 0); await w.locator('.toast.ok').waitFor({ timeout: 20000 }); await btn(T.mods.mine).first().click(); await w.waitForTimeout(500); await shot('mods');
assert.equal((await host('info')).value.settings.modsNotice, true);
// Forge from before the fix: the person knows.
await btn(T.nav.farm).click(); await btn(T.home.plant).first().click(); await w.locator('.choice', { has: w.locator('h3', { hasText: /^Forge$/ }) }).click(); await btn(T.common.next).click(); await w.getByRole('option', { name: '1.12.2', exact: true }).click(); await w.waitForTimeout(700); assert.equal(await text(T.wizard.oldLog).count(), 0);
await w.getByRole('option', { name: '1.7.10', exact: true }).click(); await text(T.wizard.oldLog).waitFor(); await shot('old-log'); await w.keyboard.press('Escape');
// A server made by somebody else: what it asks Java for is seen, and nothing goes on without trust.
const other = path.join(tmp, 'Ajeno'); fs.mkdirSync(other); fs.writeFileSync(path.join(other, 'server.jar'), 'x'); fs.writeFileSync(path.join(other, 'server.properties'), 'server-port=25590\n'); fs.writeFileSync(path.join(other, 'user_jvm_args.txt'), '-Xmx1G -XX:+UseZGC\n-javaagent:libraries/hidden/agent-1.0.jar=server\n-agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=*:5005\n');
await btn(T.home.import).first().click(); await host('test:pick', other); await btn(T.import.pick).click(); await text(T.import.odd).waitFor(); await w.getByLabel(T.import.type, { exact: true }).selectOption('vanilla'); await w.getByLabel(T.import.version, { exact: true }).fill('26.3'); const bring = btn(T.import.go), box = (x) => w.getByRole('checkbox', { name: x, exact: true });
await box(T.import.eula).check(); assert.ok(await bring.isDisabled(), 'trust comes first'); await box(T.import.trust).check(); await w.locator('.modal-body').evaluate((e) => e.scrollTo(0, 4000)); await shot('import'); await bring.click(); await text(T.import.done).waitFor({ timeout: 60000 });
const brought = (await host('list')).value.find((x) => x.name === 'Ajeno'); assert.equal((await host('settings', brought.id)).value.jvmArgs, '-XX:+UseZGC'); await host('remove', brought.id, true); await w.waitForTimeout(500);
await btn(T.nav.farm).click(); await plant('Paper', 'Village', false); await btn(T.wizard.goServer).click(); await tab(T.tabs.plugins).waitFor();
await tab(T.tabs.settings).click(); await w.getByLabel(T.settings.jvm, { exact: true }).fill('-XX:+NoSuchFlag'); await btn(T.common.save).click(); await text(T.common.saved).waitFor(); await tab(T.tabs.console).click(); await btn(T.actions.start).click(); await text(T.live.causes).waitFor({ timeout: 30000 }); await shot('failure');
await btn(T.nav.farm).click(); await plant('Fabric', 'Harvest', false); await btn(T.common.close).first().click(); await plot('Mod Forest').getByRole('button', { name: T.actions.start, exact: true }).click(); await w.waitForTimeout(1500); await shot('farm-day');
await plot('Mod Forest').locator('.state.online').waitFor({ timeout: 240000 }); await hour(18.4); await w.waitForTimeout(700); await shot('farm-sunset'); await hour(22); await w.waitForTimeout(700); await shot('farm-night');
// Every part of the day paints something.
const sky = (o) => w.evaluate((x) => { window.__sky = x; }, o), picture = () => w.evaluate(() => document.querySelector('.sky').toDataURL()); const views = new Set();
for (const [name, h, o] of [['dawn', 6.1, {}], ['eclipse', 12.5, { moon: 0, eclipse: { of: 'sun', at: 0 } }], ['red-moon', 22, { moon: 0.5, eclipse: { of: 'moon', at: 0 } }], ['dusk', 18.9, {}]]) { await hour(h); await sky(o); await w.waitForTimeout(400); views.add(await picture()); await shot(`sky-${name}`); }
assert.equal(views.size, 4); await sky(undefined); const before = await picture(); await w.waitForTimeout(700); assert.notEqual(await picture(), before, 'the sky moves');
await hour(10);

// Preferences: window sizes, page sizes, sounds, background.
await btn(T.nav.settings).click(); await shot('preferences'); await w.locator('main').evaluate((e) => e.scrollTo(0, 500)); await shot('preferences-2'); await w.locator('main').evaluate((e) => e.scrollTo(0, 4000)); await shot('preferences-3'); await w.locator('main').evaluate((e) => e.scrollTo(0, 0));
const size = w.getByLabel(T.config.size, { exact: true });
const inner = (x, y) => app.evaluate(({ BrowserWindow }, [a, b]) => BrowserWindow.getAllWindows()[0].setContentSize(a, b), [x, y]);
assert.ok((await size.locator('option').count()) >= 3); await w.getByRole('radio', { name: '125%', exact: true }).click(); await w.waitForTimeout(500); assert.equal((await host('info')).value.settings.scale, 1.25); await w.getByRole('radio', { name: '100%', exact: true }).click(); await w.waitForTimeout(400);
// At the smallest window nothing may be cut, on any page.
await inner(1084, 661); await w.waitForTimeout(300);
for (const p of ['guide', 'about', 'farm']) { await btn(T.nav[p]).click(); await w.waitForTimeout(300); await shot(`small-${p}`); if (p === 'about') await w.keyboard.press('Escape'); }
await plot('Quiet Valley').getByRole('button', { name: T.home.manage, exact: true }).click(); for (const x of ['console', 'settings', 'players', 'worlds', 'backups', 'more']) { await tab(T.tabs[x]).click(); await w.waitForTimeout(300); await shot(`small-${x}`); }
assert.deepEqual((await host('info')).value.resume.tab, 'more');
// The X asks what to do. The answer is remembered, and the server goes on.
await host('test:close'); await text(T.closing.title).waitFor(); await shot('closing'); await w.getByRole('switch', { name: T.closing.remember }).click(); await btn(T.closing.background).click(); await w.waitForTimeout(700);
let saved = (await host('info')).value.settings; assert.equal(saved.lang, L); assert.equal(saved.onClose, 'background'); assert.equal(saved.askClose, false);
await btn(T.nav.farm).click(); await plot('Mod Forest').locator('.state.online').waitFor(); await plot('Mod Forest').getByRole('button', { name: T.actions.stop, exact: true }).click(); await plot('Mod Forest').locator('.state.stopped').waitFor({ timeout: 60000 });
// A server from 1.7.10 to 1.13 made by version 1.0.0 lost its whitelist. It is told until the person closes the door.
const village = (await host('list')).value.find((x) => x.name === 'Village'), hurt = (f, change) => { const p = path.join(village.dir, f); fs.writeFileSync(p, change(fs.readFileSync(p, 'utf8'))); };
process.kill(-program.pid, 'SIGKILL'); await new Promise((r) => setTimeout(r, 500)); hurt('granja.json', (x) => JSON.stringify({ ...JSON.parse(x), supportedKeys: [] })); hurt('server.properties', (x) => x.replace('white-list=true', 'white-list=false'));
launch(); await awake(); errs.length = 0; await w.reload(); await btn(T.nav.farm).click(); const open = text(T.players.lost.title); await plot('Village').getByText(T.players.lost.title).waitFor(); assert.equal(await open.count(), 1); await plot('Village').scrollIntoViewIfNeeded(); await shot('lost-farm');
await plot('Village').getByRole('button', { name: T.home.manage, exact: true }).click(); await open.waitFor(); const seen = await w.locator('.log').boundingBox(); assert.ok(seen.height > 100, 'the notice must leave room for the console'); await shot('lost-server'); await w.locator('main').evaluate((e) => e.scrollTo(0, 4000)); await shot('lost-server-end'); await w.locator('main').evaluate((e) => e.scrollTo(0, 0)); await tab(T.tabs.players).click(); await shot('lost-players'); await btn(T.players.lost.on).click(); await open.waitFor({ state: 'detached' });
assert.ok(fs.readFileSync(path.join(village.dir, 'server.properties'), 'utf8').includes('white-list=true')); await btn(T.nav.farm).click(); await w.waitForTimeout(300); assert.equal(await open.count(), 0);
await app.close().catch(() => {}); for (const k of kids) try { process.kill(k.spawnfile === program.spawnfile ? -k.pid : k.pid, 'SIGKILL'); } catch { /* already gone */ }
console.log(L, 'does not fit:', [...new Set(wide)]); assert.deepEqual(errs, []); assert.deepEqual(wide, []); fs.rmSync(tmp, { recursive: true, force: true }); console.log(L, 'OK'); process.exit(0);
