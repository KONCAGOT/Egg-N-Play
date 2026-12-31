//! Starting, stopping and watching the servers.
use super::*;
use crate::{
    diagnose::{diagnose, JsRe},
    jvm::build_args,
    mcversion::at_least,
    native::{now_ms, sample},
    process::{tps_command, ExitInfo, ProcEvent, StartOptions},
    types::LaunchSpec,
    upnp,
};
use std::sync::LazyLock;

/// The two game rules have other names since this version.
const SNAKE_RULES_SINCE: &str = "1.21.11";
const RESTART_AFTER: Duration = Duration::from_secs(5);
const CRASH_WINDOW: u64 = 600_000;
const TPS_EVERY: u64 = 30_000;
/// `/^\s*eula\s*=\s*true/m`
static EULA: LazyLock<JsRe> = LazyLock::new(|| JsRe::new(r"(?:^|[\n\r\u{2028}\u{2029}])\s*eula\s*=\s*true"));
/// Blocks.
pub(super) fn eula_accepted(dir: &Path) -> bool { fs::read(dir.join("eula.txt")).is_ok_and(|b| EULA.test(&String::from_utf8_lossy(&b))) }

impl Entry {
    /// Waits until the end of a run is already in the state. The events of a server are read a moment after they happen.
    async fn settled(&self, run: u64) { let _ = self.ended.subscribe().wait_for(|n| *n >= run).await; }
    fn has_ended(&self, run: u64) { self.ended.send_modify(|n| *n = (*n).max(run)); }
}

impl Manager {
    /// Makes sure that nothing would stop this server from opening its port.
    async fn preflight(&self, e: &Arc<Entry>) -> Result<(String, f64)> {
        let (ip, port) = bind_of(&e.effective().await?);
        let not_mine = || AppError::new("ipNotMine").with("ip", ip.as_str());
        if !owns_address(&ip) { return Err(not_mine()); }
        self.port_is_free(e, &ip, port)?;
        // Windows may need a moment to free the port of a server that has just closed.
        let mut bind = bind_at(&ip, port).await?;
        for _ in 0..4 { if bind != Bind::InUse { break; } tokio::time::sleep(Duration::from_millis(400)).await; bind = bind_at(&ip, port).await?; }
        match bind { Bind::NotMine => return Err(not_mine()), Bind::InUse => return Err(AppError::new("portInUse").with("port", json_number(port))), Bind::Ok => {} }
        let (dir, launch) = (e.dir.clone(), e.st().meta.typed::<LaunchSpec>("launch")?);
        blocking(move || {
            let (LaunchSpec::Jar { file } | LaunchSpec::Args { file }) = launch;
            if !dir.join(&file).exists() { return Err(AppError::new("filesMissing").with("file", file)); }
            if eula_accepted(&dir) { Ok(()) } else { Err(AppError::new("eulaNeeded")) }
        }).await?;
        Ok((ip, port))
    }
    /// Looks only at servers that run or are about to.
    fn port_is_free(&self, e: &Arc<Entry>, ip: &str, port: f64) -> Result<()> {
        for o in self.all() {
            if Arc::ptr_eq(&o, e) { continue; }
            let st = o.st();
            if (o.proc.running() || st.busy == Some("start")) && st.launched_at.as_ref().is_some_and(|l| binds_overlap((ip, port), (&l.0, l.1))) { return Err(AppError::new("portOtherServer").with("port", json_number(port)).with("name", st.meta.str("name"))); }
        }
        Ok(())
    }

    pub async fn start(self: &Arc<Self>, id: &str) -> Result<()> { self.start_as(id, false).await }
    async fn start_as(self: &Arc<Self>, id: &str, auto: bool) -> Result<()> {
        let e = self.entry(id)?;
        {
            let mut st = e.st();
            if e.proc.running() { return Ok(()); }
            st.restart = None;
            if !auto { st.crashes.clear(); }
            st.error = None; st.findings.clear(); st.diagnosed = false;
        }
        let r = match self.claim(&e, "start", false) {
            // It started between the two looks.
            Ok(_) if e.proc.running() => { e.st().busy = None; Ok(()) }
            Ok(name) => {
                { let mut st = e.st(); st.starts += 1; st.diagnosed = false; }
                let own = e.clone();
                ended(self.run_task("start", name, Some(e.clone()), true, |me, p, c| async move { me.launch(&own, &p, &c).await.map(|()| Value::Null) }).1).await.map(drop)
            }
            Err(x) => Err(x),
        };
        if let Err(x) = &r {
            // A Java that could not be started also counts as a close, and what that left is what the person has always seen.
            { let mut st = e.st(); if !st.diagnosed { st.error = Some(x.clone()); } }
            self.changed(id);
        }
        r
    }
    async fn launch(self: &Arc<Self>, e: &Arc<Entry>, on_progress: &OnProgress, cancel: &CancellationToken) -> Result<()> {
        let at = self.preflight(e).await?;
        let major = e.st().meta.num("javaMajor") as u32;
        let java = self.d.java.ensure(major, on_progress, cancel).await?;
        let (kind, mc, build) = { let st = e.st(); (st.meta.typed::<ServerType>("type")?, st.meta.str("mcVersion").to_owned(), st.meta.str("build").to_owned()) };
        log4shell::put_file(&e.dir, kind, &mc, &build).await?;
        // From here to the birth of the process nobody else touches the settings: a change goes either before, to the file, or after, to `pending`.
        let disk = e.disk().await?;
        e.settled(e.proc.run()).await;
        let pending = object(&e.st().meta, "pending");
        if !pending.is_empty() {
            let mut p = e.props().await?;
            for (k, v) in &pending { p.set(k, v.as_str().unwrap_or("")); }
            atomic_write(&e.props_file(), p.to_string()).await?;
            e.edit(&disk, |m| m.set("pending", json!({}))).await?;
        }
        let m = e.meta();
        let args = build_args(m.num("ramMin"), m.num("ramMax"), m.flag("aikar"), m.str("jvmArgs"), log4shell::arguments(kind, &mc, &build), &m.typed::<LaunchSpec>("launch")?);
        {
            // Two servers that start at once with the same port: only the first one gets it.
            let _one = lock(&self.launching);
            self.port_is_free(e, &at.0, at.1)?;
            let mut st = e.st();
            st.launched = Some(fingerprint(&m)); st.launched_at = Some(at);
            st.cpu = CpuMeter::new(); st.stats = LiveStats::default(); st.tps_misses = 0; st.last_tps = 0;
        }
        let r = e.proc.start(StartOptions { java, args, cwd: e.dir.clone() }, &self.job).await;
        if r.is_err() {
            { let mut st = e.st(); st.launched = None; st.launched_at = None; }
            // This run will have no end to read.
            if e.proc.state() == ServerState::Starting { e.has_ended(e.proc.run()); }
        }
        r
    }

    /// False when the server did not close in time. Only the person can decide to force it.
    pub async fn stop(&self, id: &str) -> Result<bool> {
        let e = self.entry(id)?;
        let (run, closed) = {
            let mut st = e.st();
            st.stops += 1;
            if st.restart.take().is_some() { self.changed(id); }
            if !e.proc.running() { return Ok(true); }
            if st.busy == Some("backup") { return Err(AppError::new("busy").with("name", st.meta.str("name"))); }
            // Asked under the lock, so a backup cannot begin between the question and the order.
            (e.proc.run(), e.proc.stop(self.d.stop_timeout))
        };
        let closed = closed.await;
        if closed { e.settled(run).await; }
        Ok(closed)
    }
    pub async fn restart(self: &Arc<Self>, id: &str) -> Result<bool> {
        if !self.stop(id).await? { return Ok(false); }
        self.start(id).await.map(|()| true)
    }
    pub async fn force_stop(&self, id: &str) -> Result<()> {
        let e = self.entry(id)?;
        let (run, running) = (e.proc.run(), e.proc.running());
        e.proc.kill().await;
        if running { e.settled(run).await; }
        Ok(())
    }
    /// Friends may come in through the router while this server is online. It is off until the person asks for it.
    pub async fn set_upnp(self: &Arc<Self>, id: &str, on: bool) -> Result<()> {
        let e = self.entry(id)?;
        { let disk = e.disk().await?; e.edit(&disk, |m| if on { m.set("upnp", true); } else { m.unset("upnp"); }).await?; }
        { let mut st = e.st(); st.door_job.cancel(); st.door = Door::default(); }
        if e.proc.state() == ServerState::Online { self.open_door(&e); }
        self.changed(id);
        Ok(())
    }
    fn open_door(self: &Arc<Self>, e: &Arc<Entry>) {
        let job = CancellationToken::new();
        let run = e.proc.run();
        let (ip, port) = {
            let mut st = e.st();
            if !st.meta.flag("upnp") { return; }
            let Some((ip, port)) = st.launched_at.clone() else { return };
            // The one before closes its port first, and it may be the same port.
            st.door_job.cancel(); st.door_job = job.clone(); st.door = Door { state: DoorState::Opening, ..Door::default() };
            (ip, port as u16)
        };
        let (me, own) = (self.clone(), e.clone());
        self.doors.spawn_on(async move {
            let _turn = own.door_turn.lock().await;
            let say = |d: Door| { let mut st = own.st(); if !job.is_cancelled() { st.door = d; drop(st); me.changed(&own.id); } };
            let mut open: Option<upnp::Door> = None;
            while !job.is_cancelled() && own.proc.running() && own.proc.run() == run {
                let fine = match &open { Some(d) => d.renew().await, None => false };
                if !fine {
                    if let Some(d) = open.take() { d.close().await; }
                    match upnp::open(&ip, port).await {
                        Ok(d) => {
                            if let Some(p) = d.permanent() { me.note_left(&own, Some(p)).await; }
                            say(Door { state: DoorState::Open, address: d.address(), reason: None }); open = Some(d);
                        }
                        Err(why) => { say(Door { state: DoorState::Failed, address: String::new(), reason: Some(why) }); break; }
                    }
                }
                let _ = job.run_until_cancelled(tokio::time::sleep(upnp::RENEW)).await;
            }
            if let Some(d) = open {
                if d.close().await && d.permanent().is_some() { me.note_left(&own, None).await; }
            }
            let mut st = own.st();
            if st.door.state == DoorState::Open && !own.proc.running() { st.door = Door::default(); drop(st); me.changed(&own.id); }
        }, &self.rt);
    }
    async fn note_left(&self, e: &Entry, port: Option<u16>) { if let Ok(disk) = e.disk().await { let _ = e.edit(&disk, |m| match port { Some(p) => m.set("upnpLeft", p), None => m.unset("upnpLeft") }).await; } }
    /// Ports that stayed open because the app ended badly and the router never forgets.
    pub(super) fn close_left_doors(self: &Arc<Self>) {
        for e in self.all() {
            let left = e.st().meta.num("upnpLeft") as u16;
            if left == 0 { continue; }
            let me = self.clone();
            self.doors.spawn_on(async move { let _turn = e.door_turn.lock().await; if !e.proc.running() && upnp::close_left("", left).await { me.note_left(&e, None).await; } }, &self.rt);
        }
    }
    /// Waits a little until the router has closed every port. For the end of the app.
    pub async fn close_doors(&self) {
        for e in self.all() { e.st().door_job.cancel(); }
        self.doors.close();
        let _ = tokio::time::timeout(Duration::from_secs(8), self.doors.wait()).await;
        self.doors.reopen();
    }
    pub fn send(&self, id: &str, command: &str) -> Result<bool> { Ok(self.entry(id)?.proc.send(command)) }
    pub fn running_ids(&self) -> Vec<String> { self.all().iter().filter(|e| e.proc.running()).map(|e| e.id.clone()).collect() }
    /// Returns the ids that did not close in time.
    pub async fn stop_all(&self) -> Vec<String> {
        for e in self.all() { let mut st = e.st(); st.restart = None; st.stops += 1; }
        let closing = self.all().into_iter().filter(|e| e.proc.running()).map(|e| async move { (!e.proc.stop(self.d.stop_timeout).await).then(|| e.id.clone()) });
        futures_util::future::join_all(closing).await.into_iter().flatten().collect()
    }

    pub(super) fn send_rules(e: &Entry) {
        let m = e.meta();
        let (keys, rules) = (rule_keys(&m), object(&m, "rules"));
        let blocks = if at_least(m.str("mcVersion"), SNAKE_RULES_SINCE) { "command_blocks_work" } else { "commandBlocksEnabled" };
        for (key, name) in [("pvp", "pvp"), ("commandBlocks", blocks)] {
            if let Some(v) = rules.get(key).filter(|v| keys.contains(&key) && !v.is_null()) { e.proc.send(&format!("gamerule {name} {v}")); }
        }
    }
    /// Never waits: the events of a server must not pile up.
    pub(super) fn on_event(self: &Arc<Self>, e: &Arc<Entry>, x: ProcEvent) {
        match x {
            ProcEvent::State(s) => { if s == ServerState::Online { self.when_online(e); } self.changed(&e.id); }
            ProcEvent::Players(p) => { e.st().stats.players = p; self.changed(&e.id); }
            ProcEvent::Lines(lines) => self.emit(Event::Lines { id: e.id.clone(), lines }),
            ProcEvent::Exit(i) => self.when_exit(e, i),
        }
    }
    /// Old servers write their settings again just when they are ready, and for a moment the file is empty or half written.
    /// Nothing is learned until it has been the same for a second. Without an answer, the next start tries again.
    async fn settled_keys(e: &Arc<Entry>) -> Option<Vec<String>> {
        let (mut last, mut same) = (vec![], 0);
        for _ in 0..80 {
            let now = e.props().await.ok()?.keys();
            same = if !now.is_empty() && now == last { same + 1 } else { 0 };
            if same >= 4 { return Some(now); }
            last = now;
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        None
    }
    fn when_online(self: &Arc<Self>, e: &Arc<Entry>) {
        self.emit(Event::Notice { code: "online", name: e.name() });
        Self::send_rules(e);
        self.open_door(e);
        // An empty list is from version 1.0.0, which did not know how to read the settings of 1.7.10 to 1.13.
        let meta = e.meta();
        if meta.flag("learnKeys") || texts(&meta, "supportedKeys").is_empty() {
            let (me, e) = (self.clone(), e.clone());
            self.rt.spawn(async move {
                let Some(keys) = Self::settled_keys(&e).await else { return };
                let Ok(disk) = e.disk().await else { return };
                let _ = e.edit(&disk, |m| { if settings_lost(m) { m.set("settingsLost", true); } m.set("supportedKeys", json!(keys)); m.set("learnKeys", json!(false)); }).await;
                me.changed(&e.id);
            });
        }
        let first = texts(&e.st().meta, "firstPlayers");
        if first.is_empty() { return; }
        for n in &first { e.proc.send(&format!("whitelist add {n}")); e.proc.send(&format!("op {n}")); }
        let e = e.clone();
        self.rt.spawn(async move { if let Ok(disk) = e.disk().await { let _ = e.edit(&disk, |m| m.set("firstPlayers", json!([]))).await; } });
    }
    fn when_exit(self: &Arc<Self>, e: &Arc<Entry>, i: ExitInfo) {
        let (starts, stops) = { let mut st = e.st(); st.stats = LiveStats::default(); st.launched = None; st.launched_at = None; st.door_job.cancel(); (st.starts, st.stops) };
        e.has_ended(i.run);
        if i.expected { self.changed(&e.id); return; }
        let (me, e) = (self.clone(), e.clone());
        self.rt.spawn(async move {
            let d = diagnose(&e.dir, i.last_lines, i.started_at).await.unwrap_or_default();
            let (name, waiting) = {
                let mut guard = e.st();
                let st = &mut *guard;
                let (now, name) = (now_ms(), st.meta.str("name").to_owned());
                st.crashes.retain(|t| now.saturating_sub(*t) < CRASH_WINDOW);
                st.crashes.push(now);
                // If the person started it again meanwhile, this is old news for the card, and the decision is already theirs.
                let current = st.starts == starts;
                if current {
                    st.findings = d.findings;
                    st.error = Some(AppError::new(if i.was_ready { "crashed" } else { "startFailed" }).with("name", name.as_str()).detail(d.report.unwrap_or_default()));
                    st.diagnosed = true;
                }
                let again = current && st.stops == stops && st.meta.flag("autoRestart") && i.was_ready && st.crashes.len() <= 3 && !me.closed.is_cancelled();
                if again { st.restarts += 1; st.restart = Some(st.restarts); }
                (name, st.restart.filter(|_| again))
            };
            me.emit(Event::Notice { code: if waiting.is_some() { "crashedRestarting" } else { "crashed" }, name });
            if let Some(n) = waiting { me.restart_later(&e, n); }
            me.changed(&e.id);
        });
    }
    fn restart_later(self: &Arc<Self>, e: &Arc<Entry>, n: u64) {
        let (me, e) = (Arc::downgrade(self), e.clone());
        self.rt.spawn(async move {
            tokio::time::sleep(RESTART_AFTER).await;
            { let mut st = e.st(); if st.restart != Some(n) { return; } st.restart = None; }
            if let Some(me) = me.upgrade() { let _ = me.start_as(&e.id, true).await; }
        });
    }

    pub(super) async fn tick(self: &Arc<Self>) {
        for e in self.all() {
            let (run, Some(s)) = (e.proc.run(), e.proc.pid().and_then(sample)) else { continue };
            let ask = {
                let mut guard = e.st();
                let st = &mut *guard;
                if !e.proc.running() || e.proc.run() != run { continue; }
                let now = now_ms();
                st.stats.cpu = st.cpu.push(s.cpu_ms); st.stats.ram = s.ram; st.stats.uptime = now.saturating_sub(e.proc.started_at()) / 1000;
                let ask = e.proc.state() == ServerState::Online && now.saturating_sub(st.last_tps) > TPS_EVERY && st.tps_misses < 3;
                if ask { st.last_tps = now; }
                ask
            };
            self.changed(&e.id);
            if ask { self.rt.spawn(Self::poll_tps(e, run)); }
        }
    }
    /// Only some server types report TPS. The question and answer never reach the console the person sees.
    async fn poll_tps(e: Arc<Entry>, run: u64) {
        let Ok(kind) = e.st().meta.typed::<ServerType>("type") else { return };
        if tps_command(kind).is_none() { return; }
        let tps = e.proc.query_tps(kind).await;
        let mut st = e.st();
        if !e.proc.running() || e.proc.run() != run { return; }
        match tps { Some(t) => st.stats.tps = Some(t), None => st.tps_misses += 1 }
    }

    pub(super) async fn run_schedule(self: &Arc<Self>) {
        for e in self.all() {
            let due = {
                let st = e.st();
                let (b, running) = (object(&st.meta, "backup"), e.proc.running());
                let last = [st.meta.str("lastBackupAt"), st.meta.str("createdAt")].into_iter().find(|t| !t.is_empty()).and_then(|t| t.parse::<jiff::Timestamp>().ok()).map(|t| t.as_millisecond() as f64);
                let hours = b.get("everyHours").and_then(Value::as_f64).unwrap_or(0.0);
                b.get("enabled").and_then(Value::as_bool).unwrap_or(false) && st.busy.is_none() && !(running && e.proc.state() != ServerState::Online)
                    // A stopped world does not change, so it is copied again only if it ran since the last backup.
                    && last.is_none_or(|last| now_ms() as f64 - last >= hours * 3_600_000.0 && (running || e.proc.started_at() as f64 >= last))
            };
            if !due { continue; }
            let Ok(done) = self.begin_backup(&e, crate::backups::BackupKind::Programado) else { continue };
            let code = if ended(done.1).await.is_ok() { "backupDone" } else { "backupFailed" };
            self.emit(Event::Notice { code, name: e.name() });
        }
    }
    /// What the clock does every minute.
    #[cfg(feature = "test-hooks")]
    pub async fn schedule_now(self: &Arc<Self>) { self.run_schedule().await }
    #[cfg(feature = "test-hooks")]
    pub fn pid(&self, id: &str) -> Option<u32> { self.entry(id).ok()?.proc.pid() }
}
