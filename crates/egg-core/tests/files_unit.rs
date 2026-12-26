//! Files, worlds, backups and lists on a temporary folder.
#![allow(clippy::unwrap_used)]
use egg_core::{backups as b, error::AppError, fsutil::*, properties::Properties, settings::validate_prop, types::{no_progress, CancellationToken, OnProgress, Progress}, worlds as w};
use std::{fs, io::Write, path::Path, sync::{Arc, Mutex}};
use tempfile::{tempdir, TempDir};
use zip::write::SimpleFileOptions;

fn put(root: &Path, files: &[(&str, &str)]) { for (n, t) in files { let p = root.join(n); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, t).unwrap(); } }
fn files(root: &Path) -> Vec<(String, String)> { walk(root, None).into_iter().filter(|e| !e.dir).map(|e| (e.rel, String::from_utf8_lossy(&fs::read(e.abs).unwrap()).into_owned())).collect() }
fn zip_of(dir: &TempDir, entries: &[(&str, &str)]) -> std::path::PathBuf {
    let p = dir.path().join("prueba.zip");
    let mut z = zip::ZipWriter::new(fs::File::create(&p).unwrap());
    for (n, t) in entries { z.start_file(*n, SimpleFileOptions::default()).unwrap(); z.write_all(t.as_bytes()).unwrap(); }
    z.finish().unwrap();
    p
}
fn never() -> CancellationToken { CancellationToken::new() }

#[tokio::test]
async fn atomic_write_keeps_the_previous_copy() {
    let d = tempdir().unwrap();
    let f = d.path().join("nueva/granja.json");
    for t in ["{\"a\":1}", "{\"a\":2}", "{\"a\":3}"] { atomic_write(&f, t).await.unwrap(); }
    assert_eq!(files(d.path()), [("nueva/granja.json".into(), "{\"a\":3}".into()), ("nueva/granja.json.bak".into(), "{\"a\":2}".into())]);
    fs::write(&f, "{dañado").unwrap();
    assert_eq!(read_json(&f).await.unwrap()["a"], 2);
    fs::write(&f, "null").unwrap();
    assert_eq!(read_json(&f).await, None);
    assert_eq!(read_json(&d.path().join("no")).await, None);
}
#[tokio::test]
async fn delete_and_move() {
    let d = tempdir().unwrap();
    put(d.path(), &[("a/b/c.txt", "1")]);
    remove_tree(&d.path().join("falta")).await.unwrap();
    move_dir(&d.path().join("a"), &d.path().join("z")).await.unwrap();
    assert_eq!(files(d.path()), [("z/b/c.txt".into(), "1".into())]);
    let mut only_read = fs::metadata(d.path().join("z/b/c.txt")).unwrap().permissions();
    only_read.set_readonly(true);
    fs::set_permissions(d.path().join("z/b/c.txt"), only_read).unwrap();
    remove_tree(&d.path().join("z")).await.unwrap();
    assert!(!d.path().join("z").exists());
    assert!(move_dir(&d.path().join("no"), &d.path().join("x")).await.is_err());
    assert!(free_space(d.path()).unwrap() > 0);
}
#[cfg(windows)]
#[tokio::test]
async fn waits_for_a_file_in_use() {
    use std::os::windows::fs::OpenOptionsExt;
    let d = tempdir().unwrap();
    put(d.path(), &[("a.txt", "1"), ("b.txt", "2")]);
    for n in ["a.txt", "b.txt"] {
        let held = fs::OpenOptions::new().read(true).share_mode(0).open(d.path().join(n)).unwrap();
        std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(400)); drop(held); });
        if n == "a.txt" { move_dir(&d.path().join(n), &d.path().join("c.txt")).await.unwrap(); } else { remove_tree(&d.path().join(n)).await.unwrap(); }
    }
    assert_eq!(files(d.path()), [("c.txt".into(), "1".into())]);
}
#[tokio::test]
async fn copy_with_progress_and_cancel() {
    let d = tempdir().unwrap();
    put(d.path(), &[("a/uno", "11"), ("a/no/x", "3"), ("a/dos/y", "22")]);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (s, cancel) = (seen.clone(), never());
    let on: OnProgress = Arc::new(move |p: Progress| s.lock().unwrap().push((p.stage, p.done, p.total)));
    copy_tree(&d.path().join("a"), &d.path().join("b"), Some(Arc::new(|r: &str| r == "no")), "copying", &on, &cancel).await.unwrap();
    assert_eq!(files(&d.path().join("b")), [("dos/y".into(), "22".into()), ("uno".into(), "11".into())]);
    assert_eq!(seen.lock().unwrap().last().unwrap(), &("copying".into(), Some(4), Some(4)));
    cancel.cancel();
    assert!(copy_tree(&d.path().join("a"), &d.path().join("c"), None, "copying", &on, &cancel).await.unwrap_err().is("cancelled"));
    let zip = d.path().join("z.zip");
    assert!(zip_dir(&d.path().join("a"), &zip, None, &on, &cancel).await.unwrap_err().is("cancelled"));
    assert!(!zip.exists() && !with_suffix(&zip, ".parcial").exists());
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn fix_b3_full_disk_while_zipping() {
    for size in [10, 3_000_000] {
        let d = tempdir().unwrap();
        put(d.path(), &[("srv/server.jar", &"x".repeat(size))]);
        let zip = d.path().join("copia.zip");
        // Every write to this device answers that the disk is full.
        std::os::unix::fs::symlink("/dev/full", with_suffix(&zip, ".parcial")).unwrap();
        let e = tokio::time::timeout(std::time::Duration::from_secs(10), zip_dir(&d.path().join("srv"), &zip, None, &no_progress(), &never())).await.expect("it hangs").unwrap_err();
        assert_eq!((e.code.as_str(), e.params.len()), ("diskFull", 0));
        assert!(!zip.exists() && fs::symlink_metadata(with_suffix(&zip, ".parcial")).is_err());
    }
}
#[test]
fn fix_b10_damaged_last_line() {
    for (text, key) in [("motd=hola\nroto\\", "roto\\"), ("a\\", "a\\"), ("motd=1\r\n\\", "\\")] {
        let mut p = Properties::parse(text);
        assert_eq!(p.get(key), Some(""), "{text}");
        assert!(p.to_string().trim_end().ends_with(text.lines().last().unwrap()));
        p.set("pvp", "true");
        assert_eq!(Properties::parse(&p.to_string().replace("\\\n", "\\\\\n")).get("pvp"), Some("true"));
    }
}
#[test]
fn properties_example() {
    let mut p = Properties::parse("#Minecraft\r\nmotd=La\\u0020granja\r\n\r\nrara clave\r\nmotd = b\\=c \r\n");
    assert_eq!((p.get("motd"), p.get("rara")), (Some("b=c "), Some("clave")));
    p.set("motd", " Íñigo: 😀");
    p.set("nueva", "1");
    p.delete("rara");
    assert_eq!(p.to_string(), "#Minecraft\r\nmotd=La\\u0020granja\r\n\r\nmotd=\\ \\u00CD\\u00F1igo\\: \\uD83D\\uDE00\r\nnueva=1\r\n");
}
#[test]
fn address_of_another_pc() {
    assert_eq!(validate_prop("server-ip", "203.0.113.9"), Err(AppError::new("ipNotMine").with("ip", "203.0.113.9")));
    assert!(validate_prop("server-ip", "").is_ok() && validate_prop("server-ip", "0.0.0.0").is_ok());
}

#[tokio::test]
async fn zip_names_that_are_refused() {
    for name in ["a.txt:oculto", "x/b:c", "NUL", "x/con.txt", "aux .json", "COM1", "x/lpt9.log", "com¹", "CONOUT$", "a/.../b", "a/ /b"] {
        let d = tempdir().unwrap();
        let e = unzip(&zip_of(&d, &[("bien", "1"), (name, "2")]), &d.path().join("x"), None, "s", &no_progress(), &never()).await.unwrap_err();
        assert_eq!((e.code.as_str(), e.params["file"].as_str(), e.detail.as_str()), ("badZip", Some("prueba.zip"), name));
    }
    let d = tempdir().unwrap();
    unzip(&zip_of(&d, &[("console.txt", "1"), ("com10", "2"), ("nulo/auxiliar", "3")]), &d.path().join("x"), None, "s", &no_progress(), &never()).await.unwrap();
    // A new name can uncover an absolute path or climb.
    for (from, to) in [("m/C:/x", "C:/x"), ("m//etc/x", "/etc/x"), ("m/x", "../x"), ("m/x", "a\\..\\..\\x"), ("m/x", "\\\\pc\\x")] {
        let map: MapName = Arc::new(move |_| Some(to.into()));
        assert!(unzip(&zip_of(&d, &[(from, "1")]), &d.path().join("y"), Some(map), "s", &no_progress(), &never()).await.unwrap_err().is("badZip"), "{to}");
    }
}

#[tokio::test]
async fn fix_b6_nether_and_end_come_back() {
    let d = tempdir().unwrap();
    let (a, z, zip) = (d.path().join("a"), d.path().join("z"), d.path().join("Mi mundo.zip"));
    put(&a, &[("world/level.dat", "L"), ("world/session.lock", "s"), ("world_nether/DIM-1/r.mca", "N"), ("world_nether/level.dat", "NL"), ("world_the_end/DIM1/r.mca", "E"), ("world_end_no/x", "x"), ("server.jar", "j")]);
    w::export_world(&a, "world", &zip, &no_progress()).await.unwrap();
    put(&z, &[("Mi_mundo_nether/otro", "de antes")]);
    let name = w::import_world(&z, &zip, &no_progress()).await.unwrap();
    assert_eq!(name, "Mi_mundo 2", "the folder of another world is not mixed");
    assert_eq!(w::world_folders(&z, &name), ["Mi_mundo 2", "Mi_mundo 2_nether", "Mi_mundo 2_the_end"]);
    let pairs = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
    assert_eq!(files(&z), pairs(&[("Mi_mundo 2/level.dat", "L"), ("Mi_mundo 2_nether/DIM-1/r.mca", "N"), ("Mi_mundo 2_nether/level.dat", "NL"), ("Mi_mundo 2_the_end/DIM1/r.mca", "E"), ("Mi_mundo_nether/otro", "de antes")]));
    w::rename_world(&z, &name, "world").await.unwrap();
    assert_eq!(w::world_folders(&z, "world").len(), 3);
    let list = w::list_worlds(&z, "world").await.unwrap();
    assert_eq!((list.len(), list[0].size, list[0].active), (1, 5, true));
    // The same inside another folder, and a world alone.
    let deep = zip_of(&d, &[("copia/w/level.dat", "1"), ("copia/w_nether/x", "2"), ("w_the_end/x", "no")]);
    let name = w::import_world(&d.path().join("q"), &deep, &no_progress()).await;
    assert_eq!(name.unwrap(), "prueba");
    assert_eq!(files(&d.path().join("q")), pairs(&[("prueba/level.dat", "1"), ("prueba_nether/x", "2")]));
}
#[tokio::test]
async fn worlds_from_folders() {
    let d = tempdir().unwrap();
    put(d.path(), &[("orig/Mi mundo/level.dat", "L"), ("orig/Mi mundo/session.lock", "s"), ("orig/nada/x", "x"), ("srv/ñu/level.dat", "1"), ("srv/zeta/level.dat", "1"), ("srv/Oso/level.dat", "1"), ("srv/mods/x", "1")]);
    let srv = d.path().join("srv");
    for want in ["Mi_mundo", "Mi_mundo 2"] { assert_eq!(w::import_world(&srv, &d.path().join("orig/Mi mundo"), &no_progress()).await.unwrap(), want); }
    assert!(w::import_world(&srv, &d.path().join("orig/nada"), &no_progress()).await.unwrap_err().is("notAWorld"));
    assert!(w::export_world(&srv, "falta", &d.path().join("x.zip"), &no_progress()).await.unwrap_err().is("notAWorld"));
    let names: Vec<_> = w::list_worlds(&srv, "zeta").await.unwrap().into_iter().map(|w| w.name).collect();
    assert_eq!(names, ["zeta", "Mi_mundo", "Mi_mundo 2", "ñu", "Oso"]);
    assert!(read_names(&srv).unwrap().iter().all(|(n, _)| !n.starts_with(".importando")));
}
#[tokio::test]
async fn retention_and_names() {
    let d = tempdir().unwrap();
    let n = |s: &str, k: &str| format!("2026-01-01_10-00-{s}_{k}_26.3_ligero.zip");
    for f in [n("00", "manual"), n("01", "programado"), n("02", "mundo"), n("02-2", "programado"), n("03", "version"), "otro.zip".into()] { fs::write(d.path().join(f), "x").unwrap(); }
    assert_eq!(b::prune(d.path(), 2.0).await.unwrap(), [n("02", "mundo"), n("01", "programado")]);
    assert_eq!(b::prune(d.path(), 0.0).await.unwrap(), [n("02-2", "programado")]);
    assert_eq!(b::list_backups(d.path()).await.len(), 2);
    assert!(b::list_backups(&d.path().join("no")).await.is_empty());
    put(d.path(), &[("srv/a", "1")]);
    let mut made = Vec::new();
    for _ in 0..3 { made.push(b::make_backup(&d.path().join("srv"), &d.path().join("r"), b::BackupKind::Manual, "26.3", false, &no_progress(), &never()).await.unwrap()); }
    made.reverse();
    assert_eq!(b::list_backups(&d.path().join("r")).await.into_iter().map(|b| b.file).collect::<Vec<_>>(), made);
}
#[tokio::test]
async fn restore_keeps_what_the_backup_lacks() {
    for full in [false, true] {
        let d = tempdir().unwrap();
        let (srv, zip) = (d.path().join("servidores/x"), d.path().join("c.zip"));
        put(&srv, &[("granja.json", "viejo"), ("world/level.dat", "1"), ("server.jar", "jar1"), ("libraries/a.jar", "lib1")]);
        let skip: Skip = Arc::new(move |r| b::skip_always(r) || (!full && (r == "server.jar" || r.starts_with("libraries"))));
        zip_dir(&srv, &zip, Some(skip), &no_progress(), &never()).await.unwrap();
        put(&srv, &[("world/level.dat", "2"), ("world/nuevo", "n"), ("server.jar", "jar2"), ("logs/latest.log", "log"), ("nuevo.txt", "n")]);
        b::restore_into(&srv, &zip, full, "meta", &no_progress()).await.unwrap();
        let mut want = vec![("granja.json", "meta"), ("granja.json.bak", "viejo"), ("libraries/a.jar", "lib1"), ("logs/latest.log", "log"), ("server.jar", if full { "jar1" } else { "jar2" }), ("world/level.dat", "1")];
        want.sort();
        assert_eq!(files(&srv), want.into_iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>());
        assert_eq!(read_names(&d.path().join("servidores")).unwrap().len(), 1);
        // A folder that only happens to be called like that is not deleted.
        put(d.path(), &[("servidores/x.anterior/y", "1")]);
        assert_eq!(b::restore_into(&srv, &zip, full, "meta", &no_progress()).await.unwrap_err().code, "restoreLeftover");
        b::recover_restores(&d.path().join("servidores")).await.unwrap();
        assert!(d.path().join("servidores/x.anterior/y").exists());
        let bad = zip_of(&d, &[]);
        assert_eq!(b::restore_into(&srv, &bad, full, "meta", &no_progress()).await.unwrap_err().code, "badZip");
    }
}
#[tokio::test]
async fn damaged_backup_changes_nothing() {
    let d = tempdir().unwrap();
    let srv = d.path().join("servidores/x");
    put(&srv, &[("server.jar", "j"), ("a", "1"), ("logs/l", "l")]);
    let before = files(d.path());
    let zip = zip_of(&d, &[("a", "2"), ("bb:c", "mal")]);
    assert!(b::restore_into(&srv, &zip, false, "m", &no_progress()).await.unwrap_err().is("badZip"));
    fs::remove_file(zip).unwrap();
    assert_eq!(files(d.path()), before);
}

#[tokio::test]
async fn a_player_without_id_can_be_removed_and_the_rest_is_kept() {
    use egg_core::players::{edit_list, PlayerEntry, PlayerList};
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("ops.json");
    std::fs::write(&f, r#"[{"name":"Ana"},{"name":"Beto"},{"name":"Caro","uuid":"u","level":2,"mine":1}]"#).unwrap();
    let entry = |v: serde_json::Value| serde_json::from_value::<PlayerEntry>(v).unwrap();
    edit_list(d.path(), "26.3", PlayerList::Ops, &entry(serde_json::json!({"name": "Ana"})), false).await.unwrap();
    edit_list(d.path(), "26.3", PlayerList::Ops, &entry(serde_json::json!({"name": "Caro", "uuid": "u", "level": 2, "mine": 1})), true).await.unwrap();
    let now: serde_json::Value = serde_json::from_slice(&std::fs::read(&f).unwrap()).unwrap();
    assert_eq!(now, serde_json::json!([{"name": "Beto"}, {"name": "Caro", "uuid": "u", "level": 4, "mine": 1, "bypassesPlayerLimit": false}]));
}
