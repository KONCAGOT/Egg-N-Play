// The fake internet of the tests as a small HTTP server, so Rust and scripts can share it. The answers are in fixtures/mock.ts.
// https://host/path is asked as http://127.0.0.1:<port>/host/path. Control: /__/state, /__/counts, /__/file, /__/reset.
// Usage: EGG_FX=<folder with real files> node tests/mock-server.mjs [port] [--with-stdin]. With --with-stdin it ends when stdin closes.
import http from 'node:http';
import { Readable } from 'node:stream';
import { fileURLToPath } from 'node:url';
import zlib from 'node:zlib';
import { build } from 'esbuild';

async function answers() {
  const { outputFiles } = await build({ entryPoints: [fileURLToPath(new URL('fixtures/mock.ts', import.meta.url))], bundle: true, write: false, platform: 'node', format: 'esm', logLevel: 'error' });
  return import(`data:text/javascript;base64,${Buffer.from(outputFiles[0].text).toString('base64')}`);
}

/** Answers that real sites rarely give. */
const odd = {
  '/headers': (q, r) => r.end(JSON.stringify({ agent: q.headers['user-agent'] })),
  '/text': (q, r) => r.end('hola'),
  '/json': (q, r) => r.end('{"a":1}'),
  '/empty': (q, r) => r.end(),
  '/bom': (q, r) => r.end(Buffer.concat([Buffer.from([0xef, 0xbb, 0xbf]), Buffer.from('{"a":1}'), Buffer.from([0xff, 0xc3])])),
  '/gzip': (q, r) => { r.writeHead(200, { 'content-encoding': 'gzip' }); r.end(zlib.gzipSync('hola comprimido')); },
  '/cut': (q, r) => { r.writeHead(200, { 'content-length': 100 }); r.write('x'.repeat(50)); setTimeout(() => r.destroy(), 30); },
  '/cut-chunked': (q, r) => { r.write('abc'); setTimeout(() => r.destroy(), 30); },
  '/drop': (q, r) => r.destroy(),
  '/loop': (q, r) => { r.writeHead(302, { location: 'loop' }); r.end(); },
  '/moved': (q, r) => { r.writeHead(301, { location: 'moved-here' }); r.end(); },
  '/moved-here': (q, r) => r.end('hola'),
  '/moved-nowhere': (q, r) => { r.writeHead(302); r.end(); },
};

export async function startMock(port = 0) {
  const { mockFetch, state, counts, extraFiles } = await answers();
  const server = http.createServer((q, r) => {
    r.on('error', () => undefined);
    const u = new URL(q.url, 'http://x');
    const reply = (o) => { r.setHeader('content-type', 'application/json'); r.end(JSON.stringify(o ?? null)); };
    if (u.pathname === '/__/counts') return reply(counts);
    if (u.pathname === '/__/state') { for (const [k, v] of u.searchParams) state[k] = Number(v) || 0; return reply(state); }
    if (u.pathname === '/__/reset') { Object.assign(state, { offline: 0, corrupt: 0, slowMs: 0 }); for (const k of Object.keys(counts)) delete counts[k]; return reply(null); }
    if (u.pathname === '/__/file') return reply(extraFiles.set(u.searchParams.get('url'), u.searchParams.get('file')).size);
    const url = `https:/${q.url}`;
    if (q.url.startsWith('/odd.test/')) {
      counts[url] = (counts[url] ?? 0) + 1;
      const name = u.pathname.slice('/odd.test'.length), status = /^\/status\/(\d+)/.exec(name);
      if (status) { r.writeHead(Number(status[1])); return r.end(); }
      return (odd[name] ?? ((_, x) => { x.writeHead(404); x.end(); }))(q, r);
    }
    mockFetch(url).then((a) => {
      r.writeHead(a.status, Object.fromEntries(a.headers));
      if (!a.body) return r.end();
      const body = Readable.fromWeb(a.body);
      body.on('error', () => r.destroy());
      r.on('close', () => body.destroy());
      body.pipe(r);
    }).catch(() => q.socket.destroy());
  });
  await new Promise((done) => { server.listen(port, '127.0.0.1', done); });
  return { base: `http://127.0.0.1:${server.address().port}`, server, state, counts, extraFiles, mockFetch };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { base } = await startMock(Number(process.argv.slice(2).find((a) => /^\d+$/.test(a)) ?? 0));
  console.log(base);
  if (process.argv.includes('--with-stdin')) process.stdin.on('end', () => process.exit()).resume();
}
