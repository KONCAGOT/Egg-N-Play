//! A farm in a temporary folder whose Java is `examples/fake_server.rs`, or a real one.
#![allow(dead_code, clippy::unwrap_used)]
use egg_core::{error::{AppError, Result}, fsutil::remove_tree, http::Http, java::JavaManager, manager::{Event, Manager, ManagerDeps, ServerView, SettingsPatch, TaskInfo, TaskState}, types::ServerState};
use serde_json::{json, Value};
use std::{fs, path::{Path, PathBuf}, sync::{Arc, Mutex}, time::Duration};
use tokio::sync::{mpsc, watch};

pub const MS: fn(u64) -> Duration = Duration::from_millis;
/// Cargo builds the examples together with the tests. With `--test <name>` alone it does not: add `--examples`.
pub fn example(name: &str) -> PathBuf {
    let p = std::env::current_exe().unwrap().parent().unwrap().parent().unwrap().join("examples").join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    assert!(p.exists(), "{} is missing: build with --examples", p.display());
    p
}

type Seen = Arc<Mutex<Vec<Event>>>;
pub struct Farm { pub m: Arc<Manager>, pub root: PathBuf, pub trashed: Arc<Mutex<Vec<String>>>, pub seen: Seen, pub news: watch::Sender<u64>, options: Options }
#[derive(Clone)]
pub struct Options { pub base: String, pub java: Option<PathBuf>, pub stop: Duration, pub stats: Duration, pub save: Duration, /** Time that the Recycle Bin takes. */ pub trash: Duration }
impl Default for Options { fn default() -> Self { Self { base: "http://127.0.0.1:9".into(), java: Some(example("fake_server")), stop: MS(20_000), stats: MS(100), save: MS(800), trash: MS(0) } } }

impl Farm {
    pub async fn open(root: &Path, options: Options) -> Self {
        let http = Arc::new(Http::new(root.join("cache"), "test").unwrap().with_base(&options.base));
        let java = Arc::new(match &options.java { Some(j) => JavaManager::with_override(root.join("java"), http.clone(), j), None => JavaManager::new(root.join("java"), http.clone()) });
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (trashed, seen, news) = (Arc::<Mutex<Vec<String>>>::default(), Seen::default(), watch::Sender::new(0));
        let (bin, wait) = (trashed.clone(), options.trash);
        let trash: egg_core::manager::TrashFn = Arc::new(move |p| { let bin = bin.clone(); Box::pin(async move { tokio::time::sleep(wait).await; bin.lock().unwrap().push(p.file_name().unwrap().to_string_lossy().into_owned()); remove_tree(&p).await }) });
        let m = Manager::open(ManagerDeps { root: root.into(), http, java, trash, stop_timeout: options.stop, stats_every: options.stats, save_timeout: options.save }, tx).await.unwrap();
        let (list, bell) = (seen.clone(), news.clone());
        tokio::spawn(async move { while let Some(e) = rx.recv().await { list.lock().unwrap().push(e); bell.send_modify(|n| *n += 1); } });
        Self { m, root: root.into(), trashed, seen, news, options }
    }
    /// Closes the farm and opens it again, as a new start of the app.
    pub async fn reopen(self) -> Self { let Self { m, root, options, .. } = self; m.dispose(); drop(m); Self::open(&root, options).await }
    pub async fn until<T>(&self, what: &str, mut f: impl FnMut(&[Event]) -> Option<T>) -> T {
        let mut news = self.news.subscribe();
        let wait = async { loop { news.borrow_and_update(); if let Some(v) = f(&self.seen.lock().unwrap()) { return v; } news.changed().await.unwrap(); } };
        tokio::time::timeout(Duration::from_secs(400), wait).await.unwrap_or_else(|_| panic!("timeout: {what}"))
    }
    pub async fn task_end(&self, id: &str) -> TaskInfo { self.until("the end of a task", |s| s.iter().find_map(|e| match e { Event::Task(t) if t.id == id && t.state != TaskState::Running => Some(t.clone()), _ => None })).await }
    /// What a task returns, or its error.
    pub async fn end(&self, id: Result<String>) -> Result<Value> { let t = self.task_end(&id?).await; t.error.map_or(Ok(t.result), Err) }
    pub async fn made(&self, id: Result<String>) -> String { self.end(id).await.unwrap().as_str().unwrap().into() }
    pub async fn view(&self, id: &str) -> ServerView { self.m.list().await.unwrap().into_iter().find(|v| v.id == id).unwrap() }
    pub async fn wait(&self, id: &str, s: ServerState) {
        for _ in 0..40_000 { if self.view(id).await.state == s { return; } tokio::time::sleep(MS(10)).await; }
        panic!("timeout waiting for {s:?}");
    }
    pub async fn online(&self, id: &str) { self.m.start(id).await.unwrap(); self.wait(id, ServerState::Online).await; }
    pub fn console(&self, id: &str) -> Vec<String> { self.m.console(id).unwrap().into_iter().map(|l| l.text).collect() }
    pub fn path(&self, id: &str, file: &str) -> PathBuf { self.m.dir_of(id).unwrap().join(file) }
    pub fn read(&self, id: &str, file: &str) -> String { let p = self.path(id, file); fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display())) }
    pub fn meta(&self, id: &str) -> Value { serde_json::from_str(&self.read(id, "granja.json")).unwrap() }
    pub fn notices(&self) -> Vec<String> { self.seen.lock().unwrap().iter().filter_map(|e| match e { Event::Notice { code, name } => Some(format!("{code} {name}")), _ => None }).collect() }
}
pub fn patch(v: Value) -> SettingsPatch { serde_json::from_value(v).unwrap() }
pub fn code<T: std::fmt::Debug>(r: Result<T>) -> String { r.map_or_else(|e: AppError| e.code, |v| panic!("no error: {v:?}")) }

pub fn write(root: &Path, files: &[(&str, &str)]) { for (n, t) in files { let p = root.join(n); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, t).unwrap(); } }
pub const KEYS: [&str; 15] = ["allow-flight", "difficulty", "gamemode", "hardcore", "level-name", "level-seed", "max-players", "motd", "online-mode", "server-ip", "server-port", "simulation-distance", "spawn-protection", "view-distance", "white-list"];
pub fn id_of(n: u8) -> String { format!("00000000-0000-4000-8000-0000000000{n:02}") }
/// Puts a finished server in the farm before it opens, as if an earlier version had made it. Returns its id.
pub fn place(root: &Path, n: u8, name: &str, port: u16, change: Value) -> String {
    let mut meta = json!({
        "schema": 1, "id": id_of(n), "name": name, "type": "vanilla", "mcVersion": "26.3", "build": "26.3", "launch": { "kind": "jar", "file": "server.jar" }, "javaMajor": 25, "ramMin": 512, "ramMax": 1024, "jvmArgs": "", "aikar": false, "autoRestart": false,
        "backup": { "enabled": false, "everyHours": 12, "keep": 5 }, "supportedKeys": KEYS, "pending": {}, "rules": {}, "firstPlayers": [], "crop": 0, "createdAt": format!("2026-01-0{n}T00:00:00.000Z"), "eulaAcceptedAt": "2026-01-01T00:00:00.000Z",
    });
    for (k, v) in change.as_object().unwrap() { meta[k] = v.clone(); }
    let dir = root.join("servidores").join(name);
    write(&dir, &[("granja.json", &serde_json::to_string_pretty(&meta).unwrap()), ("server.jar", "jar"), ("eula.txt", "eula=true\n"), ("server.properties", &format!("motd={name}\nserver-ip=127.0.0.1\nserver-port={port}\n")), ("world/level.dat", "mundo")]);
    id_of(n)
}
