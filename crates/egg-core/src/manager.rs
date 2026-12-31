//! Every server of the farm: what the page asks for ends here.
//!
//! How changes from several places at once stay in order:
//! - `Entry::st` is a short lock over what is in memory. It is never held while waiting, so `list()` always answers.
//! - `Entry::disk` is held by whoever changes `granja.json`, `server.properties` or the folder itself, from the read to the
//!   write. Waiting for it can take as long as a restore, so nothing that only looks may ask for it.
//! - `busy` marks the server for one task at a time. A second task fails at once.
//! - `Manager::names` is held from the check of a name or folder to its use.
//!
//! They are taken in this order: `disk`, `names`, `st`.
mod content;
mod install;
mod run;

use crate::{
    backups::recover_restores,
    error::{AppError, At, Result},
    fsutil::{atomic_write, blocking, read_json, read_names, remove_tree},
    http::Http,
    java::JavaManager,
    jsstr::{js_num_text, js_number, js_round, js_trim, json_number, locale_compare, to_fixed1, utf16_len, Lang},
    jvm::{aikar_flags, validate_jvm_args},
    log4shell,
    mcversion::{compare_versions, is_release},
    native::{self, CpuMeter, Job},
    ping::parse_address,
    ports::{binds_overlap, can_bind, lan_address, owns_address, suggest_port, Bind, DEFAULT_PORT},
    process::{ProcEvents, ServerProcess},
    properties::Properties,
    providers,
    settings::{from_file_value, prop_def, to_file_value, validate_prop, PROP_DEFS},
    types::{pretty, BuildInfo, CancellationToken, ConsoleLine, Finding, GameVersion, LiveStats, Meta, OnProgress, Progress, ServerState, ServerType},
};
use futures_util::{future::BoxFuture, FutureExt};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Map, Value};
use std::{
    fs, future::Future, panic::AssertUnwindSafe, path::{Path, PathBuf}, sync::{Arc, Mutex, MutexGuard, PoisonError, Weak}, time::{Duration, Instant},
};
use tokio::{runtime::Handle, sync::{mpsc, oneshot, watch}, time::{interval_at, MissedTickBehavior}};

pub use install::{FolderInfo, ImportRequest};
pub use content::{Found, Players};

/// Moves a file or folder to the Recycle Bin.
pub type TrashFn = Arc<dyn Fn(PathBuf) -> BoxFuture<'static, Result<()>> + Send + Sync>;
pub struct ManagerDeps { pub root: PathBuf, pub http: Arc<Http>, pub java: Arc<JavaManager>, pub trash: TrashFn, pub stop_timeout: Duration, pub stats_every: Duration, pub save_timeout: Duration }

#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)] // They are read one by one and never pile up.
pub enum Event {
    /// `None` when the list of servers is another one.
    Changed(Option<String>),
    Lines { id: String, lines: Vec<ConsoleLine> },
    Task(TaskInfo),
    Notice { code: &'static str, name: String },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskState { Running, Done, Failed, Cancelled }
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskInfo {
    pub id: String, pub kind: &'static str, pub name: String, pub server_id: Option<String>, pub progress: Progress, pub state: TaskState, pub cancellable: bool,
    #[serde(skip_serializing_if = "Value::is_null")] pub result: Value,
    #[serde(skip_serializing_if = "Option::is_none")] pub error: Option<AppError>,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DoorState { #[default] Closed, Opening, Open, Failed }
/// The port that the router opens for friends.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Door { pub state: DoorState, pub address: String, pub reason: Option<crate::upnp::Fail> }
/// What granja.json says goes out as it is, so a damaged file spoils one card and not the whole list.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerView {
    pub id: String, pub name: String, #[serde(rename = "type")] pub kind: Value, pub mc_version: Value, pub build: Value, pub crop: Value, pub dir: String,
    pub state: ServerState, pub busy: bool, pub restart_needed: bool, pub stats: LiveStats, pub max_players: Value, pub ram_min: Value, pub ram_max: Value, pub ip: String,
    /// The number in the file, whatever it is.
    #[serde(rename = "port")] pub written_port: Value,
    /// The same as a real port, or 0.
    #[serde(skip)] pub port: u16,
    pub lan: Option<String>, pub public_address: String, pub upnp: bool, pub door: Door, pub java_major: Value, pub error: Option<AppError>, pub findings: Vec<Finding>,
    /// Its maker never closed Log4Shell in it. This app does it when it starts.
    #[serde(rename = "oldLog", skip_serializing_if = "std::ops::Not::not")] pub old_log: bool,
    /// Anybody may come in, and nobody chose it.
    #[serde(rename = "whitelistLost", skip_serializing_if = "std::ops::Not::not")] pub whitelist_lost: bool,
}
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerSettings {
    pub name: String, pub ram_min: Value, pub ram_max: Value, pub jvm_args: Value, pub aikar: Value, pub auto_restart: Value, pub backup: Value, pub rules: Value, pub props: Map<String, Value>,
    pub supported: Vec<String>, pub pending_keys: Vec<String>, pub restart_needed: bool, pub rule_keys: Vec<&'static str>,
}
/// The page may have no number (an empty box). JavaScript kept it as NaN and JSON brings it as null: it must not pass as "no change".
fn number<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<f64, D::Error> { Ok(Option::deserialize(d)?.unwrap_or(f64::NAN)) }
fn some_number<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<f64>, D::Error> { number(d).map(Some) }
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateRequest {
    pub name: String, #[serde(rename = "type")] pub kind: ServerType, pub mc_version: String, pub build: String, #[serde(deserialize_with = "number")] pub ram_min: f64, #[serde(deserialize_with = "number")] pub ram_max: f64,
    #[serde(deserialize_with = "number")] pub port: f64, #[serde(default)] pub ip: String, #[serde(default)] pub props: Map<String, Value>, #[serde(default)] pub rules: Map<String, Value>, #[serde(default)] pub player: String, pub eula: bool,
}
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SettingsPatch {
    pub name: Option<String>, #[serde(deserialize_with = "some_number")] pub ram_min: Option<f64>, #[serde(deserialize_with = "some_number")] pub ram_max: Option<f64>, pub jvm_args: Option<String>, pub aikar: Option<bool>, pub auto_restart: Option<bool>,
    pub backup: Option<Map<String, Value>>, pub rules: Option<Map<String, Value>>, pub props: Option<Map<String, Value>>, pub public_address: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Memory { pub total: u64, pub free: u64, pub assigned: u64, pub running: Vec<String> }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PortStatus { Ok, InUse, NotMine, OtherServer }
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PortCheck { pub status: PortStatus, #[serde(skip_serializing_if = "Option::is_none")] pub name: Option<String> }

const META: &str = "granja.json";
/// `pvp` and command blocks moved from server.properties to game rules in this version.
const RULES_SINCE: &str = "1.21.9";
const PROGRESS_EVERY: Duration = Duration::from_millis(120);
const SCHEDULE_EVERY: Duration = Duration::from_secs(60);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(PoisonError::into_inner) }
fn text(m: &Map<String, Value>, k: &str) -> String { m.get(k).and_then(Value::as_str).unwrap_or("").into() }
fn field(m: &Meta, k: &str) -> Value { m.0.get(k).cloned().unwrap_or(Value::Null) }
fn object(m: &Meta, k: &str) -> Map<String, Value> { m.0.get(k).and_then(Value::as_object).cloned().unwrap_or_default() }
fn texts(m: &Meta, k: &str) -> Vec<String> { m.0.get(k).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(String::from).collect() }
/// Address and port of a set of properties. The port is whatever JavaScript would read there.
fn bind_of(p: &Map<String, Value>) -> (String, f64) { (text(p, "server-ip"), p.get("server-port").and_then(Value::as_str).map_or(f64::from(DEFAULT_PORT), js_number)) }
async fn bind_at(ip: &str, port: f64) -> Result<Bind> {
    if port.fract() != 0.0 || !(0.0..=65535.0).contains(&port) { return Err(AppError::unexpected(format!("options.port should be >= 0 and < 65536. Received type number ({}).", js_num_text(port)))); }
    Ok(can_bind(ip, port as u16).await)
}
/// What must be the same for a running server not to need a restart.
fn fingerprint(m: &Meta) -> Vec<Value> { ["ramMin", "ramMax", "jvmArgs", "aikar", "launch"].map(|k| field(m, k)).into() }
/// Version 1.0.0 forgot what was chosen for servers from 1.7.10 to 1.13, the whitelist too, and left this list empty.
/// True until somebody decides about the whitelist.
fn settings_lost(m: &Meta) -> bool { m.0.get("settingsLost").and_then(Value::as_bool).unwrap_or_else(|| texts(m, "supportedKeys").is_empty()) }
/// Which of the two moved settings this version keeps as game rules.
fn rule_keys(m: &Meta) -> Vec<&'static str> {
    let mc = m.str("mcVersion");
    if !is_release(mc) || compare_versions(mc, RULES_SINCE).is_lt() { return vec![]; }
    let have = texts(m, "supportedKeys");
    [("pvp", "pvp"), ("enable-command-block", "commandBlocks")].into_iter().filter(|(key, _)| !have.iter().any(|h| h == key)).map(|(_, rule)| rule).collect()
}

/// What is in memory about one server.
struct State {
    meta: Meta, stats: LiveStats, cpu: CpuMeter, busy: Option<&'static str>, crashes: Vec<u64>, launched: Option<Vec<Value>>, launched_at: Option<(String, f64)>, error: Option<AppError>, findings: Vec<Finding>,
    tps_misses: u32, last_tps: u64,
    /// Number of the automatic restart that is waiting, if any.
    restart: Option<u64>, restarts: u64,
    /// How many times it was asked to start and to stop, so that what was decided before does not act after.
    starts: u64, stops: u64,
    /// The close of the present start already left its own error.
    diagnosed: bool,
    /// On its way to the Recycle Bin, or already there.
    leaving: bool, gone: bool,
    door: Door, door_job: CancellationToken,
}
struct Entry { /** One job at a time speaks with the router about this server. */ door_turn: tokio::sync::Mutex<()>, id: String, dir: PathBuf, proc: ServerProcess, st: Mutex<State>, disk: tokio::sync::Mutex<()>, /** The last run whose end is already in `st`. */ ended: watch::Sender<u64> }
type Disk<'a> = tokio::sync::MutexGuard<'a, ()>;
impl Entry {
    fn st(&self) -> MutexGuard<'_, State> { lock(&self.st) }
    fn name(&self) -> String { self.st().meta.str("name").into() }
    fn meta(&self) -> Meta { self.st().meta.clone() }
    /// The right to change the files. It fails if the server was deleted while waiting, because a write would bring its folder back.
    async fn disk(&self) -> Result<Disk<'_>> {
        let d = self.disk.lock().await;
        if self.st().gone { return Err(AppError::new("serverGone")); }
        Ok(d)
    }
    /// Changes granja.json. What is in memory changes only when the file is written.
    async fn edit(&self, _: &Disk<'_>, change: impl FnOnce(&mut Meta)) -> Result<()> {
        let mut m = self.meta();
        change(&mut m);
        atomic_write(&self.dir.join(META), pretty(&m.0)).await?;
        self.st().meta = m;
        Ok(())
    }
    fn props_file(&self) -> PathBuf { self.dir.join("server.properties") }
    /// A missing file counts as empty.
    fn props_now(&self) -> Properties { Properties::parse(&fs::read(self.props_file()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()) }
    async fn props(self: &Arc<Self>) -> Result<Properties> { let e = self.clone(); blocking(move || Ok(e.props_now())).await }
    /// File values plus the changes that wait for the next start.
    fn effective_now(&self) -> Map<String, Value> { let mut p = self.props_now().to_object(); p.extend(object(&self.st().meta, "pending")); p }
    async fn effective(self: &Arc<Self>) -> Result<Map<String, Value>> { let e = self.clone(); blocking(move || Ok(e.effective_now())).await }
    fn restart_needed(&self, st: &State) -> bool { self.proc.running() && (!object(&st.meta, "pending").is_empty() || st.launched.as_ref().is_some_and(|l| *l != fingerprint(&st.meta))) }
    fn stopped(&self, st: &State) -> Result<()> { if self.proc.running() { Err(AppError::new("stopFirst").with("name", st.meta.str("name"))) } else { Ok(()) } }
    fn must_be_stopped(&self) -> Result<()> { self.stopped(&self.st()) }
    fn view(&self) -> (String, ServerView) {
        let p = self.effective_now();
        let (ip, port) = bind_of(&p);
        let st = self.st();
        let m = &st.meta;
        (m.str("createdAt").into(), ServerView {
            id: self.id.clone(), name: m.str("name").into(), kind: field(m, "type"), mc_version: field(m, "mcVersion"), build: field(m, "build"), crop: field(m, "crop"), dir: self.dir.to_string_lossy().into_owned(),
            state: self.proc.state(), busy: st.busy.is_some(), restart_needed: self.restart_needed(&st), stats: st.stats.clone(), max_players: json_number(p.get("max-players").and_then(Value::as_str).map_or(20.0, js_number)),
            ram_min: field(m, "ramMin"), ram_max: field(m, "ramMax"), lan: lan_address(&ip, port), ip, written_port: json_number(port), port: if port.fract() == 0.0 { port as u16 } else { 0 },
            public_address: m.str("publicAddress").into(), upnp: m.flag("upnp"), door: st.door.clone(), java_major: field(m, "javaMajor"), error: st.error.clone(), findings: st.findings.clone(), old_log: m.typed::<ServerType>("type").is_ok_and(|k| !log4shell::fixed_by_its_maker(k, m.str("mcVersion"), m.str("build"))),
            whitelist_lost: settings_lost(m) && p.get("white-list").and_then(Value::as_str) != Some("true"),
        })
    }
}

struct Task { cancel: CancellationToken, live: Mutex<(TaskInfo, Instant)> }
impl Task {
    fn info(&self) -> TaskInfo { lock(&self.live).0.clone() }
    /// The event leaves under the lock, so the last one is really the last.
    fn update(&self, events: &mpsc::UnboundedSender<Event>, change: impl FnOnce(&mut TaskInfo) -> bool) {
        let mut l = lock(&self.live);
        let now = Instant::now();
        if change(&mut l.0) || now - l.1 > PROGRESS_EVERY { l.1 = now; let _ = events.send(Event::Task(l.0.clone())); }
    }
}
type Done = oneshot::Receiver<Result<Value>>;
/// The end of a task that somebody waits for.
async fn ended(done: Done) -> Result<Value> { done.await.unwrap_or_else(|_| Err(AppError::unexpected("the task was left"))) }

pub struct Manager {
    d: ManagerDeps, events: mpsc::UnboundedSender<Event>, rt: Handle,
    /// Ends every server if the app dies.
    job: Job,
    entries: Mutex<Vec<Arc<Entry>>>, tasks: Mutex<Vec<Arc<Task>>>, names: tokio::sync::Mutex<()>, launching: Mutex<()>, doors: tokio_util::task::TaskTracker, closed: CancellationToken,
    servers_dir: PathBuf, backups_dir: PathBuf, temp_dir: PathBuf,
}

impl Manager {
    pub async fn open(d: ManagerDeps, events: mpsc::UnboundedSender<Event>) -> Result<Arc<Self>> {
        let [servers_dir, backups_dir, temp_dir] = ["servidores", "respaldos", "temporal"].map(|n| d.root.join(n));
        for dir in [&servers_dir, &backups_dir, &temp_dir] { tokio::fs::create_dir_all(dir).await.at(dir)?; }
        // Leftovers of an installation that was interrupted.
        for (n, _) in read_names(&temp_dir).at(&temp_dir)? { let _ = remove_tree(&temp_dir.join(n)).await; }
        // One server that cannot be put in order now must not keep the others closed. The next start tries again.
        let _ = recover_restores(&servers_dir).await;
        let (stats_every, names) = (d.stats_every, read_names(&servers_dir).at(&servers_dir)?);
        let me = Arc::new(Self { d, events, rt: Handle::current(), job: Job::new(), entries: Mutex::default(), tasks: Mutex::default(), names: tokio::sync::Mutex::default(), launching: Mutex::default(), doors: tokio_util::task::TaskTracker::new(), closed: CancellationToken::new(), servers_dir, backups_dir, temp_dir });
        for (n, _) in names { if !n.ends_with(".anterior") && !n.ends_with(".restaurando") { me.load(me.servers_dir.join(n)).await; } }
        me.close_left_doors();
        me.every(stats_every, |me| async move { me.tick().await });
        // A long backup must not delay those of the other servers, so each minute has its own round.
        me.every(SCHEDULE_EVERY, |me| async move { let rt = me.rt.clone(); rt.spawn(async move { me.run_schedule().await }); });
        Ok(me)
    }
    pub fn dispose(&self) { self.closed.cancel(); for e in self.all() { e.st().restart = None; } }
    fn every<F: Future<Output = ()> + Send>(self: &Arc<Self>, period: Duration, run: impl Fn(Arc<Self>) -> F + Send + Sync + 'static) {
        let (me, closed) = (Arc::downgrade(self), self.closed.clone());
        self.rt.spawn(async move {
            let mut clock = interval_at(tokio::time::Instant::now() + period, period);
            clock.set_missed_tick_behavior(MissedTickBehavior::Delay);
            while closed.run_until_cancelled(clock.tick()).await.is_some() { let Some(me) = Weak::upgrade(&me) else { return }; run(me).await; }
        });
    }
    async fn load(self: &Arc<Self>, dir: PathBuf) {
        let Some(Value::Object(m)) = read_json(&dir.join(META)).await else { return };
        let usable = !text(&m, "id").is_empty() && m.get("launch").is_some_and(|l| !l.is_null());
        if usable && self.entry(&text(&m, "id")).is_err() { self.register(Meta(m), dir); }
    }
    fn register(self: &Arc<Self>, meta: Meta, dir: PathBuf) {
        let (proc, events) = ServerProcess::new();
        let st = State { meta, stats: LiveStats::default(), cpu: CpuMeter::new(), busy: None, crashes: vec![], launched: None, launched_at: None, error: None, findings: vec![], tps_misses: 0, last_tps: 0, restart: None, restarts: 0, starts: 0, stops: 0, diagnosed: false, leaving: false, gone: false, door: Door::default(), door_job: CancellationToken::new() };
        let e = Arc::new(Entry { door_turn: tokio::sync::Mutex::default(), id: st.meta.str("id").into(), dir, proc, st: Mutex::new(st), disk: tokio::sync::Mutex::default(), ended: watch::Sender::new(0) });
        self.listen(&e, events);
        lock(&self.entries).push(e);
    }
    /// The reader must not keep the server or the manager alive.
    fn listen(self: &Arc<Self>, e: &Arc<Entry>, mut events: ProcEvents) {
        let (me, e) = (Arc::downgrade(self), Arc::downgrade(e));
        self.rt.spawn(async move { while let Some(x) = events.next().await { let (Some(me), Some(e)) = (me.upgrade(), e.upgrade()) else { return }; me.on_event(&e, x); } });
    }
    fn all(&self) -> Vec<Arc<Entry>> { lock(&self.entries).clone() }
    fn entry(&self, id: &str) -> Result<Arc<Entry>> { lock(&self.entries).iter().find(|e| e.id == id).cloned().ok_or_else(|| AppError::new("serverGone")) }
    fn emit(&self, e: Event) { let _ = self.events.send(e); }
    fn changed(&self, id: &str) { self.emit(Event::Changed(Some(id.into()))); }
    fn backup_dir(&self, e: &Entry) -> PathBuf { self.backups_dir.join(&e.id) }

    // ---- Views ----
    pub async fn list(&self) -> Result<Vec<ServerView>> {
        let all = self.all();
        blocking(move || {
            let mut v: Vec<_> = all.iter().map(|e| e.view()).collect();
            v.sort_by(|a, b| locale_compare(&a.0, &b.0, Lang::En, false));
            Ok(v.into_iter().map(|x| x.1).collect())
        }).await
    }
    pub async fn settings(&self, id: &str) -> Result<ServerSettings> {
        let e = self.entry(id)?;
        let mut props = e.effective().await?;
        for d in &PROP_DEFS { if let Some(v) = props.get_mut(d.key) { let shown = from_file_value(d, v.as_str().unwrap_or("")); *v = shown.into(); } }
        let st = e.st();
        let m = &st.meta;
        Ok(ServerSettings {
            name: m.str("name").into(), ram_min: field(m, "ramMin"), ram_max: field(m, "ramMax"), jvm_args: field(m, "jvmArgs"), aikar: field(m, "aikar"), auto_restart: field(m, "autoRestart"), backup: field(m, "backup"), rules: field(m, "rules"), props,
            supported: texts(m, "supportedKeys"), pending_keys: object(m, "pending").into_iter().map(|x| x.0).collect(), restart_needed: e.restart_needed(&st), rule_keys: rule_keys(m),
        })
    }
    pub fn console(&self, id: &str) -> Result<Vec<ConsoleLine>> { Ok(self.entry(id)?.proc.lines()) }
    pub fn memory(&self) -> Memory {
        let running: Vec<_> = self.all().into_iter().filter(|e| e.proc.running()).collect();
        let m = native::memory();
        Memory { total: m.total, free: m.free, assigned: running.iter().map(|e| (e.st().meta.num("ramMax") * 1_048_576.0) as u64).sum(), running: running.iter().map(|e| e.id.clone()).collect() }
    }
    pub fn flags(&self, ram_max: f64) -> String { aikar_flags(ram_max).join(" ") }
    pub fn dir_of(&self, id: &str) -> Result<PathBuf> { Ok(self.entry(id)?.dir.clone()) }
    pub fn backup_folder(&self, id: &str) -> Result<PathBuf> { Ok(self.backup_dir(&*self.entry(id)?)) }
    pub fn java_path(&self, id: &str) -> Result<Option<PathBuf>> { Ok(self.d.java.find(self.entry(id)?.st().meta.num("javaMajor") as u32)) }
    pub fn any_busy(&self) -> bool { !lock(&self.tasks).is_empty() }

    // ---- Versions and ports ----
    pub async fn versions(&self, kind: ServerType, snapshots: bool) -> Result<Vec<GameVersion>> { providers::versions(&self.d.http, kind, snapshots).await }
    pub async fn builds(&self, kind: ServerType, mc: &str) -> Result<Vec<BuildInfo>> { providers::builds(&self.d.http, kind, mc).await }
    pub fn offline(&self) -> bool { self.d.http.offline() }
    pub async fn next_port(&self) -> Result<u16> {
        let all = self.all();
        let taken: Vec<f64> = blocking(move || Ok(all.iter().map(|e| bind_of(&e.effective_now()).1).collect())).await?;
        Ok(suggest_port(&taken, DEFAULT_PORT).await)
    }
    /// Checks a server's address against the other servers and against other programs.
    pub async fn check_port(&self, id: Option<&str>, ip: &str, port: f64) -> Result<PortCheck> {
        let only = |status| Ok(PortCheck { status, name: None });
        if !owns_address(ip) { return only(PortStatus::NotMine); }
        let (own, others): (Vec<_>, Vec<_>) = self.all().into_iter().partition(|e| Some(e.id.as_str()) == id);
        for e in others {
            let (other_ip, other) = bind_of(&e.effective().await?);
            if binds_overlap((ip, port), (&other_ip, other)) { return Ok(PortCheck { status: PortStatus::OtherServer, name: Some(e.name()) }); }
        }
        if own.first().is_some_and(|e| e.proc.running() && e.st().launched_at.as_ref().is_some_and(|l| binds_overlap((&l.0, l.1), (ip, port)))) { return only(PortStatus::Ok); }
        only(match bind_at(ip, port).await? { Bind::Ok => PortStatus::Ok, Bind::InUse => PortStatus::InUse, Bind::NotMine => PortStatus::NotMine })
    }

    // ---- Tasks ----
    /// Takes the server for one task. Returns its name.
    fn claim(&self, e: &Entry, kind: &'static str, stopped: bool) -> Result<String> {
        let mut st = e.st();
        if stopped { e.stopped(&st)?; }
        let name: String = st.meta.str("name").into();
        if st.gone { return Err(AppError::new("serverGone")); }
        if st.busy.is_some() || st.leaving { return Err(AppError::new("busy").with("name", name)); }
        st.busy = Some(kind);
        Ok(name)
    }
    /// Runs a task to its end, whether or not somebody waits for it. The server, if any, must be already claimed.
    fn run_task<F, Fut>(self: &Arc<Self>, kind: &'static str, name: String, e: Option<Arc<Entry>>, cancellable: bool, job: F) -> (String, Done)
    where F: FnOnce(Arc<Self>, OnProgress, CancellationToken) -> Fut + Send + 'static, Fut: Future<Output = Result<Value>> + Send + 'static {
        let (id, cancel, server_id) = (uuid::Uuid::new_v4().to_string(), CancellationToken::new(), e.as_ref().map(|e| e.id.clone()));
        let info = TaskInfo { id: id.clone(), kind, name, server_id: server_id.clone(), progress: Progress::stage("preparing"), state: TaskState::Running, cancellable, result: Value::Null, error: None };
        let task = Arc::new(Task { cancel: cancel.clone(), live: Mutex::new((info, Instant::now())) });
        lock(&self.tasks).push(task.clone());
        task.update(&self.events, |_| true);
        if let Some(id) = &server_id { self.changed(id); }
        let (tx, done) = oneshot::channel();
        let me = self.clone();
        self.rt.spawn(async move {
            let (t, events) = (task.clone(), me.events.clone());
            let on_progress: OnProgress = Arc::new(move |p| t.update(&events, |i| { let new_stage = p.stage != i.progress.stage; i.progress = p; new_stage }));
            let (m, c) = (me.clone(), cancel.clone());
            // Even a mistake in the job must not leave the server busy for ever.
            let r = AssertUnwindSafe(async move { job(m, on_progress, c).await }).catch_unwind().await.unwrap_or_else(|_| Err(AppError::unexpected(format!("{kind} stopped"))));
            if let Some(e) = &e { e.st().busy = None; }
            task.update(&me.events, |i| {
                match &r { Ok(v) => { i.state = TaskState::Done; i.result = v.clone(); } Err(x) => { i.state = if cancel.is_cancelled() { TaskState::Cancelled } else { TaskState::Failed }; i.error = Some(x.clone()); } }
                true
            });
            lock(&me.tasks).retain(|t| !Arc::ptr_eq(t, &task));
            me.emit(Event::Changed(server_id));
            let _ = tx.send(r);
        });
        (id, done)
    }
    /// A task on one server. Returns its id at once.
    fn on_server<F, Fut>(self: &Arc<Self>, kind: &'static str, id: &str, stopped: bool, cancellable: bool, job: F) -> Result<String>
    where F: FnOnce(Arc<Self>, Arc<Entry>, OnProgress, CancellationToken) -> Fut + Send + 'static, Fut: Future<Output = Result<Value>> + Send + 'static {
        let e = self.entry(id)?;
        let name = self.claim(&e, kind, stopped)?;
        Ok(self.run_task(kind, name, Some(e.clone()), cancellable, move |me, p, c| job(me, e, p, c)).0)
    }
    pub fn cancel_task(&self, id: &str) { let t = lock(&self.tasks).iter().find(|t| t.info().id == id).cloned(); if let Some(t) = t { t.cancel.cancel(); } }
    pub fn active_tasks(&self) -> Vec<TaskInfo> { lock(&self.tasks).iter().map(|t| t.info()).collect() }

    // ---- Settings ----
    fn check_ram(min: f64, max: f64) -> Result<()> {
        let whole = |x: f64| x.is_finite() && x.fract() == 0.0;
        if !whole(min) || !whole(max) || min < 256.0 || max < 512.0 || min > max { return Err(AppError::new("ramRange").with("min", json_number(min)).with("max", json_number(max))); }
        let total = native::memory().total as f64;
        if max * 1_048_576.0 > total { return Err(AppError::new("ramTooMuch").with("max", to_fixed1(max / 1024.0)).with("total", to_fixed1(total / 1_073_741_824.0))); }
        Ok(())
    }
    /// The name as it will be stored.
    fn check_name(&self, name: &str, except: Option<&str>) -> Result<String> {
        let n = js_trim(name);
        if n.is_empty() || utf16_len(n) > 48 { return Err(AppError::new("badName")); }
        if self.all().iter().any(|e| Some(e.id.as_str()) != except && e.name().to_lowercase() == n.to_lowercase()) { return Err(AppError::new("nameTaken").with("name", n)); }
        Ok(n.into())
    }
    pub async fn update_settings(&self, id: &str, patch: SettingsPatch) -> Result<()> {
        let e = self.entry(id)?;
        let disk = e.disk().await?;
        // Two servers must not get the same name at the same time.
        let _names = if patch.name.is_some() { Some(self.names.lock().await) } else { None };
        let mut m = e.meta();
        if let Some(n) = &patch.name { m.set("name", self.check_name(n, Some(id))?); }
        if patch.ram_min.is_some() || patch.ram_max.is_some() {
            let (min, max) = (patch.ram_min.unwrap_or(m.num("ramMin")), patch.ram_max.unwrap_or(m.num("ramMax")));
            Self::check_ram(min, max)?;
            m.set("ramMin", json_number(min)); m.set("ramMax", json_number(max));
        }
        if let Some(a) = &patch.jvm_args { validate_jvm_args(a)?; m.set("jvmArgs", js_trim(a)); }
        if let Some(x) = patch.aikar { m.set("aikar", x); }
        if let Some(x) = patch.auto_restart { m.set("autoRestart", x); }
        if let Some(b) = &patch.backup {
            let within = |k: &str, usual: f64, most: f64| { let n = js_round(b.get(k).and_then(Value::as_f64).unwrap_or(f64::NAN)); json_number((if n.is_nan() || n == 0.0 { usual } else { n }).clamp(1.0, most)) };
            m.set("backup", json!({ "enabled": b.get("enabled").and_then(Value::as_bool).unwrap_or(false), "everyHours": within("everyHours", 12.0, 168.0), "keep": within("keep", 5.0, 50.0) }));
        }
        if let Some(x) = &patch.public_address {
            if js_trim(x).is_empty() { m.unset("publicAddress"); } else { let a = parse_address(x)?; m.set("publicAddress", a.port.map_or_else(|| a.host.clone(), |p| format!("{}:{p}", a.host))); }
        }
        if let Some(r) = &patch.rules { let mut all = object(&m, "rules"); all.extend(r.clone()); m.set("rules", all); }
        if let Some(props) = &patch.props {
            let (mut file, supported, mut new) = (e.props().await?, texts(&m, "supportedKeys"), vec![]);
            for (k, v) in props {
                let (def, v) = (prop_def(k), v.as_str().ok_or_else(|| AppError::unexpected(format!("{k} is not a text")))?);
                // Every version has a whitelist, so it can be closed before the rest is known again.
                let known = supported.contains(k) || (supported.is_empty() && k == "white-list");
                if def.is_some() && !known { return Err(AppError::new("unsupportedKey").with("key", k.as_str()).with("version", m.str("mcVersion"))); }
                validate_prop(k, v)?;
                new.push((k, def.map_or_else(|| v.into(), |d| to_file_value(d, v, file.get(k)))));
            }
            let (before, mut pending) = (object(&m, "pending"), object(&m, "pending"));
            if e.proc.running() {
                // The server rewrites this file from memory while it runs, so changes wait in our own file.
                for (k, v) in new { if file.get(k) == Some(&v) { pending.shift_remove(k); } else { pending.insert(k.clone(), v.into()); } }
            } else {
                // A change that was still waiting is older than this one.
                for (k, v) in new { file.set(k, &v); pending.shift_remove(k); }
                atomic_write(&e.props_file(), file.to_string()).await?;
            }
            if pending != before { m.set("pending", pending); }
            if props.contains_key("white-list") && settings_lost(&m) { m.set("settingsLost", false); }
        }
        e.edit(&disk, |old| *old = m).await?;
        if patch.rules.is_some() && e.proc.state() == ServerState::Online { Self::send_rules(&e); }
        self.changed(id);
        Ok(())
    }
    /// The person knows that anybody can come in, and wants it so.
    pub async fn leave_open(&self, id: &str) -> Result<()> {
        let e = self.entry(id)?;
        { let disk = e.disk().await?; if settings_lost(&e.meta()) { e.edit(&disk, |m| m.set("settingsLost", false)).await?; } }
        self.changed(id);
        Ok(())
    }
    pub async fn raw_props(&self, id: &str) -> Result<String> {
        let e = self.entry(id)?;
        let mut p = e.props().await?;
        for (k, v) in object(&e.st().meta, "pending") { p.set(&k, v.as_str().unwrap_or("")); }
        Ok(p.to_string())
    }
    pub async fn save_raw_props(&self, id: &str, new: &str) -> Result<()> {
        let e = self.entry(id)?;
        let disk = e.disk().await?;
        e.must_be_stopped()?;
        let (p, known, m) = (Properties::parse(new), e.props().await?, e.meta());
        let supported = texts(&m, "supportedKeys");
        for d in &PROP_DEFS {
            let Some(v) = p.get(d.key) else { continue };
            if !supported.iter().any(|k| k == d.key) && known.get(d.key).is_none() { return Err(AppError::new("unsupportedKey").with("key", d.key).with("version", m.str("mcVersion"))); }
            validate_prop(d.key, &from_file_value(d, v))?;
        }
        atomic_write(&e.props_file(), p.to_string()).await?;
        let decided = p.get("white-list") != known.get("white-list");
        e.edit(&disk, |m| { m.set("pending", json!({})); if decided && settings_lost(m) { m.set("settingsLost", false); } }).await?;
        self.changed(id);
        Ok(())
    }

    /// The folder goes to the Recycle Bin. Its backups stay unless the person also asks to remove them.
    pub async fn remove(&self, id: &str, with_backups: bool) -> Result<()> {
        let e = self.entry(id)?;
        {
            let mut st = e.st();
            e.stopped(&st)?;
            if st.busy.is_some() || st.leaving { return Err(AppError::new("busy").with("name", st.meta.str("name"))); }
            st.leaving = true;
            st.restart = None;
        }
        let moved = self.discard(&e, with_backups).await;
        e.st().leaving = false;
        moved?;
        lock(&self.entries).retain(|x| !Arc::ptr_eq(x, &e));
        self.emit(Event::Changed(None));
        Ok(())
    }
    async fn discard(&self, e: &Entry, with_backups: bool) -> Result<()> {
        let _disk = e.disk().await?;
        (self.d.trash)(e.dir.clone()).await?;
        let backups = self.backup_dir(e);
        if with_backups && backups.exists() { (self.d.trash)(backups).await?; }
        e.st().gone = true;
        Ok(())
    }
}
/// Is `p` inside of the farm? The texts are compared as they are, as always.
fn starts_like(p: &Path, root: &Path) -> bool {
    let full = |p: &Path| { let mut out = PathBuf::new(); for c in std::path::absolute(p).unwrap_or_else(|_| p.into()).components() { if c == std::path::Component::ParentDir { out.pop(); } else { out.push(c); } } out.to_string_lossy().into_owned() };
    full(p).starts_with(&full(root))
}
