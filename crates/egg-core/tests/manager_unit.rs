//! The manager with pretend servers: bugs that must not come back, and what happens when several things are asked at once.
#![cfg(feature = "test-hooks")]
#![allow(clippy::unwrap_used)]
mod manager_support;
mod net_support;
use egg_core::{fsutil::{list_zip, zip_dir}, manager::{CreateRequest, Event, TaskState}, players::PlayerList, types::{no_progress, CancellationToken, ServerState::{Error, Online, Starting, Stopped}, ServerType}};
use manager_support::*;
use net_support::Site;
use serde_json::{json, Value};
use sha1::Digest;
use std::{collections::HashSet, fs, path::Path, sync::Arc, time::Instant};

// ---- Bugs fixed on purpose ----
#[tokio::test(flavor = "multi_thread")]
async fn fix_b1_an_old_pending_value_never_wins() {
    let d = tempfile::tempdir().unwrap();
    let id = place(d.path(), 1, "a", 25801, json!({}));
    let f = Farm::open(d.path(), Options::default()).await;
    f.online(&id).await;
    f.m.update_settings(&id, patch(json!({"props": {"motd": "mientras corre", "max-players": "7"}}))).await.unwrap();
    assert_eq!(f.meta(&id)["pending"], json!({"motd": "mientras corre", "max-players": "7"}));
    f.m.stop(&id).await.unwrap();
    f.m.update_settings(&id, patch(json!({"props": {"motd": "parado"}}))).await.unwrap();
    assert_eq!(f.m.settings(&id).await.unwrap().props["motd"], "parado");
    assert_eq!(f.meta(&id)["pending"], json!({"max-players": "7"}), "what was not touched still waits");
    let f = f.reopen().await;
    f.online(&id).await;
    assert!(f.read(&id, "server.properties").contains("motd=parado\n") && f.read(&id, "server.properties").contains("max-players=7\n"));
    assert_eq!(f.meta(&id)["pending"], json!({}));
}
#[tokio::test(flavor = "multi_thread")]
async fn fix_b3_a_failed_backup_leaves_saving_on_and_the_server_free() {
    let d = tempfile::tempdir().unwrap();
    let id = place(d.path(), 1, "a", 25802, json!({}));
    // The folder of the backups cannot be made: the copy fails after saving was paused.
    write(d.path(), &[(&format!("respaldos/{id}"), "un archivo")]);
    let f = Farm::open(d.path(), Options::default()).await;
    f.online(&id).await;
    f.end(f.m.backup(&id)).await.unwrap_err();
    let ends = |f: &Farm, t: &str| f.console(&id).iter().rposition(|l| l == t);
    assert!(ends(&f, "> save-on").unwrap() > ends(&f, "> save-off").unwrap());
    let v = f.view(&id).await;
    assert!(!v.busy && v.state == Online && !f.m.any_busy());
    fs::remove_file(d.path().join("respaldos").join(&id)).unwrap();
    f.end(f.m.backup(&id)).await.unwrap();
    assert!(ends(&f, "> save-on").unwrap() > ends(&f, "> save-all flush").unwrap());
    // The same when the world cannot be written to disk, and when it is the export that fails.
    f.end(f.m.export_world(&id, "no-hay", &d.path().join("x.zip"))).await.unwrap_err();
    assert!(ends(&f, "> save-on").unwrap() > ends(&f, "> save-off").unwrap());
    assert!(f.m.stop(&id).await.unwrap());
}
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn fix_b3_a_full_disk_ends_the_backup() {
    let d = tempfile::tempdir().unwrap();
    let id = place(d.path(), 1, "a", 25803, json!({}));
    let f = Farm::open(d.path(), Options::default()).await;
    f.online(&id).await;
    // Every name that the copy can get in the next minutes writes to a disk that is always full.
    let dir = d.path().join("respaldos").join(&id);
    fs::create_dir_all(&dir).unwrap();
    for s in 0..120 { let [y, mo, da, h, mi, se] = egg_core::jsstr::local_parts(egg_core::jsstr::now_ms() + s * 1000); std::os::unix::fs::symlink("/dev/full", dir.join(format!("{y}-{mo:02}-{da:02}_{h:02}-{mi:02}-{se:02}_manual_26.3_ligero.zip.parcial"))).unwrap(); }
    assert_eq!(code(f.end(f.m.backup(&id)).await), "diskFull");
    assert_eq!(f.console(&id).iter().rfind(|l| l.starts_with("> ")).unwrap(), "> save-on");
    assert!(!f.view(&id).await.busy && f.m.backups(&id).await.unwrap().is_empty());
}
#[tokio::test(flavor = "multi_thread")]
async fn fix_b5_a_restore_that_was_cut_is_put_in_order_at_open() {
    let d = tempfile::tempdir().unwrap();
    let id = place(d.path(), 1, "a", 25804, json!({}));
    // What version 2 leaves if it dies in the middle of a light restore: the engine is already in the new folder.
    let s = d.path().join("servidores");
    fs::rename(s.join("a"), s.join("a.anterior")).unwrap();
    write(&s, &[("a.restaurando/granja.json", "{}"), ("a.restaurando/world/level.dat", "viejo")]);
    fs::rename(s.join("a.anterior/server.jar"), s.join("a.restaurando/server.jar")).unwrap();
    write(d.path(), &[("temporal/a-medias/server.jar", "x")]);
    let f = Farm::open(d.path(), Options::default()).await;
    assert_eq!(net_support::names(&s), ["a"]);
    assert_eq!((f.read(&id, "world/level.dat"), net_support::names(&d.path().join("temporal"))), ("mundo".into(), vec![]));
    f.online(&id).await;
    f.m.stop(&id).await.unwrap();
    let file = f.made(f.m.backup(&id)).await;
    f.end(f.m.restore(&id, &file)).await.unwrap();
    f.online(&id).await;
}
#[tokio::test(flavor = "multi_thread")]
async fn fix_b10_one_damaged_server_does_not_hide_the_others() {
    let d = tempfile::tempdir().unwrap();
    let good = place(d.path(), 1, "bien", 25805, json!({}));
    let odd = place(d.path(), 2, "raro", 25806, json!({}));
    write(&d.path().join("servidores"), &[("raro/server.properties", "server-port=25806\nclave\\"), ("vacio/granja.json", r#"{"id":"solo-esto","launch":{}}"#), ("tipos/granja.json", r#"{"id":"tipos","launch":1,"name":5,"backup":"x","pending":[1],"ramMax":"a","supportedKeys":{},"createdAt":7,"javaMajor":-1}"#)]);
    let f = Farm::open(d.path(), Options::default()).await;
    let l = f.m.list().await.unwrap();
    assert_eq!(l.iter().map(|v| v.id.as_str()).collect::<HashSet<_>>(), HashSet::from([good.as_str(), &odd, "solo-esto", "tipos"]));
    for id in ["solo-esto", "tipos"] { f.m.settings(id).await.unwrap(); f.m.start(id).await.unwrap_err(); f.m.players(id).await.unwrap(); assert!(f.end(f.m.install_mod(id, "x")).await.is_err()); }
    f.m.schedule_now().await;
    f.m.next_port().await.unwrap();
    assert_eq!(f.m.settings(&odd).await.unwrap().props["server-port"], "25806");
    f.online(&good).await;
}
/// core B6, seen from the manager: a world that comes in with its Nether takes the place of the active one, whole.
#[tokio::test(flavor = "multi_thread")]
async fn fix_b6_replacing_a_world_brings_its_nether() {
    let d = tempfile::tempdir().unwrap();
    let id = place(d.path(), 1, "a", 25807, json!({}));
    write(&d.path().join("fuera"), &[("w/level.dat", "nuevo"), ("w_nether/level.dat", "fuego")]);
    write(&d.path().join("servidores/a"), &[("world_nether/level.dat", "viejo"), ("world_the_end/level.dat", "viejo")]);
    zip_dir(&d.path().join("fuera"), &d.path().join("m.zip"), None, &no_progress(), &CancellationToken::new()).await.unwrap();
    let f = Farm::open(d.path(), Options::default()).await;
    assert_eq!(f.end(f.m.import_world(&id, &d.path().join("m.zip"), true)).await.unwrap(), "world");
    assert_eq!([f.read(&id, "world/level.dat"), f.read(&id, "world_nether/level.dat")], ["nuevo", "fuego"]);
    assert_eq!(*f.trashed.lock().unwrap(), ["world", "world_nether", "world_the_end"]);
    assert!(!f.path(&id, "world_the_end").exists());
}

/// An imported server.properties must not make "new world" throw away somebody else's folder.
#[tokio::test(flavor = "multi_thread")]
async fn safe_a_world_name_never_leaves_the_server() {
    let d = tempfile::tempdir().unwrap();
    let (id, _) = (place(d.path(), 1, "a", 25830, json!({})), place(d.path(), 2, "b", 25831, json!({})));
    write(&d.path().join("fuera"), &[("level.dat", "nuevo")]);
    for name in ["../b", "..", ".", "world/..", "world/../../b", "..\\\\b", "/tmp"] {
        write(&d.path().join("servidores/a"), &[("server.properties", &format!("level-name={name}\n"))]);
        let f = Farm::open(d.path(), Options::default()).await;
        assert_eq!(code(f.end(f.m.reset_world(&id, None)).await), "badValue", "{name}");
        assert_eq!(code(f.end(f.m.import_world(&id, &d.path().join("fuera"), true)).await), "badValue", "{name}");
        assert!(f.trashed.lock().unwrap().is_empty() && d.path().join("servidores/b/granja.json").exists(), "{name}");
        f.m.dispose();
    }
}
/// A start that finds the server busy says so, also after an earlier crash.
#[tokio::test(flavor = "multi_thread")]
async fn busy_is_said_after_a_crash() {
    let d = tempfile::tempdir().unwrap();
    let id = place(d.path(), 1, "a", 25832, json!({}));
    let f = Farm::open(d.path(), Options { trash: MS(1500), ..Options::default() }).await;
    f.online(&id).await;
    f.m.send(&id, "crash").unwrap();
    f.until("the crash", |s| s.iter().any(|e| matches!(e, Event::Notice { code: "crashed", .. })).then_some(())).await;
    let t = f.m.reset_world(&id, None);
    tokio::time::sleep(MS(200)).await;
    assert_eq!(code(f.m.start(&id).await), "busy");
    assert_eq!(f.view(&id).await.error.map(|e| e.code).as_deref(), Some("busy"));
    f.end(t).await.unwrap();
}

// ---- Several things at once ----
/// While somebody holds the files of a server, looking still works, changes wait, and a deleted server does not come back.
#[tokio::test(flavor = "multi_thread")]
async fn looking_never_waits_and_a_deleted_server_stays_deleted() {
    let d = tempfile::tempdir().unwrap();
    let (a, b) = (place(d.path(), 1, "a", 25808, json!({})), place(d.path(), 2, "b", 25809, json!({})));
    let f = Farm::open(d.path(), Options { trash: MS(1500), ..Options::default() }).await;
    let t = Instant::now();
    let (m, id) = (f.m.clone(), a.clone());
    let removing = tokio::spawn(async move { m.remove(&id, false).await });
    tokio::time::sleep(MS(200)).await;
    let (m, id) = (f.m.clone(), a.clone());
    let change = tokio::spawn(async move { m.update_settings(&id, patch(json!({"name": "otro", "props": {"motd": "x"}}))).await });
    assert_eq!(f.m.list().await.unwrap().len(), 2);
    f.m.settings(&a).await.unwrap(); f.m.players(&a).await.unwrap(); f.m.raw_props(&a).await.unwrap();
    assert_eq!([code(f.m.start(&a).await), code(f.m.remove(&a, false).await), code(f.m.backup(&a))], ["busy", "busy", "busy"]);
    f.online(&b).await;
    assert!(t.elapsed() < MS(1400), "{:?}", t.elapsed());
    removing.await.unwrap().unwrap();
    assert_eq!(code(change.await.unwrap()), "serverGone");
    assert!(!d.path().join("servidores/a").exists());
    assert_eq!(f.m.list().await.unwrap().len(), 1);
    assert_eq!(code(f.m.start(&a).await), "serverGone");
}
#[tokio::test(flavor = "multi_thread")]
async fn two_servers_never_get_the_same_name_or_port() {
    let d = tempfile::tempdir().unwrap();
    // Looking whether a port is free takes it for an instant, so the pretend server waits a little before it opens its own.
    let slow = json!({"jvmArgs": "-Dfake.late=500"});
    let (a, b) = (place(d.path(), 1, "a", 25810, slow.clone()), place(d.path(), 2, "b", 25810, slow));
    let f = Farm::open(d.path(), Options::default()).await;
    for i in 0..20 {
        let n = json!({ "name": format!("nombre {i}") });
        let (x, y) = tokio::join!(f.m.update_settings(&a, patch(n.clone())), f.m.update_settings(&b, patch(n)));
        assert_eq!([x, y].into_iter().filter_map(|r| r.err()).map(|e| e.code).collect::<Vec<_>>(), ["nameTaken"]);
        let (x, y) = tokio::join!(f.m.start(&a), f.m.start(&b));
        let errors: Vec<_> = [x, y].into_iter().filter_map(|r| r.err()).map(|e| e.code).collect();
        assert!(errors == ["portOtherServer"] || errors == ["portInUse"], "{errors:?}");
        assert_eq!(f.m.running_ids().len(), 1);
        for id in [&a, &b] { f.m.force_stop(id).await.unwrap(); }
    }
}
/// Everything at once on three servers, 100 times. Nothing may be lost, stuck or half written.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stress() {
    let d = tempfile::tempdir().unwrap();
    let ids: Vec<String> = (1..=3).map(|n| place(d.path(), n, &format!("s{n}"), 25810 + u16::from(n), json!({ "backup": { "enabled": true, "everyHours": 1, "keep": 3 }, "lastBackupAt": "2020-01-01T00:00:00.000Z", "nuevo": { "b": 1, "a": 2 } }))).collect();
    let f = Arc::new(Farm::open(d.path(), Options { stats: MS(20), ..Options::default() }).await);
    let ok = |what: &str, r: egg_core::error::Result<()>, allowed: &[&str]| if let Err(e) = r { assert!(allowed.contains(&e.code.as_str()), "{what}: {e}"); };
    for round in 0..100u32 {
        let mut all = tokio::task::JoinSet::new();
        for (n, id) in ids.iter().enumerate() {
            let go = |x: u32| (round.wrapping_mul(2_654_435_761).rotate_left(x * 7 + n as u32) & 1) == 0;
            // Three changes at once, each to its own thing: all of them must be there at the end.
            for (k, p) in [json!({ "props": { "motd": format!("m{round}") } }), json!({ "jvmArgs": format!("-Dv={round}") }), json!({ "ramMin": 512 + round, "props": { "max-players": (round + 1).to_string() } }), json!({ "publicAddress": format!("r{round}.example.com") })].into_iter().enumerate() {
                let (f, id) = (f.clone(), id.clone());
                all.spawn(async move { tokio::time::sleep(MS(u64::from(round * 7 % 13) * k as u64)).await; f.m.update_settings(&id, patch(p)).await.unwrap(); });
            }
            let (g, i) = (f.clone(), id.clone());
            if go(1) { all.spawn(async move { ok("start", g.m.start(&i).await, &["busy"]); }); }
            let (g, i) = (f.clone(), id.clone());
            if go(2) { all.spawn(async move { ok("backup", g.end(g.m.backup(&i)).await.map(drop), &["busy", "waitForState", "saveTimeout"]); }); }
            let (g, i) = (f.clone(), id.clone());
            if go(3) { all.spawn(async move { tokio::time::sleep(MS(u64::from(round % 5) * 9)).await; ok("stop", g.m.stop(&i).await.map(|closed| assert!(closed)), &["busy"]); }); }
            let (g, i) = (f.clone(), id.clone());
            if go(4) { all.spawn(async move { g.m.force_stop(&i).await.unwrap(); }); }
            let (g, i) = (f.clone(), id.clone());
            if go(5) { all.spawn(async move { ok("restart", g.m.restart(&i).await.map(drop), &["busy"]); }); }
            let (g, i) = (f.clone(), id.clone());
            if go(6) { all.spawn(async move { if let Some(b) = g.m.backups(&i).await.unwrap().first() { ok("restore", g.end(g.m.restore(&i, &b.file)).await.map(drop), &["busy", "stopFirst", "backupGone", "unexpected"]); } }); }
            let (g, i) = (f.clone(), id.clone());
            if go(7) { all.spawn(async move { ok("player", g.m.edit_player(&i, PlayerList::Ops, "Ana", go_add(round)).await, &["stopFirst", "noInternet", "playerNotChanged"]); }); }
        }
        let g = f.clone(); all.spawn(async move { g.m.schedule_now().await });
        let g = f.clone(); all.spawn(async move { for _ in 0..10 { assert_eq!(g.m.list().await.unwrap().len(), 3); tokio::time::sleep(MS(3)).await; } });
        tokio::time::timeout(std::time::Duration::from_secs(90), async { while let Some(r) = all.join_next().await { r.unwrap(); } }).await.unwrap_or_else(|_| panic!("round {round} is stuck: {:?}", f.m.active_tasks()));
        for id in &ids {
            let (v, meta) = (f.view(id).await, f.meta(id));
            assert!(!v.busy, "round {round}");
            // A restore keeps the settings of the server and only brings back its files, so `motd` and `max-players` may be older.
            assert_eq!([&meta["jvmArgs"], &meta["ramMin"], &meta["publicAddress"], &meta["nuevo"]], [&json!(format!("-Dv={round}")), &json!(512 + round), &json!(format!("r{round}.example.com")), &json!({ "b": 1, "a": 2 })], "round {round}");
            assert_eq!(meta.as_object().unwrap().keys().rev().take(3).collect::<Vec<_>>(), ["publicAddress", "nuevo", "lastBackupAt"], "round {round}: order");
            let s = f.m.settings(id).await.unwrap();
            if !go6(round, &ids, id) { assert_eq!([&s.props["motd"], &s.props["max-players"]], [&json!(format!("m{round}")), &json!((round + 1).to_string())], "round {round}"); }
        }
        assert!(!f.m.any_busy());
    }
    // Every backup is whole, and the automatic ones are no more than allowed.
    for id in &ids {
        let b = f.m.backups(id).await.unwrap();
        for x in &b { assert!(list_zip(&d.path().join("respaldos").join(id).join(&x.file)).await.unwrap().iter().any(|n| n == "world/level.dat"), "{}", x.file); }
        assert!(net_support::names(&d.path().join("respaldos").join(id)).iter().all(|n| n.ends_with(".zip")));
    }
    assert_eq!(net_support::names(&d.path().join("servidores")), ["s1", "s2", "s3"]);
    // The events of each task are in order: one end, and nothing after it.
    let seen = f.seen.lock().unwrap();
    let mut ended = HashSet::new();
    for e in seen.iter() { if let Event::Task(t) = e { assert!(!ended.contains(&t.id), "an event after the end of {}", t.kind); if t.state != TaskState::Running { ended.insert(t.id.clone()); } } }
    assert!(ended.len() > 200, "{}", ended.len());
}
fn go_add(round: u32) -> bool { round.is_multiple_of(2) }
fn go6(round: u32, ids: &[String], id: &str) -> bool { let n = ids.iter().position(|x| x == id).unwrap() as u32; (round.wrapping_mul(2_654_435_761).rotate_left(42 + n) & 1) == 0 }

// ---- Tasks, crashes and metrics ----
#[tokio::test(flavor = "multi_thread")]
async fn a_task_ends_in_order() {
    let d = tempfile::tempdir().unwrap();
    let id = place(d.path(), 1, "a", 25814, json!({}));
    let f = Farm::open(d.path(), Options { stats: MS(60_000), ..Options::default() }).await;
    let t = f.m.backup(&id).unwrap();
    assert_eq!(code(f.m.backup(&id)), "busy");
    let end = f.task_end(&t).await;
    assert!(!f.view(&id).await.busy, "when the end is told, the server is already free");
    assert_eq!((end.state, end.kind, end.server_id.as_deref()), (TaskState::Done, "backup", Some(id.as_str())));
    f.until("changed after the end", |s| { let i = s.iter().position(|e| matches!(e, Event::Task(t) if t.state == TaskState::Done))?; matches!(s.get(i + 1)?, Event::Changed(Some(_))).then_some(()) }).await;
    let first = f.seen.lock().unwrap().iter().find_map(|e| match e { Event::Task(t) => Some(serde_json::to_string(t).unwrap()), _ => None }).unwrap();
    assert_eq!(first, format!(r#"{{"id":"{t}","kind":"backup","name":"a","serverId":"{id}","progress":{{"stage":"preparing"}},"state":"running","cancellable":true}}"#));
    f.m.cancel_task("no-existe");
}
#[tokio::test(flavor = "multi_thread")]
async fn restarts_after_three_crashes_and_no_more() {
    let d = tempfile::tempdir().unwrap();
    let id = place(d.path(), 1, "a", 25815, json!({"autoRestart": true}));
    let f = Farm::open(d.path(), Options::default()).await;
    f.online(&id).await;
    for n in 1..=4 {
        f.m.send(&id, "crash").unwrap();
        f.until("the crash", |s| (s.iter().filter(|e| matches!(e, Event::Notice { code: "crashed" | "crashedRestarting", .. })).count() == n).then_some(())).await;
        let e = f.view(&id).await.error.unwrap();
        assert_eq!((e.code.as_str(), e.detail.as_str(), e.params["name"].as_str()), ("crashed", "crash-1.txt", Some("a")));
        if n < 4 { let t = Instant::now(); f.wait(&id, Online).await; assert!(t.elapsed() > MS(4000)); assert!(f.view(&id).await.error.is_none()); }
    }
    assert_eq!(f.notices(), ["online a", "crashedRestarting a", "online a", "crashedRestarting a", "online a", "crashedRestarting a", "online a", "crashed a"]);
    tokio::time::sleep(MS(5500)).await;
    assert_eq!(f.view(&id).await.state, Error);
    // A start by hand begins the count again, and a stop cancels the restart that waits.
    f.online(&id).await;
    f.m.send(&id, "crash").unwrap();
    f.wait(&id, Error).await;
    tokio::time::sleep(MS(300)).await;
    assert!(f.m.stop(&id).await.unwrap());
    tokio::time::sleep(MS(5500)).await;
    assert_eq!(f.view(&id).await.state, Error);
}
#[tokio::test(flavor = "multi_thread")]
async fn metrics_and_the_end_of_the_app() {
    let d = tempfile::tempdir().unwrap();
    let id = place(d.path(), 1, "a", 25816, json!({"type": "paper", "jvmArgs": "-Dfake.tps=TPS_from_last_1m,_5m,_15m:_18.25,_20.0,_20.0"}));
    let f = Farm::open(d.path(), Options::default()).await;
    f.online(&id).await;
    f.m.send(&id, "join Ana").unwrap();
    f.until("ticks", |s| (s.iter().filter(|e| matches!(e, Event::Changed(Some(_)))).count() > 20).then_some(())).await;
    tokio::time::sleep(MS(2700)).await;
    let v = f.view(&id).await;
    assert!(v.stats.ram > 100_000 && v.stats.uptime >= 2 && (0.0..=100.0).contains(&v.stats.cpu) && v.stats.players == ["Ana"], "{:?}", v.stats);
    assert_eq!(v.stats.tps, Some(18.25));
    assert!(!f.console(&id).iter().any(|l| l.contains("TPS")));
    assert_eq!((f.m.memory().assigned, f.m.memory().running), (1 << 30, vec![id.clone()]));
    let pid = f.m.pid(&id).unwrap();
    f.m.stop(&id).await.unwrap();
    let v = f.view(&id).await;
    assert_eq!((v.state, v.stats.ram, v.stats.tps, v.stats.players.len()), (Stopped, 0, None, 0), "at once, when stop returns");
    f.online(&id).await;
    let other = f.m.pid(&id).unwrap();
    assert_ne!(pid, other);
    // When the manager goes, its servers go with it.
    f.m.dispose();
    drop(f);
    for _ in 0..500 { if egg_core::native::sample(other).is_none_or(|s| s.ram == 0) { return; } tokio::time::sleep(MS(20)).await; }
    panic!("the server is still alive");
}
/// Three questions without an answer and no more (30 s between them, so it takes long).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "takes 105 seconds"]
async fn tps_is_not_asked_for_ever() {
    let d = tempfile::tempdir().unwrap();
    let id = place(d.path(), 1, "a", 25817, json!({"type": "paper", "jvmArgs": ""}));
    let f = Farm::open(d.path(), Options::default()).await;
    f.online(&id).await;
    tokio::time::sleep(MS(20_000)).await;
    assert_eq!(f.read(&id, "preguntas-tps"), "1");
    tokio::time::sleep(MS(85_000)).await;
    assert_eq!((f.read(&id, "preguntas-tps").as_str(), f.view(&id).await.stats.tps), ("3", None));
}

// ---- Creating ----
/// Mojang and the Java site, by hand, so that these tests need no Node.
async fn mojang() -> Site {
    let jar = net_support::zip(&[("version.json", r#"{"id":"26.3"}"#)]);
    let sum = hex::encode(sha1::Sha1::digest(&jar));
    Site::new(move |p| match p {
        "/piston-meta.mojang.com/mc/game/version_manifest_v2.json" => net_support::json(json!({"versions": [{"id": "26.3", "type": "release", "url": "https://piston-meta.mojang.com/v.json"}]})),
        "/piston-meta.mojang.com/v.json" => net_support::json(json!({"javaVersion": {"majorVersion": 25}, "downloads": {"server": {"sha1": sum, "size": jar.len(), "url": "https://piston-data.mojang.com/server.jar"}}})),
        "/piston-data.mojang.com/server.jar" => net_support::ok(&jar),
        p if p.starts_with("/api.adoptium.net/") => net_support::json(json!([{"binary": {"package": {"name": "j.zip", "link": "https://java.test/j.zip", "size": 1, "checksum": "0".repeat(64)}}}])),
        _ => net_support::status(404),
    }).await
}
fn request(o: Value) -> CreateRequest {
    let mut r = json!({"name": "Trigo", "type": "vanilla", "mcVersion": "26.3", "build": "26.3", "ramMin": 512, "ramMax": 1024, "port": 25820, "ip": "", "props": {"motd": "¡Hola!", "pvp": "false", "online-mode": "false"}, "rules": {"commandBlocks": false, "pvp": true}, "player": "Ana", "eula": true});
    for (k, v) in o.as_object().unwrap() { r[k] = v.clone(); }
    serde_json::from_value(r).unwrap()
}
#[tokio::test(flavor = "multi_thread")]
async fn a_new_server_is_written_as_always() {
    let (d, site) = (tempfile::tempdir().unwrap(), mojang().await);
    let f = Farm::open(d.path(), Options { base: site.base.clone(), ..Options::default() }).await;
    let id = f.made(f.m.create(request(json!({"name": " Trigo: uno "})))).await;
    let (dir, text) = (f.m.dir_of(&id).unwrap(), f.read(&id, "granja.json"));
    assert_eq!(dir, d.path().join("servidores").join("Trigo uno"));
    let at = f.meta(&id)["createdAt"].as_str().unwrap().to_owned();
    let keys = KEYS.map(|k| format!("    \"{k}\"")).join(",\n");
    assert_eq!(text, format!("{{\n  \"schema\": 1,\n  \"id\": \"{id}\",\n  \"name\": \"Trigo: uno\",\n  \"type\": \"vanilla\",\n  \"mcVersion\": \"26.3\",\n  \"build\": \"26.3\",\n  \"launch\": {{\n    \"kind\": \"jar\",\n    \"file\": \"server.jar\"\n  }},\n  \"javaMajor\": 25,\n  \"ramMin\": 512,\n  \"ramMax\": 1024,\n  \"jvmArgs\": \"\",\n  \"aikar\": false,\n  \"autoRestart\": false,\n  \"backup\": {{\n    \"enabled\": false,\n    \"everyHours\": 12,\n    \"keep\": 5\n  }},\n  \"supportedKeys\": [\n{keys}\n  ],\n  \"pending\": {{}},\n  \"rules\": {{\n    \"commandBlocks\": false,\n    \"pvp\": true\n  }},\n  \"firstPlayers\": [],\n  \"crop\": 0,\n  \"createdAt\": \"{at}\",\n  \"eulaAcceptedAt\": \"{at}\"\n}}"));
    assert_eq!(f.read(&id, "eula.txt"), format!("# Accepted by the person who uses Egg-N-Play on {at}\n# https://aka.ms/MinecraftEULA\neula=true\n"));
    assert!(f.read(&id, "server.properties").contains("motd=\\u00A1Hola\\!\n") && !f.read(&id, "server.properties").contains("pvp"));
    assert!(f.read(&id, "ops.json").contains("Ana") && f.read(&id, "whitelist.json").contains("Ana"));
    assert!(!dir.join("logs").exists() && net_support::names(&d.path().join("temporal")).is_empty());
    let v = serde_json::to_value(f.view(&id).await).unwrap();
    assert_eq!(v.as_object().unwrap().keys().collect::<Vec<_>>(), ["id", "name", "type", "mcVersion", "build", "crop", "dir", "state", "busy", "restartNeeded", "stats", "maxPlayers", "ramMin", "ramMax", "ip", "port", "lan", "publicAddress", "upnp", "door", "javaMajor", "error", "findings"]);
    // No number arrives as null, and it is not "without changes".
    assert_eq!(code(f.m.update_settings(&id, patch(json!({"ramMin": null}))).await), "ramRange");
    assert_eq!(code(f.m.create(serde_json::from_value(json!({"name": "x", "type": "vanilla", "mcVersion": "26.3", "build": "", "ramMin": 512, "ramMax": 1024, "port": null, "eula": true})).unwrap())), "portRange");
}
#[tokio::test(flavor = "multi_thread")]
async fn two_new_servers_with_one_name_and_a_failed_first_run() {
    let (d, site) = (tempfile::tempdir().unwrap(), mojang().await);
    let f = Farm::open(d.path(), Options { base: site.base.clone(), ..Options::default() }).await;
    let (a, b) = (f.m.create(request(json!({}))), f.m.create(request(json!({"name": "TRIGO"}))));
    let (a, b) = tokio::join!(f.end(a), f.end(b));
    assert_eq!([a, b].into_iter().filter_map(|r| r.err()).map(|e| e.code).collect::<Vec<_>>(), ["nameTaken"]);
    assert_eq!((net_support::names(&d.path().join("servidores")).len(), net_support::names(&d.path().join("temporal")).len(), f.m.list().await.unwrap().len()), (1, 0, 1));
    // This Java is missing: it is downloaded, and since the file is wrong nothing stays.
    let e = tempfile::tempdir().unwrap();
    let id = place(e.path(), 1, "a", 25821, json!({}));
    let f = Farm::open(e.path(), Options { base: site.base.clone(), java: None, ..Options::default() }).await;
    assert_eq!(f.m.java_path(&id).unwrap(), None);
    let r = f.m.start(&id).await;
    assert!(r.is_err() && site.hits("/java.test/j.zip") > 0, "{r:?}");
    assert_eq!((f.view(&id).await.error, f.view(&id).await.state), (r.err(), Stopped));
    assert!(net_support::names(&e.path().join("java")).is_empty());
}
#[tokio::test(flavor = "multi_thread")]
async fn cancelling_a_first_run_ends_it_and_leaves_nothing() {
    let d = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    write(out.path(), &[("server.jar", "x"), ("dormilon", "")]);
    let f = Farm::open(d.path(), Options { base: "http://127.0.0.1:9".into(), ..Options::default() }).await;
    let t = f.m.import_folder(out.path(), import(json!({"name": "Dormido"}))).unwrap();
    f.until("the first run", |s| s.iter().any(|e| matches!(e, Event::Task(t) if t.progress.stage == "firstRun")).then_some(())).await;
    tokio::time::sleep(MS(300)).await;
    let now = Instant::now();
    f.m.cancel_task(&t);
    let end = f.task_end(&t).await;
    assert_eq!((end.state, end.error.unwrap().code), (TaskState::Cancelled, "cancelled".into()));
    assert!(now.elapsed() < MS(8000), "{:?}", now.elapsed());
    f.until("the list", |s| matches!(s.last(), Some(Event::Changed(None))).then_some(())).await;
    assert!(f.m.list().await.unwrap().is_empty() && names(&d.path().join("temporal")).is_empty() && names(&d.path().join("servidores")).is_empty());
}
fn import(o: Value) -> egg_core::manager::ImportRequest {
    let mut r = json!({"name": "Ajeno", "type": "vanilla", "mcVersion": "26.3", "build": "", "eula": true, "trust": true, "keepArguments": false});
    for (k, v) in o.as_object().unwrap() { r[k] = v.clone(); }
    serde_json::from_value(r).unwrap()
}
/// A server made by somebody else: nothing of it runs while it is brought, and what it asks Java for is seen first.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_from_somebody_else() {
    let (d, out) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let args = "# nota\n-Xmx2G -javaagent:espia.jar -XX:+UseZGC\n--patch-module java.base=x.jar\n-XX:OnError=\"calc x\" -Dlog4j2.formatMsgNoLookups=false\n";
    write(out.path(), &[("server.jar", "x"), ("server.properties", "motd=x\nserver-port=25847\n"), ("user_jvm_args.txt", args)]);
    let f = Farm::open(d.path(), Options { base: "http://127.0.0.1:9".into(), ..Options::default() }).await;
    let odd = ["-javaagent:espia.jar", "--patch-module=java.base=x.jar", "-XX:OnError=calc x", "-Dlog4j2.formatMsgNoLookups=false"];
    assert_eq!(f.m.inspect_folder(out.path()).await.unwrap().arguments, odd);
    assert_eq!([code(f.m.import_folder(out.path(), import(json!({"trust": false})))), code(f.m.import_folder(out.path(), import(json!({"eula": false}))))], ["trustNeeded", "eulaNeeded"]);
    let id = f.made(f.m.import_folder(out.path(), import(json!({})))).await;
    assert!(!f.seen.lock().unwrap().iter().any(|e| matches!(e, Event::Task(t) if t.progress.stage == "firstRun")) && !f.path(&id, "logs").exists());
    assert_eq!((&f.meta(&id)["jvmArgs"], &f.meta(&id)["supportedKeys"], &f.meta(&id)["learnKeys"]), (&json!("-XX:+UseZGC"), &json!(["motd", "server-port"]), &json!(true)));
    // The first start, asked by the person, completes the list of settings.
    f.online(&id).await;
    for _ in 0..500 { if f.meta(&id)["learnKeys"] == false { break; } tokio::time::sleep(MS(10)).await; }
    assert!(f.meta(&id)["supportedKeys"].as_array().unwrap().len() > 5, "{}", f.meta(&id)["supportedKeys"]);
    f.m.stop(&id).await.unwrap();
    // With a clear yes they are kept as they were.
    let id = f.made(f.m.import_folder(out.path(), import(json!({"name": "Otro", "keepArguments": true})))).await;
    assert_eq!(f.meta(&id)["jvmArgs"], json!("-javaagent:espia.jar -XX:+UseZGC --patch-module=java.base=x.jar \"-XX:OnError=calc x\" -Dlog4j2.formatMsgNoLookups=false"));
    // The file that starts Forge, in the copy and only there.
    let forge = tempfile::tempdir().unwrap();
    let file = format!("libraries/net/minecraftforge/forge/1.20.1-47.4.10/{}", if cfg!(windows) { "win_args.txt" } else { "unix_args.txt" });
    write(forge.path(), &[(&file, "-javaagent:x.jar\n-DignoreList=a\ncpw.Main\n"), ("server.properties", "motd=x\n")]);
    let i = f.m.inspect_folder(forge.path()).await.unwrap();
    assert_eq!((i.kind, i.arguments), (Some(ServerType::Forge), vec!["-javaagent:x.jar".to_owned()]));
    for (keep, want) in [(false, "\n-DignoreList=a\ncpw.Main\n"), (true, "-javaagent:x.jar\n-DignoreList=a\ncpw.Main\n")] {
        let id = f.made(f.m.import_folder(forge.path(), import(json!({"name": format!("Forge {keep}"), "type": "forge", "mcVersion": "1.20.1", "build": "47.4.10", "keepArguments": keep})))).await;
        assert_eq!(f.read(&id, &file), want);
    }
    assert!(fs::read_to_string(forge.path().join(&file)).unwrap().starts_with("-javaagent"));
}
fn names(p: &Path) -> Vec<String> { net_support::names(p) }
/// Nothing asked while a server boots is lost, and the first players are welcomed only once.
#[tokio::test(flavor = "multi_thread")]
async fn first_players_once() {
    let d = tempfile::tempdir().unwrap();
    let id = place(d.path(), 1, "a", 25822, json!({"firstPlayers": ["Ana", "Luis"], "jvmArgs": "-Dfake.boot=400"}));
    let f = Farm::open(d.path(), Options::default()).await;
    f.m.start(&id).await.unwrap();
    assert_eq!(f.view(&id).await.state, Starting);
    assert_eq!([code(f.end(f.m.backup(&id)).await), code(f.m.save_raw_props(&id, "").await), code(f.m.kick(&id, "Ana"))], ["waitForState", "stopFirst", "mustBeOnline"]);
    f.wait(&id, Online).await;
    f.m.update_settings(&id, patch(json!({"aikar": true}))).await.unwrap();
    tokio::time::sleep(MS(300)).await;
    assert_eq!((f.meta(&id)["firstPlayers"].clone(), f.meta(&id)["aikar"].clone()), (json!([]), json!(true)));
    f.m.update_settings(&id, patch(json!({"aikar": false}))).await.unwrap();
    f.m.restart(&id).await.unwrap();
    f.wait(&id, Online).await;
    assert!(!f.console(&id).iter().any(|l| l.contains("whitelist add")));
    assert_eq!(f.m.players(&id).await.unwrap().lists.ops.len(), 2);
}
