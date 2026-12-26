//! Adding, turning off and updating mods.
#![cfg(feature = "test-hooks")]
#![allow(clippy::unwrap_used)]
mod net_support;
use egg_core::error::AppError;
use egg_core::http::{Http, USER_AGENT};
use egg_core::mods::*;
use egg_core::types::{no_progress, CancellationToken, ServerType};
use net_support::{json as reply, names, ok, sha256, status, zip, Site};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};

const T: ServerType = ServerType::Fabric;
fn failed<V>(r: Result<V, AppError>) -> (String, Value) { let e = r.err().unwrap(); (e.code, Value::Object(e.params)) }

/// The manager runs these in tasks of their own, which only takes futures that can change thread.
#[allow(dead_code)]
fn can_change_thread(http: &'static Http) {
    use egg_core::{java::JavaManager, ping, providers::*};
    fn ok(_: impl Send + 'static) {}
    static GO: std::sync::LazyLock<(CancellationToken, egg_core::types::OnProgress)> = std::sync::LazyLock::new(|| (CancellationToken::new(), no_progress()));
    let dir = Path::new("");
    ok(async move { let _ = list_mods(dir, T, "").await; });
    ok(async move { let _ = add_mod(dir, T, "", dir).await; });
    ok(async move { let _ = set_mod_enabled(dir, T, "", true).await; });
    ok(async move { let _ = search_modrinth(http, T, "", "", 0).await; });
    ok(async move { let _ = install_from_modrinth(http, dir, T, "", "", &GO.1, &GO.0).await; });
    ok(async move { let _ = (versions(http, T, true).await, builds(http, T, "").await, required_java(http, "").await); });
    ok(async move { let _ = install(&InstallContext { http, dir, mc: "", build: "", java: dir, signal: &GO.0, on_progress: &GO.1 }, T).await; });
    ok(async move { let _ = run_hidden(dir, &[""], dir, &GO.0, INSTALLER_LIMIT).await; });
    ok(async move { let _ = ping::ping("", ping::TIMEOUT, false).await; });
    ok(async move { let _ = JavaManager::new("", std::sync::Arc::new(Http::new("", "").unwrap())).ensure(8, &GO.1, &GO.0).await; });
}

#[tokio::test]
async fn files() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, from) = (tmp.path().join("server"), tmp.path().join("in"));
    std::fs::create_dir_all(&from).unwrap();
    let jar = |n: &str, b: &[u8]| { std::fs::write(from.join(n), b).unwrap(); from.join(n) };
    let good = jar("Alfa.JAR", &zip(&[("fabric.mod.json", r#"{"id":"a","version":"1","environment":"client"}"#)]));
    assert_eq!(list_mods(&dir, T, "26.3").await.unwrap(), []);
    assert_eq!(failed(add_mod(&dir, ServerType::Vanilla, "26.3", &good).await), ("noModsHere".into(), json!({})));
    assert_eq!(failed(add_mod(&dir, T, "26.3", &jar("a.zip", b"")).await), ("notAJar".into(), json!({ "file": "a.zip" })));
    assert_eq!(failed(add_mod(&dir, T, "26.3", &jar("b.jar", b"no zip")).await), ("badZip".into(), json!({ "file": "b.jar" })));
    assert!(!dir.exists());
    // A warning does not stop it.
    let i = add_mod(&dir, T, "26.3", &good).await.unwrap();
    assert_eq!(serde_json::to_string(&i).unwrap(), format!(r#"{{"file":"Alfa.JAR","enabled":true,"name":"Alfa.JAR","version":"1","id":"a","loaders":["fabric"],"range":"","size":{},"warning":"clientOnly"}}"#, std::fs::metadata(&good).unwrap().len()));
    let mine = dir.join("mods/Alfa.JAR");
    assert_eq!(std::fs::read(&mine).unwrap(), std::fs::read(&good).unwrap());
    add_mod(&dir, T, "26.3", &dir.join("mods/../mods/Alfa.JAR")).await.unwrap();
    assert_eq!(std::fs::read(&mine).unwrap(), std::fs::read(&good).unwrap(), "adding the file that is already there must not empty it");
    assert_eq!(loaders_for(ServerType::Purpur), ["purpur", "paper", "spigot", "bukkit"]);
    add_mod(&dir, ServerType::Purpur, "26.3", &good).await.unwrap();
    assert_eq!(names(&dir), ["mods", "plugins"]);

    set_mod_enabled(&dir, T, "Alfa.JAR", true).await.unwrap();
    set_mod_enabled(&dir, T, "Alfa.JAR", false).await.unwrap();
    assert_eq!(names(&dir.join("mods")), ["Alfa.JAR.disabled"]);
    set_mod_enabled(&dir, T, "Alfa.JAR.disabled", false).await.unwrap();
    let l = list_mods(&dir, T, "26.3").await.unwrap();
    assert_eq!((l.len(), l[0].enabled, l[0].file.as_str()), (1, false, "Alfa.JAR.disabled"));
    set_mod_enabled(&dir, T, "Alfa.JAR.disabled", true).await.unwrap();
    assert_eq!(names(&dir.join("mods")), ["Alfa.JAR"]);
    assert_eq!(set_mod_enabled(&dir, T, "../../in/Alfa.JAR", false).await.unwrap_err().detail, "path outside folder");
    assert_eq!(set_mod_enabled(&dir, ServerType::Vanilla, "a.jar", false).await.unwrap_err().code, "unexpected");
    assert!(good.exists());
}

fn version(id: &str, file: &str, number: &str, needs: Value) -> Value {
    let b = zip(&[("x", file)]);
    json!({ "id": format!("v-{id}"), "project_id": id, "name": format!("Mod {id}"), "version_number": number, "version_type": "release", "dependencies": needs, "files": [
        { "url": "https://cdn.test/wrong", "filename": "wrong.jar", "primary": false }, { "url": format!("https://cdn.test/{file}"), "filename": file, "primary": true, "size": b.len(), "hashes": { "sha256": sha256(&b), "sha1": hex::encode(<sha1::Sha1 as sha2::Digest>::digest(&b)) } } ] })
}
#[tokio::test]
async fn modrinth_updates_and_dependencies() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("s");
    let newest = Arc::new(Mutex::new("a-1.jar"));
    let n = newest.clone();
    let site = Site::new(move |p| {
        let need = |p: Option<&str>, v: Option<&str>, t: &str| json!({ "project_id": p, "version_id": v, "dependency_type": t });
        if let Some(f) = p.strip_prefix("/cdn.test/") { return ok(zip(&[("x", f)])); }
        match p.split('?').next().unwrap() {
            "/api.modrinth.com/v2/project/A/version" => {
                let mut beta = version("A", "beta.jar", "9", json!([]));
                beta["version_type"] = json!("beta");
                reply(json!([beta, version("A", *n.lock().unwrap(), "1", json!([need(Some("B"), None, "required"), need(None, Some("fixed"), "required"), need(Some("C"), None, "optional"), need(Some("A"), None, "required")]))]))
            }
            "/api.modrinth.com/v2/project/B/version" => reply(json!([version("B", "b.jar", "2", json!([need(Some("D"), Some("fixed"), "required")]))])),
            "/api.modrinth.com/v2/version/fixed" => reply(version("D", "d.jar", "3", json!([]))),
            "/api.modrinth.com/v2/project/none/version" => ok("[]"),
            _ => status(404),
        }
    }).await;
    let http = Http::new(tmp.path().join("cache"), USER_AGENT).unwrap().with_base(&site.base);
    let (none, go) = (no_progress(), CancellationToken::new());
    let add = async |p: &str| install_from_modrinth(&http, &dir, T, "26.3", p, &none, &go).await;
    let mods = dir.join("mods");
    // d.jar is already there, turned off: it is written down but not downloaded.
    std::fs::create_dir_all(&mods).unwrap();
    std::fs::write(mods.join("d.jar.disabled"), "mine").unwrap();
    assert_eq!(add("A").await.unwrap(), ["Mod A", "Mod B"]);
    assert_eq!((names(&mods), site.hits("/cdn.test/d.jar")), (vec!["a-1.jar".into(), "b.jar".into(), "d.jar.disabled".into()], 0));
    let index = |n: &str| std::fs::read_to_string(dir.join("granja-mods.json")).unwrap().contains(n);
    assert!(index("\"D\": {\n    \"file\": \"d.jar\",\n    \"version\": \"3\"\n  }") && index("a-1.jar"));
    assert_eq!(installed_projects(&dir, T).await, ["A", "B", "D"]);

    // An update replaces the old file and leaves what it needs alone.
    *newest.lock().unwrap() = "a-2.jar";
    std::fs::remove_file(http.cache_file(&format!("https://{}", site.asked.lock().unwrap()[0].trim_start_matches('/')))).unwrap();
    assert_eq!(add("A").await.unwrap(), ["Mod A"]);
    assert_eq!((names(&mods), site.hits("/cdn.test/b.jar")), (vec!["a-2.jar".into(), "b.jar".into(), "d.jar.disabled".into()], 1));
    std::fs::remove_file(mods.join("b.jar")).unwrap();
    assert_eq!(installed_projects(&dir, T).await, ["A", "D"]);

    assert_eq!(failed(add("none").await), ("noCompatibleMod".into(), json!({ "version": "26.3" })));
    assert_eq!(failed(add("other").await).0, "notFound");
    assert_eq!(install_from_modrinth(&http, &dir, ServerType::Vanilla, "26.3", "A", &none, &go).await.unwrap_err().code, "unexpected");
}
/// The list of installed mods may come with an imported server.
#[tokio::test]
async fn safe_an_update_deletes_one_file_at_most() {
    let tmp = tempfile::tempdir().unwrap();
    let site = Site::new(|p| if let Some(f) = p.strip_prefix("/cdn.test/") { ok(zip(&[("x", f)])) } else { reply(json!([version("A", "a-2.jar", "2", json!([]))])) }).await;
    let http = Http::new(tmp.path().join("cache"), USER_AGENT).unwrap().with_base(&site.base);
    for old in [json!({ "version": "1" }), json!({ "file": "" }), json!({ "file": "config" }), json!({ "file": "../world" }), json!({ "file": "." }), json!({ "file": ".." }), json!({ "file": "..\\\\world" })] {
        let dir = tmp.path().join("s");
        let _ = std::fs::remove_dir_all(&dir);
        for (f, t) in [("mods/config/a.toml", "x"), ("mods/other.jar", "x"), ("world/level.dat", "x")] { let p = dir.join(f); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, t).unwrap(); }
        std::fs::write(dir.join("granja-mods.json"), json!({ "A": old }).to_string()).unwrap();
        assert_eq!(install_from_modrinth(&http, &dir, T, "26.3", "A", &no_progress(), &CancellationToken::new()).await.unwrap(), ["Mod A"]);
        assert_eq!(names(&dir.join("mods")), ["a-2.jar", "config", "other.jar"], "{old}");
        assert!(dir.join("mods/config/a.toml").exists() && dir.join("world/level.dat").exists());
    }
}
#[tokio::test]
async fn search_without_the_retired_filter() {
    let tmp = tempfile::tempdir().unwrap();
    let site = Site::new(|p| if p.contains("server_side") { status(400) } else { reply(json!({ "hits": [{ "project_id": "A", "slug": "a", "title": "Ñ", "description": "d", "author": "x", "downloads": 7, "icon_url": "https://i.test/a.png" }], "total_hits": 41 })) }).await;
    let http = Http::new(Path::new(tmp.path()), USER_AGENT).unwrap().with_base(&site.base);
    let r = search_modrinth(&http, T, "26.3", "x", 40).await.unwrap();
    assert_eq!(json!(r), json!({ "hits": [{ "id": "A", "slug": "a", "title": "Ñ", "description": "d", "author": "x", "downloads": 7, "icon": "https://i.test/a.png" }], "total": 41 }));
    assert_eq!(site.asked.lock().unwrap().len(), 2);
}
