import { createHash } from 'node:crypto';
import { existsSync, readFileSync, createReadStream, statSync } from 'node:fs';
import * as path from 'node:path';
import { Readable } from 'node:stream';

/**
 * Answers with the same shapes that the official services document, because the build machine cannot reach them.
 * The server jars themselves are the real ones when EGG_FX points to them.
 */
export const FX = process.env.EGG_FX ?? 'fixtures-not-set';
export const REAL = { vanilla: path.join(FX, 'vanilla/server.jar'), forge: path.join(FX, 'forge'), installer: path.join(FX, 'installer.jar') };
export const hasReal = () => existsSync(REAL.vanilla) && existsSync(REAL.forge) && existsSync(REAL.installer);

const sum = (f: string, a: string) => createHash(a).update(readFileSync(f)).digest('hex');
const cache = new Map<string, string>();
const hash = (f: string, a: string) => { const k = f + a; if (!cache.has(k)) cache.set(k, sum(f, a)); return cache.get(k)!; };

const RELEASES: [string, number, string][] = [['26.4.1', 25, '2026-12-17'], ['26.4', 25, '2026-12-08'], ['26.3', 25, '2026-09-15'], ['26.2', 25, '2026-06-16'], ['26.1.2', 25, '2026-04-09'], ['1.21.11', 21, '2025-12-09'], ['1.21.1', 21, '2024-08-08'], ['1.20.1', 17, '2023-06-12'], ['1.17.1', 16, '2021-07-06'], ['1.16.5', 8, '2021-01-14'], ['1.12.2', 8, '2017-09-18'], ['1.7.10', 8, '2014-05-14'], ['1.6.4', 8, '2013-09-19']];
export const counts: Record<string, number> = {};
export const state = { offline: false, corrupt: false, slowMs: 0 };

// As many versions as the real lists have today, so crowded screens are tested too.
const MANY = process.env.EGG_MANY ? ['26.4.1', '26.4', '26.3', '26.2', '26.1.2', '26.1.1', '26.1', ...[21, 20, 19, 18, 17, 16, 15, 14, 13, 12, 11, 10, 9, 8].flatMap((n) => Array.from({ length: n === 21 ? 12 : n === 20 ? 7 : 5 }, (_, i, ) => (i ? `1.${n}.${i}` : `1.${n}`)).reverse()), '1.7.10'] : null;

const json = (o: unknown) => new Response(JSON.stringify(o), { headers: { 'content-type': 'application/json' } });
function file(f: string): Response {
  const size = statSync(f).size;
  if (state.corrupt) return new Response('not the real file');
  let body = Readable.toWeb(createReadStream(f, { highWaterMark: 512 * 1024 })) as ReadableStream;
  if (state.slowMs) body = body.pipeThrough(new TransformStream({ async transform(c, ctl) { await new Promise((r) => setTimeout(r, state.slowMs)); ctl.enqueue(c); } }));
  return new Response(body, { headers: { 'content-length': String(size) } });
}

export const extraFiles = new Map<string, string>();
export const mockFetch: typeof fetch = async (input) => {
  const url = String(input), u = new URL(url), p = u.pathname;
  counts[url] = (counts[url] ?? 0) + 1;
  if (state.offline) throw new TypeError('fetch failed');
  if (u.host === 'api.github.com') return json({ tag_name: 'v99.12.10', html_url: 'https://example.test' });
  if (extraFiles.has(url)) return file(extraFiles.get(url)!);
  if (MANY && p.endsWith('version_manifest_v2.json')) return json({ latest: {}, versions: MANY.map((id) => ({ id, type: 'release', url: 'https://piston-meta.mojang.com/v/x.json', sha1: '', releaseTime: '2020' })) });
  if (u.host === 'piston-meta.mojang.com' && p.endsWith('version_manifest_v2.json')) return json({ latest: { release: '26.4.1', snapshot: '26.5-snapshot-1' }, versions: [{ id: '26.5-snapshot-1', type: 'snapshot', url: 'https://piston-meta.mojang.com/v/26.5-snapshot-1.json', sha1: '', releaseTime: '2026-12-22T10:00:00+00:00' }, ...RELEASES.map(([id, , d]) => ({ id, type: 'release', url: `https://piston-meta.mojang.com/v/${id}.json`, sha1: '', releaseTime: `${d}T10:00:00+00:00` }))] });
  if (u.host === 'piston-meta.mojang.com') {
    const id = path.basename(p, '.json'), r = RELEASES.find((x) => x[0] === id);
    return json({ javaVersion: { component: 'x', majorVersion: r?.[1] ?? 25 }, downloads: id === '1.6.4' ? {} : { server: { sha1: hash(REAL.vanilla, 'sha1'), size: statSync(REAL.vanilla).size, url: 'https://piston-data.mojang.com/server.jar' } } });
  }
  if (u.host === 'piston-data.mojang.com') return file(REAL.vanilla);
  if (MANY && p.endsWith('/forge/maven-metadata.xml')) return new Response(MANY.flatMap((v) => [3, 2, 1].map((b) => `<version>${v}-60.1.${b}</version>`)).join(''));
  if (p.endsWith('/forge/maven-metadata.xml')) return new Response(`<metadata><versioning><versions>${['26.4.1-68.0.1', '26.3-66.1.13', '26.3-66.0.0', '1.20.1-47.4.10', '1.12.2-14.23.5.2860', '1.7.10-10.13.4.1614-1.7.10', '1.7.10_pre4-10.12.2.1149-prerelease', '1.6.4-9.11.1.1345'].map((v) => `<version>${v}</version>`).join('')}</versions></versioning></metadata>`);
  if (p.endsWith('promotions_slim.json')) return json({ homepage: '', promos: { '26.3-latest': '66.1.13', '26.3-recommended': '66.1.13', '26.4.1-latest': '68.0.1', '1.20.1-recommended': '47.4.10' } });
  if (/-installer\.jar\.sha1$/.test(p)) return new Response(hash(REAL.installer, 'sha1'));
  if (/-installer\.jar$/.test(p)) return file(REAL.installer);
  if (u.host === 'maven.neoforged.net' && p.includes('/api/')) return json({ isSnapshot: false, versions: ['0.25w14craftmine.3-beta', '20.2.3-beta', '20.2.88', '21.0.0-beta', '21.1.1', '21.1.200', '21.11.48', '26.1.0.0-alpha.1+snapshot-1', '26.1.0.1-beta', '26.1.2.71', '26.3.0.76', '26.4.1.5-beta'] });
  if (u.host === 'meta.fabricmc.net') {
    if (p.endsWith('/game')) return json([{ version: '26.5-snapshot-1', stable: false }, { version: '26.4.1', stable: true }, { version: '26.3', stable: true }]);
    if (p.endsWith('/installer')) return json([{ version: '1.1.1', stable: true }]);
    if (p.endsWith('/server/json')) return json({ mainClass: 'net.minecraft.bundler.Main', libraries: [{ name: 'org.ow2.asm:asm:9.9', url: 'https://maven.fabricmc.net/', sha256: hash(REAL.installer, 'sha256') }, { name: 'net.fabricmc:fabric-loader:0.20.1', url: 'https://maven.fabricmc.net/' }] });
    return json([{ loader: { version: '0.20.1', stable: true } }, { loader: { version: '0.19.5', stable: false } }]);
  }
  // The starter is the game itself here, so it opens. Its real layout is checked in net_java.rs.
  if (u.host === 'maven.fabricmc.net') { const f = p.includes('/fabric-installer/') ? REAL.vanilla : REAL.installer; return p.endsWith('.sha256') ? new Response(hash(f, 'sha256')) : p.endsWith('.jar') ? file(f) : new Response('no', { status: 404 }); }
  if (u.host === 'fill.papermc.io') {
    if (p.endsWith('/builds')) return json([{ id: 41, channel: 'STABLE', downloads: { 'server:default': { name: 'paper.jar', url: 'https://fill-data.papermc.io/v1/objects/x/paper.jar', size: statSync(REAL.vanilla).size, checksums: { sha256: hash(REAL.vanilla, 'sha256') } } } }, { id: 42, channel: 'BETA', downloads: { 'server:default': { name: 'paper.jar', url: 'https://fill-data.papermc.io/v1/objects/x/paper.jar', checksums: { sha256: hash(REAL.vanilla, 'sha256') } } } }]);
    return json({ project: { id: 'paper', name: 'Paper' }, versions: { '26.3': ['26.3', '26.3-rc-1'], '26.2': ['26.2'], '1.21': ['1.21.11', '1.21.1'] } });
  }
  if (u.host === 'fill-data.papermc.io') return file(REAL.vanilla);
  if (u.host === 'api.purpurmc.org') {
    if (p.endsWith('/download')) return file(REAL.vanilla);
    if (p.endsWith('/purpur')) return json({ project: 'purpur', metadata: { current: '26.3' }, versions: ['1.14.1', '1.21.11', '26.3', '26.4.1'] });
    if (/\/\d+$/.test(p)) return json({ build: '2662', md5: hash(REAL.vanilla, 'md5') });
    return json({ project: 'purpur', version: '26.3', builds: { latest: '2662', all: ['2660', '2661', '2662'] } });
  }
  if (u.host === 'api.mojang.com') return p.endsWith('/Farmer_01') ? json({ id: '0f0e1d2c3b4a49588776655443322110', name: 'Farmer_01' }) : new Response('{}', { status: 404 });
  if (u.host === 'api.modrinth.com') return modrinth(u);
  return new Response('no', { status: 404 });
};

const mods = [['AAA1', 'Extra Orchard', 'Más cultivos y semillas para tu mundo.', ['BBB2']], ['BBB2', 'Root Library', 'Código compartido que otros mods necesitan.', []], ['CCC3', 'Mapa del Valle', 'Un mapa en el navegador para todos los jugadores.', []], ['DDD4', 'Corral Ordenado', 'Cofres y corrales que se ordenan solos.', []]] as [string, string, string, string[]][];
function modrinth(u: URL): Response {
  if (u.pathname.endsWith('/search')) {
    const q = (u.searchParams.get('query') ?? '').toLowerCase(), h = mods.filter((m) => m[1].toLowerCase().includes(q));
    return json({ hits: h.map((m, i) => ({ project_id: m[0], slug: m[0].toLowerCase(), title: m[1], description: m[2], author: 'example', downloads: 120000 >> i, icon_url: null })), offset: 0, limit: 20, total_hits: h.length });
  }
  const id = /project\/(\w+)\/version/.exec(u.pathname)?.[1], m = mods.find((x) => x[0] === id), jar = path.join(FX, 'mod.jar');
  if (!m) return new Response('{}', { status: 404 });
  return json([{ id: `v${id}`, project_id: id, name: m[1], version_number: '1.0', version_type: 'release', dependencies: m[3].map((d) => ({ version_id: null, project_id: d, dependency_type: 'required' })), files: [{ url: `https://cdn.modrinth.com/${id}.jar`, filename: `${id}.jar`, primary: true, size: statSync(jar).size, hashes: { sha512: hash(jar, 'sha512') } }] }]);
}
for (const m of mods) extraFiles.set(`https://cdn.modrinth.com/${m[0]}.jar`, path.join(FX, 'mod.jar'));
