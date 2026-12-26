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

const LIST: [(&str, &str, &str); 9] = [("26.3", "release", "2026-09-15"), ("1.12.2", "release", "2017-09-18"), ("1.7.10", "release", "2014-06-26"), ("14w20a", "snapshot", "2014-05-15"), ("1.6.4", "release", "2013-09-19"), ("1.2.5", "release", "2012-03-29T22:00:00+00:00"), ("12w08a", "snapshot", "2012-02-23"), ("1.2.4", "release", "2012-03-22"), ("b1.7.3", "old_beta", "2011-07-08")];
async fn mojang() -> Site {
    let (old, new) = (b"viejo".to_vec(), b"nuevo".to_vec());
    let sum = |b: &[u8]| hex::encode(sha1::Sha1::digest(b));
    let (a, b) = (sum(&old), sum(&new));
    let of = move |jar: &str, sum: &str, day: &str| net_support::json(json!({"releaseTime": day, "javaVersion": {"majorVersion": 8}, "downloads": {"server": {"sha1": sum, "size": 5, "url": format!("https://piston-data.mojang.com/{jar}.jar")}}}));
    Site::new(move |p| match p {
        "/piston-meta.mojang.com/mc/game/version_manifest_v2.json" => net_support::json(json!({"versions": LIST.map(|(id, kind, day)| json!({"id": id, "type": kind, "releaseTime": day, "url": format!("https://piston-meta.mojang.com/v/{id}")}))})),
        "/piston-meta.mojang.com/v/1.6.4" => of("viejo", &a, "2013-09-19"), "/piston-meta.mojang.com/v/14w20a" => of("viejo", &a, "2014-05-15"),
        p if p.starts_with("/piston-meta.mojang.com/v/") => of("nuevo", &b, "2020"),
        "/piston-data.mojang.com/viejo.jar" => net_support::ok(&old), "/piston-data.mojang.com/nuevo.jar" => net_support::ok(&new),
        // The real file cannot be reached here, so the checksum must refuse this one.
        p if p.starts_with("/launcher.mojang.com/") => net_support::ok("no es el archivo"),
        _ => net_support::status(404),
    }).await
}
fn request(name: &str, mc: &str, port: u16) -> CreateRequest { serde_json::from_value(json!({"name": name, "type": "vanilla", "mcVersion": mc, "build": mc, "ramMin": 512, "ramMax": 1024, "port": port, "ip": "127.0.0.1", "props": {"motd": "Hola", "online-mode": "false", "white-list": "true"}, "rules": {}, "player": "Ana_1", "eula": true})).unwrap() }

#[tokio::test(flavor = "multi_thread")]
async fn a_server_from_before_the_eula() {
    let (d, site) = (tempfile::tempdir().unwrap(), mojang().await);
    let f = Farm::open(d.path(), Options { base: site.base.clone(), ..Options::default() }).await;
    let ids = |v: Vec<egg_core::types::GameVersion>| v.into_iter().map(|v| v.id).collect::<Vec<_>>();
    use egg_core::types::ServerType::Vanilla;
    assert_eq!(ids(f.m.versions(Vanilla, false).await.unwrap()), ["26.3", "1.12.2", "1.7.10", "1.6.4", "1.2.5"]);
    assert_eq!(ids(f.m.versions(Vanilla, true).await.unwrap()), ["26.3", "1.12.2", "1.7.10", "14w20a", "1.6.4", "1.2.5"]);
    for (name, mc, port) in [("Viejo", "1.6.4", 25861), ("Prueba", "14w20a", 25862)] {
        let id = f.made(f.m.create(request(name, mc, port))).await;
        let dir = f.m.dir_of(&id).unwrap();
        assert!(!dir.join("world").exists(), "the world of the first run is not kept");
        let p = f.read(&id, "server.properties");
        for x in ["server-ip=127.0.0.1\n", &format!("server-port={port}\n"), "motd=Hola\n", "online-mode=false\n", "white-list=true\n", "view-distance=10\n"] { assert!(p.contains(x), "{x} in {p}"); }
        if mc != "1.6.4" { fs::write(dir.join("log4j2_17-111.xml"), "ya estaba").unwrap(); }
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
async fn the_log4j_hole_is_closed_or_the_server_does_not_open() {
    use egg_core::{providers::safe_log, types::ServerType::{Fabric, Forge, Vanilla}};
    let names = |k, v| { let (f, a) = safe_log(k, v); (f.map(|f| f.1), a.len()) };
    for (k, v, want) in [(Vanilla, "1.6.4", (None, 0)), (Vanilla, "1.7", (Some("log4j2_17-111.xml"), 2)), (Vanilla, "13w41a", (Some("log4j2_17-111.xml"), 2)), (Vanilla, "1.11.2", (Some("log4j2_17-111.xml"), 2)), (Vanilla, "1.12", (Some("log4j2_112-116.xml"), 2)), (Vanilla, "1.16.5", (Some("log4j2_112-116.xml"), 2)), (Vanilla, "1.17.1", (None, 1)), (Vanilla, "1.18", (None, 1)), (Vanilla, "1.18.1", (None, 0)), (Vanilla, "26.3", (None, 0)), (Forge, "1.12.2", (None, 1)), (Fabric, "1.16.5", (None, 1)), (Fabric, "26.3", (None, 0))] { assert_eq!(names(k, v), want, "{v}"); }
    let (d, site) = (tempfile::tempdir().unwrap(), mojang().await);
    let id = place(d.path(), 1, "a", 25863, json!({"mcVersion": "1.12.2"}));
    let f = Farm::open(d.path(), Options { base: site.base.clone(), ..Options::default() }).await;
    assert_eq!(code(f.m.start(&id).await), "badChecksum");
    assert!(!f.path(&id, "log4j2_112-116.xml").exists());
    fs::write(f.path(&id, "log4j2_112-116.xml"), "ya estaba").unwrap();
    f.online(&id).await;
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
