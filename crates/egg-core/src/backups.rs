//! Backups: names, contents, retention and restoring.
use crate::{
    error::{AppError, At, Result},
    fsutil::{atomic_write_now, base_name, blocking, inside, list_zip_now, move_dir_now, read_names, remove_tree_now, unzip_now, with_suffix, zip_dir, Kind, Skip},
    jsstr::{iso_from, json_parse, local_ms, local_parts, locale_compare, now_ms, Lang},
    types::{CancellationToken, OnProgress},
    worlds::no_lock,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{fs, path::{Path, PathBuf}, sync::{Arc, LazyLock}};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackupKind { Manual, Programado, Version, Mundo, Restaurar }
impl BackupKind {
    const ALL: [Self; 5] = [Self::Manual, Self::Programado, Self::Version, Self::Mundo, Self::Restaurar];
    pub fn as_str(self) -> &'static str { match self { Self::Manual => "manual", Self::Programado => "programado", Self::Version => "version", Self::Mundo => "mundo", Self::Restaurar => "restaurar" } }
}
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BackupInfo { pub file: String, pub kind: BackupKind, pub mc: String, pub full: bool, pub at: String, pub size: u64 }

static NAME: LazyLock<Option<fancy_regex::Regex>> = LazyLock::new(|| fancy_regex::Regex::new(r"^([0-9]{4})-([0-9]{2})-([0-9]{2})_([0-9]{2})-([0-9]{2})-([0-9]{2})(?:-[0-9]+)?_(manual|programado|version|mundo|restaurar)_([^\n\r\u{2028}\u{2029}]+)_(completo|ligero)\.zip$").ok());
/// Kind, version, completeness and date that a file name says. None for other files.
fn parse_name(file: &str) -> Option<BackupInfo> {
    let m = NAME.as_ref()?.captures(file).ok()??;
    let text = |i: usize| m.get(i).map_or("", |g| g.as_str());
    let num = |i: usize| text(i).parse::<i64>().unwrap_or(0);
    let kind = BackupKind::ALL.into_iter().find(|k| k.as_str() == text(7))?;
    Some(BackupInfo { file: file.into(), kind, mc: text(8).into(), full: text(9) == "completo", at: iso_from(local_ms(num(1), num(2), num(3), num(4), num(5), num(6))), size: 0 })
}

/// Never useful in a backup, or locked by the running server.
pub fn skip_always(rel: &str) -> bool {
    ["logs", "crash-reports", "cache", "debug"].contains(&rel.split('/').next().unwrap_or("")) || no_lock(rel) || [".tmp", ".parcial", ".lck"].iter().any(|x| rel.ends_with(x))
}
/// Game files that can be downloaded again. A full backup keeps them, a light one does not.
fn is_engine(rel: &str) -> bool {
    ["libraries", "versions"].contains(&rel.split('/').next().unwrap_or("")) || (!rel.contains('/') && rel.len() > 4 && rel.ends_with(".jar"))
}

/// Newest first.
pub async fn list_backups(dir: &Path) -> Vec<BackupInfo> {
    let dir = dir.to_path_buf();
    blocking(move || {
        let mut out: Vec<BackupInfo> = read_names(&dir).unwrap_or_default().iter().filter_map(|(n, _)| {
            let info = parse_name(n)?;
            Some(BackupInfo { size: fs::metadata(dir.join(n)).ok()?.len(), ..info })
        }).collect();
        // In this order `_` goes before `-`, so the second backup of the same second (`-2`) is the newer one.
        out.sort_by(|a, b| locale_compare(&b.file, &a.file, Lang::En, false));
        Ok(out)
    }).await.unwrap_or_default()
}
/// Returns the name of the new file.
pub async fn make_backup(server_dir: &Path, backup_dir: &Path, kind: BackupKind, mc: &str, full: bool, on_progress: &OnProgress, cancel: &CancellationToken) -> Result<String> {
    let [y, mo, d, h, mi, s] = local_parts(now_ms());
    let name = |extra: &str| format!("{y}-{mo:02}-{d:02}_{h:02}-{mi:02}-{s:02}{extra}_{}_{mc}_{}.zip", kind.as_str(), if full { "completo" } else { "ligero" });
    let mut file = name("");
    for i in 2.. {
        if !backup_dir.join(&file).exists() { break; }
        file = name(&format!("-{i}"));
    }
    let skip: Skip = Arc::new(move |r| skip_always(r) || (!full && is_engine(r)));
    zip_dir(server_dir, &backup_dir.join(&file), Some(skip), on_progress, cancel).await?;
    Ok(file)
}
/// Deletes the oldest automatic backups and returns their names. Copies made by hand are never deleted.
pub async fn prune(dir: &Path, keep: f64) -> Result<Vec<String>> {
    let old: Vec<String> = list_backups(dir).await.into_iter().filter(|b| b.kind != BackupKind::Manual).skip(keep.max(1.0) as usize).map(|b| b.file).collect();
    for f in &old {
        let p = inside(dir, f)?;
        match fs::remove_file(&p) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(AppError::io(e, p)), _ => {} }
    }
    Ok(old)
}

// ---- Restoring ----
//
// Next to the server `x` there are `x.restaurando` (new files), `x.anterior` (previous files) and a small note,
// `x.restaurando.json`, that says which items were taken from the server. The restore counts from the moment in which
// `x.restaurando` becomes `x`. Whatever interrupts it before, everything goes back; after, only the cleaning is left.

struct Paths { server: PathBuf, fresh: PathBuf, old: PathBuf, note: PathBuf }
impl Paths {
    fn of(server: &Path) -> Self { Self { server: server.into(), fresh: with_suffix(server, ".restaurando"), old: with_suffix(server, ".anterior"), note: with_suffix(server, ".restaurando.json") } }
}
/// Called after each change on disk. Tests stop there, as if the app had died.
type Step<'a> = &'a mut dyn FnMut() -> Result<()>;

/// Replaces the files of a stopped server with those of a backup. `granja_json` is the metadata that the server must have
/// afterwards; it goes in before the swap, so that an interruption never leaves the metadata of the backup.
pub async fn restore_into(server_dir: &Path, zip: &Path, full: bool, granja_json: &str, on_progress: &OnProgress) -> Result<()> {
    let (p, zip, meta, on_progress) = (Paths::of(server_dir), zip.to_path_buf(), granja_json.to_owned(), on_progress.clone());
    blocking(move || {
        let done = restore_now(&p, &zip, full, &meta, &on_progress, &mut || Ok(()));
        if done.is_err() && p.note.exists() { let _ = recover_now(&p, &mut || Ok(())); }
        done
    }).await
}
fn write_note(p: &Paths, taken: &[String]) -> Result<()> { atomic_write_now(&p.note, json!({ "taken": taken }).to_string().as_bytes(), false) }
fn restore_now(p: &Paths, zip: &Path, full: bool, meta: &str, on_progress: &OnProgress, step: Step) -> Result<()> {
    if list_zip_now(zip)?.is_empty() { return Err(AppError::new("badZip").with("file", base_name(zip))); }
    // A previous failure may still have files of the server in the folder that is emptied here.
    if p.note.exists() { recover_now(p, &mut || Ok(()))?; }
    remove_tree_now(&p.fresh)?;
    if p.old.exists() { return Err(AppError::new("restoreLeftover").with("path", p.old.to_string_lossy())); }
    write_note(p, &[])?;
    step()?;
    unzip_now(zip, &p.fresh, None, "restoring", on_progress, &CancellationToken::new())?;
    step()?;
    atomic_write_now(&p.fresh.join("granja.json"), meta.as_bytes(), true)?;
    step()?;
    // Things that the backup leaves out on purpose are carried over from the current folder.
    let taken: Vec<String> = read_names(&p.server).at(&p.server)?.into_iter().map(|(n, _)| n).filter(|n| (skip_always(n) || (!full && is_engine(n))) && !p.fresh.join(n).exists()).collect();
    write_note(p, &taken)?;
    step()?;
    for n in &taken { move_dir_now(&p.server.join(n), &p.fresh.join(n))?; step()?; }
    move_dir_now(&p.server, &p.old)?;
    step()?;
    move_dir_now(&p.fresh, &p.server)?;
    step()?;
    remove_tree_now(&p.old)?;
    step()?;
    remove_tree_now(&p.note)
}
/// Finishes or undoes one interrupted restore. It can be interrupted too and called again.
fn recover_now(p: &Paths, step: Step) -> Result<()> {
    if !p.server.exists() {
        if !p.old.exists() { return Ok(()); }
        move_dir_now(&p.old, &p.server)?;
        step()?;
    }
    if p.fresh.exists() {
        let note = fs::read(&p.note).ok().and_then(|b| json_parse(&String::from_utf8_lossy(&b)));
        let taken: Vec<String> = match note.as_ref().and_then(|n| n.get("taken")).and_then(Value::as_array) {
            Some(a) => a.iter().filter_map(Value::as_str).map(String::from).collect(),
            // Version 2 left no note. What a backup never has came from the server.
            None => read_names(&p.fresh).at(&p.fresh)?.into_iter().map(|(n, _)| n).filter(|n| skip_always(n) || is_engine(n)).collect(),
        };
        for n in taken {
            let (from, to) = (inside(&p.fresh, &n)?, inside(&p.server, &n)?);
            if from.exists() && !to.exists() { move_dir_now(&from, &to)?; step()?; }
        }
        remove_tree_now(&p.fresh)?;
        step()?;
    } else if p.note.exists() {
        remove_tree_now(&p.old)?;
        step()?;
    }
    remove_tree_now(&p.note)
}
/// To call at start, before the servers are loaded: puts every restore that was cut in order. All are tried; the first error is returned.
pub async fn recover_restores(servers_dir: &Path) -> Result<()> {
    let dir = servers_dir.to_path_buf();
    blocking(move || {
        let names = read_names(&dir).at(&dir)?;
        let mut first = Ok(());
        for (n, kind) in &names {
            // Without a note only a missing server is repaired: a folder may just be called like that.
            let server = match (n.strip_suffix(".restaurando.json"), n.strip_suffix(".anterior")) {
                (Some(x), _) if *kind == Kind::File => dir.join(x),
                (_, Some(x)) if *kind == Kind::Dir && !dir.join(x).exists() => dir.join(x),
                _ => continue,
            };
            let done = recover_now(&Paths::of(&server), &mut || Ok(()));
            if first.is_ok() { first = done; }
        }
        first
    }).await
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::{fsutil::walk, types::no_progress};
    fn put(root: &Path, files: &[(&str, &str)]) { for (n, t) in files { let p = root.join(n); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, t).unwrap(); } }
    fn files(root: &Path) -> Vec<(String, String)> { walk(root, None).into_iter().map(|e| (e.rel, if e.dir { "dir".into() } else { fs::read_to_string(e.abs).unwrap() })).collect() }
    /// Lets `n` changes happen and then behaves as if the app had died.
    fn dies_after(mut n: usize) -> impl FnMut() -> Result<()> { move || { if n == 0 { return Err(AppError::new("died")); } n -= 1; Ok(()) } }

    async fn farm(zip: &Path, d: &Path) -> Paths {
        let p = Paths::of(&d.join("servidores/x"));
        put(&p.server, &[("granja.json", "meta de antes"), ("world/level.dat", "viejo")]);
        zip_dir(&p.server, zip, None, &no_progress(), &CancellationToken::new()).await.unwrap();
        put(&p.server, &[("granja.json", "meta de ahora"), ("world/level.dat", "nuevo"), ("server.jar", "jar"), ("libraries/a/b.jar", "lib"), ("versions/v.jar", "v"), ("logs/latest.log", "log"), ("solo-ahora.txt", "1")]);
        p
    }
    #[tokio::test]
    async fn fix_b5_restore_cut_at_any_step() {
        let (mut undone, mut finished) = (0, 0);
        for cut in 0.. {
            for cut_again in 0..12 {
                let d = tempfile::tempdir().unwrap();
                let zip = d.path().join("c.zip");
                let p = farm(&zip, d.path()).await;
                let root = d.path().join("servidores");
                let before = files(&root);
                if restore_now(&p, &zip, false, "meta final", &no_progress(), &mut dies_after(cut)).is_ok() { assert!(undone >= 7 && finished >= 2, "{undone} {finished}"); return; }
                // The app may also die while it puts things in order.
                let died_again = recover_now(&p, &mut dies_after(cut_again)).is_err();
                recover_restores(&root).await.unwrap();
                let after = files(&root);
                if after == before { undone += 1; } else {
                    finished += 1;
                    let text = |n: &str| fs::read_to_string(p.server.join(n)).unwrap();
                    assert_eq!([text("granja.json"), text("world/level.dat"), text("server.jar"), text("libraries/a/b.jar"), text("versions/v.jar"), text("logs/latest.log")], ["meta final", "viejo", "jar", "lib", "v", "log"], "cut {cut}/{cut_again}");
                    assert_eq!(read_names(&root).unwrap(), [("x".to_string(), Kind::Dir)]);
                }
                if !died_again { break; }
            }
        }
    }
    /// The state that version 2 leaves when it dies between its two renames, or before them.
    #[tokio::test]
    async fn fix_b5_left_by_version_2() {
        let d = tempfile::tempdir().unwrap();
        let p = Paths::of(&d.path().join("x"));
        put(&p.old, &[("granja.json", "m"), ("world/level.dat", "nuevo"), ("solo", "1")]);
        put(&p.fresh, &[("granja.json", "de antes"), ("world/level.dat", "viejo"), ("server.jar", "jar"), ("libraries/a.jar", "lib"), ("logs/l", "log")]);
        recover_restores(d.path()).await.unwrap();
        assert_eq!(files(d.path()).into_iter().filter(|(_, t)| t != "dir").collect::<Vec<_>>(), [("x/granja.json", "m"), ("x/libraries/a.jar", "lib"), ("x/logs/l", "log"), ("x/server.jar", "jar"), ("x/solo", "1"), ("x/world/level.dat", "nuevo")].map(|(a, b)| (a.to_string(), b.to_string())));
    }
}
