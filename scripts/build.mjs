/** Builds the program and its installer. Usage: node scripts/build.mjs [--gnu]
 *  On Windows it uses the usual compiler (MSVC). --gnu builds for Windows from Linux; see docs/ARCHITECTURE.md. */
import * as fs from 'node:fs'; import * as path from 'node:path'; import { execFileSync } from 'node:child_process';
const gnu = process.argv.includes('--gnu'), run = (cmd, args, env = {}) => execFileSync(cmd, args, { stdio: 'inherit', env: { ...process.env, ...env } });
if (!gnu && process.platform !== 'win32') { console.error('The installer is built on Windows, or with --gnu on Linux.'); process.exit(1); }
run(process.execPath, ['node_modules/typescript/bin/tsc', '-p', '.']); run(process.execPath, ['scripts/check-locales.mjs']); run(process.execPath, ['scripts/bundle.mjs']);
const target = process.env.CARGO_TARGET_DIR ?? (gnu ? 'target/win' : 'target'), args = ['build', '--release', '--locked', '-p', 'egg-n-play', '--features', 'tauri/custom-protocol'];
if (gnu) args.push('--target', 'x86_64-pc-windows-gnu', '-Zbuild-std=std,panic_abort,panic_unwind');
run('cargo', args, { CARGO_TARGET_DIR: target, ...(gnu ? { RUSTC_BOOTSTRAP: '1' } : {}) });
const from = path.join(target, gnu ? 'x86_64-pc-windows-gnu/release' : 'release'), to = 'dist/program';
fs.rmSync(to, { recursive: true, force: true }); fs.mkdirSync(to, { recursive: true }); fs.copyFileSync(path.join(from, 'egg-n-play.exe'), path.join(to, 'Egg-N-Play.exe'));
// Only the GNU compiler needs this file next to the program.
if (gnu) fs.copyFileSync(path.join(from, 'WebView2Loader.dll'), path.join(to, 'WebView2Loader.dll'));
run(process.execPath, ['scripts/licenses.mjs']); run(process.execPath, ['scripts/make-installer.mjs', to]);
