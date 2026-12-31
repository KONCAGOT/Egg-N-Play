//! The end-to-end tests of version 2 (tests/real.test.ts), with real Minecraft 26.3 and Forge 66.1.13 servers and the same
//! fake internet. Skipped when their files or Java are not on this PC (EGG_FX, EGG_JAVA).
#![cfg(feature = "test-hooks")]
#![allow(clippy::unwrap_used)]
mod manager_support;
mod net_support;
use egg_core::{manager::CreateRequest, ping::{ping, PingResult}, players::{PlayerList, offline_uuid}, process::tps_command, properties::Properties, types::{ServerState::{Error, Online, Stopped}, ServerType}};
use manager_support::*;
use net_support::{fx, java, mock, names, Mock};
use serde_json::{json, Value};
use std::{fs, path::{Path, PathBuf}, time::{Duration, Instant}};

const LIMIT: Duration = Duration::from_secs(8);
fn request(o: Value) -> CreateRequest {
    let mut r = json!({
        "name": "Trigo", "type": "vanilla", "mcVersion": "26.3", "build": "26.3", "ramMin": 512, "ramMax": 1024, "port": 25601, "ip": "",
        "props": { "online-mode": "false", "view-distance": "3", "simulation-distance": "3", "motd": "¡Hola, compañía!", "white-list": "false", "pvp": "false", "enable-command-block": "true" }, "rules": { "pvp": false, "commandBlocks": false }, "player": "", "eula": true,
    });
    for (k, v) in o.as_object().unwrap() { r[k] = v.clone(); }
    serde_json::from_value(r).unwrap()
}
async fn answers(port: u16) -> String {
    for i in 0.. { match ping(&format!("127.0.0.1:{port}"), LIMIT, false).await.unwrap() { PingResult::Up { version, .. } => return version, PingResult::Down(why) => { assert!(i < 6, "{port}: {why:?}"); tokio::time::sleep(MS(700)).await; } } }
    unreachable!()
}
struct Real { f: Farm, net: Mock, a: String, b: String }
impl Real {
    fn prop(&self, id: &str, key: &str) -> Option<String> { Properties::parse(&self.f.read(id, "server.properties")).get(key).map(String::from) }
    async fn said(&self, id: &str, what: &str) { for _ in 0..300 { if self.f.console(id).iter().any(|l| l.contains(what)) { return; } tokio::time::sleep(MS(100)).await; } panic!("{what}: {:?}", self.f.console(id)); }
    async fn set(&self, id: &str, v: Value) { self.f.m.update_settings(id, patch(v)).await.unwrap(); }

    async fn creates_a_vanilla_server_and_writes_only_settings_that_it_supports(&mut self) {
        let m = &self.f.m;
        assert_eq!(code(m.create(request(json!({"eula": false})))), "eulaNeeded");
        assert_eq!(code(m.create(request(json!({"ip": "8.8.8.8"})))), "ipNotMine");
        self.a = self.f.made(m.create(request(json!({})))).await;
        let a = &self.a;
        assert_eq!(["view-distance", "server-port", "pvp", "enable-command-block", "motd"].map(|k| self.prop(a, k)), [Some("3"), Some("25601"), None, None, Some("¡Hola, compañía!")].map(|v| v.map(String::from)));
        assert_eq!(m.settings(a).await.unwrap().rule_keys, ["pvp", "commandBlocks"]);
        assert_eq!(code(m.create(request(json!({})))), "nameTaken");
    }
    async fn creates_a_forge_server_through_its_installer(&mut self) {
        self.b = self.f.made(self.f.m.create(request(json!({"name": "Calabaza", "type": "forge", "build": "66.1.13", "port": 25602, "props": {"view-distance": "4", "simulation-distance": "3", "white-list": "false"}})))).await;
        assert!(!names(&self.f.m.dir_of(&self.b).unwrap()).iter().any(|n| n.contains("instalador")));
    }
    async fn runs_both_at_once_and_stopping_one_leaves_the_other_online(&mut self) {
        let (f, a, b) = (&self.f, &self.a, &self.b);
        let (x, y) = tokio::join!(f.m.start(a), f.m.start(b));
        x.unwrap(); y.unwrap();
        f.wait(a, Online).await; f.wait(b, Online).await;
        assert_eq!(answers(25601).await, "26.3");
        assert!(answers(25602).await.contains("26.3"));
        tokio::time::sleep(MS(4000)).await;
        let v = f.m.list().await.unwrap();
        assert!(v[0].stats.ram > 100_000_000 && v[1].stats.ram > 100_000_000);
        assert!(v[1].stats.tps.unwrap() > 5.0 && v[0].stats.tps.is_none(), "{:?}", v[1].stats);
        assert!(!f.console(b).iter().any(|l| l.contains("TPS")), "the TPS question stays hidden");
        assert!(f.console(a).iter().any(|l| l.contains("pvp") && l.contains("false") && !l.starts_with('>')) && !f.console(a).iter().any(|l| l.contains("HERE")));
        assert!(f.m.stop(a).await.unwrap());
        assert_eq!(f.m.list().await.unwrap().iter().map(|v| v.state).collect::<Vec<_>>(), [Stopped, Online]);
        answers(25602).await;
    }
    async fn changes_wait_for_the_restart_and_never_touch_the_other_server(&mut self) {
        let (f, a, b) = (&self.f, &self.a, &self.b);
        let before = [f.read(a, "server.properties"), f.read(a, "granja.json")];
        self.set(b, json!({"ramMax": 1100, "props": {"server-port": "25603", "server-ip": "127.0.0.1", "view-distance": "5"}})).await;
        assert_eq!(self.prop(b, "server-port").unwrap(), "25602");
        assert!(f.view(b).await.restart_needed);
        assert!(f.m.restart(b).await.unwrap());
        f.wait(b, Online).await;
        answers(25603).await;
        assert_eq!([self.prop(b, "server-port"), self.prop(b, "view-distance")], [Some("25603".into()), Some("5".into())]);
        let v = f.view(b).await;
        assert!(!v.restart_needed && v.lan.is_none());
        assert_eq!([f.read(a, "server.properties"), f.read(a, "granja.json")], before);
    }
    async fn refuses_a_port_that_somebody_uses(&mut self) {
        let (m, a) = (&self.f.m, &self.a);
        self.set(a, json!({"props": {"server-port": "25603"}})).await;
        assert_eq!(code(m.start(a).await), "portOtherServer");
        assert_eq!(m.check_port(Some(a), "", 25603.0).await.unwrap().name.unwrap(), "Calabaza");
        let door = std::net::TcpListener::bind("0.0.0.0:25604").unwrap();
        self.set(a, json!({"props": {"server-port": "25604"}})).await;
        let t = Instant::now();
        assert_eq!(code(m.start(a).await), "portInUse");
        assert!(t.elapsed() > MS(1500), "it tries again before it gives up");
        drop(door);
        self.set(a, json!({"props": {"server-port": "25601"}})).await;
    }
    async fn backs_up_a_running_server_and_restores_the_world(&mut self) {
        let (f, a) = (&self.f, &self.a);
        assert!(f.m.stop(&self.b).await.unwrap());
        f.online(a).await;
        f.m.send(a, "time set 6000").unwrap(); f.m.send(a, "scoreboard objectives add cosecha dummy \"Cosecha buena\"").unwrap();
        self.said(a, "Created new objective").await;
        let zip = f.made(f.m.backup(a)).await;
        let last = |t: &str| f.console(a).iter().rposition(|l| l == t).unwrap();
        assert!(last("> save-on") > last("> save-all flush"));
        f.m.send(a, "scoreboard objectives remove cosecha").unwrap();
        self.said(a, "Removed objective").await;
        assert_eq!(code(f.m.restore(a, &zip)), "stopFirst");
        assert!(f.m.stop(a).await.unwrap());
        f.end(f.m.restore(a, &zip)).await.unwrap();
        assert_eq!(f.m.backups(a).await.unwrap().len(), 2);
        f.online(a).await;
        f.m.send(a, "scoreboard objectives list").unwrap();
        self.said(a, "Cosecha buena").await;
        assert!(f.m.stop(a).await.unwrap());
    }
    async fn players_by_file_when_stopped_and_by_command_when_online(&mut self) {
        let (f, a) = (&self.f, &self.a);
        let edit = async |name: &str, add| f.m.edit_player(a, PlayerList::Ops, name, add).await;
        let ops = async || f.m.players(a).await.unwrap().lists.ops;
        self.set(a, json!({"props": {"online-mode": "true"}})).await;
        edit("Farmer_01", true).await.unwrap();
        assert_eq!(ops().await[0]["uuid"], "0f0e1d2c-3b4a-4958-8776-655443322110");
        assert_eq!([code(edit("NoExiste123", true).await), code(edit("x; stop", true).await)], ["noSuchPlayer", "badPlayerName"]);
        edit("Farmer_01", false).await.unwrap();
        self.set(a, json!({"props": {"online-mode": "false"}})).await;
        edit("Farmer_01", true).await.unwrap();
        assert_eq!(ops().await[0]["uuid"], json!(offline_uuid("Farmer_01")));
        // Without internet the server cannot ask Mojang for the name, so it gets the cache that a connected server would have.
        fs::write(f.path(a, "usercache.json"), json!([{"uuid": ops().await[0]["uuid"], "name": "Farmer_01", "expiresOn": "2099-01-01 00:00:00 +0000"}]).to_string()).unwrap();
        f.online(a).await;
        edit("Farmer_01", false).await.unwrap();
        assert!(ops().await.is_empty());
        assert!(f.m.stop(a).await.unwrap());
    }
    async fn mods_load_in_real_forge_and_come_with_their_dependencies(&mut self) {
        let (f, b) = (&self.f, &self.b);
        f.m.add_mods(b, &[fx().join("mod.jar")]).await.unwrap();
        assert!(f.m.mods(b).await.unwrap()[0].warning.is_none());
        f.online(b).await;
        assert!(f.m.stop(b).await.unwrap());
        f.m.set_mod_enabled(b, "mod.jar", false).await.unwrap();
        assert!(!f.m.mods(b).await.unwrap()[0].enabled);
        assert_eq!(f.end(f.m.install_mod(b, "AAA1")).await.unwrap(), json!(["Extra Orchard", "Root Library"]));
        let mut have = f.m.search_mods(b, "", 0).await.unwrap().installed;
        have.sort();
        assert_eq!(have, ["AAA1", "BBB2"]);
        for x in ["AAA1.jar", "BBB2.jar"] { f.m.delete_mod(b, x).await.unwrap(); }
        assert!(f.m.delete_mod(b, "../granja.json").await.is_err());
    }
    async fn a_crash_says_its_cause_and_the_automatic_restart_brings_it_back(&mut self) {
        let (f, a) = (&self.f, &self.a);
        self.set(a, json!({"jvmArgs": "-XX:+NoExisteEsto"})).await;
        f.m.start(a).await.unwrap();
        f.wait(a, Error).await;
        f.until("the diagnosis", |s| s.iter().any(|e| matches!(e, egg_core::manager::Event::Notice { code: "crashed", .. })).then_some(())).await;
        assert_eq!(f.view(a).await.findings[0].code, "badJvmArg");
        self.set(a, json!({"jvmArgs": "", "autoRestart": true})).await;
        f.online(a).await;
        kill(f.m.pid(a).unwrap());
        f.wait(a, Error).await;
        f.wait(a, Online).await;
        assert!(f.m.stop(a).await.unwrap());
        self.set(a, json!({"autoRestart": false})).await;
    }
    async fn worlds_go_out_come_in_and_start_again(&mut self) {
        let (f, a, out) = (&self.f, &self.a, self.f.root.join("mundo.zip"));
        f.end(f.m.export_world(a, "world", &out)).await.unwrap();
        let n = f.made(f.m.import_world(a, &out, false)).await;
        let list = async || f.m.worlds(a).await.unwrap().into_iter().map(|w| (w.name, w.active)).collect::<Vec<_>>();
        assert_eq!(list().await, [(n, true), ("world".into(), false)]);
        f.m.use_world(a, "world").await.unwrap();
        f.trashed.lock().unwrap().clear();
        f.end(f.m.reset_world(a, Some("semilla".into()))).await.unwrap();
        assert_eq!(*f.trashed.lock().unwrap(), ["world"]);
        f.end(f.m.import_world(a, &out, true)).await.unwrap();
        assert!(list().await.contains(&("world".into(), true)));
        assert_eq!(code(f.end(f.m.import_world(a, &fx().join("mod.jar"), false)).await), "notAWorld");
    }
    async fn another_version_keeps_the_settings_and_a_full_backup_undoes_it(&mut self) {
        let (f, a) = (&self.f, &self.a);
        f.end(f.m.change_version(a, "26.4.1", "26.4.1")).await.unwrap();
        let v = f.view(a).await;
        assert_eq!((v.mc_version, v.port), (json!("26.4.1"), 25601));
        assert_eq!(f.m.settings(a).await.unwrap().props["view-distance"], "3");
        let full = f.m.backups(a).await.unwrap().into_iter().find(|x| x.full).unwrap();
        assert_eq!(full.mc, "26.3");
        f.end(f.m.restore(a, &full.file)).await.unwrap();
        assert_eq!(f.view(a).await.mc_version, "26.3");
        f.online(a).await;
        assert!(f.m.stop(a).await.unwrap());
    }
    async fn a_bad_download_or_a_cancel_leaves_nothing_behind(&mut self) {
        let f = &self.f;
        self.net.control("state?corrupt=1").await;
        assert_eq!(code(f.end(f.m.create(request(json!({"name": "Mala", "port": 25610})))).await), "badChecksum");
        self.net.control("state?corrupt=0&slowMs=40").await;
        let t = f.m.create(request(json!({"name": "Cancelada", "port": 25611}))).unwrap();
        tokio::time::sleep(MS(500)).await;
        f.m.cancel_task(&t);
        assert_eq!(code(f.end(Ok(t)).await), "cancelled");
        self.net.control("state?slowMs=0").await;
        assert!(names(&f.root.join("temporal")).is_empty());
        assert_eq!(f.m.list().await.unwrap().len(), 2);
    }
    async fn duplicate_import_delete_and_open_again(mut self) -> Farm {
        let (f, a) = (&self.f, &self.a);
        let c = f.made(f.m.duplicate(a, "Trigo copia")).await;
        assert_ne!(f.view(&c).await.port, 25601);
        let ext = tempfile::tempdir().unwrap();
        copy(&fx().join("forge"), ext.path());
        fs::write(ext.path().join("user_jvm_args.txt"), "# nota\n-Xmx3G -XX:+UseZGC\n").unwrap();
        let info = serde_json::to_value(f.m.inspect_folder(ext.path()).await.unwrap()).unwrap();
        assert_eq!([&info["type"], &info["mcVersion"], &info["build"], &info["eula"]], [&json!("forge"), &json!("26.3"), &json!("66.1.13"), &json!(false)]);
        let d = f.made(f.m.import_folder(ext.path(), serde_json::from_value(json!({"name": "Importado", "type": "forge", "mcVersion": "26.3", "build": "66.1.13", "eula": true, "trust": true, "keepArguments": false})).unwrap())).await;
        let s = f.m.settings(&d).await.unwrap();
        assert_eq!((s.ram_max, s.jvm_args), (json!(3072), json!("-XX:+UseZGC")));
        assert!(!ext.path().join("granja.json").exists());
        assert_eq!(f.m.inspect_folder(&f.m.dir_of(a).unwrap()).await.unwrap().kind, Some(ServerType::Vanilla));
        f.m.remove(&c, true).await.unwrap();
        self.f = self.f.reopen().await;
        assert_eq!(self.f.m.list().await.unwrap().into_iter().map(|v| v.name).collect::<Vec<_>>(), ["Trigo", "Calabaza", "Importado"]);
        self.f
    }
}
fn copy(from: &Path, to: &Path) { fs::create_dir_all(to).unwrap(); for e in fs::read_dir(from).unwrap().flatten() { let t: PathBuf = to.join(e.file_name()); if e.path().is_dir() { copy(&e.path(), &t); } else { fs::copy(e.path(), t).unwrap(); } } }
/// Ends a program as the Task Manager does.
fn kill(pid: u32) {
    #[cfg(unix)]
    let done = std::process::Command::new("kill").args(["-9", &pid.to_string()]).status();
    #[cfg(windows)]
    let done = std::process::Command::new("taskkill").args(["/F", "/PID", &pid.to_string()]).status();
    assert!(done.unwrap().success());
}

/// One after another, because each one uses what the one before left.
#[tokio::test(flavor = "multi_thread")]
async fn real_servers() {
    if std::env::var_os("EGG_JAVA").is_none() { std::env::set_var("EGG_JAVA", "/usr/lib/jvm/java-25-openjdk-amd64/bin/java"); }
    if !java().exists() || !fx().join("forge").exists() || !fx().join("vanilla/server.jar").exists() { eprintln!("SKIPPED: no real server files or Java"); return; }
    std::env::set_var("EGG_FAKE_FORGE", fx().join("forge"));
    assert_eq!(tps_command(ServerType::Forge), Some("forge tps"));
    let (d, net) = (tempfile::tempdir().unwrap(), mock().await);
    let f = Farm::open(d.path(), Options { base: net.base.clone(), java: Some(java()), stop: MS(90_000), stats: MS(500), save: MS(120_000), trash: MS(0) }).await;
    let mut r = Real { f, net, a: String::new(), b: String::new() };
    macro_rules! step { ($($name:ident)*) => { $(let t = Instant::now(); r.$name().await; eprintln!("{:>6.1} s  {}", t.elapsed().as_secs_f32(), stringify!($name));)* } }
    step! {
        creates_a_vanilla_server_and_writes_only_settings_that_it_supports
        creates_a_forge_server_through_its_installer
        runs_both_at_once_and_stopping_one_leaves_the_other_online
        changes_wait_for_the_restart_and_never_touch_the_other_server
        refuses_a_port_that_somebody_uses
        backs_up_a_running_server_and_restores_the_world
        players_by_file_when_stopped_and_by_command_when_online
        mods_load_in_real_forge_and_come_with_their_dependencies
        a_crash_says_its_cause_and_the_automatic_restart_brings_it_back
        worlds_go_out_come_in_and_start_again
        another_version_keeps_the_settings_and_a_full_backup_undoes_it
        a_bad_download_or_a_cancel_leaves_nothing_behind
    }
    let f = r.duplicate_import_delete_and_open_again().await;
    assert!(f.m.stop_all().await.is_empty());
}
