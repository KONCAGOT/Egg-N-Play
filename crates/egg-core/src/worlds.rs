//! Worlds of a server: list, import and export.
use crate::{
    error::{AppError, At, Result},
    fsutil::{base_name, blocking, copy_tree, folder_size, list_zip, move_dir, read_names, remove_tree, safe_name, unique_dir, unzip, zip_dir, Kind, MapName, Skip},
    jsstr::{iso_from, locale_compare, now_ms, system_ms, Lang},
    types::{CancellationToken, OnProgress},
};
use serde::Serialize;
use std::{fs, path::{Path, PathBuf}, sync::Arc};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WorldInfo { pub name: String, pub active: bool, pub size: u64, pub modified: String }
/// The running server holds this file.
pub fn no_lock(rel: &str) -> bool { rel == "session.lock" || rel.ends_with("/session.lock") }

/// Paper and Purpur used to keep the Nether and the End in folders next to the main world.
const COMPANIONS: [&str; 2] = ["_nether", "_the_end"];
/// The folders of a world that exist, the main one first.
pub fn world_folders(dir: &Path, name: &str) -> Vec<String> {
    std::iter::once("").chain(COMPANIONS).map(|c| format!("{name}{c}")).filter(|n| dir.join(n).exists()).collect()
}

pub async fn list_worlds(dir: &Path, active: &str) -> Result<Vec<WorldInfo>> {
    let (dir, active) = (dir.to_path_buf(), active.to_owned());
    blocking(move || {
        let names: Vec<String> = read_names(&dir).unwrap_or_default().into_iter().filter(|(_, k)| *k == Kind::Dir).map(|(n, _)| n).collect();
        let mut out = Vec::new();
        for name in &names {
            if COMPANIONS.iter().filter_map(|c| name.strip_suffix(c)).any(|main| names.iter().any(|n| n == main)) { continue; }
            let level = dir.join(name).join("level.dat");
            if !level.exists() { continue; }
            let size = world_folders(&dir, name).iter().map(|f| folder_size(&dir.join(f))).sum();
            let modified = fs::metadata(&level).and_then(|m| m.modified()).at(&level)?;
            out.push(WorldInfo { name: name.clone(), active: *name == active, size, modified: iso_from(system_ms(modified)) });
        }
        out.sort_by(|a, b| b.active.cmp(&a.active).then_with(|| locale_compare(&a.name, &b.name, Lang::Es, false)));
        Ok(out)
    }).await
}

/// Copies a world folder or zip into the server and returns its name there. Finds level.dat even when it is inside other
/// folders, and brings the Nether and the End folders that a zip has next to the world.
pub async fn import_world(dir: &Path, source: &Path, on_progress: &OnProgress) -> Result<String> {
    let is_dir = fs::metadata(source).at(source)?.is_dir();
    let file = base_name(source);
    let stem = if file.to_ascii_lowercase().ends_with(".zip") { file.get(..file.len() - 4).unwrap_or(&file) } else { &file };
    let base = safe_name(stem).replace(' ', "_");
    let tmp = dir.join(format!(".importando-{}", now_ms()));
    let done = bring(dir, source, is_dir, &base, &tmp, on_progress).await;
    let cleaned = remove_tree(&tmp).await;
    done.and_then(|name| cleaned.map(|()| name))
}
/// Folders inside the temporary one.
const PARTS: [&str; 3] = ["main", "_nether", "_the_end"];
async fn bring(dir: &Path, source: &Path, is_dir: bool, base: &str, tmp: &Path, on_progress: &OnProgress) -> Result<String> {
    let (never, not_a_world) = (CancellationToken::new(), || AppError::new("notAWorld").with("file", base_name(source)));
    if is_dir {
        if !source.join("level.dat").exists() { return Err(not_a_world()); }
        copy_tree(source, &tmp.join(PARTS[0]), Some(Arc::new(no_lock)), "copyingWorld", on_progress, &never).await?;
    } else {
        let names = list_zip(source).await?;
        let level = names.iter().filter(|n| *n == "level.dat" || n.ends_with("/level.dat")).min_by_key(|n| n.encode_utf16().count()).ok_or_else(not_a_world)?;
        let main = level.strip_suffix("level.dat").unwrap_or_default().to_owned();
        let mut roots = vec![(main.clone(), PARTS[0])];
        if let Some(world) = main.strip_suffix('/') { roots.extend(COMPANIONS.map(|c| (format!("{world}{c}/"), c))); }
        let map: MapName = Arc::new(move |n| {
            let (rest, part) = roots.iter().find_map(|(root, part)| n.strip_prefix(root.as_str()).map(|r| (r, part)))?;
            if rest.is_empty() || no_lock(n) { return None; }
            // An absolute name uncovered here must stay as it is, so that it is refused.
            Some(if rest.starts_with('/') { rest.into() } else { format!("{part}/{rest}") })
        });
        unzip(source, tmp, Some(map), "copyingWorld", on_progress, &never).await?;
    }
    let companions: Vec<&str> = COMPANIONS.into_iter().filter(|c| tmp.join(c).exists()).collect();
    // The folders of another world must not mix with the ones that come now.
    let mut name = base_name(&unique_dir(dir, base));
    for i in 2.. {
        if !dir.join(&name).exists() && companions.iter().all(|c| !dir.join(format!("{name}{c}")).exists()) { break; }
        name = format!("{base} {i}");
    }
    let mut moved: Vec<PathBuf> = Vec::new();
    for (part, suffix) in companions.iter().map(|c| (*c, *c)).chain([(PARTS[0], "")]) {
        let to = dir.join(format!("{name}{suffix}"));
        if let Err(e) = move_dir(&tmp.join(part), &to).await {
            for m in moved { let _ = remove_tree(&m).await; }
            return Err(e);
        }
        moved.push(to);
    }
    Ok(name)
}
/// Gives a world another name, with its Nether and End folders.
pub async fn rename_world(dir: &Path, from: &str, to: &str) -> Result<()> {
    for f in world_folders(dir, from) { move_dir(&dir.join(&f), &dir.join(format!("{to}{}", f.strip_prefix(from).unwrap_or_default()))).await?; }
    Ok(())
}

pub async fn export_world(dir: &Path, name: &str, zip_path: &Path, on_progress: &OnProgress) -> Result<()> {
    let parts = world_folders(dir, name);
    if parts.is_empty() { return Err(AppError::new("notAWorld").with("file", name)); }
    let skip: Skip = Arc::new(move |r| no_lock(r) || !parts.iter().any(|p| r.split('/').next() == Some(p)));
    zip_dir(dir, zip_path, Some(skip), on_progress, &CancellationToken::new()).await.map(drop)
}
