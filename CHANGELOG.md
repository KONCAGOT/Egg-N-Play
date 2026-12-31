# Changelog

## 1.0.1

Security. Your servers, worlds and settings stay as they are.

- Log4Shell (CVE-2021-44228) is also closed in old Forge, Fabric, Paper and Purpur servers, 1.7 to 1.18, not only in Vanilla. No Java argument of a server can turn this protection off, and the app says when the author of a version never fixed it.
- Nothing runs without its checksum: Java is not downloaded if its publisher gives none, and Fabric is now installed piece by piece, each one checked.
- Bringing a server made by somebody else no longer starts it to learn its settings, unless it has no settings file, and always asks first if you trust it. The app shows the unusual Java arguments that it carries, such as `-javaagent`, and leaves them out unless you say otherwise.
- A clear question before letting strangers in: when a server without a whitelist or without account verification can be reached from the internet.
- A notice, only once, that a mod is a program that runs on your PC.
- Forge for 1.12.2 can be planted. The app could not prepare its settings, because that Forge closes before writing them until the EULA is accepted.
- **Check your whitelist** if you made a server from 1.7.10 to 1.13 with version 1.0.0: the settings chosen while planting it (whitelist, port, players, message) were lost without a word, and its page showed no settings. New ones keep them, and the old ones show them again after they are started once. The app now says in which servers anyone can come in because of this, and closes the door with one click.
- Removing your servers while uninstalling no longer empties a folder on another disk that is linked from a server.
- With a bad connection, a download goes on from where it was cut instead of starting again.
- The port suggested for a new server no longer says at times that another program uses it.
- Fabric Loader older than 0.12.12 is not offered for new servers. The newer ones work with the same versions of Minecraft.

## 1.0.0

First public version.

- Vanilla, Forge, NeoForge, Fabric, Paper and Purpur servers, each with the right Java. Vanilla goes from 1.2.5 to the newest snapshot.
- Mods and plugins, backups, worlds, players, and plain explanations when something fails.
- Several servers at once, also in the background.
- Play over the internet with playit.gg, or with UPnP and no sign-up. The router opens the port only while the server is online.
- Vanilla 1.7 to 1.18 servers start with the Log4j protection that Mojang asks for.
- English, Español, Peruano, Français, Português, 日本語, Italiano and 简体中文.
- The sky of the farm follows your own time zone: sunrise, sunset, the real phase of the moon, and an eclipse at every new and full moon.
- A notice when there is a new version. It never installs anything, and it can be turned off.
