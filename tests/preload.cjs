const { contextBridge } = require('electron');
const at = `http://127.0.0.1:${process.env.EGG_TEST_PORT}`, subs = new Map();
(async () => { const r = await fetch(`${at}/events`); let buf = ''; for await (const c of r.body.pipeThrough(new TextDecoderStream())) { buf += c; let i; while ((i = buf.indexOf('\n\n')) >= 0) { const e = JSON.parse(buf.slice(6, i)); buf = buf.slice(i + 2); for (const f of subs.get(e.name) ?? []) f(e.value); } } })();
const call = async (name, args) => (await fetch(at, { method: 'POST', body: JSON.stringify({ name, args }) })).json();
contextBridge.exposeInMainWorld('egg', { call, on: (n, f) => { if (!subs.has(n)) subs.set(n, new Set()); subs.get(n).add(f); return () => subs.get(n).delete(f); } });
