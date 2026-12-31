//! Every call that the page may make. Anything else is refused.
use crate::{app::App, settings, win};
use egg_core::{error::{AppError, Result}, ping, ports, types::ServerType};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::{path::{Path, PathBuf}, sync::Arc};
use tauri::{Manager as _, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

#[tauri::command]
pub async fn api(app: tauri::State<'_, Arc<App>>, window: WebviewWindow, name: String, args: Vec<Value>) -> std::result::Result<Value, String> {
    if window.label() != "main" { return Err("unknown sender".into()); }
    Ok(reply(app.inner(), &name, args).await)
}
pub async fn reply(app: &Arc<App>, name: &str, args: Vec<Value>) -> Value { match call(app, name, &Args(args)).await { Ok(value) => json!({ "ok": true, "value": value }), Err(error) => json!({ "ok": false, "error": error }) } }
struct Args(Vec<Value>);
impl Args {
    fn get<T: DeserializeOwned>(&self, i: usize) -> Result<T> { serde_json::from_value(self.0.get(i).cloned().unwrap_or(Value::Null)).map_err(|e| AppError::unexpected(format!("argument {i}: {e}"))) }
    fn str(&self, i: usize) -> Result<String> { self.get(i) }
}
fn out(v: impl serde::Serialize) -> Result<Value> { serde_json::to_value(v).map_err(AppError::unexpected) }

enum Pick<'a> { Folder(Option<&'a str>), Files(&'static str), File(&'static str), Save(&'static str, String) }
async fn pick(app: &Arc<App>, what: Pick<'_>) -> Vec<PathBuf> {
    #[cfg(feature = "test-hooks")] if let Some(p) = crate::testhost::PICK.lock().ok().and_then(|mut p| p.take()) { app.grant(std::slice::from_ref(&p)); return vec![p]; }
    let (tx, rx) = tokio::sync::oneshot::channel(); let mut d = app.handle.dialog().file(); if let Some(w) = app.handle.get_webview_window("main") { d = d.set_parent(&w); }
    let path = |p: tauri_plugin_dialog::FilePath| p.into_path().ok(); let ext = |d: tauri_plugin_dialog::FileDialogBuilder<tauri::Wry>, e: &'static str| d.add_filter(format!(".{e}"), &[e]);
    match what {
        Pick::Folder(t) => { if let Some(t) = t { d = d.set_title(t); } d.pick_folder(move |p| { let _ = tx.send(p.and_then(path).into_iter().collect::<Vec<_>>()); }); }
        Pick::Files(e) => ext(d, e).pick_files(move |p| { let _ = tx.send(p.unwrap_or_default().into_iter().filter_map(path).collect()); }),
        Pick::File(e) => ext(d, e).pick_file(move |p| { let _ = tx.send(p.and_then(path).into_iter().collect()); }),
        Pick::Save(e, name) => ext(d, e).set_file_name(name).save_file(move |p| { let _ = tx.send(p.and_then(path).into_iter().collect()); }),
    }
    let got = rx.await.unwrap_or_default(); app.grant(&got); got
}
fn show(p: &Path) -> String { p.to_string_lossy().into_owned() }
async fn open_folder(p: &Path) -> Result<Value> { tokio::fs::create_dir_all(p).await.map_err(|e| AppError::io(e, p))?; win::open(&show(p)); Ok(Value::Null) }
fn check_root(p: &str) -> Value {
    let mut at = Path::new(p); while !at.exists() { let Some(up) = at.parent() else { break }; at = up; }
    json!({ "path": p, "cloud": settings::looks_like_cloud(p), "free": egg_core::fsutil::free_space(at).unwrap_or(0) })
}

async fn call(app: &Arc<App>, name: &str, a: &Args) -> Result<Value> {
    // Calls that work before there is a farm.
    match name {
        "ready" => { app.page_ready(); return Ok(Value::Null); }
        "keepPage" => { app.keep_page(a.get(0)?, a.get(1)?); return Ok(Value::Null); }
        "closing" => { app.close_seen(); return Ok(Value::Null); }
        "closeAnswer" => { let (mode, remember): (String, bool) = (a.get(0)?, a.get(1)?); app.close_answer(&mode, remember).await?; return Ok(Value::Null); }
        "toggleFullscreen" => { app.toggle_fullscreen(); return Ok(Value::Null); }
        "setWindow" => { app.set_window(&a.str(0)?); return Ok(Value::Null); }
        "toBackground" => { app.to_background(); return Ok(Value::Null); }
        "openPlayit" => { win::open("https://playit.gg/"); return Ok(Value::Null); }
        "openUpdate" => { if let Some(r) = crate::update::repository() { win::open(&crate::update::page(&r)); } return Ok(Value::Null); }
        "openEula" => { win::open("https://www.minecraft.net/eula"); return Ok(Value::Null); }
        "copy" => { let t = a.str(0)?; return tokio::task::spawn_blocking(move || arboard::Clipboard::new().and_then(|mut c| c.set_text(t))).await.map_err(AppError::unexpected)?.map_err(AppError::unexpected).map(|()| Value::Null); }
        "info" => return Ok(app.info().await),
        "saveSettings" => return app.save_settings(&a.get(0)?).await,
        "pickRoot" => return Ok(pick(app, Pick::Folder(Some(app.texts().get("first.label")))).await.first().map_or(Value::Null, |p| check_root(&show(p)))),
        "checkRoot" => { let p = a.str(0)?; if Path::new(&p) != app.suggested_root() { app.granted(Path::new(&p))?; } return Ok(check_root(&p)); }
        "useRoot" => { let p = PathBuf::from(a.str(0)?); if p != app.suggested_root() { app.granted(&p)?; } app.use_root(&p).await?; return Ok(Value::Null); }
        "openRoot" => { let r = app.settings().root.ok_or_else(|| AppError::unexpected("no root"))?; return open_folder(Path::new(&r)).await; }
        "addresses" => return out(ports::local_addresses()),
        "list" => return match app.manager() { Some(m) => out(m.list().await?), None => Ok(json!([])) },
        "tasks" => return match app.manager() { Some(m) => out(m.active_tasks()), None => Ok(json!([])) },
        "memory" => return match app.manager() { Some(m) => out(m.memory()), None => { let x = egg_core::native::memory(); Ok(json!({ "total": x.total, "free": x.free, "assigned": 0, "running": [] })) } },
        _ => {}
    }
    let m = app.manager().ok_or_else(|| AppError::new("serverGone"))?;
    let id = || a.str(0);
    match name {
        "checkAddress" => { let (id, address) = (id()?, a.str(1)?); if let Some(v) = m.list().await?.into_iter().find(|v| v.id == id && v.state == egg_core::types::ServerState::Online) { let old = v.mc_version.as_str().is_some_and(|v| egg_core::mcversion::before(v, "1.7")); let mut r = ping::ping(&address, std::time::Duration::from_secs(8), old).await?; if let ping::PingResult::Up { version, .. } = &mut r { if version.is_empty() { *version = v.mc_version.as_str().unwrap_or_default().into(); } } out(r) } else { Ok(json!({ "ok": false, "reason": "offline" })) } }
        "cancelTask" => { m.cancel_task(&id()?); Ok(Value::Null) }
        "versions" => { let list = m.versions(a.get::<ServerType>(0)?, a.get(1)?).await?; Ok(json!({ "list": list, "offline": m.offline() })) }
        "builds" => out(m.builds(a.get(0)?, &a.str(1)?).await?),
        "nextPort" => out(m.next_port().await?),
        "checkPort" => out(m.check_port(a.get::<Option<String>>(0)?.as_deref(), &a.str(1)?, a.get(2)?).await?),
        "create" => { let r: egg_core::manager::CreateRequest = a.get(0)?; let player = r.player.clone(); let t = m.create(r)?; if !player.is_empty() { let _ = app.save_settings(&json!({ "lastPlayer": player }).as_object().cloned().unwrap_or_default()).await; } out(t) }
        "leaveOpen" => { m.leave_open(&id()?).await?; Ok(Value::Null) }
        "setUpnp" => { m.set_upnp(&id()?, a.get(1)?).await?; Ok(Value::Null) }
        "start" => out(m.start(&id()?).await?), "stop" => out(m.stop(&id()?).await?), "restart" => out(m.restart(&id()?).await?), "forceStop" => out(m.force_stop(&id()?).await?),
        "send" => out(m.send(&id()?, &a.str(1)?)?), "console" => out(m.console(&id()?)?),
        "settings" => out(m.settings(&id()?).await?), "updateSettings" => out(m.update_settings(&id()?, a.get(1)?).await?), "rawProps" => out(m.raw_props(&id()?).await?), "saveRawProps" => out(m.save_raw_props(&id()?, &a.str(1)?).await?),
        "mods" => out(m.mods(&id()?).await?),
        "addMods" => { let files: Vec<PathBuf> = a.get(1)?; for f in &files { app.granted(f)?; } out(m.add_mods(&id()?, &files).await?) }
        "pickMods" => { let f = pick(app, Pick::Files("jar")).await; out(m.add_mods(&id()?, &f).await?) }
        "setModEnabled" => out(m.set_mod_enabled(&id()?, &a.str(1)?, a.get(2)?).await?), "deleteMod" => out(m.delete_mod(&id()?, &a.str(1)?).await?),
        "searchMods" => out(m.search_mods(&id()?, &a.str(1)?, a.get(2)?).await?), "installMod" => out(m.install_mod(&id()?, &a.str(1)?)?),
        "players" => out(m.players(&id()?).await?), "editPlayer" => out(m.edit_player(&id()?, a.get(1)?, &a.str(2)?, a.get(3)?).await?), "kick" => out(m.kick(&id()?, &a.str(1)?)?),
        "worlds" => out(m.worlds(&id()?).await?),
        "pickWorld" => Ok(pick(app, if a.str(0)? == "zip" { Pick::File("zip") } else { Pick::Folder(None) }).await.first().map_or(Value::Null, |p| json!(show(p)))),
        "importWorld" => { let p = PathBuf::from(a.str(1)?); app.granted(&p)?; out(m.import_world(&id()?, &p, a.get(2)?)?) }
        "exportWorld" => { let (id, name) = (id()?, a.str(1)?); match pick(app, Pick::Save("zip", format!("{name}.zip"))).await.first() { Some(p) => out(m.export_world(&id, &name, p)?), None => Ok(Value::Null) } }
        "useWorld" => out(m.use_world(&id()?, &a.str(1)?).await?), "resetWorld" => out(m.reset_world(&id()?, a.get::<Option<String>>(1)?)?),
        "backups" => out(m.backups(&id()?).await?), "backup" => out(m.backup(&id()?)?), "restore" => out(m.restore(&id()?, &a.str(1)?)?), "deleteBackup" => out(m.delete_backup(&id()?, &a.str(1)?).await?), "openBackups" => open_folder(&m.backup_folder(&id()?)?).await,
        "changeVersion" => out(m.change_version(&id()?, &a.str(1)?, &a.str(2)?)?), "duplicate" => out(m.duplicate(&id()?, &a.str(1)?)?), "remove" => out(m.remove(&id()?, a.get(1)?).await?), "openFolder" => open_folder(&m.dir_of(&id()?)?).await,
        "pickServerFolder" => match pick(app, Pick::Folder(None)).await.first() { Some(p) => { let mut v = out(m.inspect_folder(p).await?)?; v["path"] = json!(show(p)); Ok(v) } None => Ok(Value::Null) },
        "importFolder" => { let p = PathBuf::from(a.str(0)?); app.granted(&p)?; out(m.import_folder(&p, a.get(1)?)?) }
        "firewall" => { let id = id()?; let s = m.list().await?.into_iter().find(|v| v.id == id); let (Some(s), Some(java)) = (s, m.java_path(&id)?) else { return Err(AppError::new("firewallFailed")) }; egg_core::native::allow_in_firewall(&s.name, s.port, &java).await?; Ok(Value::Null) }
        _ => Err(AppError::unexpected(format!("unknown call {name}"))),
    }
}
