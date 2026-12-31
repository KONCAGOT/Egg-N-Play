//! New servers: created, copied or brought from a folder, and changes of version.
use super::*;
use crate::{
    backups::{skip_always, BackupKind},
    diagnose::JsRe,
    fsutil::{base_name, copy_tree, move_dir, read_zip_texts, safe_name, unique_dir, Skip},
    java::usable_java,
    jsstr::{iso_now, json_parse, utf16_slice},
    jvm::{build_args, split_args},
    mcversion::{at_least, before, neoforge_to_mc},
    players::{edit_list, lookup_player, read_players, PlayerEntry, valid_name, PlayerList},
    process::StartOptions,
    providers::{find_launch, install, starts_without_eula, required_java, run_hidden, InstallContext},
    settings::PropKind,
    trust,
    types::LaunchSpec,
};
use std::sync::LazyLock;

/// Every version has many more.
const FEW_SETTINGS: usize = 10;
const LEARN_WORLD: &str = "egg-n-play-temporal";
const FIRST_RUN_LIMIT: Duration = Duration::from_secs(6 * 60);
static OLD_FORGE: LazyLock<JsRe> = LazyLock::new(|| JsRe::new(r"^forge-(\d+(?:\.\d+)+)-(\d+(?:\.\d+)+).*\.jar$"));
static INSTALLER: LazyLock<JsRe> = LazyLock::new(|| JsRe::ignore_case("installer"));
static FABRIC_JAR: LazyLock<JsRe> = LazyLock::new(|| JsRe::ignore_case("^fabric-server"));
static PURPUR: LazyLock<JsRe> = LazyLock::new(|| JsRe::ignore_case("purpur"));
static PAPER: LazyLock<JsRe> = LazyLock::new(|| JsRe::ignore_case("paper"));
static GAME_VERSION: LazyLock<JsRe> = LazyLock::new(|| JsRe::new("game-version=(.+)"));
static LOADER_VERSION: LazyLock<JsRe> = LazyLock::new(|| JsRe::new("fabric-loader-version=(.+)"));
static XMX: LazyLock<JsRe> = LazyLock::new(|| JsRe::new(r"^-Xmx(\d+)([MGmg])$"));

/// What a folder made without this app seems to be.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderInfo { #[serde(rename = "type")] pub kind: Option<ServerType>, pub mc_version: String, pub build: String, pub eula: bool, pub name: String,
    /// What it asks Java for that is not usual.
    pub arguments: Vec<String> }
/// What the person answered about a server made by somebody else.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportRequest { pub name: String, #[serde(rename = "type")] pub kind: ServerType, pub mc_version: String, pub build: String, pub eula: bool,
    /// The person trusts whoever made it. Its programs and mods will run in this PC.
    pub trust: bool,
    /// Keep also the arguments that are not usual.
    pub keep_arguments: bool }

struct Installed { launch: LaunchSpec, java_major: u32, supported: Vec<String> }
fn names_in(dir: &Path) -> Vec<String> { read_names(dir).unwrap_or_default().into_iter().map(|n| n.0).collect() }
async fn file_text(p: &Path) -> Option<String> { tokio::fs::read(p).await.ok().map(|b| String::from_utf8_lossy(&b).into_owned()) }
fn is_jar(n: &str) -> bool { n.len() > 4 && n.ends_with(".jar") }
/// The game's own files at the top of a server, which a change of version replaces.
fn is_game_file(n: &str) -> bool { ["libraries", "versions", ".fabric", "run.bat", "run.sh", "user_jvm_args.txt"].contains(&n) || is_jar(n) }
/// Writes only keys that this version knows, in the style that it uses.
fn apply_props(p: &mut Properties, props: &Map<String, Value>, supported: &[String]) {
    for (k, v) in props {
        let (def, v) = (prop_def(k), v.as_str().unwrap_or(""));
        if def.is_some() && !supported.contains(k) { continue; }
        let new = def.map_or_else(|| v.into(), |d| to_file_value(d, v, p.get(k)));
        p.set(k, &new);
    }
}
/// Arguments of `user_jvm_args.txt` without its comments.
fn user_args(file: &str) -> Vec<String> {
    let lines: Vec<&str> = file.split(['\n', '\r', '\u{2028}', '\u{2029}']).filter(|l| !js_trim(l).starts_with('#')).collect();
    split_args(&lines.join("\n"))
}
/// Only what is really an argument, with those of two words written as one.
fn asked_args(file: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for a in user_args(file) {
        if a.starts_with(['-', '@']) { out.push(a); continue; }
        if let Some(last) = out.last_mut().filter(|l| ["--add-opens", "--add-exports", "--add-modules", "--add-reads", "--patch-module", "--enable-native-access", "--module-path"].contains(&l.as_str())) { *last = format!("{last}={a}"); }
    }
    out
}

impl Manager {
    /// Downloads and installs a server into a folder, then lets that exact version write its own default settings.
    async fn install_into(&self, dir: &Path, kind: ServerType, mc: &str, build: &str, on_progress: &OnProgress, cancel: &CancellationToken) -> Result<Installed> {
        tokio::fs::create_dir_all(dir).await.at(dir)?;
        on_progress(Progress::stage("checkingJava"));
        let java_major = usable_java(required_java(&self.d.http, mc).await);
        let java = self.d.java.ensure(java_major, on_progress, cancel).await?;
        let launch = install(&InstallContext { http: &self.d.http, dir, mc, build, java: &java, signal: cancel, on_progress }, kind).await?;
        on_progress(Progress::stage("firstRun"));
        let written = if kind == ServerType::Vanilla && starts_without_eula(&self.d.http, mc).await { Self::learn_by_running(dir, mc, &launch, &java, cancel).await? } else { Self::learn_settings(dir, mc, &launch, &java, cancel).await? };
        let supported = Properties::parse(&written).keys();
        remove_tree(&dir.join("logs")).await?;
        Ok(Installed { launch, java_major, supported })
    }
    /// Gets the server.properties that this exact version writes by itself. No world is made and no port is opened.
    /// Most servers write it and close when the EULA file is missing. Newer Forge checks the EULA first, so it gets
    /// the settings-only option instead. The person has already accepted the EULA at this point.
    async fn learn_settings(dir: &Path, mc: &str, launch: &LaunchSpec, java: &Path, cancel: &CancellationToken) -> Result<String> {
        let (file, eula) = (dir.join("server.properties"), dir.join("eula.txt"));
        let mut args = build_args(512.0, 1024.0, false, "", vec![], launch);
        remove_tree(&eula).await?;
        let mut out = run_hidden(java, &args, dir, cancel, FIRST_RUN_LIMIT).await?.output;
        if !file.exists() && at_least(mc, "1.16") {
            tokio::fs::write(&eula, "eula=true\n").await.at(&eula)?;
            args.push("--initSettings".into());
            out = run_hidden(java, &args, dir, cancel, FIRST_RUN_LIMIT).await?.output;
        }
        // Forge from 1.12.2 to 1.15 asks for the EULA first too, and has no such option: it has to open. If it was closing for another reason, that says why.
        if !file.exists() && !at_least(mc, "1.16") {
            tokio::fs::write(&eula, "eula=true\n").await.at(&eula)?;
            return Self::learn_by_running(dir, mc, launch, java, cancel).await;
        }
        if !file.exists() { let n = utf16_len(&out); return Err(AppError::new("firstRunFailed").with("version", mc).detail(utf16_slice(&out, n.saturating_sub(3000), n))); }
        let text = file_text(&file).await.ok_or_else(|| AppError::new("firstRunFailed").with("version", mc))?;
        if Properties::parse(&text).keys().len() >= FEW_SETTINGS { return Ok(text); }
        // From 1.7.10 to 1.13 it leaves an empty file, and writes its settings only when it really opens. The person has accepted the EULA.
        tokio::fs::write(&eula, "eula=true\n").await.at(&eula)?;
        Self::learn_by_running(dir, mc, launch, java, cancel).await
    }
    /// Old servers have no other way to say their settings. This one opens only for this PC, on a free port and with a world of its own, and closes as soon as it is ready.
    async fn learn_by_running(dir: &Path, mc: &str, launch: &LaunchSpec, java: &Path, cancel: &CancellationToken) -> Result<String> {
        let (file, port) = (dir.join("server.properties"), suggest_port(&[], 45_565).await);
        atomic_write(&file, format!("server-ip=127.0.0.1\nserver-port={port}\nonline-mode=false\nlevel-name={LEARN_WORLD}\n")).await?;
        let (job, (server, _events)) = (native::Job::new(), ServerProcess::new());
        server.start(StartOptions { java: java.into(), args: build_args(512.0, 1024.0, false, "", vec![], launch), cwd: dir.into() }, &job).await?;
        let until = Instant::now() + FIRST_RUN_LIMIT;
        while server.running() && server.state() != ServerState::Online && !cancel.is_cancelled() && Instant::now() < until { tokio::time::sleep(Duration::from_millis(100)).await; }
        let ready = server.state() == ServerState::Online;
        if !(ready && server.stop(Duration::from_secs(60)).await) { server.kill().await; }
        if cancel.is_cancelled() { return Err(AppError::cancelled()); }
        let failed = || { let out = server.lines().into_iter().map(|l| l.text).collect::<Vec<_>>().join("\n"); let n = utf16_len(&out); AppError::new("firstRunFailed").with("version", mc).detail(utf16_slice(&out, n.saturating_sub(3000), n)) };
        let mut p = Properties::parse(&file_text(&file).await.ok_or_else(failed)?);
        if p.keys().len() < FEW_SETTINGS { return Err(failed()); }
        // The world of this first run was never asked for. It has its own name, so a world that somebody brought is never touched. Paper makes three folders.
        for end in ["", "_nether", "_the_end"] { remove_tree(&dir.join(format!("{LEARN_WORLD}{end}"))).await?; }
        p.set("level-name", "world");
        p.set("server-ip", ""); p.set("server-port", &DEFAULT_PORT.to_string()); p.set("online-mode", "true");
        let text = p.to_string();
        atomic_write(&file, text.clone()).await?;
        Ok(text)
    }
    /// Gives a finished folder its place in the farm. The caller holds `names`.
    async fn settle_in(self: &Arc<Self>, tmp: &Path, meta: Value, _: &tokio::sync::MutexGuard<'_, ()>) -> Result<Value> {
        let Value::Object(meta) = meta else { return Err(AppError::unexpected("not an object")) };
        let id = text(&meta, "id");
        let dir = unique_dir(&self.servers_dir, &safe_name(&text(&meta, "name")));
        move_dir(tmp, &dir).await?;
        self.register(Meta(meta), dir);
        Ok(id.into())
    }
    fn crop(&self) -> usize { lock(&self.entries).len() % 7 }

    pub fn create(self: &Arc<Self>, r: CreateRequest) -> Result<String> {
        if !r.eula { return Err(AppError::new("eulaNeeded")); }
        let name = self.check_name(&r.name, None)?;
        Self::check_ram(r.ram_min, r.ram_max)?;
        if !r.player.is_empty() && !valid_name(&r.player) { return Err(AppError::new("badPlayerName").with("name", r.player)); }
        let mut props = r.props.clone();
        props.insert("server-port".into(), js_num_text(r.port).into());
        props.insert("server-ip".into(), r.ip.clone().into());
        for (k, v) in &props { validate_prop(k, v.as_str().ok_or_else(|| AppError::unexpected(format!("{k} is not a text")))?)?; }
        Ok(self.run_task("create", name.clone(), None, true, move |me, p, c| async move {
            let id = uuid::Uuid::new_v4().to_string();
            let tmp = me.temp_dir.join(&id);
            let done = me.create_in(&tmp, &id, &name, &r, &props, &p, &c).await;
            let _ = remove_tree(&tmp).await;
            done
        }).0)
    }
    #[allow(clippy::too_many_arguments)]
    async fn create_in(self: &Arc<Self>, tmp: &Path, id: &str, name: &str, r: &CreateRequest, props: &Map<String, Value>, on_progress: &OnProgress, cancel: &CancellationToken) -> Result<Value> {
        let inst = self.install_into(tmp, r.kind, &r.mc_version, &r.build, on_progress, cancel).await?;
        on_progress(Progress::stage("saving"));
        let file = tmp.join("server.properties");
        let mut p = Properties::parse(&file_text(&file).await.unwrap_or_default());
        apply_props(&mut p, props, &inst.supported);
        atomic_write(&file, p.to_string()).await?;
        // The person's own name goes straight into the lists. If Mojang cannot be reached now, it is added on the first start.
        let me = if r.player.is_empty() { None } else { lookup_player(&self.d.http, &r.player, props.get("online-mode").and_then(Value::as_str) != Some("false")).await.ok() };
        if let Some(me) = &me { for l in [PlayerList::Whitelist, PlayerList::Ops] { edit_list(tmp, &r.mc_version, l, me, true).await?; } }
        let now = iso_now();
        atomic_write(&tmp.join("eula.txt"), format!("# Accepted by the person who uses Egg-N-Play on {now}\n# https://aka.ms/MinecraftEULA\neula=true\n")).await?;
        let first: &[&str] = if r.player.is_empty() || me.is_some() { &[] } else { &[&r.player] };
        let names = self.names.lock().await;
        let meta = json!({
            "schema": 1, "id": id, "name": name, "type": r.kind, "mcVersion": r.mc_version, "build": r.build, "launch": inst.launch, "javaMajor": inst.java_major, "ramMin": json_number(r.ram_min), "ramMax": json_number(r.ram_max), "jvmArgs": "", "aikar": false, "autoRestart": false,
            "backup": { "enabled": false, "everyHours": 12, "keep": 5 }, "supportedKeys": inst.supported, "pending": {}, "rules": r.rules, "firstPlayers": first, "crop": self.crop(), "createdAt": now, "eulaAcceptedAt": now,
        });
        atomic_write(&tmp.join(META), pretty(&meta)).await?;
        if cancel.is_cancelled() { return Err(AppError::cancelled()); }
        self.check_name(name, None)?;
        self.settle_in(tmp, meta, &names).await
    }

    pub fn change_version(self: &Arc<Self>, id: &str, mc: &str, build: &str) -> Result<String> {
        let (mc, build) = (mc.to_owned(), build.to_owned());
        self.on_server("changeVersion", id, true, true, move |me, e, p, c| async move {
            let tmp = me.temp_dir.join(uuid::Uuid::new_v4().to_string());
            let done = me.replace_version(&e, &tmp, &mc, &build, &p, &c).await;
            let _ = remove_tree(&tmp).await;
            done.map(|()| Value::Null)
        })
    }
    async fn replace_version(&self, e: &Arc<Entry>, tmp: &Path, mc: &str, build: &str, on_progress: &OnProgress, cancel: &CancellationToken) -> Result<()> {
        // Everything is prepared aside first, so a failed download changes nothing.
        let kind = e.st().meta.typed("type")?;
        let inst = self.install_into(tmp, kind, mc, build, on_progress, cancel).await?;
        self.backup_now(e, BackupKind::Version, true, on_progress, cancel).await?;
        let disk = e.disk().await?;
        if cancel.is_cancelled() { return Err(AppError::cancelled()); }
        on_progress(Progress::stage("saving"));
        for (n, _) in read_names(&e.dir).at(&e.dir)? { if is_game_file(&n) { remove_tree(&e.dir.join(n)).await?; } }
        for (n, _) in read_names(tmp).at(tmp)? { let to = e.dir.join(&n); if !to.exists() { move_dir(&tmp.join(&n), &to).await?; } }
        // The lists change from JSON to text when going back to before 1.7.6. The other way, the server does it.
        let was = e.st().meta.str("mcVersion").to_owned();
        if before(mc, "1.7.6") && !before(&was, "1.7.6") {
            let l = read_players(&e.dir, &was).await;
            for (list, all) in [(PlayerList::Ops, l.ops), (PlayerList::Whitelist, l.whitelist), (PlayerList::Banned, l.banned)] {
                for name in all.iter().filter_map(|p| p.get("name")?.as_str()) { edit_list(&e.dir, mc, list, &PlayerEntry { name: name.into(), ..PlayerEntry::default() }, true).await?; }
            }
        }
        // Settings that exist only in the new version start with its default values. Yours stay as they are.
        let (mut mine, fresh) = (e.props().await?, Properties::parse(&file_text(&tmp.join("server.properties")).await.unwrap_or_default()));
        for k in fresh.keys() {
            let (have, new) = (mine.get(&k).map(String::from), fresh.get(&k).unwrap_or(""));
            match (have, prop_def(&k)) {
                (None, _) => mine.set(&k, new),
                (Some(have), Some(d)) if matches!(d.kind, PropKind::Enum(_)) => mine.set(&k, &to_file_value(d, &from_file_value(d, &have), Some(new))),
                _ => {}
            }
        }
        let mut rules = object(&e.st().meta, "rules");
        for d in PROP_DEFS.iter().filter(|d| !inst.supported.iter().any(|k| k == d.key)) {
            let rule = match d.key { "pvp" => Some("pvp"), "enable-command-block" => Some("commandBlocks"), _ => None };
            if let (Some(rule), Some(old)) = (rule, mine.get(d.key)) { if rules.get(rule).is_none_or(Value::is_null) { rules.insert(rule.into(), (old == "true").into()); } }
            mine.delete(d.key);
        }
        atomic_write(&e.props_file(), mine.to_string()).await?;
        e.edit(&disk, |m| {
            if settings_lost(m) { m.set("settingsLost", true); }
            m.set("rules", rules);
            m.set("mcVersion", mc); m.set("build", build); m.set("launch", json!(inst.launch)); m.set("javaMajor", inst.java_major); m.set("supportedKeys", inst.supported); m.set("pending", json!({}));
        }).await?;
        let mut st = e.st();
        st.error = None; st.findings.clear();
        Ok(())
    }

    pub fn duplicate(self: &Arc<Self>, id: &str, new_name: &str) -> Result<String> {
        self.entry(id)?;
        let name = self.check_name(new_name, None)?;
        self.on_server("duplicate", id, true, true, move |me, e, p, c| async move {
            let port = me.next_port().await?;
            let nid = uuid::Uuid::new_v4().to_string();
            let tmp = me.temp_dir.join(&nid);
            let done = me.copy_in(&e, &tmp, &nid, &name, port, &p, &c).await;
            let _ = remove_tree(&tmp).await;
            done
        })
    }
    #[allow(clippy::too_many_arguments)]
    async fn copy_in(self: &Arc<Self>, e: &Entry, tmp: &Path, id: &str, name: &str, port: u16, on_progress: &OnProgress, cancel: &CancellationToken) -> Result<Value> {
        let skip: Skip = Arc::new(|r| skip_always(r) || r == META || r == "granja.json.bak");
        copy_tree(&e.dir, tmp, Some(skip), "copying", on_progress, cancel).await?;
        let file = tmp.join("server.properties");
        let mut p = Properties::parse(&String::from_utf8_lossy(&tokio::fs::read(&file).await.at(&file)?));
        p.set("server-port", &port.to_string());
        atomic_write(&file, p.to_string()).await?;
        let names = self.names.lock().await;
        let mut meta = e.meta();
        meta.set("id", id); meta.set("name", name); meta.set("crop", self.crop()); meta.set("createdAt", iso_now());
        meta.unset("lastBackupAt"); meta.unset("publicAddress"); meta.unset("upnp"); meta.unset("upnpLeft");
        atomic_write(&tmp.join(META), pretty(&meta.0)).await?;
        self.settle_in(tmp, Value::Object(meta.0), &names).await
    }

    /// Looks at a folder made without this app and works out what it is.
    pub async fn inspect_folder(&self, dir: &Path) -> Result<FolderInfo> {
        let (names, newest) = (names_in(dir), |base: &str| { let mut v = names_in(&dir.join(base)); v.sort_by(|a, b| compare_versions(b, a)); v.into_iter().next() });
        let (mut kind, mut mc, mut build) = (None, String::new(), String::new());
        let (forge, neo) = (newest("libraries/net/minecraftforge/forge"), newest("libraries/net/neoforged/neoforge"));
        let old = names.iter().filter(|n| !n.contains("installer")).find_map(|n| Some((OLD_FORGE.group(n, 1)?.to_owned(), OLD_FORGE.group(n, 2)?.to_owned())));
        if let Some(n) = neo { kind = Some(ServerType::Neoforge); mc = neoforge_to_mc(&n).unwrap_or_default(); build = n; }
        else if let Some(f) = forge { kind = Some(ServerType::Forge); let mut parts = f.split('-'); mc = parts.next().unwrap_or("").into(); build = parts.next().map(String::from).or(old.map(|o| o.1)).unwrap_or_default(); }
        else if let Some(o) = old { kind = Some(ServerType::Forge); (mc, build) = o; }
        else {
            let jars: Vec<&String> = names.iter().filter(|n| n.ends_with(".jar") && !INSTALLER.test(n)).collect();
            let fabric = jars.iter().any(|n| FABRIC_JAR.test(n)) || names.iter().any(|n| n == ".fabric");
            let mut candidates: Vec<PathBuf> = jars.iter().map(|j| dir.join(j)).collect();
            for v in names_in(&dir.join("versions")) { let v = dir.join("versions").join(v); candidates.extend(names_in(&v).into_iter().filter(|f| f.ends_with(".jar")).map(|f| v.join(f))); }
            for j in candidates {
                let t = read_zip_texts(&j, |n| ["version.json", "install.properties", "META-INF/MANIFEST.MF"].contains(&n)).await.unwrap_or_default();
                if mc.is_empty() { if let Some(v) = t.get("version.json").and_then(|x| json_parse(x)) { mc = v.get("id").and_then(Value::as_str).and_then(|i| i.split(' ').next()).unwrap_or("").into(); } }
                if let Some(ip) = t.get("install.properties") {
                    if mc.is_empty() { mc = js_trim(GAME_VERSION.group(ip, 1).unwrap_or("")).into(); }
                    if build.is_empty() { build = js_trim(LOADER_VERSION.group(ip, 1).unwrap_or("")).into(); }
                }
                let title = format!("{} {}", base_name(&j), t.get("META-INF/MANIFEST.MF").map_or("", |s| s));
                if kind.is_none() && PURPUR.test(&title) { kind = Some(ServerType::Purpur); }
                if kind.is_none() && PAPER.test(&title) { kind = Some(ServerType::Paper); }
            }
            if fabric { kind = Some(ServerType::Fabric); }
            if kind.is_none() && !mc.is_empty() { kind = Some(ServerType::Vanilla); }
        }
        let mut arguments: Vec<String> = asked_args(&file_text(&dir.join("user_jvm_args.txt")).await.unwrap_or_default()).into_iter().filter(|a| !trust::is_usual(a)).collect();
        if let Some(LaunchSpec::Args { file }) = kind.and_then(|k| find_launch(dir, k, cfg!(windows))) { arguments.extend(trust::intruders(&file_text(&dir.join(file)).await.unwrap_or_default())); }
        Ok(FolderInfo { kind, mc_version: mc, build, eula: run::eula_accepted(dir), name: base_name(dir), arguments })
    }

    pub fn import_folder(self: &Arc<Self>, source: &Path, r: ImportRequest) -> Result<String> {
        let name = self.check_name(&r.name, None)?;
        if !r.eula { return Err(AppError::new("eulaNeeded")); }
        if !r.trust { return Err(AppError::new("trustNeeded")); }
        if starts_like(source, &self.d.root) { return Err(AppError::new("alreadyInFarm")); }
        let source = source.to_path_buf();
        Ok(self.run_task("importServer", name.clone(), None, true, move |me, p, c| async move {
            if find_launch(&source, r.kind, cfg!(windows)).is_none() { return Err(AppError::new("notAServer").with("path", source.to_string_lossy())); }
            let id = uuid::Uuid::new_v4().to_string();
            let tmp = me.temp_dir.join(&id);
            let done = me.bring_in(&source, &tmp, &id, &name, &r, &p, &c).await;
            let _ = remove_tree(&tmp).await;
            done
        }).0)
    }
    #[allow(clippy::too_many_arguments)]
    async fn bring_in(self: &Arc<Self>, source: &Path, tmp: &Path, id: &str, name: &str, r: &ImportRequest, on_progress: &OnProgress, cancel: &CancellationToken) -> Result<Value> {
        let (kind, mc, build) = (r.kind, r.mc_version.as_str(), r.build.as_str());
        // The original folder is only read, never changed.
        copy_tree(source, tmp, Some(Arc::new(|r| skip_always(r) || r == META)), "copying", on_progress, cancel).await?;
        let launch = find_launch(tmp, kind, cfg!(windows)).ok_or_else(|| AppError::new("notAServer").with("path", source.to_string_lossy()))?;
        let file = tmp.join("server.properties");
        let had = file_text(&file).await.filter(|t| !Properties::parse(t).keys().is_empty());
        if let (LaunchSpec::Args { file }, false) = (&launch, r.keep_arguments) {
            let (at, text) = (tmp.join(file), file_text(&tmp.join(file)).await.unwrap_or_default());
            if !trust::intruders(&text).is_empty() { atomic_write(&at, trust::without_intruders(&text)).await?; }
        }
        let java_major = usable_java(required_java(&self.d.http, mc).await);
        // With its settings already there, nothing of it needs to run now.
        let fresh = if had.is_some() { None } else {
            let java = self.d.java.ensure(java_major, on_progress, cancel).await?;
            on_progress(Progress::stage("firstRun"));
            Some(Self::learn_settings(tmp, mc, &launch, &java, cancel).await?)
        };
        let supported = Properties::parse(fresh.as_ref().or(had.as_ref()).map_or("", |s| s)).keys();
        let mut p = Properties::parse(had.as_ref().or(fresh.as_ref()).map_or("", |s| s));
        let port = p.get("server-port").map_or(f64::from(DEFAULT_PORT), js_number);
        let ip = p.get("server-ip").unwrap_or("").to_owned();
        if self.check_port(None, &ip, port).await?.status == PortStatus::OtherServer { p.set("server-port", &self.next_port().await?.to_string()); }
        if !owns_address(&ip) { p.set("server-ip", ""); }
        atomic_write(&file, p.to_string()).await?;
        let now = iso_now();
        atomic_write(&tmp.join("eula.txt"), "eula=true\n").await?;
        let user = asked_args(&file_text(&tmp.join("user_jvm_args.txt")).await.unwrap_or_default());
        let asked = user.iter().find(|a| a.starts_with("-Xmx")).and_then(|a| Some(js_number(XMX.group(a, 1)?) * if XMX.group(a, 2)?.eq_ignore_ascii_case("g") { 1024.0 } else { 1.0 }));
        let ram_max = ((native::memory().total / 1_048_576) as f64).min(asked.unwrap_or(4096.0));
        let args: Vec<String> = user.into_iter().filter(|a| !a.starts_with("-Xms") && !a.starts_with("-Xmx") && (r.keep_arguments || trust::is_usual(a)))
            .map(|a| if a.contains(char::is_whitespace) { format!("\"{a}\"") } else { a }).collect();
        let names = self.names.lock().await;
        let meta = json!({
            "schema": 1, "id": id, "name": name, "type": kind, "mcVersion": mc, "build": if build.is_empty() { mc } else { build }, "launch": launch, "javaMajor": java_major, "ramMin": json_number(ram_max.min(1024.0)), "ramMax": json_number(ram_max), "jvmArgs": args.join(" "), "aikar": false, "autoRestart": false,
            "backup": { "enabled": false, "everyHours": 12, "keep": 5 }, "supportedKeys": supported, "pending": {}, "rules": {}, "firstPlayers": [], "crop": self.crop(), "createdAt": now, "eulaAcceptedAt": now,
            // A file made by hand can lack settings. The game completes it in the first start.
            "learnKeys": fresh.is_none(),
        });
        atomic_write(&tmp.join(META), pretty(&meta)).await?;
        if cancel.is_cancelled() { return Err(AppError::cancelled()); }
        self.settle_in(tmp, meta, &names).await
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn user_jvm_args_as_in_javascript() {
        assert_eq!(user_args("# nota\r\n-Xmx3G -XX:+UseZGC\r\n  # -Xms1G\n\n -Da=\"b c\" #x\n"), ["-Xmx3G", "-XX:+UseZGC", "-Da=b c", "#x"]);
        assert_eq!(user_args(""), Vec::<String>::new());
        assert_eq!(asked_args("--add-opens java.base/java.lang=ALL-UNNAMED -Xmx3G resto\n@otro.txt #x\n"), ["--add-opens=java.base/java.lang=ALL-UNNAMED", "-Xmx3G", "@otro.txt"]);
    }
    #[test]
    fn game_files() {
        for y in ["server.jar", "libraries", "run.bat", ".fabric", "x.jar"] { assert!(is_game_file(y), "{y}"); }
        for n in [".jar", "server.jar.bak", "world", "mods", "RUN.BAT", "x.JAR"] { assert!(!is_game_file(n), "{n}"); }
    }
    #[test]
    fn every_pattern_is_valid() {
        for (re, t) in [(&OLD_FORGE, "forge-1.7.10-10.13.4.1614-1.7.10-universal.jar"), (&GAME_VERSION, "game-version=1"), (&LOADER_VERSION, "fabric-loader-version=1"), (&XMX, "-Xmx2G"), (&PURPUR, "Purpur"), (&PAPER, "PAPER"), (&FABRIC_JAR, "Fabric-Server.jar"), (&INSTALLER, "INSTALLER")] { assert!(re.test(t), "{t}"); }
    }
}
