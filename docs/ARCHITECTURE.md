# How the program is built

Three parts, each one unaware of the next:

- **`crates/egg-core`** does the work: servers, Java, downloads, backups, worlds, mods, players and crash help. It knows nothing about windows.
- **`src-tauri`** is the program: window, tray, Windows dialogs and notices, start animation, settings. `api.rs` lists every call that the page may make.
- **`ui`** is the page, written with Preact. It has no access to files, programs or the network. It asks `src-tauri` through `window.egg`, defined in `bridge.js`.

## Rules worth knowing

- **Errors** are `AppError { code, params, detail }`. The page turns the code into a text of `locales`. There is no `unwrap` outside of tests.
- **Cancelling:** long tasks receive a `CancellationToken` and leave nothing half done.
- **Files** are written next to the final one and then renamed, with a `.bak` of the previous copy.
- **Paths** that come from a file, a zip or the page go through `fsutil::inside` or `list_zip`. The page can only use paths that the person picked or dropped.
- **Downloads** are HTTPS only and always checked. If a publisher gives no checksum, the file is not used. Fabric's own starter would download without checking, so `providers.rs` puts each of its files in place first and it downloads nothing.
- **Log4Shell** is closed in `log4shell.rs`, in every server from 1.7 to 1.18, whatever its maker did. Its Java arguments go after those of the person, so nothing can turn them off.
- **Servers made by others** are read by `trust.rs`: only the Java arguments in its list are kept without asking, and nothing of it runs while it is brought. Only one without `server.properties` is started once, to learn its settings, and always after the person said that they trust it.
- **Closing:** a server is asked to stop and gets time to save. Each Java is in a Windows Job Object, so none is left behind if the program ends badly.
- **Background:** the page is removed to free memory and comes back to the same place. It stays only if something is unsaved or a task is waited for.
- **Locks:** never hold one while calling Tauri. A `match` or `if let` keeps it until its end.

## Where a server lives

```
Egg-N-Play/
  servidores/<name>/   the server. granja.json holds what only this app knows
  respaldos/<id>/      backups, as zip files
  java/                one Java for each version that is needed
  cache/ temporal/     can be deleted while the app is closed
```

The settings are in `%APPDATA%\Egg-N-Play\configuracion.json`. These names do not change with the language, so that the app always finds the worlds.

## Tests

| Command | What it needs |
|---|---|
| `cargo test` | Nothing else |
| `cargo test --features egg-core/test-hooks` | Builds a pretend server and a pretend internet. Run `cargo build -p egg-core --examples --features test-hooks` first |
| the same, with `EGG_FX` and `EGG_JAVA` | Real Minecraft files (`vanilla/server.jar`, an installed `forge/`, `installer.jar`, `mod.jar`) and Java 25. Tests that need them are skipped without them |
| `node tests/sky.mjs` | Any system. The sunrises, moons and eclipses of the farm's sky, in several time zones |
| `tests/ui.sh es`, `tests/window.mjs`, `tests/fuzz.mjs` | Linux with a virtual screen. They walk through the page in a language, check the real window, and send hostile calls |

The `test-hooks` feature opens a local port for the tests. It is never part of a release.

## Building for Windows from Linux

`node scripts/build.mjs --gnu` builds with the GNU compiler. It needs MinGW, NSIS and the standard library's source. The published installer is built this way. On Windows, `npm run build` uses the usual Microsoft compiler.
