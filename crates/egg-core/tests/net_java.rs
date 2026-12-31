//! Java downloads, programs that run hidden, and installers.
#![cfg(feature = "test-hooks")]
#![allow(clippy::unwrap_used)]
mod net_support;
use egg_core::http::{Http, USER_AGENT};
use egg_core::java::{usable_java, JavaManager};
use egg_core::providers::{self, run_hidden, InstallContext};
use egg_core::types::{no_progress, CancellationToken, LaunchSpec, OnProgress, ServerType};
use net_support::{fx, java, json as reply, mock, names, ok, sha256, status, zip, Reply, Site};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const EXE: &str = if cfg!(windows) { "java.exe" } else { "java" };
fn assets(checksum: &str, name: &str) -> serde_json::Value { json!([{ "binary": { "package": { "name": "x.msi" } } }, { "release_name": "x", "binary": { "package": { "name": name, "link": "https://github.com/j.zip", "checksum": checksum, "size": 1 } } }]) }
/// `list` answers for the JRE and the JDK of any version.
async fn adoptium(jar: Vec<u8>, list: impl Fn(&str) -> Reply + Send + Sync + 'static) -> Site {
    Site::new(move |p| if p == "/github.com/j.zip" { ok(&jar) } else if p.contains("image_type=jre") { list("jre") } else { list("jdk") }).await
}
fn manager(dir: &Path, site: &Site) -> JavaManager { JavaManager::new(dir.join("java"), Arc::new(Http::new(dir.join("cache"), USER_AGENT).unwrap().with_base(&site.base))) }

#[tokio::test]
async fn java_is_checked_unpacked_and_shared() {
    let tmp = tempfile::tempdir().unwrap();
    let z = zip(&[("jdk-25+1-jre/release", "x"), (&format!("jdk-25+1-jre/bin/{EXE}"), "java")]);
    let sum = sha256(&z);
    let site = adoptium(z.clone(), |_| reply(assets(&"b".repeat(64), "OpenJDK25U-jre.zip"))).await;
    let e = manager(tmp.path(), &site).ensure(25, &no_progress(), &CancellationToken::new()).await.unwrap_err();
    assert_eq!((e.code.as_str(), &e.params["file"]), ("badChecksum", &json!("OpenJDK25U-jre.zip")));
    assert_eq!(names(&tmp.path().join("java")), [""; 0]);

    let tmp = tempfile::tempdir().unwrap();
    // The name in the answer cannot choose another folder.
    let site = adoptium(z, move |_| reply(assets(&sum, "../../OpenJDK25U-jre.zip"))).await;
    let jm = manager(tmp.path(), &site);
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let s = seen.clone();
    let p: OnProgress = Arc::new(move |p| s.lock().unwrap().push(format!("{} {:?}", p.stage, p.note)));
    let (none, go) = (no_progress(), CancellationToken::new());
    let (a, b) = tokio::join!(jm.ensure(25, &p, &go), jm.ensure(25, &none, &go));
    let want = tmp.path().join("java/java-25/bin").join(EXE);
    assert_eq!((a.unwrap(), b.unwrap(), site.hits("/github.com/j.zip")), (want.clone(), want.clone(), 1));
    assert_eq!(std::fs::read_to_string(want).unwrap(), "java");
    assert_eq!(names(&tmp.path().join("java")), ["java-25"]);
    assert_eq!(names(tmp.path()), ["cache", "java"]);
    let mut seen = seen.lock().unwrap().clone();
    seen.dedup();
    assert_eq!(seen, ["downloadingJava Some(\"Java 25\")", "extractingJava None"]);
    let first = site.asked.lock().unwrap()[0].clone();
    assert_eq!(first, "/api.adoptium.net/v3/assets/latest/25/hotspot?architecture=x64&image_type=jre&os=windows&vendor=eclipse");
    // Already there: nothing is asked.
    let before = site.asked.lock().unwrap().len();
    jm.ensure(25, &none, &go).await.unwrap();
    assert_eq!(site.asked.lock().unwrap().len(), before);

    for d in ["java-8/bin", "java-21", "java-x/bin", "java-0/bin", "java-17/bin"] { std::fs::create_dir_all(tmp.path().join("java").join(d)).unwrap(); }
    for d in ["java-8", "java-x", "java-0", "java-17"] { std::fs::write(tmp.path().join("java").join(d).join("bin").join(EXE), "").unwrap(); }
    assert_eq!(jm.installed(), [8, 17, 25]);
    assert_eq!((usable_java(16), usable_java(17), usable_java(8)), (17, 17, 8));
}
#[tokio::test]
async fn java_from_the_jdk_or_missing() {
    let z = zip(&[("jdk/bin/other", "x"), (&format!("top/bin/{EXE}"), "java")]);
    let sum = sha256(&z);
    for (jre, jdk, works) in [("404", "good", true), ("[]", "good", true), ("404", "404", false), ("[]", "[]", false), ("tar", "tar", false)] {
        let (tmp, sum) = (tempfile::tempdir().unwrap(), sum.clone());
        let site = adoptium(z.clone(), move |i| match if i == "jre" { jre } else { jdk } { "404" => status(404), "good" => reply(assets(&sum, "j.zip")), "tar" => reply(assets("", "j.tar.gz")), _ => ok("[]") }).await;
        let r = manager(tmp.path(), &site).ensure(21, &no_progress(), &CancellationToken::new()).await;
        if works { assert!(r.unwrap().ends_with(Path::new("java-21/bin").join(EXE))); } else { let e = r.unwrap_err(); assert_eq!((e.code.as_str(), &e.params["major"]), ("javaMissing", &json!(21))); }
    }
    // The zip has no Java inside. Another error than 404 stops at once.
    let tmp = tempfile::tempdir().unwrap();
    let empty = zip(&[("a/b", "")]);
    let sum = sha256(&empty);
    let site = adoptium(empty, move |_| reply(assets(&sum, "j.zip"))).await;
    assert_eq!(manager(tmp.path(), &site).ensure(21, &no_progress(), &CancellationToken::new()).await.unwrap_err().code, "javaMissing");
    assert_eq!(names(&tmp.path().join("java")), [""; 0]);
    // Without its checksum it is not even downloaded.
    for sum in ["", "00", "no"] {
        let tmp = tempfile::tempdir().unwrap();
        let site = adoptium(z.clone(), move |_| reply(assets(sum, "j.zip"))).await;
        assert_eq!(manager(tmp.path(), &site).ensure(21, &no_progress(), &CancellationToken::new()).await.unwrap_err().code, "noChecksum", "{sum}");
        assert_eq!((site.hits("/github.com/j.zip"), names(&tmp.path().join("java")).len()), (0, 0));
    }
    let site = adoptium(vec![], |_| status(403)).await;
    assert_eq!(manager(tmp.path(), &site).ensure(8, &no_progress(), &CancellationToken::new()).await.unwrap_err().code, "serverAnswer");
    assert_eq!(site.asked.lock().unwrap().len(), 1);
}
#[tokio::test]
async fn java_download_goes_on_without_the_first_caller() {
    let tmp = tempfile::tempdir().unwrap();
    let site = Site::new(|p| if p.contains("adoptium") { reply(assets(&"0".repeat(64), "j.zip")) } else { Reply::Hang(b"HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\nabc".to_vec()) }).await;
    let jm = manager(tmp.path(), &site);
    let (none, first, second) = (no_progress(), CancellationToken::new(), CancellationToken::new());
    assert!(tokio::time::timeout(Duration::from_millis(400), jm.ensure(25, &none, &first)).await.is_err());
    let stop = async { tokio::time::sleep(Duration::from_millis(300)).await; second.cancel(); tokio::time::sleep(Duration::from_millis(300)).await; first.cancel(); };
    let start = Instant::now();
    let (r, ()) = tokio::join!(jm.ensure(25, &none, &second), stop);
    assert_eq!(r.unwrap_err().code, "cancelled");
    assert!(start.elapsed() > Duration::from_millis(550), "only the first caller can cancel it");
    assert_eq!((site.hits("/github.com/j.zip"), names(&tmp.path().join("java"))), (1, vec![]));
}

// ---- Programs that run hidden. This same test program is the child. ----
fn me() -> PathBuf { std::env::current_exe().unwrap() }
fn child(name: &str) -> Vec<String> { ["--exact", name, "--ignored", "--nocapture"].map(str::to_owned).to_vec() }
#[test]
#[ignore = "started by hidden_run"]
fn child_talks() {
    let line = "ñ".repeat(100);
    for _ in 0..700 { println!("{line}"); }
    eprintln!("from err in {}", std::env::current_dir().unwrap().display());
    println!("stdin {}", std::io::stdin().lines().count());
    println!("the end");
    std::process::exit(3);
}
#[test]
#[ignore = "started by hidden_run"]
fn child_with_a_child() {
    let mut c = std::process::Command::new(me()).args(child("grandchild")).spawn().unwrap();
    c.wait().unwrap();
}
#[test]
#[ignore = "started by hidden_run"]
fn grandchild() {
    println!("grandchild ready");
    for i in 0..300 { std::fs::write("alive", i.to_string()).unwrap(); std::thread::sleep(Duration::from_millis(50)); }
}
#[tokio::test]
async fn hidden_run() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, go) = (std::fs::canonicalize(tmp.path()).unwrap(), CancellationToken::new());
    let r = run_hidden(&me(), &child("child_talks"), &dir, &go, Duration::from_secs(60)).await.unwrap();
    assert_eq!(r.code, 3);
    assert!(r.output.contains("from err in") && r.output.contains("stdin 0") && r.output.contains("the end"));
    assert_eq!(r.output.encode_utf16().count(), 60_000, "only the end is kept");

    // Neither the program nor what it started is alive after the time limit or a cancel.
    let still = || { let a = std::fs::read(dir.join("alive")).unwrap(); std::thread::sleep(Duration::from_millis(400)); a == std::fs::read(dir.join("alive")).unwrap() };
    let r = run_hidden(&me(), &child("child_with_a_child"), &dir, &go, Duration::from_secs(2)).await.unwrap();
    assert_eq!(r.code, -1);
    assert!(r.output.contains("grandchild ready"));
    assert!(still());
    let start = Instant::now();
    let stop = async { tokio::time::sleep(Duration::from_secs(2)).await; go.cancel(); };
    let (args, exe) = (child("child_with_a_child"), me());
    let (r, ()) = tokio::join!(run_hidden(&exe, &args, &dir, &go, Duration::from_secs(60)), stop);
    assert_eq!(r.unwrap_err().code, "cancelled");
    assert!(start.elapsed() < Duration::from_secs(5) && still());
    assert!(run_hidden(&dir.join("no-java"), &args, &dir, &CancellationToken::new(), Duration::from_secs(1)).await.is_err());
}

#[tokio::test]
async fn installers() {
    if !java().exists() || !fx().join("forge").exists() { eprintln!("SKIPPED: no real server files or Java"); return; }
    let m = mock().await;
    std::env::set_var("EGG_FAKE_FORGE", fx().join("forge"));
    let tmp = tempfile::tempdir().unwrap();
    let http = Http::new(tmp.path().join("cache"), USER_AGENT).unwrap().with_base(&m.base);
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let s = seen.clone();
    let p: OnProgress = Arc::new(move |p| s.lock().unwrap().push(format!("{} {}", p.stage, p.note.unwrap_or_default())));
    let (dir, go, java) = (tmp.path().join("new farm"), CancellationToken::new(), java());
    let ctx = |build: &'static str| InstallContext { http: &http, dir: &dir, mc: "26.3", build, java: &java, signal: &go, on_progress: &p };
    let launch = providers::install(&ctx("66.1.13"), ServerType::Forge).await.unwrap();
    let args = if cfg!(windows) { "win_args.txt" } else { "unix_args.txt" };
    assert_eq!(launch, LaunchSpec::Args { file: format!("libraries/net/minecraftforge/forge/26.3-66.1.13/{args}") });
    assert!(dir.join("forge-26.3-66.1.13-shim.jar").exists() && names(&dir).iter().all(|n| !n.contains("instalador")));
    let jar = "https://maven.minecraftforge.net/net/minecraftforge/forge/26.3-66.1.13/forge-26.3-66.1.13-installer.jar";
    assert_eq!((m.hits(jar).await, m.hits(&format!("{jar}.sha256")).await, m.hits(&format!("{jar}.sha1")).await), (1, 1, 1));
    let mut stages = seen.lock().unwrap().clone();
    stages.dedup();
    assert_eq!(stages, ["downloading Forge 66.1.13", "installerRunning "]);

    let e = providers::install(&ctx("1.2.3"), ServerType::Forge).await.unwrap_err();
    assert_eq!((e.code.as_str(), &e.params["version"]), ("versionGone", &json!("26.3 / 1.2.3")));
    // NeoForge runs the same stand-in, which leaves no NeoForge files: a good exit code is not enough.
    let e = providers::install(&ctx("26.3.0.76"), ServerType::Neoforge).await.unwrap_err();
    assert_eq!((e.code.as_str(), &e.params["build"]), ("installerFailed", &json!("26.3.0.76")));
    assert!(e.detail.contains("The server installed successfully"), "{}", e.detail);
    assert!(names(&dir).iter().all(|n| !n.contains("instalador")));
    // And good files are not enough with a bad exit code.
    std::env::set_var("EGG_FAKE_FORGE", fx().join("no-such-folder"));
    let e = providers::install(&ctx("66.1.13"), ServerType::Forge).await.unwrap_err();
    assert_eq!(e.code, "installerFailed");
    assert!(e.detail.contains("Exception") && e.detail.encode_utf16().count() <= 3000);
    m.control("state?corrupt=1").await;
    let e = providers::install(&ctx("66.1.13"), ServerType::Forge).await.unwrap_err();
    assert_eq!((e.code.as_str(), &e.params["file"]), ("badChecksum", &json!("instalador-temporal.jar")));
    let e = providers::install(&InstallContext { mc: "26.3", build: "26.3", ..ctx("") }, ServerType::Vanilla).await.unwrap_err();
    assert_eq!((e.code.as_str(), &e.params["file"]), ("badChecksum", &json!("server.jar")));
    assert!(names(&dir).iter().all(|n| !n.contains("parcial") && n != "server.jar"));
}

/// An installer is a program that this PC will run, so it needs its checksum.
#[tokio::test]
async fn safe_no_installer_without_its_checksum() {
    let jar = "/maven.neoforged.net/releases/net/neoforged/neoforge/26.3.0.1/neoforge-26.3.0.1-installer.jar";
    for bad in [503, 404, 200] {
        let site = Site::new(move |p| if p.ends_with(".jar") { ok("a program") } else if bad == 200 { ok("not a checksum") } else { status(bad) }).await;
        let tmp = tempfile::tempdir().unwrap();
        let http = Http::new(tmp.path().join("cache"), USER_AGENT).unwrap().with_base(&site.base);
        let (dir, go, p) = (tmp.path().join("s"), CancellationToken::new(), no_progress());
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = InstallContext { http: &http, dir: &dir, mc: "26.3", build: "26.3.0.1", java: Path::new("never"), signal: &go, on_progress: &p };
        assert!(providers::install(&ctx, ServerType::Neoforge).await.is_err());
        assert_eq!((site.hits(jar), names(&dir).len()), (0, 0));
    }
}
/// Fabric, piece by piece: each file with its checksum, and laid out so that its starter downloads nothing.
#[tokio::test]
async fn fabric_is_checked_whole() {
    const LOADER: &str = "/maven.fabricmc.net/net/fabricmc/fabric-loader/0.19.5/fabric-loader-0.19.5.jar";
    const NAMES: &str = "/maven.fabricmc.net/net/fabricmc/intermediary/1.16.5/intermediary-1.16.5.jar";
    const ASM: &str = "/maven.fabricmc.net/org/ow2/asm/asm/9.9/asm-9.9.jar";
    const GAME: &str = "/piston-data.mojang.com/s.jar";
    const STARTER: &str = "/maven.fabricmc.net/net/fabricmc/fabric-installer/1.1.1/fabric-installer-1.1.1-server.jar";
    let loader = zip(&[("META-INF/MANIFEST.MF", "Manifest-Version: 1.0\r\nMain-Class: net.fabricmc.loader.launch.server.FabricServerLauncher\r\n\r\n")]);
    let starter = zip(&[("META-INF/MANIFEST.MF", "Manifest-Version: 1.0\r\nMain-Class: net.fabricmc.installer.ServerLauncher\r\n\r\n")]);
    // Each one in turn is not what was promised, and at the end all are.
    for bad in [LOADER, NAMES, ASM, GAME, STARTER, "a path", "nothing"] {
        let (loader, starter) = (loader.clone(), starter.clone());
        let game = { use sha1::Digest; hex::encode(sha1::Sha1::digest(GAME)) };
        let site = Site::new(move |p| {
            let real = |p: &str| match p { LOADER => loader.clone(), STARTER => starter.clone(), p => p.as_bytes().to_vec() };
            if p == bad { return ok("another program"); }
            if let Some(of) = p.strip_suffix(".sha256") { return if [LOADER, NAMES, STARTER].contains(&of) { ok(sha256(&real(of))) } else { status(404) }; }
            match p {
                "/meta.fabricmc.net/v2/versions/installer" => reply(json!([{ "version": "1.1.1", "stable": true }])),
                "/meta.fabricmc.net/v2/versions/loader/1.16.5/0.19.5/server/json" => reply(json!({ "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotServer", "libraries": [
                    { "name": if bad == "a path" { "org.ow2.asm:..:9.9" } else { "org.ow2.asm:asm:9.9" }, "url": "https://maven.fabricmc.net/", "sha256": sha256(ASM.as_bytes()), "size": ASM.len() },
                    { "name": "net.fabricmc:intermediary:1.16.5", "url": "https://maven.fabricmc.net/" }, { "name": "net.fabricmc:fabric-loader:0.19.5", "url": "https://maven.fabricmc.net/" }] })),
                "/piston-meta.mojang.com/mc/game/version_manifest_v2.json" => reply(json!({ "versions": [{ "id": "1.16.5", "type": "release", "url": "https://piston-meta.mojang.com/v.json" }] })),
                "/piston-meta.mojang.com/v.json" => reply(json!({ "downloads": { "server": { "sha1": game, "size": GAME.len(), "url": "https://piston-data.mojang.com/s.jar" } } })),
                LOADER | NAMES | ASM | GAME | STARTER => ok(real(p)),
                _ => status(404),
            }
        }).await;
        let tmp = tempfile::tempdir().unwrap();
        let http = Http::new(tmp.path().join("cache"), USER_AGENT).unwrap().with_base(&site.base);
        let (dir, go, p) = (tmp.path().join("s"), CancellationToken::new(), no_progress());
        let r = providers::install(&InstallContext { http: &http, dir: &dir, mc: "1.16.5", build: "0.19.5", java: Path::new("never"), signal: &go, on_progress: &p }, ServerType::Fabric).await;
        if bad != "nothing" {
            assert_eq!(r.unwrap_err().code, if bad == "a path" { "unexpected" } else { "badChecksum" }, "{bad}");
            assert!(!dir.join("fabric-server-launch.jar").exists(), "{bad}");
            continue;
        }
        assert_eq!(r.unwrap(), LaunchSpec::Jar { file: "fabric-server-launch.jar".into() });
        assert_eq!(names(&dir.join(".fabric/server")), ["1.16.5-server.jar", "fabric-loader-server-0.19.5-minecraft-1.16.5.jar"]);
        let inside = |f: &str, n: &str| { let mut z = ::zip::ZipArchive::new(std::fs::File::open(dir.join(f)).unwrap()).unwrap(); let mut t = String::new(); std::io::Read::read_to_string(&mut z.by_name(n).unwrap(), &mut t).unwrap(); t };
        assert_eq!(inside("fabric-server-launch.jar", "install.properties"), "fabric-loader-version=0.19.5\ngame-version=1.16.5");
        assert!(inside("fabric-server-launch.jar", "META-INF/MANIFEST.MF").contains("ServerLauncher"));
        let launch = ".fabric/server/fabric-loader-server-0.19.5-minecraft-1.16.5.jar";
        assert_eq!(inside(launch, "fabric-server-launch.properties"), "launch.mainClass=net.fabricmc.loader.impl.launch.knot.KnotServer\n");
        let m = inside(launch, "META-INF/MANIFEST.MF");
        assert!(m.split("\r\n").all(|l| l.len() <= 70), "{m}");
        let m = m.replace("\r\n ", "");
        assert!(m.contains("Main-Class: net.fabricmc.loader.launch.server.FabricServerLauncher\r\n"));
        let paths: Vec<&str> = m.lines().find_map(|l| l.strip_prefix("Class-Path: ")).unwrap().split(' ').collect();
        assert_eq!(paths.len(), 3);
        for p in paths { assert!(dir.join(".fabric/server").join(p).is_file(), "{p}"); }
        if let Some(to) = std::env::var_os("EGG_TMP_OUT") { std::fs::rename(&dir, to).unwrap(); }
    }
}
#[tokio::test]
async fn purpur_is_checked_with_its_md5() {
    use sha2::Digest;
    for (sum, good) in [(hex::encode(md5::Md5::digest(b"a server")), true), ("0".repeat(32), false), (String::new(), false)] {
        let site = Site::new(move |p| if p.ends_with("/download") { ok("a server") } else { reply(json!({ "build": "7", "md5": sum })) }).await;
        let tmp = tempfile::tempdir().unwrap();
        let http = Http::new(tmp.path().join("cache"), USER_AGENT).unwrap().with_base(&site.base);
        let (dir, go, p) = (tmp.path().join("s"), CancellationToken::new(), no_progress());
        let r = providers::install(&InstallContext { http: &http, dir: &dir, mc: "26.3", build: "7", java: Path::new("never"), signal: &go, on_progress: &p }, ServerType::Purpur).await;
        assert_eq!((r.is_ok(), dir.join("server.jar").exists()), (good, good));
    }
}
