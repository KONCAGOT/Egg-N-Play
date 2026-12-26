//! The program around the page: window, tray, closing, background and quitting.
use crate::{i18n, i18n::Texts, settings::{self, AppSettings, FARM, MARK}, sound, update, win};
use egg_core::{error::{AppError, Result}, fsutil, http::Http, java::JavaManager, manager::{Event, Manager, ManagerDeps}, native, types::ServerState};
use serde_json::{json, Map, Value};
use std::{collections::{HashMap, HashSet}, path::{Path, PathBuf}, sync::{atomic::{AtomicBool, AtomicU64, Ordering::SeqCst}, Arc, Mutex, MutexGuard, PoisonError}, time::{Duration, Instant}};
use tauri::{image::Image, menu::{MenuBuilder, MenuItemBuilder}, tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent}, webview::{Color, NewWindowResponse, PermissionResponse}, AppHandle, DragDropEvent, Emitter, LogicalSize, Manager as _, Theme, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Shortest time on screen for the start animation: enough to see the chick hatch.
/// The egg hatches and the credit can be read.
pub const HATCH: Duration = Duration::from_millis(2300);
const PAGE: (f64, f64) = (980.0, 600.0);
const SIZES: [(f64, f64); 9] = [(1100.0, 700.0), (1280.0, 720.0), (1280.0, 800.0), (1366.0, 768.0), (1440.0, 900.0), (1600.0, 900.0), (1680.0, 1050.0), (1920.0, 1080.0), (2560.0, 1440.0)];
const SCALES: [f64; 8] = [0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];
/// Never hold one of these while calling Tauri or another method: a `match` or `if let` keeps it until its end.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(PoisonError::into_inner) }

#[derive(Default)]
struct Page { ready: bool, route: Value, busy: bool, away: bool }
#[derive(Default)]
struct Farm { manager: Option<Arc<Manager>>, java: Option<Arc<JavaManager>>, http: Option<Arc<Http>> }
pub struct App {
    pub handle: AppHandle, file: PathBuf, started: Instant, settings: Mutex<AppSettings>, farm: Mutex<Farm>, page: Mutex<Page>, granted: Mutex<HashSet<PathBuf>>,
    tray: Mutex<Option<TrayIcon>>, tray_text: Mutex<(String, usize)>, splash: Mutex<Option<Box<dyn Fn() + Send>>>, seen: Mutex<HashMap<String, (ServerState, usize)>>,
    quitting: AtomicBool, asking: AtomicBool, told_tray: AtomicBool, close_wait: AtomicBool, tell: AtomicU64, first_show: AtomicBool, egg: tokio::sync::Notify, edge: Mutex<(f64, f64)>,
    /// The newest version on GitHub, if it is newer than this one.
    update: Mutex<Option<String>>, ask_update: tokio::sync::Notify,
}

impl App {
    pub fn new(handle: AppHandle, started: Instant) -> Arc<Self> {
        let data = handle.path().data_dir().map(|d| d.join(FARM)).unwrap_or_else(|_| PathBuf::from(FARM)); let file = data.join("configuracion.json"); let loaded = settings::load(&file); let mut s = loaded.settings;
        if loaded.first_launch {
            let chosen = program_dir().and_then(|d| std::fs::read_to_string(d.join("installer-language.txt")).ok()).and_then(|t| i18n::from_lcid(&t));
            s.lang = chosen.unwrap_or_else(|| i18n::detect(&win::languages())).into();
        }
        Arc::new(Self { handle, file, started, settings: Mutex::new(s), farm: Mutex::default(), page: Mutex::default(), granted: Mutex::default(), tray: Mutex::default(), tray_text: Mutex::new((String::new(), usize::MAX)), splash: Mutex::default(), seen: Mutex::default(), quitting: AtomicBool::new(false), asking: AtomicBool::new(false), told_tray: AtomicBool::new(false), close_wait: AtomicBool::new(false), tell: AtomicU64::new(0), first_show: AtomicBool::new(true), egg: tokio::sync::Notify::new(), edge: Mutex::default(), update: Mutex::default(), ask_update: tokio::sync::Notify::new() })
    }
    pub fn settings(&self) -> AppSettings { lock(&self.settings).clone() }
    pub fn texts(&self) -> Texts { Texts::new(&lock(&self.settings).lang) }
    pub fn manager(&self) -> Option<Arc<Manager>> { lock(&self.farm).manager.clone() }
    #[cfg(windows)]
    pub fn set_splash(&self, close: Box<dyn Fn() + Send>) { *lock(&self.splash) = Some(close); }
    fn window(&self) -> Option<WebviewWindow> { self.handle.get_webview_window("main") }
    fn send(&self, name: &str, v: impl serde::Serialize + Clone) {
        #[cfg(feature = "test-hooks")]
        crate::testhost::push(name, &serde_json::to_value(&v).unwrap_or_default());
        let _ = self.handle.emit_to("main", &format!("ev:{name}"), v); }
    fn still(&self) -> bool { !lock(&self.settings).animate_logo || win::reduced_motion() }

    // ---- Paths that the person chose. The page cannot name any other. ----
    pub fn grant(&self, paths: &[PathBuf]) { lock(&self.granted).extend(paths.iter().cloned()); }
    pub fn granted(&self, p: &Path) -> Result<()> { if lock(&self.granted).contains(p) { Ok(()) } else { Err(AppError::unexpected("this path was not chosen by the person")) } }

    // ---- Farm ----
    pub fn suggested_root(&self) -> PathBuf { self.handle.path().home_dir().unwrap_or_default().join(FARM) }
    pub async fn use_root(self: &Arc<Self>, chosen: &Path) -> Result<()> {
        if self.manager().is_some() { return Err(AppError::unexpected("root already set")); }
        let root = settings::farm_for(chosen);
        if program_dir().is_some_and(|p| settings::inside_program(&root, &p)) { return Err(AppError::new("badFolder")); }
        let made = async { tokio::fs::create_dir_all(&root).await?; tokio::fs::write(root.join(MARK), "Created by Egg-N-Play.\n").await }.await;
        if made.is_err() { return Err(AppError::new("badFolder")); }
        self.open_farm(&root).await?;
        let text = root.to_string_lossy().into_owned(); lock(&self.settings).root = Some(text.clone()); self.save_settings(&Map::new()).await?;
        // The uninstaller reads this file, in the format that it understands, to know which folder to ask about.
        let ini: Vec<u8> = format!("\u{feff}[farm]\r\nfolder={text}\r\n").encode_utf16().flat_map(u16::to_le_bytes).collect();
        fsutil::atomic_write(&self.file.with_file_name("carpeta.ini"), &ini).await?;
        self.ask_update.notify_one(); self.send("root", Value::Null); Ok(())
    }
    pub async fn open_farm(self: &Arc<Self>, root: &Path) -> Result<()> {
        let http = Arc::new(new_http(root.join("cache"), &self.agent())?); let java = Arc::new(new_java(root.join("java"), http.clone()));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let trash: egg_core::manager::TrashFn = Arc::new(|p| Box::pin(async move { native::trash(&p).await }));
        let m = Manager::open(ManagerDeps { root: root.into(), http: http.clone(), java: java.clone(), trash, stop_timeout: Duration::from_secs(90), stats_every: Duration::from_secs(2), save_timeout: Duration::from_secs(60) }, tx).await?;
        *lock(&self.farm) = Farm { manager: Some(m), java: Some(java), http: Some(http) };
        let app = self.clone();
        tauri::async_runtime::spawn(async move {
            while let Some(e) = rx.recv().await {
                match e {
                    Event::Changed(id) => { app.send("changed", id); app.update_tray(); app.chime().await; }
                    Event::Lines { id, lines } => app.send("lines", json!({ "id": id, "lines": lines })),
                    Event::Task(t) => app.send("task", t),
                    Event::Notice { code, name } => {
                        app.send("notice", code); let w = app.window();
                        if w.is_none() && code.starts_with("backup") { app.sound(if code == "backupDone" { "ok" } else { "error" }); }
                        if code == "online" && w.and_then(|w| w.is_focused().ok()) == Some(true) { continue; }
                        let t = app.texts(); let say = |i| t.item(&format!("notices.{code}"), i).replace("{name}", &name); app.notify(&say(0), &say(1));
                    }
                }
            }
        });
        Ok(())
    }
    /// The version to tell about, unless the person does not want to hear about it.
    fn update(&self) -> Option<String> { let s = self.settings(); lock(&self.update).clone().filter(|v| s.update_check && *v != s.skip_version) }
    /// Asks GitHub once a day while the app is open. Failing is normal without internet, so nobody is bothered.
    pub fn watch_updates(self: &Arc<Self>) {
        let Some(repo) = update::repository() else { return }; let app = self.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_secs(if cfg!(feature = "test-hooks") { 1 } else { 15 })).await;
            loop {
                let cache = app.settings().root.filter(|_| lock(&app.farm).manager.is_some()).map(|r| Path::new(&r).join("cache"));
                if let (true, Some(cache)) = (app.settings().update_check, cache) {
                    // Its own client: the contact written for Paper is not sent here, and a failure does not mean that the lists are old.
                    if let Ok(http) = new_http(cache, &format!("Egg-N-Play/{VERSION}")) {
                        if let Ok(v) = http.json(&update::question(&repo), Duration::from_secs(24 * 3600)).await {
                            let found = v["tag_name"].as_str().and_then(update::newer); let changed = { let mut u = lock(&app.update); let c = *u != found; *u = found; c };
                            if changed { app.send("update", app.update()); }
                        }
                    }
                }
                tokio::select! { () = tokio::time::sleep(Duration::from_secs(3600)) => {}, () = app.ask_update.notified() => {} }
            }
        });
    }
    fn agent(&self) -> String { let base = format!("Egg-N-Play/{VERSION}"); let c: String = lock(&self.settings).contact.trim().chars().filter(|c| (' '..='~').contains(c)).collect(); if c.is_empty() { base } else { format!("{base} ({c})") } }
    fn sound(&self, name: &'static str) { let s = self.settings(); if s.sounds { sound::play(name, s.volume); } }
    /// The page makes these sounds. With no page, the same changes sound from here.
    async fn chime(self: &Arc<Self>) {
        let away = self.window().is_none(); let Some(m) = self.manager() else { return };
        // Without this, every statistic would read the servers' files again while the page is already doing it.
        if !away { lock(&self.seen).clear(); return; }
        let Ok(now) = m.list().await else { return }; let mut seen = lock(&self.seen); let first = seen.is_empty(); let mut play = vec![];
        for v in &now {
            let n = v.stats.players.len(); let old = seen.insert(v.id.clone(), (v.state, n)); let Some((s, p)) = old.filter(|_| !first) else { continue };
            if s != v.state { play.push(match v.state { ServerState::Starting => "start", ServerState::Online => "online", ServerState::Error => "crash", ServerState::Stopping => "stop", ServerState::Stopped if s != ServerState::Stopping => "stop", ServerState::Stopped => continue }); }
            else if v.state == ServerState::Online && n != p { play.push(if n > p { "join" } else { "leave" }); }
        }
        drop(seen); for s in play { self.sound(s); }
    }
    pub async fn info(self: &Arc<Self>) -> Value {
        let s = self.settings(); let route = lock(&self.page).route.clone(); let (open, java) = { let f = lock(&self.farm); (f.manager.is_some(), f.java.clone()) }; let javas = match java { Some(j) => j.installed(), None => vec![] };
        let mut sv = s.to_value(); if !open { sv["root"] = Value::Null; }
        json!({ "settings": sv, "version": VERSION, "reducedMotion": win::reduced_motion(), "suggestedRoot": self.suggested_root().to_string_lossy(), "window": self.window_state(), "javas": javas, "resume": route, "update": self.update(), "canUpdate": update::repository().is_some() })
    }
    pub async fn save_settings(self: &Arc<Self>, patch: &Map<String, Value>) -> Result<Value> {
        let (before, now) = { let mut s = lock(&self.settings); let b = s.clone(); *s = b.merged(patch); (b, s.clone()) };
        let http = lock(&self.farm).http.clone(); if let Some(h) = http { h.set_user_agent(&self.agent()); }
        if now.lang != before.lang { self.update_tray(); if let Some(w) = self.window() { let _ = w.set_title(self.texts().get("app")); } }
        if (now.scale - before.scale).abs() > f64::EPSILON { self.apply_scale(); }
        if now.update_check != before.update_check || now.skip_version != before.skip_version { self.send("update", self.update()); self.ask_update.notify_one(); }
        settings::save(&self.file, &now).await?; self.egg.notify_one(); Ok(now.to_value())
    }

    // ---- Window. Sizes are of the whole window, frame included, in units that do not depend on the screen's scale. ----
    fn area(&self) -> (f64, f64) {
        let m = self.window().and_then(|w| w.current_monitor().ok().flatten()).or_else(|| self.handle.primary_monitor().ok().flatten());
        m.map_or((1920.0, 1040.0), |m| { let a = m.work_area().size.to_logical::<f64>(m.scale_factor()); (a.width, a.height) })
    }
    fn scales(&self) -> Vec<f64> { let a = self.area(); SCALES.into_iter().filter(|k| *k <= 1.0 || (a.0 >= PAGE.0 * k && a.1 - 34.0 >= PAGE.1 * k)).collect() }
    fn scale(&self) -> f64 { let (want, ok) = (lock(&self.settings).scale, self.scales()); if ok.contains(&want) { want } else { ok.into_iter().rfind(|k| *k <= want).unwrap_or(1.0) } }
    /// A size chosen on a bigger screen must not leave the window outside of this one.
    fn fit(&self, w: f64, h: f64) -> (f64, f64) { let (a, k) = (self.area(), self.scale()); let min = if k <= 1.0 { (1100.0, 700.0) } else { (PAGE.0 * k, PAGE.1 * k + 34.0) }; (a.0.min(min.0.max(w)).round(), a.1.min(min.1.max(h)).round()) }
    fn outer(w: &WebviewWindow) -> (f64, f64) { let k = w.scale_factor().unwrap_or(1.0); w.outer_size().map_or((0.0, 0.0), |s| { let s = s.to_logical::<f64>(k); (s.width.round(), s.height.round()) }) }
    fn frame(w: &WebviewWindow) -> (f64, f64) { let k = w.scale_factor().unwrap_or(1.0); match (w.outer_size(), w.inner_size()) { (Ok(o), Ok(i)) => (f64::from(o.width.saturating_sub(i.width)) / k, f64::from(o.height.saturating_sub(i.height)) / k), _ => (0.0, 0.0) } }
    fn set_outer(&self, w: &WebviewWindow, size: (f64, f64)) { let f = Self::frame(w); let _ = w.set_size(LogicalSize::new(size.0 - f.0, size.1 - f.1)); }
    /// In full screen the window has no frame, so the last one that it had is used.
    fn set_minimum(&self, w: &WebviewWindow) { if !w.is_fullscreen().unwrap_or(false) { *lock(&self.edge) = Self::frame(w); } let (f, m) = (*lock(&self.edge), self.fit(0.0, 0.0)); let _ = w.set_min_size(Some(LogicalSize::new(m.0 - f.0, m.1 - f.1))); }
    fn apply_scale(self: &Arc<Self>) {
        let Some(w) = self.window() else { return }; let _ = w.set_zoom(self.scale()); self.set_minimum(&w);
        if !w.is_maximized().unwrap_or(false) && !w.is_fullscreen().unwrap_or(false) { let now = Self::outer(&w); let n = self.fit(now.0, now.1); if n != now { self.set_outer(&w, n); let _ = w.center(); } }
        self.tell_window();
    }
    fn window_state(&self) -> Value {
        let (a, min) = (self.area(), self.fit(0.0, 0.0)); let w = self.window();
        let current = match &w { Some(w) if w.is_fullscreen().unwrap_or(false) => "fullscreen".into(), Some(w) if w.is_maximized().unwrap_or(false) => "maximized".into(), Some(w) => { let s = Self::outer(w); format!("{}x{}", s.0, s.1) } None => "0x0".into() };
        json!({ "current": current, "sizes": SIZES.iter().filter(|s| s.0 <= a.0 && s.1 <= a.1 && s.0 >= min.0 && s.1 >= min.1).map(|s| format!("{}x{}", s.0, s.1)).collect::<Vec<_>>(), "scales": self.scales(), "scale": self.scale() })
    }
    /// Tells the page about the new size, and remembers it, once it stops changing.
    fn tell_window(self: &Arc<Self>) {
        let n = self.tell.fetch_add(1, SeqCst) + 1; let app = self.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(250)).await; if app.tell.load(SeqCst) != n { return; }
            let Some(w) = app.window().filter(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(true)) else { return };
            let mode = if w.is_fullscreen().unwrap_or(false) { "fullscreen" } else if w.is_maximized().unwrap_or(false) { "maximized" } else { "normal" }; let size = Self::outer(&w);
            let now = { let mut s = lock(&app.settings); s.window.mode = mode.into(); if mode == "normal" { (s.window.w, s.window.h) = size; } s.clone() };
            let _ = settings::save(&app.file, &now).await; app.send("window", app.window_state());
        });
    }
    pub fn toggle_fullscreen(&self) { if let Some(w) = self.window() { let _ = w.set_fullscreen(!w.is_fullscreen().unwrap_or(false)); } }
    pub fn set_window(self: &Arc<Self>, v: &str) {
        let Some(w) = self.window() else { return };
        if v == "fullscreen" { let _ = w.set_fullscreen(true); return; }
        let _ = w.set_fullscreen(false); if v == "maximized" { let _ = w.maximize(); return; }
        let size = v.split_once('x').filter(|(a, b)| [a, b].iter().all(|n| (3..=4).contains(&n.len()) && n.bytes().all(|c| c.is_ascii_digit()))).and_then(|(a, b)| Some((a.parse::<f64>().ok()?, b.parse::<f64>().ok()?)));
        if let Some((x, y)) = size { if w.is_maximized().unwrap_or(false) { let _ = w.unmaximize(); } let s = self.fit(x, y); self.set_outer(&w, s); let _ = w.center(); self.tell_window(); }
    }
    pub fn create_window(self: &Arc<Self>) -> tauri::Result<()> {
        { let mut p = lock(&self.page); *p = Page { route: p.route.take(), ..Page::default() }; }
        let s = self.settings(); let size = self.fit(s.window.w, s.window.h); let app = self.clone();
        let b = WebviewWindowBuilder::new(&self.handle, "main", WebviewUrl::App("index.html".into())).title(self.texts().get("app")).inner_size(size.0, size.1).center().visible(false).theme(Some(Theme::Light)).background_color(Color(0x3d, 0x4a, 0x78, 255))
            .initialization_script(include_str!("bridge.js")).zoom_hotkeys_enabled(false).browser_accelerator_keys(false).general_autofill_enabled(false).devtools(cfg!(debug_assertions)).data_directory(self.file.with_file_name("webview"))
            // Nothing leaves the app's own page, nothing opens another window and no permission is ever given.
            .on_navigation(|u| u.scheme() == "tauri" || (matches!(u.scheme(), "http" | "https") && u.host_str() == Some("tauri.localhost"))).on_new_window(|_, _| NewWindowResponse::Deny).on_permission_request(|_, _| PermissionResponse::Deny).on_download(|_, _| false);
        // The first two are the defaults of the library. The rest keep the engine from calling home on its own, as version 2 did.
        #[cfg(windows)]
        let b = b.additional_browser_args("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required --disable-component-update --disable-background-networking");
        let w = b.build()?; self.set_minimum(&w); self.set_outer(&w, size); let _ = w.center(); let _ = w.set_zoom(self.scale());
        w.on_window_event(move |e| app.window_event(e));
        // If the page cannot say that it is ready, the window is shown anyway, so that something can be seen.
        let app = self.clone(); tauri::async_runtime::spawn(async move { tokio::time::sleep(Duration::from_secs(12)).await; if !lock(&app.page).ready { app.reveal(); } });
        self.egg.notify_one(); Ok(())
    }
    fn window_event(self: &Arc<Self>, e: &WindowEvent) {
        match e {
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => self.tell_window(),
            WindowEvent::CloseRequested { api, .. } if !self.quitting.load(SeqCst) => { api.prevent_close(); self.close_asked(); }
            WindowEvent::DragDrop(d) => {
                let k = self.window().map_or(1.0, |w| w.scale_factor().unwrap_or(1.0)) * self.scale(); let at = |p: &tauri::PhysicalPosition<f64>| (p.x / k, p.y / k);
                match d {
                    DragDropEvent::Enter { position, .. } | DragDropEvent::Over { position } => { let (x, y) = at(position); self.send("drag", json!({ "kind": "over", "x": x, "y": y })); }
                    DragDropEvent::Drop { paths, position } => { self.grant(paths); let (x, y) = at(position); self.send("drag", json!({ "kind": "drop", "x": x, "y": y, "files": paths })); }
                    _ => self.send("drag", json!({ "kind": "leave" })),
                }
            }
            _ => {}
        }
    }
    pub fn page_ready(self: &Arc<Self>) {
        lock(&self.page).ready = true; let app = self.clone();
        tauri::async_runtime::spawn(async move { if lock(&app.splash).is_some() { tokio::time::sleep(HATCH.saturating_sub(app.started.elapsed())).await; } app.reveal(); });
    }
    fn reveal(self: &Arc<Self>) {
        let Some(w) = self.window() else { return }; let first = self.first_show.swap(false, SeqCst); let mode = lock(&self.settings).window.mode.clone();
        if first || !w.is_visible().unwrap_or(false) { if mode == "maximized" { let _ = w.maximize(); } let _ = w.show(); if mode == "fullscreen" { let _ = w.set_fullscreen(true); } let _ = w.set_focus(); }
        self.close_splash(); self.tell_window();
    }
    /// Without the browser engine there is no page. The servers may still be running, so then the app stays beside the clock.
    pub fn window_failed(self: &Arc<Self>, e: &tauri::Error) {
        self.close_splash();
        let (app, t, e) = (self.clone(), self.texts(), e.to_string());
        tauri::async_runtime::spawn(async move {
            app.say(t.item("errors.unexpected", 0), &format!("{}\n\nMicrosoft Edge WebView2: {e}", t.item("errors.unexpected", 2))).await;
            if app.manager().is_none_or(|m| m.running_ids().is_empty()) { app.leave(); }
        });
    }
    /// A message with one button.
    pub async fn say(&self, message: &str, detail: &str) {
        let (m, d, close, name) = (message.to_string(), detail.to_string(), self.texts().get("common.close").to_string(), self.texts().get("app"));
        let _ = tokio::task::spawn_blocking(move || win::ask(&win::Ask { owner: 0, warning: true, title: name, message: &m, detail: &d, buttons: &[&close], default: 0, cancel: 0 })).await;
    }
    pub fn close_splash(&self) { let splash = lock(&self.splash).take(); if let Some(close) = splash { close(); } }
    pub fn show_window(self: &Arc<Self>) {
        if self.quitting.load(SeqCst) { return; }
        lock(&self.page).away = false;
        match self.window() { Some(w) => { if lock(&self.page).ready || w.is_visible().unwrap_or(false) { let _ = w.unminimize(); let _ = w.show(); let _ = w.set_focus(); } } None => { if let Err(e) = self.create_window() { self.window_failed(&e); } } }
    }
    /// The page says where it is, so that it can come back to the same place, and whether closing it would lose something.
    pub fn keep_page(self: &Arc<Self>, route: Value, busy: bool) {
        let done = { let mut p = lock(&self.page); p.route = route; p.busy = busy; p.away && !busy }; if !done { return; }
        // It was only waiting in the background for a task. A moment more, for its sound.
        let app = self.clone(); tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_secs(4)).await; let free = { let p = lock(&app.page); p.away && !p.busy };
            if let Some(w) = app.window().filter(|w| free && !w.is_visible().unwrap_or(true)) { let _ = w.destroy(); }
        });
    }

    // ---- Closing, background and quitting ----
    pub fn close_asked(self: &Arc<Self>) {
        if !lock(&self.settings).ask_close || !lock(&self.page).ready { return self.close_now(); }
        self.close_wait.store(true, SeqCst); self.send("closing", Value::Null); let app = self.clone();
        // A page that does not answer must not make the X useless.
        tauri::async_runtime::spawn(async move { tokio::time::sleep(Duration::from_millis(1500)).await; if app.close_wait.swap(false, SeqCst) { app.close_now(); } });
    }
    pub fn close_seen(&self) { self.close_wait.store(false, SeqCst); }
    fn close_now(self: &Arc<Self>) { if lock(&self.settings).on_close == "quit" { self.request_quit(); } else { self.to_background(); } }
    pub async fn close_answer(self: &Arc<Self>, mode: &str, remember: bool) -> Result<()> {
        if remember { self.save_settings(&json!({ "onClose": mode, "askClose": false }).as_object().cloned().unwrap_or_default()).await?; }
        if mode == "quit" { self.request_quit(); } else { self.to_background(); } Ok(())
    }
    /// Without the page there is no browser engine in memory. It stays only when closing it would lose something unsaved.
    pub fn to_background(self: &Arc<Self>) {
        let Some(w) = self.window() else { return }; let busy = { let mut p = lock(&self.page); p.away = true; p.busy }; if busy { let _ = w.hide(); } else { let _ = w.destroy(); }
        if !self.told_tray.swap(true, SeqCst) { let t = self.texts(); self.notify(t.get("tray.hiddenTitle"), t.get("tray.hiddenBody")); }
    }
    fn notify(self: &Arc<Self>, title: &str, body: &str) { let app = self.clone(); win::notify(title, body, move || app.show_window()); }
    #[allow(clippy::too_many_arguments)]
    async fn ask(self: &Arc<Self>, warning: bool, title: String, message: String, detail: String, buttons: [String; 2], default: usize, cancel: usize) -> usize {
        let owner = self.window().filter(|w| w.is_visible().unwrap_or(false)).map_or(0, |w| hwnd(&w));
        tokio::task::spawn_blocking(move || win::ask(&win::Ask { owner, warning, title: &title, message: &message, detail: &detail, buttons: &[&buttons[0], &buttons[1]], default, cancel })).await.unwrap_or(cancel)
    }
    /// Offers to force each server that did not close in time.
    async fn ask_about_stuck(self: &Arc<Self>, m: &Arc<Manager>, ids: Vec<String>) {
        let t = self.texts();
        for id in ids { while m.running_ids().contains(&id) {
            let name = m.list().await.ok().and_then(|l| l.into_iter().find(|s| s.id == id)).map(|s| s.name).unwrap_or_default();
            if self.ask(true, t.get("app").into(), t.get("quit.stuck").replace("{name}", &name), t.get("quit.stuckDetail").into(), [t.get("quit.wait").into(), t.get("quit.force").into()], 0, 0).await == 1 { let _ = m.force_stop(&id).await; } else { tokio::time::sleep(Duration::from_secs(30)).await; }
        } }
    }
    pub fn request_quit(self: &Arc<Self>) {
        if self.quitting.load(SeqCst) || self.asking.swap(true, SeqCst) { return; }
        let app = self.clone(); tauri::async_runtime::spawn(async move { if app.may_quit().await { app.leave(); } app.asking.store(false, SeqCst); });
    }
    async fn may_quit(self: &Arc<Self>) -> bool {
        let (Some(m), t) = (self.manager(), self.texts()) else { return true }; let n = m.running_ids().len();
        if n > 0 {
            if self.ask(false, t.get("quit.title").into(), t.plural("quit.message", n), t.get("quit.detail").into(), [t.get("quit.confirm").into(), t.get("common.cancel").into()], 0, 1).await != 0 { return false; }
            let left = m.stop_all().await; self.ask_about_stuck(&m, left).await;
        } else if m.any_busy() && self.ask(false, t.get("quit.title").into(), t.get("quit.busy").into(), t.get("quit.busyDetail").into(), [t.get("quit.busyConfirm").into(), t.get("common.cancel").into()], 1, 1).await != 0 { return false; }
        // Tasks that can stop are cancelled. The others, such as restoring a backup, finish first: cutting them could damage a world.
        for x in m.active_tasks() { m.cancel_task(&x.id); }
        while m.any_busy() { tokio::time::sleep(Duration::from_millis(100)).await; }
        m.close_doors().await;
        true
    }
    fn leave(self: &Arc<Self>) { self.quitting.store(true, SeqCst); if let Some(m) = self.manager() { m.dispose(); } let tray = lock(&self.tray).take(); drop(tray); self.handle.exit(0); }
    #[cfg(feature = "test-hooks")]
    pub fn test_state(&self) -> Value { let p = lock(&self.page); json!({ "page": self.window().is_some(), "visible": self.window().is_some_and(|w| w.is_visible().unwrap_or(false)), "ready": p.ready, "busy": p.busy, "away": p.away, "route": p.route }) }
    pub fn is_quitting(&self) -> bool { self.quitting.load(SeqCst) }
    /// Windows is shutting down: save the worlds, then let it go on.
    pub fn guard_shutdown(self: &Arc<Self>) {
        let (a, b, c) = (self.clone(), self.clone(), self.clone());
        win::guard_shutdown(win::Guard { running: Box::new(move || a.manager().is_some_and(|m| !m.running_ids().is_empty())), reason: Box::new(move || b.texts().get("quit.detail").into()), save: Box::new(move || { let app = c.clone(); tauri::async_runtime::spawn(async move { if let Some(m) = app.manager() { m.stop_all().await; m.close_doors().await; } app.leave(); }); }) });
    }

    // ---- Tray and the little egg ----
    pub fn make_tray(self: &Arc<Self>) -> tauri::Result<()> {
        let sheet = egg_sheet(win::tray_size()); let first = sheet.frames.first().cloned().unwrap_or_default(); let (a, b) = (self.clone(), self.clone());
        let tray = TrayIconBuilder::with_id("egg").icon(Image::new_owned(first, sheet.size, sheet.size)).tooltip(self.texts().get("app")).show_menu_on_left_click(false)
            .on_tray_icon_event(move |_, e| if matches!(e, TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } | TrayIconEvent::DoubleClick { button: MouseButton::Left, .. }) { let app = a.clone(); tauri::async_runtime::spawn(async move { app.show_window(); }); })
            .on_menu_event(move |_, e| { let app = b.clone(); let id = e.id().as_ref().to_string(); tauri::async_runtime::spawn(async move { match id.as_str() { "open" => app.show_window(), "quit" => app.request_quit(), "stop" => if let Some(m) = app.manager() { let left = m.stop_all().await; app.ask_about_stuck(&m, left).await; }, _ => {} } }); }).build(&self.handle)?;
        *lock(&self.tray) = Some(tray); self.update_tray();
        let app = self.clone(); tauri::async_runtime::spawn(async move { app.animate(sheet).await }); Ok(())
    }
    pub fn update_tray(&self) {
        let (t, n) = (self.texts(), self.manager().map_or(0, |m| m.running_ids().len())); let key = (lock(&self.settings).lang.clone(), n);
        // An open menu is not disturbed when nothing changed.
        let Some(tray) = lock(&self.tray).clone() else { return }; { let mut last = lock(&self.tray_text); if *last == key { return; } *last = key; }
        let _ = tray.set_tooltip(Some(if n > 0 { format!("{}: {}", t.get("app"), t.plural("tray.running", n)) } else { t.get("app").into() }));
        let item = |id: &str, k: &str, on: bool| MenuItemBuilder::with_id(id, t.get(k)).enabled(on).build(&self.handle);
        if let (Ok(open), Ok(stop), Ok(quit)) = (item("open", "tray.open", true), item("stop", "tray.stopAll", n > 0), item("quit", "tray.quit", true)) { if let Ok(menu) = MenuBuilder::new(&self.handle).items(&[&open, &stop]).separator().item(&quit).build() { let _ = tray.set_menu(Some(menu)); } }
    }
    /// Wakes only when the picture changes, and sleeps when the animation is off.
    async fn animate(self: Arc<Self>, sheet: win::Sheet) {
        let steps = sequence(include_str!("../../assets/huevo.json"), "sequence"); let big = win::WindowIcons::new(&egg_sheet(32)); let mut i = 0usize;
        let show = |f: usize| { let tray = lock(&self.tray).clone(); if let (Some(t), Some(p)) = (tray, sheet.frames.get(f)) { let _ = t.set_icon(Some(Image::new_owned(p.clone(), sheet.size, sheet.size))); }
            if let Some(w) = self.window().filter(|w| w.is_visible().unwrap_or(false)) { big.show(hwnd(&w), f); } };
        while !self.is_quitting() {
            if self.still() || steps.is_empty() { show(0); self.egg.notified().await; i = 0; continue; }
            let (f, ms) = steps[i % steps.len()]; show(f); i = (i + 1) % steps.len(); tokio::time::sleep(Duration::from_millis(u64::from(ms))).await;
        }
    }
}
#[cfg(windows)]
fn hwnd(w: &WebviewWindow) -> isize { w.hwnd().map_or(0, |h| h.0 as isize) }
#[cfg(not(windows))]
fn hwnd(_: &WebviewWindow) -> isize { 0 }
fn program_dir() -> Option<PathBuf> { std::env::current_exe().ok()?.parent().map(Into::into) }
pub fn egg_sheet(want: u32) -> win::Sheet {
    let (size, png): (u32, &[u8]) = match want { 0..=17 => (16, include_bytes!("../../assets/huevo-16.png")), 18..=21 => (20, include_bytes!("../../assets/huevo-20.png")), 22..=27 => (24, include_bytes!("../../assets/huevo-24.png")), _ => (32, include_bytes!("../../assets/huevo-32.png")) };
    sheet(png, size)
}
pub fn sheet(png: &[u8], size: u32) -> win::Sheet { Image::from_bytes(png).map_or(win::Sheet { size, frames: vec![] }, |i| win::Sheet::cut(i.rgba(), i.width(), size)) }
pub fn sequence(json: &str, key: &str) -> Vec<(usize, u32)> { serde_json::from_str::<Value>(json).ok().and_then(|v| serde_json::from_value(v.get(key)?.clone()).ok()).unwrap_or_default() }
fn new_http(cache: PathBuf, agent: &str) -> Result<Http> {
    #[cfg(feature = "test-hooks")]
    if let Ok(base) = std::env::var("EGG_HTTP") { return Ok(Http::new(cache, agent)?.with_base(&base)); }
    Http::new(cache, agent)
}
fn new_java(dir: PathBuf, http: Arc<Http>) -> JavaManager {
    #[cfg(feature = "test-hooks")]
    if let Ok(java) = std::env::var("EGG_JAVA") { return JavaManager::with_override(dir, http, PathBuf::from(java)); }
    JavaManager::new(dir, http)
}
