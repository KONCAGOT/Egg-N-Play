/** Compiles the page into dist/app. */
import { build } from 'esbuild';
import { cpSync, mkdirSync, rmSync } from 'node:fs';
const out = 'dist/app';
rmSync(out, { recursive: true, force: true }); mkdirSync(`${out}/fonts`, { recursive: true }); mkdirSync(`${out}/assets`);
await build({ entryPoints: { app: 'ui/renderer/app.tsx' }, bundle: true, minify: process.argv.includes('--prod'), platform: 'browser', format: 'iife', target: 'chrome130', jsx: 'automatic', jsxImportSource: 'preact', logLevel: 'warning', legalComments: 'none', outdir: out });
for (const f of ['index.html', 'app.css']) cpSync(`ui/renderer/${f}`, `${out}/${f}`);
for (const f of ['huevo-32', 'cultivos', 'frasco', 'pollo', 'inicio']) cpSync(`assets/${f}.png`, `${out}/assets/${f}.png`);
for (const [f, w] of [['jersey-15', 400], ['jetbrains-mono', 400], ['jetbrains-mono', 600]]) cpSync(`node_modules/@fontsource/${f}/files/${f}-latin-${w}-normal.woff2`, `${out}/fonts/${f}-latin-${w}-normal.woff2`);
// Pixel letters for Japanese and Chinese.
for (const l of ['jp', 'sc']) cpSync(`node_modules/@fontsource/fusion-pixel-12px-proportional-${l}/files/fusion-pixel-12px-proportional-${l}-latin-400-normal.woff2`, `${out}/fonts/fusion-pixel-${l}.woff2`);
for (const [f, n] of [['jersey-15', 'jersey-15'], ['jetbrains-mono', 'jetbrains-mono'], ['fusion-pixel-12px-proportional-sc', 'fusion-pixel']]) cpSync(`node_modules/@fontsource/${f}/LICENSE`, `${out}/fonts/${n}-LICENSE.txt`);
