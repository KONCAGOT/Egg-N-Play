//! Servers from before 2014, and the router that lets friends in, with a pretend one (tests/router.mjs).
#![cfg(feature = "test-hooks")]
#![allow(clippy::unwrap_used)]
mod manager_support;
mod net_support;
use egg_core::{manager::{CreateRequest, DoorState}, players::PlayerList, types::ServerState::{Online, Stopped}, upnp::Fail};
use manager_support::*;
use net_support::Site;
use serde_json::{json, Value};
use sha1::Digest;
use std::{fs, io::{BufRead, BufReader, Read}, process::{Child, Command, Stdio}};

const LIST: [(&str, &str, &str); 10] = [("26.3", "release", "2026-09-15"), ("1.13.2", "release", "2018-10-22"), ("1.12.2", "release", "2017-09-18"), ("1.7.10", "release", "2014-06-26"), ("14w20a", "snapshot", "2014-05-15"), ("1.6.4", "release", "2013-09-19"), ("1.2.5", "release", "2012-03-29T22:00:00+00:00"), ("12w08a", "snapshot", "2012-02-23"), ("1.2.4", "release", "2012-03-22"), ("b1.7.3", "old_beta", "2011-07-08")];
async fn mojang() -> Site {
    let (old, new, medium, early) = (b"viejo".to_vec(), b"nuevo".to_vec(), b"medio".to_vec(), b"pronto".to_vec());
    let sum = |b: &[u8]| hex::encode(sha1::Sha1::digest(b));
    let (a, b, c, d) = (sum(&old), sum(&new), sum(&medium), sum(&early));
    let of = move |jar: &str, sum: &str, day: &str| net_support::json(json!({"releaseTime": day, "javaVersion": {"majorVersion": 8}, "downloads": {"server": {"sha1": sum, "size": 5, "url": format!("https://piston-data.mojang.com/{jar}.jar")}}}));
    Site::new(move |p| match p {
        "/piston-meta.mojang.com/mc/game/version_manifest_v2.json" => net_support::json(json!({"versions": LIST.map(|(id, kind, day)| json!({"id": id, "type": kind, "releaseTime": day, "url": format!("https://piston-meta.mojang.com/v/{id}")}))})),
        "/piston-meta.mojang.com/v/1.6.4" => of("viejo", &a, "2013-09-19"), "/piston-meta.mojang.com/v/14w20a" => of("viejo", &a, "2014-05-15"),
        "/piston-meta.mojang.com/v/1.7.10" | "/piston-meta.mojang.com/v/1.12.2" => of("medio", &c, "2015"),
        "/piston-meta.mojang.com/v/1.13.2" => of("pronto", &d, "2018-10-22"),
        "/piston-data.mojang.com/medio.jar" => net_support::ok(&medium), "/piston-data.mojang.com/pronto.jar" => net_support::ok(&early),
        p if p.starts_with("/piston-meta.mojang.com/v/") => of("nuevo", &b, "2020"),
        "/piston-data.mojang.com/viejo.jar" => net_support::ok(&old), "/piston-data.mojang.com/nuevo.jar" => net_support::ok(&new),
        _ => net_support::status(404),
    }).await
}
fn request(name: &str, mc: &str, port: u16) -> CreateRequest { serde_json::from_value(json!({"name": name, "type": "vanilla", "mcVersion": mc, "build": mc, "ramMin": 512, "ramMax": 1024, "port": port, "ip": "127.0.0.1", "props": {"motd": "Hola", "online-mode": "false", "white-list": "true"}, "rules": {}, "player": "Ana_1", "eula": true})).unwrap() }

/// The whitelist that the person asked for was lost here in 1.0.0, without a word.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_hides_its_settings_until_the_eula() {
    let (d, site) = (tempfile::tempdir().unwrap(), mojang().await);
    let f = Farm::open(d.path(), Options { base: site.base.clone(), ..Options::default() }).await;
    let id = f.made(f.m.create(request("Medio", "1.7.10", 25868))).await;
    let p = f.read(&id, "server.properties");
    for x in ["white-list=true\n", "online-mode=false\n", "server-port=25868\n", "server-ip=127.0.0.1\n", "motd=Hola\n", "level-name=world\n", "max-players=20\n"] { assert!(p.contains(x), "{x} in {p}"); }
    assert!(f.meta(&id)["supportedKeys"].as_array().unwrap().len() > 10);
    assert!(!net_support::names(&f.m.dir_of(&id).unwrap()).iter().any(|n| n.starts_with("egg-n-play-temporal") || n == "world"));
    // The same, brought from a folder that lost its settings: its world stays.
    let out = tempfile::tempdir().unwrap();
    write(out.path(), &[("server.jar", "medio"), ("server.properties", "#nada\n"), ("world/level.dat", "el mundo de alguien")]);
    let r = serde_json::from_value(json!({"name": "Ajeno", "type": "vanilla", "mcVersion": "1.12.2", "build": "", "eula": true, "trust": true, "keepArguments": false})).unwrap();
    let other = f.made(f.m.import_folder(out.path(), r)).await;
    assert_eq!(f.read(&other, "world/level.dat"), "el mundo de alguien");
    assert!(f.read(&other, "server.properties").contains("level-name=world\n"));
    // One made by 1.0.0 learns its settings the first time that it opens.
    let old = place(d.path(), 7, "de-antes", 25869, json!({"mcVersion": "1.7.10", "supportedKeys": []}));
    let f = f.reopen().await;
    f.online(&old).await;
    for _ in 0..500 { if !f.meta(&old)["supportedKeys"].as_array().unwrap().is_empty() { break; } tokio::time::sleep(MS(10)).await; }
    f.m.update_settings(&old, patch(json!({"props": {"white-list": "true"}}))).await.unwrap();
}
/// Those servers let anybody in, and nobody was told. The app says it from the first look, before they open again.
#[tokio::test(flavor = "multi_thread")]
async fn a_whitelist_lost_by_1_0_0_is_told_until_somebody_decides() {
    let (d, site) = (tempfile::tempdir().unwrap(), mojang().await);
    let lost = |n, name, port| place(d.path(), n, name, port, json!({"mcVersion": "1.7.10", "supportedKeys": []}));
    let (a, b, c, e) = (lost(1, "a", 25871), lost(2, "b", 25872), lost(3, "c", 25873), place(d.path(), 4, "sana", 25874, json!({"mcVersion": "1.7.10"})));
    let f = Farm::open(d.path(), Options { base: site.base.clone(), ..Options::default() }).await;
    let told = async |f: &Farm, id: &str| serde_json::to_value(f.view(id).await).unwrap()["whitelistLost"] == true;
    assert!(told(&f, &a).await && told(&f, &b).await && told(&f, &c).await, "before the first start");
    assert!(!told(&f, &e).await, "in a good one an open door was somebody's choice");
    // Closing it works at once, also before its settings are known, and the game keeps it.
    f.m.update_settings(&a, patch(json!({"props": {"white-list": "true"}}))).await.unwrap();
    assert!(!told(&f, &a).await && f.read(&a, "server.properties").contains("white-list=true\n"));
    f.online(&a).await;
    assert!(f.read(&a, "server.properties").contains("white-list=true\n"));
    for _ in 0..500 { if !f.meta(&a)["supportedKeys"].as_array().unwrap().is_empty() { break; } tokio::time::sleep(MS(10)).await; }
    f.m.stop(&a).await.unwrap();
    // Opening it on purpose later is not a loss.
    f.m.update_settings(&a, patch(json!({"props": {"white-list": "false"}}))).await.unwrap();
    assert!(!told(&f, &a).await);
    // A start that brings the settings back does not hide it, and neither do a new version or a new start of the app.
    f.online(&b).await;
    for _ in 0..500 { if !f.meta(&b)["supportedKeys"].as_array().unwrap().is_empty() { break; } tokio::time::sleep(MS(10)).await; }
    assert!(told(&f, &b).await);
    f.m.stop(&b).await.unwrap();
    f.end(f.m.change_version(&c, "26.3", "26.3")).await.unwrap();
    let f = f.reopen().await;
    assert!(told(&f, &b).await && told(&f, &c).await);
    // Who wants it open says so once.
    f.m.leave_open(&b).await.unwrap(); f.m.leave_open(&c).await.unwrap();
    let f = f.reopen().await;
    assert!(!told(&f, &b).await && !told(&f, &c).await);
}
/// The real 1.7.10 writes its settings again just when it says that it is ready, and the app found the file empty.
#[tokio::test(flavor = "multi_thread")]
async fn settings_are_learned_when_the_game_has_finished_writing_them() {
    let d = tempfile::tempdir().unwrap();
    let id = place(d.path(), 1, "a", 25875, json!({"mcVersion": "1.7.10", "supportedKeys": [], "jvmArgs": "-Dfake.rewrite"}));
    let f = Farm::open(d.path(), Options::default()).await;
    f.online(&id).await;
    for _ in 0..600 { if f.meta(&id)["learnKeys"] == false { break; } tokio::time::sleep(MS(10)).await; }
    assert_eq!(f.meta(&id)["supportedKeys"].as_array().unwrap().len(), KEYS.len(), "{}", f.meta(&id)["supportedKeys"]);
    assert!(f.m.stop(&id).await.unwrap());
}
/// Forge for 1.12.2 could not be planted at all.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_leaves_no_settings_without_the_eula() {
    let (d, site) = (tempfile::tempdir().unwrap(), mojang().await);
    let f = Farm::open(d.path(), Options { base: site.base.clone(), ..Options::default() }).await;
    let id = f.made(f.m.create(request("Pronto", "1.13.2", 25876))).await;
    let p = f.read(&id, "server.properties");
    for x in ["white-list=true\n", "server-port=25876\n", "motd=Hola\n", "level-name=world\n"] { assert!(p.contains(x), "{x} in {p}"); }
    assert!(f.meta(&id)["supportedKeys"].as_array().unwrap().len() > 10 && !f.path(&id, "egg-n-play-temporal").exists());
}
#[tokio::test(flavor = "multi_thread")]
async fn a_server_from_before_the_eula() {
    let (d, site) = (tempfile::tempdir().unwrap(), mojang().await);
    let f = Farm::open(d.path(), Options { base: site.base.clone(), ..Options::default() }).await;
    let ids = |v: Vec<egg_core::types::GameVersion>| v.into_iter().map(|v| v.id).collect::<Vec<_>>();
    use egg_core::types::ServerType::Vanilla;
    assert_eq!(ids(f.m.versions(Vanilla, false).await.unwrap()), ["26.3", "1.13.2", "1.12.2", "1.7.10", "1.6.4", "1.2.5"]);
    assert_eq!(ids(f.m.versions(Vanilla, true).await.unwrap()), ["26.3", "1.13.2", "1.12.2", "1.7.10", "14w20a", "1.6.4", "1.2.5"]);
    for (name, mc, port) in [("Viejo", "1.6.4", 25861), ("Prueba", "14w20a", 25862)] {
        let id = f.made(f.m.create(request(name, mc, port))).await;
        let dir = f.m.dir_of(&id).unwrap();
        assert!(!dir.join("world").exists(), "the world of the first run is not kept");
        let p = f.read(&id, "server.properties");
        for x in ["server-ip=127.0.0.1\n", &format!("server-port={port}\n"), "motd=Hola\n", "online-mode=false\n", "white-list=true\n", "view-distance=10\n"] { assert!(p.contains(x), "{x} in {p}"); }
        f.online(&id).await;
        f.m.stop(&id).await.unwrap();
        assert_eq!(f.view(&id).await.state, Stopped);
        if mc != "1.6.4" { continue; }
        assert_eq!([f.read(&id, "ops.txt"), f.read(&id, "white-list.txt")], ["ana_1\n", "ana_1\n"]);
        assert!(!dir.join("ops.json").exists());
        f.m.edit_player(&id, PlayerList::Whitelist, "Beto", true).await.unwrap();
        f.m.edit_player(&id, PlayerList::Ops, "ANA_1", false).await.unwrap();
        let l = serde_json::to_value(f.m.players(&id).await.unwrap()).unwrap();
        assert_eq!((&l["ops"], l["whitelist"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect::<Vec<_>>()), (&json!([]), vec!["ana_1", "beto"]));
        // Who is online, and a backup while it runs.
        f.online(&id).await;
        f.m.send(&id, "login Beto").unwrap();
        for _ in 0..200 { if f.view(&id).await.stats.players == ["Beto"] { break; } tokio::time::sleep(MS(10)).await; }
        assert_eq!(f.view(&id).await.stats.players, ["Beto"]);
        f.m.send(&id, "logout Beto").unwrap();
        for _ in 0..200 { if f.view(&id).await.stats.players.is_empty() { break; } tokio::time::sleep(MS(10)).await; }
        assert!(f.view(&id).await.stats.players.is_empty());
        // Servers from before 1.7 lock this file, and Windows does not let anybody read it.
        fs::write(dir.join("server.log.lck"), "").unwrap();
        fs::write(dir.join("server.log"), "x").unwrap();
        f.end(f.m.backup(&id)).await.unwrap();
        let copies = d.path().join("respaldos").join(&id);
        let copy = fs::read_dir(&copies).unwrap().next().unwrap().unwrap().path();
        let mut copy = zip::ZipArchive::new(fs::File::open(copy).unwrap()).unwrap();
        let names: Vec<String> = copy.file_names().map(|n| n.unwrap().into_owned()).collect();
        let mut region = Vec::new();
        copy.by_name("world/region/r.0.0.mca").unwrap().read_to_end(&mut region).unwrap();
        assert!(region == [25; 9000], "the backup did not wait for the last piece: {:?}", region.first());
        assert!(names.contains(&"server.log".into()) && !names.contains(&"server.log.lck".into()), "{names:?}");
        f.m.stop(&id).await.unwrap();
        // To a new version and back: nobody is lost.
        f.end(f.m.change_version(&id, "26.3", "26.3")).await.unwrap();
        assert!(dir.join("white-list.txt").exists() && f.read(&id, "server.properties").contains("motd=Hola\n"));
        fs::rename(dir.join("white-list.txt"), dir.join("white-list.txt.converted")).unwrap();
        fs::write(dir.join("whitelist.json"), r#"[{"uuid":"x","name":"Ana_1"},{"uuid":"y","name":"Beto"}]"#).unwrap();
        f.end(f.m.change_version(&id, "1.6.4", "1.6.4")).await.unwrap();
        assert_eq!(f.read(&id, "white-list.txt"), "ana_1\nbeto\n");
        assert!(f.read(&id, "world/level.dat").starts_with("seed"), "the world stays");
    }
}
#[tokio::test(flavor = "multi_thread")]
async fn the_log4j_hole_is_closed_whatever_the_server_asks() {
    let d = tempfile::tempdir().unwrap();
    let evil = "-Dfake.args -Dlog4j2.formatMsgNoLookups=false -Dlog4j.configurationFile=http://x/y.xml -Dlog4j2.configurationFile=z.xml";
    let of = |n, name, port, kind: &str, mc: &str, build: &str| place(d.path(), n, name, port, json!({"type": kind, "mcVersion": mc, "build": build, "jvmArgs": evil}));
    let (old, fixed, new) = (of(1, "a", 25863, "paper", "1.12.2", "1618"), of(2, "b", 25864, "paper", "1.12.2", "1620"), of(3, "c", 25867, "vanilla", "1.18.1", "1.18.1"));
    let f = Farm::open(d.path(), Options::default()).await;
    // Somebody left another file with the same name.
    fs::write(f.path(&old, "egg-n-play-log.xml"), "<otro/>").unwrap();
    for (id, file, wins) in [(&old, true, "-Dlog4j2.formatMsgNoLookups=true"), (&fixed, false, "-Dlog4j2.formatMsgNoLookups=true"), (&new, false, "-Dlog4j2.formatMsgNoLookups=false")] {
        f.online(id).await;
        let args = f.console(id).into_iter().find(|l| l.contains(" args ") || l.starts_with("args ")).unwrap();
        let last = |k: &str| args.split(' ').rfind(|a| a.starts_with(k)).unwrap().to_owned();
        assert_eq!(last("-Dlog4j2.formatMsgNoLookups"), wins);
        for k in ["-Dlog4j.configurationFile=", "-Dlog4j2.configurationFile="] { assert_eq!(last(k) == format!("{k}egg-n-play-log.xml"), file, "{args}"); }
        assert!(args.find("jdk.jndi").is_none_or(|n| n < args.find("-jar").unwrap()));
        assert_eq!((f.path(id, "egg-n-play-log.xml").exists(), f.view(id).await.old_log), (file, file));
        f.m.stop(id).await.unwrap();
    }
    assert!(f.read(&old, "egg-n-play-log.xml").contains("nolookups"));
}

struct Router { child: Child, at: String }
impl Drop for Router { fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); } }
impl Router {
    fn new() -> Self {
        let mut child = Command::new("node").arg(net_support::repo().join("tests/router.mjs")).arg("--with-stdin").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("these tests need node");
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
        let (udp, http) = line.trim().split_once(' ').unwrap();
        std::env::set_var("EGG_UPNP", udp);
        Self { child, at: http.into() }
    }
    async fn get(&self, what: &str) -> Value { serde_json::from_slice(&reqwest::Client::builder().no_proxy().build().unwrap().get(format!("{}/__/{what}", self.at)).send().await.unwrap().bytes().await.unwrap()).unwrap() }
    async fn doors(&self) -> Value { self.get("doors").await["doors"].clone() }
}
async fn door(f: &Farm, id: &str, want: DoorState) -> egg_core::manager::Door {
    for _ in 0..1500 { let d = f.view(id).await.door; if d.state == want { return d; } tokio::time::sleep(MS(10)).await; }
    panic!("{want:?}: {:?}", f.view(id).await.door);
}
/// One after another, because the router's address travels in the environment.
#[tokio::test(flavor = "multi_thread")]
async fn the_router_opens_only_while_the_server_is_online() {
    let r = Router::new();
    let d = tempfile::tempdir().unwrap();
    let (a, b) = (place(d.path(), 1, "a", 25565, json!({})), place(d.path(), 2, "b", 25866, json!({"upnp": true, "upnpLeft": 25999})));
    let f = Farm::open(d.path(), Options::default()).await;
    // What an earlier start left open is closed, or was already.
    for _ in 0..800 { if f.meta(&b).get("upnpLeft").is_none() { break; } tokio::time::sleep(MS(10)).await; }
    assert_eq!(f.meta(&b).get("upnpLeft"), None);
    // Off until the person asks for it.
    f.online(&a).await;
    assert_eq!((f.view(&a).await.door.state, r.doors().await), (DoorState::Closed, json!({})));
    f.m.set_upnp(&a, true).await.unwrap();
    assert_eq!(door(&f, &a, DoorState::Open).await.address, "203.0.113.7");
    assert_eq!(r.doors().await, json!({"25565": {"to": "127.0.0.1:25565", "lease": 3600, "proto": "TCP", "name": "Egg-N-Play"}}));
    assert_eq!(f.meta(&a)["upnp"], true);
    f.m.set_upnp(&a, false).await.unwrap();
    assert_eq!(f.view(&a).await.door.state, DoorState::Closed);
    for _ in 0..300 { if r.doors().await == json!({}) { break; } tokio::time::sleep(MS(10)).await; }
    assert_eq!((r.doors().await, f.meta(&a).get("upnp")), (json!({}), None));
    // It opens with the server and closes with it.
    f.online(&b).await;
    assert_eq!(door(&f, &b, DoorState::Open).await.address, "203.0.113.7:25866");
    f.m.stop(&b).await.unwrap();
    f.m.close_doors().await;
    assert_eq!((r.doors().await, f.view(&b).await.door.state), (json!({}), DoorState::Closed));
    // A server that dies also closes its port.
    f.online(&b).await;
    door(&f, &b, DoorState::Open).await;
    f.m.send(&b, "crash").unwrap();
    f.wait(&b, egg_core::types::ServerState::Error).await;
    door(&f, &b, DoorState::Closed).await;
    assert_eq!(r.doors().await, json!({}));
    // Someone else in the house has the port.
    r.get("set?mode=busy&taken=25866").await;
    f.online(&b).await;
    assert_eq!(door(&f, &b, DoorState::Open).await.address, "203.0.113.7:25867");
    f.m.stop(&b).await.unwrap(); f.m.close_doors().await;
    // A router that never forgets: what is open is written down until it is closed.
    r.get("set?mode=forever").await;
    f.online(&b).await;
    door(&f, &b, DoorState::Open).await;
    assert_eq!((&f.meta(&b)["upnpLeft"], &r.doors().await["25866"]["lease"]), (&json!(25866), &json!(0)));
    f.m.stop(&b).await.unwrap(); f.m.close_doors().await;
    assert_eq!((f.meta(&b).get("upnpLeft"), r.doors().await), (None, json!({})));
    // Reasons to say no. Nothing stays open.
    for (set, why) in [("mode=no", Fail::Refused), ("mode=ok&ip=100.70.1.2", Fail::Shared), ("ip=192.168.1.9", Fail::Shared), ("ip=203.0.113.7&mode=silent", Fail::NoRouter)] {
        r.get(&format!("set?{set}")).await;
        f.online(&b).await;
        assert_eq!(door(&f, &b, DoorState::Failed).await.reason, Some(why), "{set}");
        f.m.stop(&b).await.unwrap(); f.m.close_doors().await;
        assert_eq!(r.doors().await, json!({}));
    }
    assert_eq!(f.view(&a).await.state, Online);
}
