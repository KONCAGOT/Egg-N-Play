//! What a server has inside: backups, worlds, mods and players.
use super::*;
use crate::{
    backups::{list_backups, make_backup, prune, restore_into, skip_always, BackupInfo, BackupKind},
    diagnose::JsRe,
    fsutil::{inside, read_zip_texts, walk, with_suffix, Skip},
    jsstr::{iso_now, json_parse},
    mcversion::before,
    mods::{self, ModInfo, SearchResult},
    players::{edit_list, list_command, lookup_player, read_players, valid_name, PlayerEntry, PlayerList, PlayerLists},
    worlds::{self, WorldInfo},
};
use std::sync::LazyLock;

static SAVED: LazyLock<JsRe> = LazyLock::new(|| JsRe::ignore_case(r"Saved the (?:game|world)|Save complete"));

#[derive(Debug, Clone, Serialize)]
pub struct Found { #[serde(flatten)] pub found: SearchResult, pub installed: Vec<String> }
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Players { pub online: Vec<String>, #[serde(flatten)] pub lists: PlayerLists, pub first_players: Vec<String> }

/// Runs work that cannot move between threads: the compiler does not accept `mods::list_mods` inside a task.
async fn aside<T: Send + 'static, F: Future<Output = Result<T>>>(f: impl FnOnce() -> F + Send + 'static) -> Result<T> { blocking(move || Handle::current().block_on(f())).await }

/// While it lives, the server keeps its world still. Whatever happens after, saving comes back on.
struct Paused(ServerProcess);
impl Drop for Paused { fn drop(&mut self) { if self.0.running() { self.0.send("save-on"); } } }

fn mc_of(e: &Entry) -> String { e.st().meta.str("mcVersion").into() }
fn same_name(p: &Value, name: &str) -> bool { p.get("name").and_then(Value::as_str).is_some_and(|n| n.to_lowercase() == name.to_lowercase()) }
fn list_of(l: &PlayerLists, which: PlayerList) -> &[Value] { match which { PlayerList::Ops => &l.ops, PlayerList::Whitelist => &l.whitelist, PlayerList::Banned => &l.banned } }

/// The size and the two tables at the start of each region. The second table has the time of each piece, so every write shows.
/// The dates of the files do not help: Windows may not update them until they are closed.
fn regions_now(dir: &Path) -> Vec<(String, u64, Vec<u8>)> {
    use std::io::Read;
    let skip: Skip = Arc::new(|r| skip_always(r) || ["libraries", "versions", "mods", "plugins"].contains(&r));
    walk(dir, Some(&skip)).into_iter().filter(|f| f.rel.ends_with(".mca")).map(|f| {
        let mut head = Vec::new();
        let size = std::fs::File::open(&f.abs).and_then(|mut x| { x.by_ref().take(8192).read_to_end(&mut head)?; Ok(x.metadata()?.len()) }).unwrap_or(f.size);
        (f.rel, size, head)
    }).collect()
}

impl Manager {
    // ---- Backups ----
    pub async fn backups(&self, id: &str) -> Result<Vec<BackupInfo>> { Ok(list_backups(&self.backup_dir(&*self.entry(id)?)).await) }

    /// An online server writes everything to disk and stops saving until the result is dropped. A stopped one needs nothing.
    async fn hold_still(&self, e: &Entry, on_progress: &OnProgress) -> Result<Option<Paused>> {
        let live = e.proc.state() == ServerState::Online;
        if !live { return if e.proc.running() { Err(AppError::new("waitForState").with("name", e.name())) } else { Ok(None) }; }
        on_progress(Progress::stage("savingWorld"));
        let paused = Paused(e.proc.clone());
        e.proc.send("save-off");
        let saved = e.proc.wait_for(|t| SAVED.test(t).then_some(()), self.d.save_timeout);
        let old = before(e.st().meta.str("mcVersion"), "1.7.10");
        e.proc.send(if old { "save-all" } else { "save-all flush" });
        saved.await.ok_or_else(|| AppError::new("saveTimeout").with("name", e.name()))?;
        if before(e.st().meta.str("mcVersion"), "1.14") { self.settled(e).await?; }
        Ok(Some(paused))
    }
    /// Servers from before 1.14 say that the world is saved while another thread still writes it.
    /// It has ended when no region has changed for a while.
    async fn settled(&self, e: &Entry) -> Result<()> {
        let until = Instant::now() + self.d.save_timeout * 10;
        let (mut last, mut quiet) = (None, 0);
        while quiet < 3 {
            if Instant::now() > until { return Err(AppError::new("saveTimeout").with("name", e.name())); }
            let dir = e.dir.clone();
            let now = Some(blocking(move || Ok(regions_now(&dir))).await?);
            quiet = if now == last { quiet + 1 } else { 0 };
            last = now;
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        Ok(())
    }
    pub(super) async fn backup_now(&self, e: &Entry, kind: BackupKind, full: bool, on_progress: &OnProgress, cancel: &CancellationToken) -> Result<String> {
        let _paused = self.hold_still(e, on_progress).await?;
        let (dir, mc) = (self.backup_dir(e), e.st().meta.str("mcVersion").to_owned());
        let file = make_backup(&e.dir, &dir, kind, &mc, full, on_progress, cancel).await?;
        { let disk = e.disk().await?; e.edit(&disk, |m| m.set("lastBackupAt", iso_now())).await?; }
        let keep = object(&e.st().meta, "backup").get("keep").and_then(Value::as_f64).unwrap_or(5.0);
        prune(&dir, keep).await?;
        Ok(file)
    }
    pub(super) fn begin_backup(self: &Arc<Self>, e: &Arc<Entry>, kind: BackupKind) -> Result<(String, Done)> {
        let (name, own) = (self.claim(e, "backup", false)?, e.clone());
        Ok(self.run_task("backup", name, Some(e.clone()), true, move |me, p, c| async move { me.backup_now(&own, kind, false, &p, &c).await.map(Value::from) }))
    }
    pub fn backup(self: &Arc<Self>, id: &str) -> Result<String> { Ok(self.begin_backup(&self.entry(id)?, BackupKind::Manual)?.0) }
    pub async fn delete_backup(&self, id: &str, file: &str) -> Result<()> { let p = inside(&self.backup_dir(&*self.entry(id)?), file)?; (self.d.trash)(p).await }
    pub fn restore(self: &Arc<Self>, id: &str, file: &str) -> Result<String> {
        let file = file.to_owned();
        self.on_server("restore", id, true, false, |me, e, p, _| async move { me.restore_now(&e, &file, &p).await.map(|()| Value::Null) })
    }
    async fn restore_now(&self, e: &Entry, file: &str, on_progress: &OnProgress) -> Result<()> {
        let dir = self.backup_dir(e);
        let zip = inside(&dir, file)?;
        let info = list_backups(&dir).await.into_iter().find(|b| b.file == file).ok_or_else(|| AppError::new("backupGone"))?;
        let mc = e.st().meta.str("mcVersion").to_owned();
        if !info.full && is_release(&info.mc) && is_release(&mc) && compare_versions(&info.mc, &mc).is_gt() { return Err(AppError::new("backupNewer").with("version", info.mc)); }
        let bad = || AppError::new("badZip").with("file", file);
        let said = read_zip_texts(&zip, |n| n == META).await?.remove(META).ok_or_else(bad)?;
        let saved = match json_parse(&said) { Some(Value::Object(o)) => o, Some(Value::Null) => return Err(bad()), _ => return Err(AppError::unexpected(format!("{META} is not valid in {file}"))) };
        let keep = with_suffix(&zip, ".restaurando");
        // The safety copy below may prune old backups, so the chosen one is held aside first.
        tokio::fs::copy(&zip, &keep).await.at(&zip)?;
        let done = self.swap_in(e, &keep, info.full, &saved, on_progress).await;
        remove_tree(&keep).await?;
        done?;
        let mut st = e.st();
        st.error = None; st.findings.clear();
        Ok(())
    }
    async fn swap_in(&self, e: &Entry, zip: &Path, full: bool, saved: &Map<String, Value>, on_progress: &OnProgress) -> Result<()> {
        self.backup_now(e, BackupKind::Restaurar, full, on_progress, &CancellationToken::new()).await?;
        let _disk = e.disk().await?;
        let mut m = e.meta();
        if full { for k in ["type", "mcVersion", "build", "launch", "javaMajor", "supportedKeys"] { match saved.get(k) { Some(v) => m.set(k, v.clone()), None => m.unset(k) } } }
        m.set("pending", json!({}));
        let text = pretty(&m.0);
        let done = restore_into(&e.dir, zip, full, &text, on_progress).await;
        // It may fail when only the cleaning was left. What counts is what the folder says now.
        if done.is_ok() || tokio::fs::read(e.dir.join(META)).await.is_ok_and(|now| now == text.as_bytes()) { e.st().meta = m; }
        done
    }

    // ---- Worlds ----
    async fn level_name(e: &Arc<Entry>) -> Result<String> { let n = text(&e.effective().await?, "level-name"); Ok(if n.is_empty() { "world".into() } else { n }) }
    /// The active world when it is about to be thrown away. An imported server.properties may name a folder outside of the server.
    async fn own_world(e: &Arc<Entry>) -> Result<String> {
        let name = Self::level_name(e).await?;
        let (dir, at) = (inside(&e.dir, "")?, inside(&e.dir, &name.replace('\\', "/")));
        if at.is_ok_and(|p| p != dir) { Ok(name) } else { Err(AppError::new("badValue").with("key", "level-name").with("value", name)) }
    }
    pub async fn worlds(&self, id: &str) -> Result<Vec<WorldInfo>> { let e = self.entry(id)?; worlds::list_worlds(&e.dir, &Self::level_name(&e).await?).await }
    async fn discard_world(&self, e: &Entry, name: &str) -> Result<()> { for f in worlds::world_folders(&e.dir, name) { (self.d.trash)(e.dir.join(f)).await?; } Ok(()) }
    fn one_prop(key: &str, value: &str) -> SettingsPatch { SettingsPatch { props: Some(Map::from_iter([(key.to_owned(), value.into())])), ..SettingsPatch::default() } }
    /// Adds a world. With `replace`, the active world goes to the Recycle Bin after a backup and the new one takes its place.
    pub fn import_world(self: &Arc<Self>, id: &str, source: &Path, replace: bool) -> Result<String> {
        let source = source.to_path_buf();
        self.on_server("importWorld", id, true, false, move |me, e, p, _| async move {
            let active = if replace { Self::own_world(&e).await? } else { Self::level_name(&e).await? };
            if replace { me.backup_now(&e, BackupKind::Mundo, false, &p, &CancellationToken::new()).await?; }
            let added = worlds::import_world(&e.dir, &source, &p).await?;
            if replace {
                me.discard_world(&e, &active).await?;
                worlds::rename_world(&e.dir, &added, &active).await?;
                return Ok(active.into());
            }
            me.update_settings(&e.id, Self::one_prop("level-name", &added)).await?;
            Ok(added.into())
        })
    }
    pub async fn use_world(&self, id: &str, name: &str) -> Result<()> {
        let e = self.entry(id)?;
        e.must_be_stopped()?;
        if !inside(&e.dir, name)?.join("level.dat").exists() { return Err(AppError::new("notAWorld").with("file", name)); }
        self.update_settings(id, Self::one_prop("level-name", name)).await
    }
    pub fn export_world(self: &Arc<Self>, id: &str, name: &str, zip: &Path) -> Result<String> {
        let (name, zip) = (name.to_owned(), zip.to_path_buf());
        self.on_server("exportWorld", id, false, false, move |me, e, p, _| async move {
            let _paused = me.hold_still(&e, &p).await?;
            worlds::export_world(&e.dir, &name, &zip, &p).await.map(|()| Value::Null)
        })
    }
    pub fn reset_world(self: &Arc<Self>, id: &str, seed: Option<String>) -> Result<String> {
        self.on_server("resetWorld", id, true, false, move |me, e, p, _| async move {
            let active = Self::own_world(&e).await?;
            me.backup_now(&e, BackupKind::Mundo, false, &p, &CancellationToken::new()).await?;
            me.discard_world(&e, &active).await?;
            let knows = texts(&e.st().meta, "supportedKeys").iter().any(|k| k == "level-seed");
            if let Some(s) = seed.filter(|_| knows) { me.update_settings(&e.id, Self::one_prop("level-seed", &s)).await?; }
            Ok(Value::Null)
        })
    }

    // ---- Mods ----
    fn mods_of(&self, id: &str) -> Result<(Arc<Entry>, ServerType, String)> { let e = self.entry(id)?; let m = e.meta(); Ok((e, m.typed("type")?, m.str("mcVersion").into())) }
    pub async fn mods(&self, id: &str) -> Result<Vec<ModInfo>> { let (e, kind, mc) = self.mods_of(id)?; aside(move || async move { mods::list_mods(&e.dir, kind, &mc).await }).await }
    pub async fn add_mods(&self, id: &str, files: &[PathBuf]) -> Result<Vec<ModInfo>> {
        let (e, kind, mc) = self.mods_of(id)?;
        let _disk = e.disk().await?;
        let mut out = vec![];
        for f in files { out.push(mods::add_mod(&e.dir, kind, &mc, f).await?); }
        Ok(out)
    }
    pub async fn set_mod_enabled(&self, id: &str, file: &str, on: bool) -> Result<()> {
        let (e, kind, _) = self.mods_of(id)?;
        let _disk = e.disk().await?;
        e.must_be_stopped()?;
        mods::set_mod_enabled(&e.dir, kind, file, on).await
    }
    pub async fn delete_mod(&self, id: &str, file: &str) -> Result<()> {
        let (e, kind, _) = self.mods_of(id)?;
        let _disk = e.disk().await?;
        e.must_be_stopped()?;
        let folder = mods::mod_folder(kind).ok_or_else(|| AppError::unexpected("this server has no mods folder"))?;
        (self.d.trash)(inside(&e.dir.join(folder), file)?).await
    }
    pub async fn search_mods(&self, id: &str, query: &str, offset: u64) -> Result<Found> {
        let (e, kind, mc) = self.mods_of(id)?;
        Ok(Found { found: mods::search_modrinth(&self.d.http, kind, &mc, query, offset).await?, installed: mods::installed_projects(&e.dir, kind).await })
    }
    pub fn install_mod(self: &Arc<Self>, id: &str, project: &str) -> Result<String> {
        let project = project.to_owned();
        self.on_server("installMod", id, false, true, move |me, e, p, c| async move {
            let (kind, mc) = { let st = e.st(); (st.meta.typed("type")?, st.meta.str("mcVersion").to_owned()) };
            aside(move || async move { mods::install_from_modrinth(&me.d.http, &e.dir, kind, &mc, &project, &p, &c).await.map(Value::from) }).await
        })
    }

    // ---- Players ----
    pub async fn players(&self, id: &str) -> Result<Players> {
        let e = self.entry(id)?;
        let lists = read_players(&e.dir, &mc_of(&e)).await;
        let first_players = texts(&e.st().meta, "firstPlayers");
        Ok(Players { online: e.proc.players(), lists, first_players })
    }
    pub async fn edit_player(&self, id: &str, list: PlayerList, name: &str, add: bool) -> Result<()> {
        let e = self.entry(id)?;
        if !valid_name(name) { return Err(AppError::new("badPlayerName").with("name", name)); }
        if e.proc.state() == ServerState::Online {
            e.proc.send(&list_command(list, name, add));
            // The server updates its own file. Wait until it shows the change, so the screen never lags behind.
            for _ in 0..25 {
                tokio::time::sleep(Duration::from_millis(200)).await;
                if list_of(&read_players(&e.dir, &mc_of(&e)).await, list).iter().any(|p| same_name(p, name)) == add { return Ok(()); }
            }
            return Err(AppError::new("playerNotChanged").with("name", name));
        }
        e.must_be_stopped()?;
        let known = list_of(&read_players(&e.dir, &mc_of(&e)).await, list).iter().find(|p| same_name(p, name)).cloned();
        let player = match known {
            Some(p) => serde_json::from_value::<PlayerEntry>(p).map_err(AppError::unexpected)?,
            None => lookup_player(&self.d.http, name, e.effective().await?.get("online-mode").and_then(Value::as_str) != Some("false")).await?,
        };
        let _disk = e.disk().await?;
        // It may have started while Mojang answered, and then it would write over this file.
        e.must_be_stopped()?;
        edit_list(&e.dir, &mc_of(&e), list, &player, add).await
    }
    pub fn kick(&self, id: &str, name: &str) -> Result<()> {
        let e = self.entry(id)?;
        if e.proc.state() != ServerState::Online { return Err(AppError::new("mustBeOnline").with("name", e.name())); }
        if !e.proc.players().iter().any(|p| p == name) { return Err(AppError::new("badPlayerName").with("name", name)); }
        e.proc.send(&format!("kick {name}"));
        Ok(())
    }
}
