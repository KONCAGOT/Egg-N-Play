//! Real Minecraft 26.3 servers. Skipped when their files or Java are not on this PC (EGG_FX, EGG_JAVA).
#![allow(clippy::unwrap_used)]
use egg_core::{native::{sample, CpuMeter, Job}, process::{ProcEvent, ServerProcess, StartOptions}, types::{ServerState, ServerType}};
use std::{fs, path::{Path, PathBuf}, time::{Duration, Instant}};

fn from_env(name: &str) -> Option<PathBuf> { let p = std::env::var_os(name).map(PathBuf::from).filter(|p| p.exists()); if p.is_none() { eprintln!("SKIPPED: {name} does not point to a file"); } p }
fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap().flatten() {
        let (n, t) = (e.file_name(), to.join(e.file_name()));
        if n == "world" || n == "logs" { continue; }
        if e.path().is_dir() { copy(&e.path(), &t); } else { fs::copy(e.path(), t).unwrap(); }
    }
}
async fn whole_life(folder: &str, launch: &[&str], kind: ServerType, port: u16) {
    let (Some(fx), Some(java)) = (from_env("EGG_FX"), from_env("EGG_JAVA")) else { return };
    let tmp = tempfile::tempdir().unwrap();
    // Java for Linux, not for Windows, fails to load Forge from a folder with accents.
    let dir = tmp.path().join(if cfg!(unix) && kind == ServerType::Forge { "Servidor de Forge" } else { "Servidor de Ñandú" });
    copy(&fx.join(folder), &dir);
    fs::write(dir.join("eula.txt"), "eula=true\n").unwrap();
    fs::write(dir.join("server.properties"), format!("server-port={port}\nserver-ip=127.0.0.1\nonline-mode=false\nview-distance=3\nsimulation-distance=3\nlevel-type=minecraft\\:flat\n")).unwrap();
    let mut args: Vec<String> = ["-Xms512M", "-Xmx1024M", "-Dfile.encoding=UTF-8", "-Dstdout.encoding=UTF-8", "-Dstderr.encoding=UTF-8"].map(String::from).to_vec();
    args.extend(launch.iter().map(|s| (*s).to_owned())); args.push("nogui".into());

    let (p, mut ev) = ServerProcess::new();
    let job = Job::new();
    let t = Instant::now();
    p.start(StartOptions { java, args, cwd: dir.clone() }, &job).await.unwrap();
    let mut cpu = CpuMeter::new();
    cpu.push(sample(p.pid().unwrap()).unwrap().cpu_ms);
    let online = tokio::time::timeout(Duration::from_secs(400), async { loop { match ev.next().await.unwrap() { ProcEvent::State(ServerState::Online) => return true, ProcEvent::Exit(i) => { eprintln!("{}", i.last_lines); return false; } _ => {} } } }).await;
    if online != Ok(true) { for l in p.lines().iter().rev().take(40).rev() { eprintln!("{}", l.text); } panic!("{online:?}"); }
    let s = sample(p.pid().unwrap()).unwrap();
    let share = cpu.push(s.cpu_ms);
    eprintln!("{folder}: online in {:?}, {} MB, {share:.0} % of the PC", t.elapsed(), s.ram >> 20);
    assert!(s.ram > 200 << 20 && s.ram < 3000 << 20 && share <= 100.0);
    // Wine answers with the CPU time of the program that asks, whatever process it asks about.
    assert!(share > 1.0 || Path::new(r"C:\windows\system32\winecfg.exe").exists());

    let text = "¡Hola, compañía! ñ 日本語 🥚";
    let heard = p.wait_for(move |l| (l.contains("[Server]") && l.contains(text)).then(|| l.to_owned()), Duration::from_secs(30));
    assert!(p.send(&format!("say {text}\nstop")));
    eprintln!("{}", heard.await.expect("the server must say the same text"));
    assert_eq!(p.state(), ServerState::Online);
    let tps = p.query_tps(kind).await;
    eprintln!("tps {tps:?}");
    if kind == ServerType::Forge { assert!(tps.unwrap() > 1.0 && !p.lines().iter().any(|l| l.text.contains("TPS"))); } else { assert_eq!(tps, None); }
    let t = Instant::now();
    assert!(p.stop(Duration::from_secs(90)).await);
    eprintln!("closed in {:?}", t.elapsed());
    let exit = loop { if let ProcEvent::Exit(i) = ev.next().await.unwrap() { break i; } };
    assert!(exit.code == Some(0) && exit.expected && exit.was_ready && !exit.forced, "{exit:?}");
    assert_eq!(p.state(), ServerState::Stopped);
    assert!(dir.join("world/level.dat").exists());
}
/// One after another: this PC may not have memory for both.
#[tokio::test(flavor = "multi_thread")]
async fn real_servers() {
    whole_life("vanilla", &["-jar", "server.jar"], ServerType::Vanilla, 25631).await;
    let forge = if cfg!(windows) { "@libraries/net/minecraftforge/forge/26.3-66.1.13/win_args.txt" } else { "@libraries/net/minecraftforge/forge/26.3-66.1.13/unix_args.txt" };
    whole_life("forge", &[forge], ServerType::Forge, 25632).await;
}
