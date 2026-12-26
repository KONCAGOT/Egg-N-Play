//! Mods and plugins: what each jar says about itself, turning them on and off, and installing them from Modrinth.
use crate::error::{AppError, At, Result};
use crate::fsutil::{atomic_write, base_name, inside, read_json, read_names, read_zip_texts, remove_tree};
use crate::http::{field, js_join, js_text, js_truthy, odd, Algorithm, Checksum, Download, Http, FRESH};
use crate::jsstr::{encode_uri_component, is_js_space, js_trim, json_parse, locale_compare, Lang};
use crate::mcversion::{compare_versions, is_release};
use crate::types::{pretty, CancellationToken, OnProgress, ServerType};
use futures_util::{StreamExt, TryStreamExt};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Warning { WrongLoader, WrongVersion, ClientOnly, Unreadable }
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModInfo { pub file: String, pub enabled: bool, pub name: String, pub version: String, pub id: String, pub loaders: Vec<&'static str>, pub range: String, pub size: u64, pub warning: Option<Warning> }

pub fn mod_folder(t: ServerType) -> Option<&'static str> {
    match t { ServerType::Vanilla => None, ServerType::Paper | ServerType::Purpur => Some("plugins"), _ => Some("mods") }
}
pub fn loaders_for(t: ServerType) -> &'static [&'static str] {
    match t {
        ServerType::Vanilla => &[],
        ServerType::Forge => &["forge"],
        ServerType::Neoforge => &["neoforge"],
        ServerType::Fabric => &["fabric"],
        ServerType::Paper => &["paper", "spigot", "bukkit"],
        ServerType::Purpur => &["purpur", "paper", "spigot", "bukkit"],
    }
}

/// Maven range used by Forge: "[1.20,1.21)", "[1.20.1]", "1.20". `None` means that it cannot be decided.
pub fn in_maven_range(v: &str, range: &str) -> Option<bool> {
    if !is_release(v) { return None; }
    let r = js_trim(range);
    if r.is_empty() || r == "*" { return Some(true); }
    if !r.starts_with(['[', '(']) { return is_release(r).then(|| compare_versions(v, r).is_ge()); }
    let (mut parts, mut rest) = (Vec::new(), r);
    while let Some(open) = rest.find(['[', '(']) {
        let from = rest.get(open..).unwrap_or("");
        let Some(end) = from.find([']', ')']) else { break };
        parts.push((from.starts_with('['), from.get(1..end).unwrap_or(""), from.get(end..=end) == Some("]")));
        rest = from.get(end + 1..).unwrap_or("");
    }
    if parts.is_empty() || r.contains("${") { return None; }
    Some(parts.iter().any(|&(from_here, body, to_here)| {
        let mut ends = body.split(',').map(js_trim);
        let (lo, hi) = (ends.next().unwrap_or(""), ends.next());
        let Some(hi) = hi else { return compare_versions(v, lo).is_eq() };
        let above = lo.is_empty() || { let c = compare_versions(v, lo); c.is_gt() || (from_here && c.is_eq()) };
        let below = hi.is_empty() || { let c = compare_versions(v, hi); c.is_lt() || (to_here && c.is_eq()) };
        above && below
    }))
}

/// Fabric predicates: ">=1.20 <1.21", "~1.20.1", "1.20.x", "*". Several texts mean any of them.
pub fn in_fabric_range(v: &str, ranges: &[&str]) -> Option<bool> {
    if !is_release(v) { return None; }
    let results: Vec<_> = ranges.iter().map(|r| fabric_all(v, r)).collect();
    if results.contains(&Some(true)) { Some(true) } else if results.contains(&None) { None } else { Some(false) }
}
/// Every part must accept the version. The first one that refuses it, or that cannot be read, decides.
fn fabric_all(v: &str, expr: &str) -> Option<bool> {
    for t in expr.split(is_js_space).filter(|t| !t.is_empty() && *t != "*") {
        if !fabric_one(v, t)? { return Some(false); }
    }
    Some(true)
}
fn fabric_one(v: &str, t: &str) -> Option<bool> {
    let op = [">=", "<=", ">", "<", "=", "~", "^"].into_iter().find(|o| t.starts_with(o)).unwrap_or("");
    let t = t.get(op.len()..)?;
    let t = t.strip_prefix('v').unwrap_or(t);
    // "1.20.x-beta": numbers and wildcards, then an optional suffix.
    let (numbers, suffix) = t.split_at(t.find('-').unwrap_or(t.len()));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let mut parts = numbers.split('.');
    if !digits(parts.next()?) || !parts.all(|p| digits(p) || matches!(p, "x" | "X" | "*")) { return None; }
    if let Some(cut) = numbers.find(['x', 'X', '*']) {
        // Any operator before a wildcard is ignored.
        let base = numbers.get(..cut - 1)?;
        return Some(v == base || v.strip_prefix(base).is_some_and(|r| r.starts_with('.')));
    }
    let c = compare_versions(v, &if suffix.len() > 1 { format!("{numbers}{suffix}") } else { numbers.to_owned() });
    let mut base = numbers.split('.');
    let (major, minor) = (base.next()?, base.next().unwrap_or("0"));
    Some(match op {
        ">=" => c.is_ge(),
        "<=" => c.is_le(),
        ">" => c.is_gt(),
        "<" => c.is_lt(),
        "~" => c.is_ge() && v.split('.').take(2).eq([major, minor]),
        "^" => c.is_ge() && v.split('.').next() == Some(major),
        _ => c.is_eq(),
    })
}

// ---- Texts inside a jar. These read what real files contain, which often is not valid TOML or YAML. ----
/// Positions where a line starts, as `^` with the `m` flag sees them.
fn line_starts(t: &str) -> impl Iterator<Item = usize> + '_ {
    std::iter::once(0).chain(t.char_indices().filter(|(_, c)| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')).map(|(i, c)| i + c.len_utf8()))
}
fn skip_space(t: &str) -> &str { t.trim_start_matches(is_js_space) }

/// The first `key = "value"`, `'value'` or bare word, at the start of a line.
fn toml_value<'a>(block: &'a str, key: &str) -> &'a str {
    let mut seen = 0;
    for at in line_starts(block) {
        // The lines of a blank stretch all lead to the same place, which was already tried.
        if at < seen { continue; }
        let line = skip_space(block.get(at..).unwrap_or(""));
        seen = block.len() - line.len() + 1;
        let Some(v) = line.strip_prefix(key).and_then(|r| skip_space(r).strip_prefix('=')).map(skip_space) else { continue };
        for q in ['"', '\''] {
            if let Some((v, _)) = v.strip_prefix(q).and_then(|v| v.split_once(q)) { return v; }
        }
        let end = v.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(v.len());
        if end > 0 { return v.get(..end).unwrap_or(""); }
    }
    ""
}
/// The text after a `[[table]]` up to the next line that starts with `[`.
fn toml_table(t: &str) -> &str {
    let mut from = 0;
    while let Some(i) = t.get(from..).and_then(|r| r.find('\n')).map(|i| i + from) {
        let rest = t.get(i + 1..).unwrap_or("");
        let next = skip_space(rest);
        if next.starts_with('[') { return t.get(..i).unwrap_or(t); }
        from = i + 1 + rest.len() - next.len();
    }
    t
}
struct TomlMod<'a> { id: &'a str, name: &'a str, version: &'a str, range: &'a str, client_only: bool }
fn parse_toml(t: &str) -> TomlMod<'_> {
    let first = t.split_once("[[mods]]").map_or("", |x| toml_table(x.1));
    let (mut range, mut rest) = ("", t);
    while let Some((_, after)) = rest.split_once("[[dependencies.") {
        rest = after;
        // The name can be anything but `]`, and at least one character.
        let Some(body) = after.find(']').filter(|i| *i > 0).and_then(|i| after.get(i..)?.strip_prefix("]]")) else { continue };
        let table = toml_table(body);
        rest = body.get(table.len()..).unwrap_or("");
        if toml_value(table, "modId") == "minecraft" { range = toml_value(table, "versionRange"); }
    }
    TomlMod { id: toml_value(first, "modId"), name: toml_value(first, "displayName"), version: toml_value(first, "version"), range, client_only: toml_value(t, "clientSideOnly") == "true" }
}

/// What is after `key:` at the start of a line, up to a character that `ends` accepts. Blank lines are skipped, so an empty value
/// takes the next line, as it always did.
fn after_key<'a>(t: &'a str, key: &str, quotes: &[char], ends: impl Fn(char) -> bool) -> Option<&'a str> {
    line_starts(t).find_map(|at| {
        let all = t.get(at..)?.strip_prefix(key)?;
        let v = skip_space(all);
        let take = |s: &'a str| Some(s.get(..s.find(&ends).unwrap_or(s.len())).unwrap_or("")).filter(|s| !s.is_empty());
        let blank = all.get(..all.len() - v.len()).is_some_and(|b| b.contains(|c| !ends(c)));
        v.strip_prefix(quotes).and_then(take).or_else(|| take(v)).map(js_trim).or(blank.then_some(""))
    })
}
fn yml<'a>(t: &'a str, key: &str) -> &'a str { after_key(t, &format!("{key}:"), &['\'', '"'], |c| matches!(c, '\'' | '"' | '\r' | '\n' | '#')).unwrap_or("") }

/// Each run of control characters becomes one space.
fn one_space(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut control = false;
    for c in t.chars() {
        if c >= ' ' { out.push(c); } else if !control { out.push(' '); }
        control = c < ' ';
    }
    out
}

/// Where the original code would have thrown because a value has another type.
struct WrongType;
impl ModInfo {
    /// The first id wins, and the last name and version. A version that the builder of the mod forgot to fill in is ignored.
    fn fill(&mut self, id: Option<&Value>, name: Option<&Value>, version: Option<&Value>) -> std::result::Result<(), WrongType> {
        if self.id.is_empty() { self.id = id.filter(|v| !v.is_null()).map(js_text).unwrap_or_default(); }
        if let Some(n) = name.filter(|v| js_truthy(v)) { self.name = js_text(n); }
        if let Some(v) = version.filter(|v| js_truthy(v)) {
            let template = match v { Value::String(s) => s.contains("${"), Value::Array(a) => a.iter().any(|x| x == "${"), _ => return Err(WrongType) };
            if !template { self.version = js_text(v); }
        }
        Ok(())
    }
    fn fill_texts(&mut self, id: &str, name: &str, version: &str) {
        if self.id.is_empty() { self.id = id.into(); }
        if !name.is_empty() { self.name = name.into(); }
        if !version.is_empty() && !version.contains("${") { self.version = version.into(); }
    }
    fn fabric(&mut self, d: &Value, mc: &str) -> std::result::Result<(Option<bool>, bool), WrongType> {
        if d.is_null() { return Err(WrongType); }
        self.fill(d.get("id"), d.get("name"), d.get("version"))?;
        let mut fits = None;
        if let Some(r) = d.get("depends").and_then(|x| x.get("minecraft")).filter(|r| js_truthy(r)) {
            let any = r.as_array().map_or(std::slice::from_ref(r), Vec::as_slice);
            if self.range.is_empty() { self.range = js_join(any, " | "); }
            if is_release(mc) {
                let any: Option<Vec<&str>> = any.iter().map(Value::as_str).collect();
                fits = in_fabric_range(mc, &any.ok_or(WrongType)?);
            }
        }
        Ok((fits, d.get("environment").is_some_and(|e| e == "client")))
    }
    fn old_forge(&mut self, d: &Value) -> std::result::Result<(), WrongType> {
        let d = if d.is_array() { d } else { d.get("modList").ok_or(WrongType)? };
        let d = d.get(0).filter(|d| !d.is_null()).ok_or(WrongType)?;
        self.fill(d.get("modid"), d.get("name"), d.get("version"))?;
        self.range = d.get("mcversion").filter(|v| !v.is_null()).map(js_text).unwrap_or_default();
        Ok(())
    }
}

const WANTED: [&str; 8] = ["fabric.mod.json", "quilt.mod.json", "META-INF/mods.toml", "META-INF/neoforge.mods.toml", "plugin.yml", "paper-plugin.yml", "mcmod.info", "META-INF/MANIFEST.MF"];

/// What a jar says about itself, and whether it fits this server.
pub async fn inspect_jar(file: &Path, kind: ServerType, mc: &str) -> Result<ModInfo> {
    let base = base_name(file);
    let size = tokio::fs::metadata(file).await.at(file)?.len();
    let name = base.strip_suffix(".disabled").unwrap_or(&base).strip_suffix(".jar").unwrap_or(&base).to_owned();
    let mut info = ModInfo { enabled: !base.ends_with(".disabled"), file: base, name, version: String::new(), id: String::new(), loaders: vec![], range: String::new(), size, warning: None };
    match read_zip_texts(file, |n| WANTED.contains(&n)).await {
        Ok(texts) => describe(&mut info, &texts, kind, mc),
        Err(_) => info.warning = Some(Warning::Unreadable),
    }
    Ok(info)
}
fn describe(info: &mut ModInfo, texts: &HashMap<String, String>, kind: ServerType, mc: &str) {
    let get = |n: &str| texts.get(n).map(String::as_str).filter(|t| !t.is_empty());
    let mut wrong: Vec<&str> = vec![];
    let mut client_only = false;
    for (name, loader) in [("META-INF/mods.toml", "forge"), ("META-INF/neoforge.mods.toml", "neoforge")] {
        let Some(t) = get(name) else { continue };
        let d = parse_toml(t);
        info.loaders.push(loader);
        info.fill_texts(d.id, d.name, d.version);
        if info.range.is_empty() { info.range = d.range.into(); }
        if !d.range.is_empty() && in_maven_range(mc, d.range) == Some(false) { wrong.push(loader); }
        if loader == kind.as_str() { client_only = d.client_only; }
    }
    if let Some(t) = get("fabric.mod.json") {
        info.loaders.push("fabric");
        // Some mods ship raw line breaks inside strings, which strict JSON rejects.
        if let Some(d) = json_parse(&one_space(t)) {
            match info.fabric(&d, mc) {
                Ok((fits, client)) => {
                    if fits == Some(false) { wrong.push("fabric"); }
                    if kind == ServerType::Fabric { client_only = client; }
                }
                Err(WrongType) => info.loaders.push("fabric"),
            }
        }
    }
    if let Some(t) = get("mcmod.info").filter(|_| info.loaders.is_empty()) {
        info.loaders.push("forge");
        // Old files are often malformed. What was read before the mistake is kept.
        if let Some(d) = json_parse(t) { let _ = info.old_forge(&d); }
    }
    if let Some(t) = texts.get("paper-plugin.yml").or_else(|| texts.get("plugin.yml")).map(String::as_str).filter(|t| !t.is_empty()) {
        info.loaders.push(if get("plugin.yml").is_some() { "bukkit" } else { "paper" });
        info.fill_texts(yml(t, "name"), yml(t, "name"), yml(t, "version"));
        let api = yml(t, "api-version");
        if is_release(api) {
            if info.range.is_empty() { info.range = format!("{api}+"); }
            if is_release(mc) && compare_versions(mc, api).is_lt() { wrong.push("bukkit"); }
        }
    }
    if info.version.is_empty() {
        let line_end = |c| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}');
        info.version = after_key(get("META-INF/MANIFEST.MF").unwrap_or(""), "Implementation-Version:", &[], line_end).unwrap_or("").into();
    }

    // NeoForge for 1.20.1 still used Forge's own file, so both are accepted there.
    let forge_too = kind == ServerType::Neoforge && is_release(mc) && compare_versions(mc, "1.20.5").is_lt();
    let fit: Vec<_> = info.loaders.iter().filter(|l| loaders_for(kind).contains(l) || (forge_too && **l == "forge")).collect();
    info.warning = if !info.loaders.is_empty() && fit.is_empty() { Some(Warning::WrongLoader) }
        else if fit.iter().any(|l| wrong.contains(l)) { Some(Warning::WrongVersion) }
        else if client_only { Some(Warning::ClientOnly) }
        else { None };
}

/// Every mod of a server, also those that are turned off, by name.
pub async fn list_mods(dir: &Path, kind: ServerType, mc: &str) -> Result<Vec<ModInfo>> {
    let Some(folder) = mod_folder(kind) else { return Ok(vec![]) };
    let root = dir.join(folder);
    let is_mod = |n: &String| { let l = n.to_ascii_lowercase(); l.strip_suffix(".disabled").unwrap_or(&l).ends_with(".jar") };
    let files: Vec<_> = read_names(&root).unwrap_or_default().into_iter().map(|n| n.0).filter(is_mod).map(|n| root.join(n)).collect();
    let mut work = Vec::with_capacity(files.len());
    for f in &files { work.push(inspect_jar(f, kind, mc)); }
    let mut all: Vec<ModInfo> = futures_util::stream::iter(work).buffered(4).try_collect().await?;
    all.sort_by(|a, b| locale_compare(&a.name, &b.name, Lang::Es, false));
    Ok(all)
}
/// Copies a jar into the server. Warnings about the loader or the version do not stop it.
pub async fn add_mod(dir: &Path, kind: ServerType, mc: &str, source: &Path) -> Result<ModInfo> {
    let folder = mod_folder(kind).ok_or_else(|| AppError::new("noModsHere"))?;
    let base = base_name(source);
    if !base.to_ascii_lowercase().ends_with(".jar") { return Err(AppError::new("notAJar").with("file", base)); }
    let info = inspect_jar(source, kind, mc).await?;
    if info.warning == Some(Warning::Unreadable) { return Err(AppError::new("badZip").with("file", base)); }
    let root = dir.join(folder);
    let dest = root.join(&base);
    tokio::fs::create_dir_all(&root).await.at(&root)?;
    if inside(&root, &source.to_string_lossy()).ok() != Some(inside(&root, &base)?) { tokio::fs::copy(source, &dest).await.at(source)?; }
    Ok(info)
}
pub async fn set_mod_enabled(dir: &Path, kind: ServerType, file: &str, enabled: bool) -> Result<()> {
    let root = mods_root(dir, kind)?;
    let from = inside(&root, file)?;
    let name = from.to_string_lossy();
    let to = match name.strip_suffix(".disabled") { Some(on) if enabled => on.to_owned(), None if !enabled => format!("{name}.disabled"), _ => return Ok(()) };
    tokio::fs::rename(&from, to).await.at(&from)
}
fn mods_root(dir: &Path, kind: ServerType) -> Result<PathBuf> { mod_folder(kind).map(|f| dir.join(f)).ok_or_else(|| AppError::unexpected("this server has no mods folder")) }

// ---- Modrinth ----
const API: &str = "https://api.modrinth.com/v2";
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hit { pub id: String, pub slug: String, pub title: String, pub description: String, pub author: String, pub downloads: u64, pub icon: String }
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SearchResult { pub hits: Vec<Hit>, pub total: u64 }

fn with_query(url: &str, pairs: &[(&str, &str)]) -> Result<String> { reqwest::Url::parse_with_params(url, pairs).map(Into::into).map_err(AppError::unexpected) }
fn json_list(items: &[&str]) -> String { json!(items).to_string() }

pub async fn search_modrinth(http: &Http, kind: ServerType, mc: &str, query: &str, offset: u64) -> Result<SearchResult> {
    let loaders: Vec<_> = loaders_for(kind).iter().map(|l| format!("categories:{l}")).collect();
    let project = if mod_folder(kind) == Some("plugins") { "project_type:plugin" } else { "project_type:mod" };
    let mut facets = vec![json!(loaders), json!([format!("versions:{mc}")]), json!([project]), json!(["server_side!=unsupported"])];
    let run = async |facets: &[Value]| {
        let order = if query.is_empty() { "downloads" } else { "relevance" };
        let url = with_query(&format!("{API}/search"), &[("query", query), ("limit", "20"), ("offset", &offset.to_string()), ("index", order), ("facets", &json!(facets).to_string())])?;
        http.json(&url, Duration::from_secs(5 * 60)).await
    };
    // Hides mods that only work on the player's game. If the site retires that filter, search without it.
    let r = match run(&facets).await { Err(e) if e.is("serverAnswer") => { facets.pop(); run(&facets).await? } r => r? };
    let hits = r.get("hits").and_then(Value::as_array).ok_or_else(|| odd("hits"))?;
    let number = |v: &Value, k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
    let t = |v: &Value, k: &str| field(v, k).to_owned();
    Ok(SearchResult {
        total: number(&r, "total_hits"),
        hits: hits.iter().map(|h| Hit { id: t(h, "project_id"), slug: t(h, "slug"), title: t(h, "title"), description: t(h, "description"), author: t(h, "author"), downloads: number(h, "downloads"), icon: t(h, "icon_url") }).collect(),
    })
}

/// granja-mods.json: which file came from which project.
fn index_file(dir: &Path) -> PathBuf { dir.join("granja-mods.json") }
async fn read_index(dir: &Path) -> Map<String, Value> { match read_json(&index_file(dir)).await { Some(Value::Object(m)) => m, _ => Map::new() } }
fn projects_in(index: &Map<String, Value>, dir: &Path, kind: ServerType) -> Vec<String> {
    let root = dir.join(mod_folder(kind).unwrap_or("mods"));
    let there = |v: &Value| { let f = field(v, "file"); root.join(f).exists() || root.join(format!("{f}.disabled")).exists() };
    index.iter().filter(|(_, v)| there(v)).map(|(k, _)| k.clone()).collect()
}
pub async fn installed_projects(dir: &Path, kind: ServerType) -> Vec<String> { projects_in(&read_index(dir).await, dir, kind) }

enum Want { Project(String), Version(String) }
async fn pick_version(http: &Http, kind: ServerType, mc: &str, want: &Want) -> Result<Value> {
    let none = || AppError::new("noCompatibleMod").with("version", mc);
    match want {
        Want::Version(id) => Some(http.json(&format!("{API}/version/{}", encode_uri_component(id)), FRESH).await?).filter(|v| !v.is_null()).ok_or_else(none),
        Want::Project(id) => {
            let url = with_query(&format!("{API}/project/{}/version", encode_uri_component(id)), &[("loaders", &json_list(loaders_for(kind))), ("game_versions", &json_list(&[mc])), ("include_changelog", "false")])?;
            let all = http.json(&url, FRESH).await?;
            let all = all.as_array().ok_or_else(|| odd("versions"))?;
            all.iter().find(|v| field(v, "version_type") == "release").or(all.first()).cloned().ok_or_else(none)
        }
    }
}
/// Installs a project and everything it needs. Every file is checked against the hash that Modrinth publishes.
/// Gives the names of what was downloaded.
pub async fn install_from_modrinth(http: &Http, dir: &Path, kind: ServerType, mc: &str, project: &str, on_progress: &OnProgress, signal: &CancellationToken) -> Result<Vec<String>> {
    let root = mods_root(dir, kind)?;
    let mut index = read_index(dir).await;
    let have: HashSet<String> = projects_in(&index, dir, kind).into_iter().collect();
    let present = list_mods(dir, kind, mc).await?;
    let mut queue = VecDeque::from([Want::Project(project.into())]);
    let (mut seen, mut plan) = (HashSet::new(), Vec::new());
    while let Some(want) = queue.pop_front() {
        let v = pick_version(http, kind, mc, &want).await?;
        let id = field(&v, "project_id").to_owned();
        if seen.contains(&id) || (have.contains(&id) && !plan.is_empty()) { continue; }
        seen.insert(id.clone());
        for d in v.get("dependencies").and_then(Value::as_array).into_iter().flatten().filter(|d| field(d, "dependency_type") == "required") {
            let (project, version) = (d.get("project_id").and_then(Value::as_str), field(d, "version_id"));
            if project.is_some_and(|p| seen.contains(p) || have.contains(p)) { continue; }
            queue.push_back(if version.is_empty() { Want::Project(project.unwrap_or("undefined").into()) } else { Want::Version(version.into()) });
        }
        plan.push((id, v));
    }
    let mut added = Vec::new();
    for (id, v) in plan {
        let files = v.get("files").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let f = files.iter().find(|f| f.get("primary").is_some_and(js_truthy)).or(files.first()).ok_or_else(|| odd("files"))?;
        let file = base_name(Path::new(field(f, "filename")));
        let entry = json!({ "file": file, "version": field(&v, "version_number") });
        if present.iter().any(|m| m.file.strip_suffix(".disabled").unwrap_or(&m.file) == file) { index.insert(id, entry); continue; }
        let sum = |a: Algorithm, k: &str| f.get("hashes").map(|h| field(h, k)).filter(|s| !s.is_empty()).map(|s| Checksum::new(a, s));
        let checksum = Some(sum(Algorithm::Sha512, "sha512").or_else(|| sum(Algorithm::Sha1, "sha1")).ok_or_else(|| odd("hashes"))?);
        let o = Download { checksum, size: f.get("size").and_then(Value::as_u64), on_progress: Some(on_progress), note: Some(field(&v, "name").into()), signal: Some(signal), stage: "" };
        let new = inside(&root, &file)?;
        http.download(field(f, "url"), &new, o).await?;
        // The list may come from somebody else's server: only a plain file of this folder is ever deleted.
        if let Some(old) = index.get(&id).map(|o| field(o, "file")).filter(|o| *o != file && !o.is_empty() && *o == base_name(Path::new(o))) {
            let old = inside(&root, old)?;
            if std::fs::symlink_metadata(&old).is_ok_and(|m| !m.is_dir()) {
                // Both files of a mod together would stop the server, so without the old one gone there is no update.
                if let Err(e) = remove_tree(&old).await { let _ = remove_tree(&new).await; return Err(e); }
            }
        }
        index.insert(id, entry);
        added.push(field(&v, "name").to_owned());
    }
    atomic_write(&index_file(dir), pretty(&index)).await?;
    Ok(added)
}
