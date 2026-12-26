<div align="center">

<img src="assets/icono.png" width="112" alt="A chick in its egg, in pixel art">

# Egg-N-Play

**Plant, care for and run Minecraft servers on your own Windows PC.**

by KONCAGOT STUDIOS

[Download the latest version](../../releases/latest)

English, Español, Peruano, Français, Português, 日本語, Italiano, 简体中文

<img src="docs/img/farm.png" width="860" alt="A farm where every field is a Minecraft server">

</div>

Hi, and welcome to the farm!

This started with a simple wish: play Minecraft with friends without fighting black windows and strange files. Here every server is a little field. You plant it, watch it sprout, and when the crops are ripe, everyone can come in and play.

It's free and open source. We hope it brings you many good evenings together.

## What it does

- Creates Vanilla, Forge, NeoForge, Fabric, Paper and Purpur servers in a few clicks, and downloads the right Java for each one. Vanilla goes from 1.2.5, the oldest server that Mojang still offers, to the newest snapshot.
- Runs several servers at once, and keeps them running in the background when you close the window.
- Changes RAM, IP, port, view distance, simulation distance and game rules, with plain explanations.
- Adds mods and plugins from Modrinth or from your PC, and warns you when one doesn't fit.
- Makes backups, imports worlds, and tells you what probably went wrong when a server fails.
- Checks that your friends can really reach your server over the internet.

<img src="docs/img/console.png" width="420" alt="The console of a running server"> <img src="docs/img/farm-night.png" width="420" alt="The farm at night">

## Install

1. Download `Egg-N-Play-Setup` from [Releases](../../releases/latest) and open it. No administrator rights needed.
2. If you see "Windows protected your PC", click **More info**, then **Run anyway** (see below).
3. Pick your language, choose a folder for your farm, and plant your first server.

> **Windows may show a warning when you install Egg-N-Play.**
> The installer isn't digitally signed yet, because certificates are expensive for a free project. Only download it from this page. The code is open, so anyone can check it.

Made for Windows 11 (64-bit). 8 GB of RAM is enough for a small server, and 16 GB is comfortable for mods.

## Play with friends anywhere

The easiest way is a free tunnel from [playit.gg](https://playit.gg). You don't touch your router, and your friends don't install anything extra.

1. **Install playit.gg** on the PC with the server, open it and follow the link it shows to connect it to your account.
2. **Create the tunnel:** in Tunnels, choose your PC and **Minecraft Java**, with local address `127.0.0.1` and your server's port (usually `25565`).
3. **Copy the address** it gives you, paste it in **Play online** inside the app, and press **Check**.
4. **Invite:** add each friend in the Players tab and send them the invitation that the app writes for you.

While you play, keep your PC, the server and playit.gg running.

If you prefer not to sign up, the same page can ask your router to open the way with **UPnP**. The port is open only while the server is online. Not every router or internet company allows it, and your friends see the public IP of your home.

Full guide with help for common problems: [English](docs/play-online/en.md), [Español](docs/play-online/es.md), [Français](docs/play-online/fr.md), [Português](docs/play-online/pt.md), [日本語](docs/play-online/ja.md), [Italiano](docs/play-online/it.md), [简体中文](docs/play-online/zh-CN.md).

## Your worlds and your privacy

- Everything stays in the folder you choose. Uninstalling keeps your worlds unless you confirm twice that you want to delete them.
- No accounts, no ads, no tracking. The app only connects to the official download sites, to the address you ask it to check, to your own router if you turn UPnP on and, once a day, to GitHub to see if there is a new version. You can turn that off in Preferences, and nothing is ever installed by itself.
- It only asks your router to open a port if you turn UPnP on, and it never turns off your firewall.

## Build it yourself

The program is written in [Rust](https://rustup.rs) with [Tauri 2](https://tauri.app), and its page in TypeScript. On Windows you need Rust, [Node.js](https://nodejs.org) 22 or newer, the Visual C++ build tools that Rust asks for, and [NSIS](https://nsis.sourceforge.io) for the installer.

```
npm ci
npm start           # open the app while you work on it
cargo test          # tests
npm run build       # the installer, in the release folder
```

| Folder | What's inside |
|---|---|
| `crates/egg-core` | Servers, versions, Java, backups, mods and crash help |
| `src-tauri` | Window, tray and Windows features |
| `ui` | Interface and sounds |
| `locales` | Every text, one file per language |
| `installer` | The installer |
| `art` | The script that models and draws the chick and the egg with Blender |

**Fix or add a translation:** edit a file in `locales`, or copy `en.json`, translate it and add it to the lists in `ui/shared/i18n.ts`, `src-tauri/src/i18n.rs` and `scripts/make-installer.mjs`. `npm run check` tells you if something is missing. The translations were written with AI help, so corrections from native speakers are very welcome.

[How the program is built](docs/ARCHITECTURE.md) explains where everything is, and which tests need extra files.

## Contributing

Ideas, bug reports, translations and code are welcome: [how to contribute](CONTRIBUTING.md). To report a security problem, please read [SECURITY.md](SECURITY.md) first. Changes of each version are in the [changelog](CHANGELOG.md).

## License

[MIT](LICENSE). Fonts and libraries keep [their own licenses](THIRD-PARTY.md).

Not an official Minecraft product. Not approved by or associated with Mojang or Microsoft. You accept the [Minecraft EULA](https://www.minecraft.net/eula) yourself before each server is created. playit.gg is an independent service, not related to this project.
