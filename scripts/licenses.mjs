/** Collects the licenses of everything inside the program into dist/LICENSES.txt, which is installed next to it. */
import * as fs from 'node:fs'; import * as path from 'node:path'; import { execFileSync } from 'node:child_process';
const meta = JSON.parse(execFileSync('cargo', ['metadata', '--format-version', '1', '--locked', '--filter-platform', 'x86_64-pc-windows-msvc'], { maxBuffer: 1 << 28 }));
const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n])), packs = new Map(meta.packages.map((p) => [p.id, p])), used = new Set(), todo = meta.packages.filter((p) => p.name === 'egg-n-play').map((p) => p.id);
while (todo.length) { const id = todo.pop(); if (used.has(id)) continue; used.add(id); for (const d of nodes.get(id).deps) if (d.dep_kinds.some((k) => k.kind === null)) todo.push(d.pkg); }
const texts = new Map(), add = (text, who) => { const k = text.replaceAll('\r', '').trim(); texts.set(k, [...(texts.get(k) ?? []), who]); }, bare = [];
for (const p of [...used].map((i) => packs.get(i)).filter((x) => x.source).sort((a, b) => a.name.localeCompare(b.name))) {
  const dir = path.dirname(p.manifest_path), files = fs.readdirSync(dir).filter((f) => /^(licen[cs]e|copying|notice|copyright|unlicense)/i.test(f) && fs.statSync(path.join(dir, f)).isFile()), who = `${p.name} ${p.version} (${p.license ?? 'see its file'})`;
  if (!files.length) bare.push(`${who}  ${p.repository ?? ''}  ${p.authors.join(', ')}`); for (const f of files) add(fs.readFileSync(path.join(dir, f), 'utf8'), who);
}
for (const [n, f] of [['Preact', 'preact/LICENSE'], ['Jersey 15', '@fontsource/jersey-15/LICENSE'], ['JetBrains Mono', '@fontsource/jetbrains-mono/LICENSE'], ['Fusion Pixel', '@fontsource/fusion-pixel-12px-proportional-sc/LICENSE']]) add(fs.readFileSync(`node_modules/${f}`, 'utf8'), n);
fs.mkdirSync('dist', { recursive: true });
fs.writeFileSync('dist/LICENSES.txt', `Egg-N-Play includes the following software. Thank you to everyone who makes it.\n\nThese packages name their license without a copy of its text:\n${bare.join('\n')}\n\n${[...texts].map(([t, w]) => `${'='.repeat(78)}\n${w.join('\n')}\n\n${t}\n`).join('\n')}`);
console.log(used.size, 'packages,', bare.length, 'without a text,', texts.size, 'texts');
const odd = [...used].map((i) => packs.get(i)).filter((p) => /(^|[^L])GPL|AGPL/.test(p.license ?? '') && !/ OR |\//.test(p.license)); if (odd.length) { console.error('Check the license of', odd.map((p) => `${p.name}: ${p.license}`)); process.exit(1); }
