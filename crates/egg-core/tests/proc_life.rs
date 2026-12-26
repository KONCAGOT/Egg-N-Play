//! The life of a process, with this same test program playing the server. It runs on Linux and Windows without Java.
#![allow(clippy::unwrap_used)]
use egg_core::{jsstr::js_parse_float, native::{sample, spawn_free, Job}, process::{ExitInfo, ProcEvent, ProcEvents, ServerProcess, StartOptions}, types::{Level, ServerState, ServerType}};
use std::{io::{BufRead, Read, Write}, path::PathBuf, process::{Command, Stdio}, thread::sleep, time::{Duration, Instant}};

const MS: fn(u64) -> Duration = Duration::from_millis;

// ---- The programs. `play(name)` starts one of them. ----
fn play(name: &str) -> StartOptions { StartOptions { java: std::env::current_exe().unwrap(), args: ["--ignored", "--exact", "--nocapture", name].map(String::from).to_vec(), cwd: std::env::temp_dir() } }
fn say(s: &str) { println!("[10:00:00] [Server thread/INFO]: {s}"); }
/// Only another test may start these: with `--ignored` alone they would wait for ever.
fn played() -> bool { println!(); std::env::args().any(|a| a == "--exact") }
fn server(obeys: bool, late: bool) {
    if !played() { return; }
    say("Starting");
    eprintln!("\tat sin.Nivel\n[x/WARN]: ojo\n\tat otra.Linea");
    let ready = move || { say("<Pedro> Done (1.0s)! For help"); sleep(MS(400)); say("Done (3,219s)! For help, type \"help\""); say("Ana_1 joined the game"); say("<Luis> Beto joined the game"); };
    if !late { std::thread::spawn(ready); }
    println!("cwd {}", std::env::current_dir().unwrap().canonicalize().unwrap().display());
    for c in std::io::stdin().lock().lines().map_while(Result::ok) {
        say(&format!("cmd:{c}"));
        match c.as_str() {
            "forge tps" => say("System chat: Overall: Mean tick time: 0.2 ms. Mean TPS: 19,500"),
            "leave" => { say("Eva joined the game"); say("Ana_1 left the game"); }
            "boom" => std::process::exit(3),
            "stop" if late => { say("Done (9.0s)! For help"); std::process::exit(0) }
            "stop" if obeys => { say("Saving worlds"); print!("sin salto ñ"); std::io::stdout().flush().unwrap(); std::process::exit(0) }
            _ => {}
        }
    }
}
#[test] #[ignore = "a server for the tests"] fn play_ok() { server(true, false); }
#[test] #[ignore = "a server for the tests"] fn play_stuck() { server(false, false); }
#[test] #[ignore = "a server for the tests"] fn play_late() { server(true, true); }
#[test] #[ignore = "a server for the tests"] fn play_bad() { if played() { eprintln!("java.net.BindException: Address already in use"); std::process::exit(1); } }
#[test] #[ignore = "a server for the tests"] fn play_quits() { if played() { std::process::exit(0); } }
#[test] #[ignore = "a server for the tests"]
fn play_chatty() {
    if !played() { return; }
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for i in 0..100_000 { writeln!(out, "[10:00:00] [Worker-Main-3/WARN]: línea {i} con bastante texto para que se parezca a la de un mod que no para 日本語").unwrap(); }
    writeln!(out, "[10:00:00] [Server thread/INFO]: Done (1.0s)!").unwrap();
    drop(out);
    std::process::exit(0);
}

// ---- Tests ----
struct Server { p: ServerProcess, ev: ProcEvents, _job: Job }
async fn boot(name: &str) -> Server { let (p, ev) = ServerProcess::new(); let job = Job::new(); p.start(play(name), &job).await.unwrap(); Server { p, ev, _job: job } }
impl Server {
    /// Everything up to and including the event that `f` accepts.
    async fn until(&mut self, f: impl Fn(&ProcEvent) -> bool) -> Vec<ProcEvent> {
        let mut out = vec![];
        loop { let e = tokio::time::timeout(Duration::from_secs(60), self.ev.next()).await.expect("no event").unwrap(); let end = f(&e); out.push(e); if end { return out; } }
    }
    async fn state(&mut self, s: ServerState) -> Vec<ProcEvent> { self.until(|e| matches!(e, ProcEvent::State(x) if *x == s)).await }
    async fn exit(&mut self) -> (Vec<ProcEvent>, ExitInfo) { let mut v = self.until(|e| matches!(e, ProcEvent::Exit(_))).await; let Some(ProcEvent::Exit(i)) = v.pop() else { panic!() }; (v, i) }
    async fn line(&mut self, has: &str) { let t = has.to_owned(); self.until(|e| matches!(e, ProcEvent::Lines(l) if l.iter().any(|l| l.text.contains(&t)))).await; }
    fn has(&self, t: &str) -> bool { self.p.lines().iter().any(|l| l.text.contains(t)) }
}

#[tokio::test(flavor = "multi_thread")]
async fn ready_only_when_it_is_then_a_clean_stop() {
    let mut s = boot("play_ok").await;
    assert_eq!((s.p.state(), s.p.run(), s.p.running()), (ServerState::Starting, 1, true));
    assert!(s.p.started_at() > 1_700_000_000_000 && s.p.pid().is_some());
    assert!(s.p.start(play("play_ok"), &s._job).await.is_err(), "a second start is refused");
    let before = s.state(ServerState::Online).await;
    assert!(!before.iter().any(|e| matches!(e, ProcEvent::State(ServerState::Error))));
    assert!(s.has("<Pedro> Done"), "a chat message does not count as ready");
    let e = s.until(|e| matches!(e, ProcEvent::Players(_))).await;
    assert!(matches!(e.last(), Some(ProcEvent::Players(p)) if p == &["Ana_1"]));
    assert!(s.has(&format!("cwd {}", std::env::temp_dir().canonicalize().unwrap().display())), "Windows can write the same folder in a short and a long way");

    let level = |t: &str| s.p.lines().iter().find(|l| l.text.contains(t)).map(|l| l.level);
    assert_eq!((level("ojo"), level("otra.Linea")), (Some(Level::Warn), Some(Level::Warn)), "a line without a level keeps the one before");

    let tps = s.p.quiet_query("forge tps", |t| t.contains("TPS") || t.contains("cmd:forge"), |t| Some(js_parse_float(&t.split_once("Mean TPS: ")?.1.replace(',', "."))), MS(500)).await;
    assert_eq!(tps, Some(19.5));
    assert!(!s.p.lines().iter().any(|l| l.text.to_lowercase().contains("tps")), "the question and the answer stay hidden");
    assert_eq!(s.p.query_tps(ServerType::Vanilla).await, None);

    assert!(s.p.send("say hola\r\nstop") && !s.p.send(" \n ") && s.p.send("  ñandú 日本語 🥚 "));
    s.line("cmd:ñandú 日本語 🥚").await;
    assert!(s.has("cmd:say hola stop") && s.p.lines().iter().any(|l| l.text == "> say hola stop" && l.level == Level::Cmd));
    assert_eq!(s.p.state(), ServerState::Online, "a line break does not add a command");
    s.p.send("leave"); s.until(|e| matches!(e, ProcEvent::Players(p) if p == &["Eva"])).await;
    assert_eq!(s.p.players(), ["Eva"]);

    assert!(s.p.stop(Duration::from_secs(20)).await);
    assert_eq!((s.p.state(), s.p.running(), s.p.pid(), s.p.players().len()), (ServerState::Stopped, false, None, 0));
    let (v, i) = s.exit().await;
    assert_eq!((i.code, i.expected, i.was_ready, i.forced, i.run, i.last_lines.as_str()), (Some(0), true, true, false, 1, ""));
    assert!(matches!(v.first(), Some(ProcEvent::Lines(_) | ProcEvent::State(ServerState::Stopping))));
    assert!(matches!(&v[v.len() - 2..], [ProcEvent::Lines(l), ProcEvent::State(ServerState::Stopped)] if l.last().unwrap().text == "sin salto ñ"), "last lines, then the state, then the exit");
    assert!(!s.p.send("x") && s.p.stop(MS(1)).await);
    s.p.kill().await;

    let last = s.p.lines().last().unwrap().n;
    s.p.start(play("play_quits"), &s._job).await.unwrap();
    let (_, i) = s.exit().await;
    assert_eq!((i.code, i.expected, i.was_ready, i.run), (Some(0), false, false, 2), "closing before being ready is a failure");
    assert_eq!(s.p.state(), ServerState::Error);
    let lines = s.p.lines();
    assert!(lines[0].n == last + 1 && !s.has("Starting"), "the console starts again but the numbers go on");
}

#[tokio::test(flavor = "multi_thread")]
async fn failures_stuck_servers_and_forced_close() {
    let mut b = boot("play_bad").await;
    let (_, i) = b.exit().await;
    assert!(i.code == Some(1) && !i.expected && i.last_lines.contains("BindException"));

    let mut c = boot("play_ok").await; c.state(ServerState::Online).await;
    let gone = c.p.wait_for(|t| t.contains("nunca").then_some(()), Duration::from_secs(60));
    c.p.send("boom");
    assert_eq!(gone.await, None, "waiting ends with the server");
    let (v, i) = c.exit().await;
    assert_eq!((i.code, i.expected, i.was_ready), (Some(3), false, true));
    assert!(matches!(v.last(), Some(ProcEvent::State(ServerState::Error))));

    let mut s = boot("play_stuck").await; s.state(ServerState::Online).await;
    let heard = s.p.wait_for(|t| t.strip_prefix("[10:00:00] [Server thread/INFO]: cmd:eco ").map(str::to_owned), Duration::from_secs(20));
    s.p.send("eco 1"); s.p.send("eco 2");
    assert_eq!(heard.await.as_deref(), Some("1"));
    let t = Instant::now();
    assert_eq!(s.p.wait_for(|_| None::<()>, MS(150)).await, None);
    assert!(t.elapsed() >= MS(150));
    assert!(!s.p.stop(MS(300)).await);
    assert_eq!((s.p.state(), s.p.running()), (ServerState::Stopping, true), "it is never killed on its own");
    s.p.kill().await;
    assert_eq!(s.p.state(), ServerState::Stopped);
    let (_, i) = s.exit().await;
    assert_eq!((i.expected, i.forced), (true, true));

    let mut l = boot("play_late").await;
    l.line("Starting").await;
    assert!(l.p.stop(Duration::from_secs(20)).await);
    let (v, i) = l.exit().await;
    assert!(i.was_ready && i.expected && !v.iter().any(|e| matches!(e, ProcEvent::State(ServerState::Online))), "ready while closing is not online");

    let (p, mut ev) = ServerProcess::new();
    assert!(p.start(StartOptions { java: std::env::temp_dir().join("no-existe-java.exe"), ..play("") }, &Job::new()).await.is_err());
    assert_eq!((p.state(), p.running()), (ServerState::Error, false));
    let mut seen = vec![]; for _ in 0..3 { seen.push(ev.next().await.unwrap()); }
    assert!(matches!(&seen[..], [ProcEvent::State(ServerState::Starting), ProcEvent::State(ServerState::Error), ProcEvent::Exit(i)] if !i.expected && i.code.unwrap() < 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn lines_come_in_batches() {
    let mut s = boot("play_stuck").await; s.state(ServerState::Online).await;
    tokio::time::sleep(MS(300)).await;
    while tokio::time::timeout(MS(150), s.ev.next()).await.is_ok() {}
    let t = Instant::now();
    s.p.send("a"); tokio::time::sleep(MS(20)).await; s.p.send("b");
    let Some(ProcEvent::Lines(l)) = s.ev.next().await else { panic!() };
    assert!(t.elapsed() >= MS(75) && l.iter().filter(|l| l.level == Level::Cmd).count() == 2, "{:?} {l:?}", t.elapsed());
}

/// Nobody reads the events until the end: the worst case for memory.
#[tokio::test(flavor = "multi_thread")]
async fn a_chatty_server_does_not_grow_memory() {
    drop(boot("play_quits").await.exit().await);
    let before = sample(std::process::id()).unwrap().ram;
    let mut s = boot("play_chatty").await;
    let (t, mut top) = (Instant::now(), 0);
    while s.p.running() { tokio::time::sleep(MS(20)).await; top = top.max(sample(std::process::id()).unwrap().ram); }
    let grown = top.saturating_sub(before) >> 20;
    eprintln!("100,000 lines in {:?}, {grown} MB more", t.elapsed());
    let lines = s.p.lines();
    assert!(lines.len() == 4000 && lines[3999].n > 100_000, "{} {}", lines.len(), lines[3999].n);
    assert!(lines.windows(2).all(|w| w[1].n == w[0].n + 1));
    let (v, i) = s.exit().await;
    let sent: usize = v.iter().map(|e| if let ProcEvent::Lines(l) = e { l.len() } else { 0 }).sum();
    assert!(i.was_ready && i.expected && sent == 4000, "{sent}");
    // Other tests of this file share the process, so the limit leaves room for them.
    assert!(grown < 40, "{grown} MB");
}

// ---- What happens to the servers when the app dies ----
#[test] #[ignore = "a program for the tests"]
fn play_child() { if !played() { return; } let mut c = Command::new(std::env::current_exe().unwrap()).args(["--ignored", "--exact", "--nocapture", "play_grandchild"]).stdout(Stdio::null()).spawn().unwrap(); println!("PID {}\nPID {}", std::process::id(), c.id()); let _ = c.wait(); }
#[test] #[ignore = "a program for the tests"]
fn play_grandchild() { if played() { sleep(Duration::from_secs(120)); } }
#[test] #[ignore = "a program for the tests"] fn play_app_with_job() { app(true); }
#[test] #[ignore = "a program for the tests"] fn play_app_without_job() { app(false); }
/// Starts a server that starts another program, says their numbers, and waits to be killed.
fn app(with_job: bool) {
    if !played() { return; }
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        let (job, o) = (Job::new(), java_with_child().unwrap_or_else(|| play("play_child")));
        println!("PROGRAM {}", o.java.display());
        let mut c = tokio::process::Command::new(&o.java);
        c.args(&o.args).current_dir(&o.cwd).stdout(Stdio::inherit()).stderr(Stdio::inherit()).stdin(Stdio::null());
        let mut child = if with_job { assert!(job.ready()); job.spawn(&mut c) } else { spawn_free(&mut c) }.unwrap();
        let _ = child.wait().await;
    });
}
/// Real Java, when this PC has it. It runs a small program that starts another Java.
fn java_with_child() -> Option<StartOptions> {
    let java = PathBuf::from(if cfg!(windows) { r"Z:\home\claude\wn\jre\jdk-25.0.5.1+2-jre\bin\java.exe" } else { "/usr/lib/jvm/java-25-openjdk-amd64/bin/java" });
    let classes = PathBuf::from(if cfg!(windows) { r"Z:\tmp\proc-java" } else { "/tmp/proc-java" });
    (java.exists() && classes.join("Padre.class").exists()).then(|| StartOptions { args: ["-Xmx64M", "-cp", classes.to_str().unwrap(), "Padre", java.to_str().unwrap()].map(String::from).to_vec(), java, cwd: classes })
}
/// A process that ended but still has a number uses no memory.
fn alive(pid: u32) -> bool { sample(pid).is_some_and(|s| s.ram > 0) }
/// Kills the app at once, as a crash would, and says which of [server, its child] were alive 3 seconds later.
fn kill_the_app(program: &str) -> Vec<(u32, bool)> {
    let mut app = Command::new(std::env::current_exe().unwrap()).args(["--ignored", "--exact", "--nocapture", program]).stdout(Stdio::piped()).stdin(Stdio::null()).spawn().unwrap();
    let mut out = std::io::BufReader::new(app.stdout.take().unwrap());
    let mut pids = vec![];
    while pids.len() < 2 {
        let mut l = String::new();
        assert!(out.read_line(&mut l).unwrap() > 0);
        if l.starts_with("PROGRAM") { eprint!("{l}"); }
        if let Some(p) = l.trim().strip_prefix("PID ") { pids.push(p.parse().unwrap()); }
    }
    std::thread::spawn(move || { let _ = out.read_to_end(&mut vec![]); });
    sleep(MS(500));
    assert!(pids.iter().all(|p| alive(*p)), "both must be running before");
    app.kill().unwrap(); app.wait().unwrap();
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(3) && pids.iter().any(|p| alive(*p)) { sleep(MS(50)); }
    pids.into_iter().map(|p| (p, alive(p))).collect()
}
fn end(pid: u32) { let p = pid.to_string(); let _ = if cfg!(windows) { Command::new("taskkill").args(["/F", "/PID", &p]).output() } else { Command::new("kill").args(["-9", &p]).output() }; }

#[test]
fn servers_and_their_children_die_with_the_app() {
    let r = kill_the_app("play_app_with_job");
    let left: Vec<bool> = r.iter().map(|x| x.1).collect();
    r.iter().filter(|x| x.1).for_each(|x| end(x.0));
    if cfg!(windows) { assert_eq!(left, [false, false]); } else { assert!(!left[0], "Linux only protects the server itself"); }
}
/// The control: without the job both survive, so the test above proves something.
#[test]
fn without_the_job_they_would_survive() {
    let r = kill_the_app("play_app_without_job");
    r.iter().for_each(|x| end(x.0));
    assert_eq!(r.iter().map(|x| x.1).collect::<Vec<_>>(), [true, true]);
}
#[tokio::test(flavor = "multi_thread")]
async fn dropping_the_job_ends_everything_in_it() {
    let s = boot("play_child").await;
    let mut pids = vec![];
    while pids.len() < 2 { tokio::time::sleep(MS(30)).await; pids = s.p.lines().iter().filter_map(|l| l.text.strip_prefix("PID ")?.trim().parse::<u32>().ok()).collect(); }
    let Server { p, ev, _job } = s;
    drop(_job);
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(5) && (p.running() || pids.iter().any(|p| alive(*p))) { tokio::time::sleep(MS(30)).await; }
    assert!(!p.running() && !pids.iter().any(|p| alive(*p)));
    drop(ev);
}
