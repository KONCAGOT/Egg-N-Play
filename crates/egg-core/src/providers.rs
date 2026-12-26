//! Where each kind of server comes from: its versions, its builds and how it is installed.
use crate::error::{AppError, At, Result};
use crate::fsutil::read_names;
use crate::http::{field, js_text, odd, Algorithm, Checksum, Download, Http, FRESH};
use crate::jsstr::{encode_uri_component, js_number, js_trim, is_js_space, utf16_len, utf16_slice};
use crate::mcversion::{before, compare_versions, fallback_java, is_release, neoforge_to_mc};
use crate::native::Job;
use crate::types::{BuildInfo, CancellationToken, GameVersion, LaunchSpec, OnProgress, Progress, ServerType};
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;

pub const MOJANG: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
pub const FORGE_META: &str = "https://maven.minecraftforge.net/net/minecraftforge/forge/maven-metadata.xml";
pub const FORGE_PROMOS: &str = "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";
pub const FORGE_MAVEN: &str = "https://maven.minecraftforge.net/net/minecraftforge/forge";
pub const NEO_VERSIONS: &str = "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge";
pub const NEO_MAVEN: &str = "https://maven.neoforged.net/releases/net/neoforged/neoforge";
pub const FABRIC: &str = "https://meta.fabricmc.net/v2/versions";
pub const PAPER: &str = "https://fill.papermc.io/v3/projects/paper";
pub const PURPUR: &str = "https://api.purpurmc.org/v2/purpur";

/// The oldest version whose server Mojang still offers, and when it came out.
pub const OLDEST: &str = "1.2.5";
const OLDEST_DAY: &str = "2012-03-29";
/// The oldest one whose Forge installer still finds its files.
pub const OLDEST_FORGE: &str = "1.7.10";
/// Until here a server did not ask for the EULA, so without it it simply starts.
const EULA_DAY: &str = "2014-07";
const INSTALLER: &str = "instalador-temporal.jar";
/// Installers may take this long.
pub const INSTALLER_LIMIT: Duration = Duration::from_secs(15 * 60);
/// UTF-16 units of the program's output that are kept.
const OUTPUT: usize = 60_000;

/// Names in a folder. A missing one has none.
fn dir_names(dir: &Path) -> Vec<String> { read_names(dir).unwrap_or_default().into_iter().map(|n| n.0).collect() }
fn list<'a>(v: &'a Value, what: &str) -> Result<&'a [Value]> { v.as_array().map(Vec::as_slice).ok_or_else(|| odd(what)) }
fn flag(v: &Value, key: &str) -> bool { v.get(key).and_then(Value::as_bool).unwrap_or(false) }
/// Versions and builds are texts in some lists and numbers in others.
fn id(v: &Value) -> String { js_text(v) }
fn newest_first<T>(v: &mut [T], version: impl Fn(&T) -> &str) { v.sort_by(|a, b| compare_versions(version(b), version(a))); }
/// Unique game versions, newest first.
fn to_game(ids: impl IntoIterator<Item = String>) -> Vec<GameVersion> {
    let mut seen = HashSet::new();
    let mut out: Vec<String> = ids.into_iter().filter(|v| seen.insert(v.clone())).collect();
    newest_first(&mut out, |v| v);
    out.into_iter().map(|id| GameVersion { stable: is_release(&id), id }).collect()
}
fn gone(version: String) -> AppError { AppError::new("versionGone").with("version", version) }

async fn mojang_versions(http: &Http) -> Result<Value> { Ok(http.json(MOJANG, FRESH).await?.get("versions").cloned().unwrap_or_default()) }
async fn mojang_details(http: &Http, mc: &str) -> Result<Value> {
    let all = mojang_versions(http).await?;
    let v = list(&all, "versions")?.iter().find(|v| field(v, "id") == mc).ok_or_else(|| gone(mc.into()))?;
    http.json(field(v, "url"), Duration::from_secs(7 * 86_400)).await
}
/// What Mojang says, or the usual one for that version when it cannot be asked.
pub async fn required_java(http: &Http, mc: &str) -> u32 {
    let said = mojang_details(http, mc).await.ok().and_then(|d| d.get("javaVersion")?.get("majorVersion")?.as_u64());
    said.and_then(|n| u32::try_from(n).ok()).unwrap_or_else(|| fallback_java(mc))
}

/// True for a server that opens at once, because it is older than the EULA question.
pub async fn starts_without_eula(http: &Http, mc: &str) -> bool {
    if is_release(mc) { return compare_versions(mc, "1.7.10").is_lt(); }
    mojang_details(http, mc).await.is_ok_and(|d| { let day = field(&d, "releaseTime"); !day.is_empty() && day < EULA_DAY })
}

/// What Mojang asks for in servers whose Log4j can be made to run code from a chat message (CVE-2021-44228).
/// <https://www.minecraft.net/article/important-message--security-vulnerability-java-edition>
const LOG_1_7: (&str, &str) = ("4bb89a97a66f350bc9f73b3ca8509632682aea2e", "log4j2_17-111.xml");
const LOG_1_12: (&str, &str) = ("02937d122c86ce73319ef9975b58896fc1b491d1", "log4j2_112-116.xml");
/// The file and the Java arguments that close that hole in this version. The other kinds of server fixed it in their own builds.
pub fn safe_log(kind: ServerType, mc: &str) -> (Option<(&'static str, &'static str)>, Vec<String>) {
    if before(mc, "1.7") || !before(mc, "1.18.1") { return (None, vec![]); }
    let file = match kind { ServerType::Vanilla if before(mc, "1.12") => Some(LOG_1_7), ServerType::Vanilla if before(mc, "1.17") => Some(LOG_1_12), _ => None };
    let mut args = vec!["-Dlog4j2.formatMsgNoLookups=true".to_owned()];
    if let Some((_, name)) = file { args.push(format!("-Dlog4j.configurationFile={name}")); }
    (file, args)
}
pub async fn fetch_safe_log(http: &Http, dir: &Path, (sum, name): (&str, &str), signal: &CancellationToken) -> Result<()> {
    if dir.join(name).exists() { return Ok(()); }
    http.download(&format!("https://launcher.mojang.com/v1/objects/{sum}/{name}"), &dir.join(name), Download { checksum: Some(Checksum::new(Algorithm::Sha1, sum)), size: None, note: None, signal: Some(signal), on_progress: None, stage: "" }).await
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForgeVersion { pub mc: String, pub build: String, pub full: String }
/// Old versions repeat the game version after the build. Pre-releases of the game are left out.
pub fn parse_forge_metadata(xml: &str) -> Vec<ForgeVersion> {
    xml.split("<version>").skip(1).filter_map(|s| {
        let full = s.split_once("</version>").map(|x| x.0).filter(|v| !v.contains('<'))?;
        let (mc, rest) = full.split_once('-')?;
        let (build, suffix) = rest.split_once('-').map_or((rest, None), |(b, s)| (b, Some(s)));
        let good = is_release(mc) && is_release(build) && suffix.is_none_or(|s| !s.is_empty() && !s.contains(['\n', '\r', '\u{2028}', '\u{2029}']));
        good.then(|| ForgeVersion { mc: mc.into(), build: build.into(), full: full.into() })
    }).collect()
}
async fn forge_versions(http: &Http) -> Result<Vec<ForgeVersion>> { Ok(parse_forge_metadata(&http.text(FORGE_META, FRESH).await?)) }
async fn neo_versions(http: &Http) -> Result<Vec<String>> {
    let v = http.json(NEO_VERSIONS, FRESH).await?;
    Ok(list(v.get("versions").unwrap_or(&Value::Null), "versions")?.iter().map(id).collect())
}
async fn paper_builds(http: &Http, mc: &str) -> Result<Value> { http.json(&format!("{PAPER}/versions/{mc}/builds"), FRESH).await }

pub async fn versions(http: &Http, kind: ServerType, snapshots: bool) -> Result<Vec<GameVersion>> {
    let from = |v: &str, oldest: &str| compare_versions(v, oldest).is_ge();
    Ok(match kind {
        ServerType::Vanilla => {
            let all = mojang_versions(http).await?;
            list(&all, "versions")?.iter().filter(|v| match field(v, "type") {
                "release" => from(field(v, "id"), OLDEST),
                "snapshot" => snapshots && field(v, "releaseTime") > OLDEST_DAY,
                _ => false,
            }).map(|v| GameVersion { id: field(v, "id").into(), stable: field(v, "type") == "release" }).collect()
        }
        ServerType::Forge => to_game(forge_versions(http).await?.into_iter().map(|v| v.mc).filter(|v| from(v, OLDEST_FORGE))),
        ServerType::Neoforge => to_game(neo_versions(http).await?.iter().filter_map(|v| neoforge_to_mc(v))),
        ServerType::Fabric => {
            let all = http.json(&format!("{FABRIC}/game"), FRESH).await?;
            list(&all, "game")?.iter().filter(|v| snapshots || flag(v, "stable")).map(|v| GameVersion { id: field(v, "version").into(), stable: flag(v, "stable") }).collect()
        }
        ServerType::Paper => {
            let all = http.json(PAPER, FRESH).await?;
            let groups = all.get("versions").and_then(Value::as_object).ok_or_else(|| odd("versions"))?;
            to_game(groups.values().filter_map(Value::as_array).flatten().map(id).filter(|v| is_release(v)))
        }
        ServerType::Purpur => {
            let all = http.json(PURPUR, FRESH).await?;
            to_game(list(all.get("versions").unwrap_or(&Value::Null), "versions")?.iter().map(id).filter(|v| is_release(v)))
        }
    })
}

pub async fn builds(http: &Http, kind: ServerType, mc: &str) -> Result<Vec<BuildInfo>> {
    let info = |id: &str, stable: bool, best: Option<&str>| BuildInfo { stable, recommended: Some(best == Some(id)), id: id.into() };
    Ok(match kind {
        ServerType::Vanilla => vec![info(mc, true, Some(mc))],
        ServerType::Forge => {
            let mut all = forge_versions(http).await?;
            all.retain(|v| v.mc == mc);
            // The list still works without the site that says which one is recommended.
            let promos = http.json(FORGE_PROMOS, FRESH).await.unwrap_or_default();
            let best = promos.get("promos").and_then(|p| p.get(format!("{mc}-recommended"))).and_then(Value::as_str);
            newest_first(&mut all, |v| &v.build);
            all.iter().map(|v| info(&v.build, true, best)).collect()
        }
        ServerType::Neoforge => {
            let mut all = neo_versions(http).await?;
            all.retain(|v| neoforge_to_mc(v).as_deref() == Some(mc));
            newest_first(&mut all, |v| v);
            let best = all.iter().find(|v| !v.contains('-')).map(String::as_str);
            all.iter().map(|v| info(v, !v.contains('-'), best)).collect()
        }
        ServerType::Fabric => {
            let all = http.json(&format!("{FABRIC}/loader/{}", encode_uri_component(mc)), FRESH).await?;
            let all: Vec<_> = list(&all, "loader")?.iter().filter_map(|v| v.get("loader")).collect();
            let best = all.iter().find(|v| flag(v, "stable")).map(|v| field(v, "version"));
            all.iter().map(|v| info(field(v, "version"), flag(v, "stable"), best)).collect()
        }
        ServerType::Paper => {
            let all = paper_builds(http, mc).await?;
            let mut all: Vec<_> = list(&all, "builds")?.iter().filter(|b| b.get("downloads").is_some_and(|d| d.get("server:default").is_some())).collect();
            all.sort_by_key(|b| std::cmp::Reverse(b.get("id").and_then(Value::as_i64)));
            let stable = |b: &Value| matches!(field(b, "channel"), "STABLE" | "RECOMMENDED");
            let number = |b: &Value| b.get("id").map(id).unwrap_or_default();
            let best = all.iter().find(|b| stable(b)).map(|b| number(b));
            all.iter().map(|b| info(&number(b), stable(b), best.as_deref())).collect()
        }
        ServerType::Purpur => {
            let all = http.json(&format!("{PURPUR}/{mc}"), FRESH).await?;
            let builds = all.get("builds").unwrap_or(&Value::Null);
            let mut ids: Vec<String> = list(builds.get("all").unwrap_or(&Value::Null), "builds")?.iter().map(id).collect();
            ids.sort_by(|a, b| js_number(b).total_cmp(&js_number(a)));
            let latest = builds.get("latest").map(id);
            ids.iter().map(|v| info(v, true, latest.as_deref())).collect()
        }
    })
}

pub struct InstallContext<'a> {
    pub http: &'a Http,
    pub dir: &'a Path,
    pub mc: &'a str,
    pub build: &'a str,
    /// Runs the installers of Forge and NeoForge.
    pub java: &'a Path,
    pub signal: &'a CancellationToken,
    pub on_progress: &'a OnProgress,
}
/// Puts the server files in the folder and says which one starts it.
pub async fn install(ctx: &InstallContext<'_>, kind: ServerType) -> Result<LaunchSpec> {
    let InstallContext { http, mc, build, .. } = *ctx;
    let get = async |url: &str, file: &str, checksum: Option<Checksum>, size: Option<u64>, note: String| {
        http.download(url, &ctx.dir.join(file), Download { checksum, size, note: Some(note), signal: Some(ctx.signal), on_progress: Some(ctx.on_progress), stage: "" }).await?;
        Ok(LaunchSpec::Jar { file: file.into() })
    };
    match kind {
        ServerType::Vanilla => {
            let details = mojang_details(http, mc).await?;
            let server = details.get("downloads").and_then(|d| d.get("server")).ok_or_else(|| AppError::new("noServerJar").with("version", mc))?;
            get(field(server, "url"), "server.jar", Some(Checksum::new(Algorithm::Sha1, field(server, "sha1"))), server.get("size").and_then(Value::as_u64), format!("Minecraft {mc}")).await
        }
        ServerType::Forge => {
            let v = forge_versions(http).await?.into_iter().find(|v| v.mc == mc && v.build == build).ok_or_else(|| gone(format!("{mc} / {build}")))?;
            run_installer(ctx, kind, &format!("{FORGE_MAVEN}/{0}/forge-{0}-installer.jar", v.full)).await
        }
        ServerType::Neoforge => run_installer(ctx, kind, &format!("{NEO_MAVEN}/{build}/neoforge-{build}-installer.jar")).await,
        ServerType::Fabric => {
            let all = http.json(&format!("{FABRIC}/installer"), FRESH).await?;
            let all = list(&all, "installer")?;
            let installer = field(all.iter().find(|v| flag(v, "stable")).or(all.first()).ok_or_else(|| odd("installer"))?, "version");
            // Fabric does not publish a checksum for this jar because it builds it on request.
            get(&format!("{FABRIC}/loader/{}/{build}/{installer}/server/jar", encode_uri_component(mc)), "fabric-server-launch.jar", None, None, format!("Fabric {build}")).await
        }
        ServerType::Paper => {
            let all = paper_builds(http, mc).await?;
            let file = list(&all, "builds")?.iter().find(|b| b.get("id").map(id).as_deref() == Some(build)).and_then(|b| b.get("downloads")?.get("server:default")).ok_or_else(|| gone(format!("{mc} / {build}")))?;
            let sum = file.get("checksums").map(|c| field(c, "sha256")).filter(|s| !s.is_empty()).map(|s| Checksum::new(Algorithm::Sha256, s)).ok_or_else(|| odd("sha256"))?;
            get(field(file, "url"), "server.jar", Some(sum), file.get("size").and_then(Value::as_u64), format!("Paper {build}")).await
        }
        ServerType::Purpur => {
            let info = http.json(&format!("{PURPUR}/{mc}/{build}"), FRESH).await?;
            let sum = Some(field(&info, "md5")).filter(|s| !s.is_empty()).map(|s| Checksum::new(Algorithm::Md5, s)).ok_or_else(|| odd("md5"))?;
            get(&format!("{PURPUR}/{mc}/{build}/download"), "server.jar", Some(sum), None, format!("Purpur {build}")).await
        }
    }
}

/// Reads the checksum that a Maven repository publishes next to each file.
async fn maven_checksum(http: &Http, url: &str) -> Result<Checksum> {
    let mut why = odd("checksum");
    for (algorithm, end) in [(Algorithm::Sha256, "sha256"), (Algorithm::Sha1, "sha1")] {
        let t = match http.text(&format!("{url}.{end}"), Duration::ZERO).await { Ok(t) => t, Err(e) => { why = e; continue; } };
        let v = js_trim(&t).split(is_js_space).next().unwrap_or("");
        if (40..=64).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_hexdigit()) { return Ok(Checksum::new(algorithm, v)); }
    }
    // This program is about to run, so it is not used without knowing that it is the right one.
    Err(why)
}
async fn run_installer(ctx: &InstallContext<'_>, kind: ServerType, url: &str) -> Result<LaunchSpec> {
    let name = if kind == ServerType::Forge { "Forge" } else { "NeoForge" };
    let o = Download { checksum: Some(maven_checksum(ctx.http, url).await?), note: Some(format!("{name} {}", ctx.build)), signal: Some(ctx.signal), on_progress: Some(ctx.on_progress), ..Download::default() };
    ctx.http.download(url, &ctx.dir.join(INSTALLER), o).await?;
    (ctx.on_progress)(Progress::stage("installerRunning"));
    let r = run_hidden(ctx.java, &["-jar", INSTALLER, "--installServer"], ctx.dir, ctx.signal, INSTALLER_LIMIT).await?;
    let launch = find_launch(ctx.dir, kind, cfg!(windows));
    for f in dir_names(ctx.dir) {
        if f.starts_with(INSTALLER) { let p = ctx.dir.join(&f); std::fs::remove_file(&p).at(&p)?; }
    }
    launch.filter(|_| r.code == 0).ok_or_else(|| AppError::new("installerFailed").with("build", ctx.build).detail(last_units(&r.output, 3000)))
}

/// The file that starts a server in this folder.
pub fn find_launch(dir: &Path, kind: ServerType, win: bool) -> Option<LaunchSpec> {
    let names = dir_names(dir);
    let lower: Vec<(String, &String)> = names.iter().map(|n| (n.to_ascii_lowercase(), n)).collect();
    let jar = |n: Option<&String>| n.map(|n| LaunchSpec::Jar { file: n.clone() });
    // A name such as `forge-….jar`, ignoring case.
    let like = |start: &str, skip_installer: bool| lower.iter().find(|(l, _)| l.starts_with(start) && l.ends_with(".jar") && l.len() >= start.len() + 4 && !(skip_installer && l.contains("installer"))).map(|x| x.1);
    match kind {
        ServerType::Forge | ServerType::Neoforge => {
            let base = if kind == ServerType::Forge { "libraries/net/minecraftforge/forge" } else { "libraries/net/neoforged/neoforge" };
            let args = if win { "win_args.txt" } else { "unix_args.txt" };
            let mut builds = dir_names(&dir.join(base));
            newest_first(&mut builds, |v| v);
            if let Some(b) = builds.iter().find(|b| dir.join(base).join(b).join(args).exists()) { return Some(LaunchSpec::Args { file: format!("{base}/{b}/{args}") }); }
            if kind == ServerType::Neoforge { return None; }
            let shim = names.iter().find(|n| n.starts_with("forge-") && n.ends_with("-shim.jar") && n.len() >= "forge--shim.jar".len());
            jar(shim.or_else(|| like("forge-", true)))
        }
        ServerType::Fabric => jar(names.iter().find(|n| *n == "fabric-server-launch.jar").or_else(|| like("fabric-server", false))),
        _ => {
            let own: Vec<_> = lower.iter().filter(|(l, n)| n.ends_with(".jar") && !l.contains("installer")).collect();
            let first = |f: &dyn Fn(&str, &str) -> bool| own.iter().find(|(l, n)| f(l, n)).map(|x| x.1);
            jar(first(&|_, n| n == "server.jar").or_else(|| first(&|l, _| l.starts_with(kind.as_str()))).or_else(|| first(&|l, _| l.contains("server"))).or_else(|| first(&|_, _| true)))
        }
    }
}

// ---- Running Java for an installer or for a first run ----
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutput {
    /// -1 when it was closed for taking too long.
    pub code: i32,
    /// The end of what it wrote, both outputs together.
    pub output: String,
}
/// Runs a program to its end without showing any window, with the variables of this app unchanged. When it is cancelled or takes too long, it ends with everything that it started.
pub async fn run_hidden(java: &Path, args: &[impl AsRef<std::ffi::OsStr>], cwd: &Path, signal: &CancellationToken, limit: Duration) -> Result<RunOutput> {
    let job = Job::new();
    let mut child = job.spawn(Command::new(java).args(args).current_dir(cwd).kill_on_drop(true).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())).at(java)?;
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let tail = Mutex::new(String::new());
    let mut work = Box::pin(async {
        tokio::join!(collect(out, &tail), collect(err, &tail));
        child.wait().await
    });
    let ended = tokio::select! {
        biased;
        () = signal.cancelled() => None,
        () = tokio::time::sleep(limit) => None,
        r = &mut work => Some(r.at(java)?),
    };
    if ended.is_none() {
        drop(job);
        // Until it has really ended its files cannot be deleted. The limit is for a PC where the job could not be made.
        let _ = tokio::time::timeout(Duration::from_secs(5), &mut work).await;
    }
    drop(work);
    if signal.is_cancelled() { return Err(AppError::cancelled()); }
    let output = last_units(&tail.into_inner().unwrap_or_else(PoisonError::into_inner), OUTPUT);
    Ok(RunOutput { code: ended.and_then(|s| s.code()).unwrap_or(-1), output })
}
async fn collect(pipe: Option<impl AsyncRead + Unpin>, tail: &Mutex<String>) {
    let (Some(mut pipe), mut b) = (pipe, vec![0u8; 65_536]) else { return };
    while let Ok(n @ 1..) = pipe.read(&mut b).await {
        let mut t = tail.lock().unwrap_or_else(PoisonError::into_inner);
        t.push_str(&String::from_utf8_lossy(b.get(..n).unwrap_or_default()));
        // Cut only now and then, because measuring the text takes time.
        if t.len() > OUTPUT * 8 { *t = last_units(&t, OUTPUT); }
    }
}
/// `s.slice(-n)`
fn last_units(s: &str, n: usize) -> String { let len = utf16_len(s); utf16_slice(s, len.saturating_sub(n), len) }
