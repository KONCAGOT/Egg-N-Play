//! Operators, whitelist and bans.
use crate::{
    error::{AppError, Result},
    fsutil::{atomic_write, read_json},
    http::Http,
    jsstr::{iso_now, utf16_slice},
    mcversion::before,
    types::pretty,
};
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{path::Path, time::Duration};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerEntry {
    pub name: String,
    /// Missing in lists written by hand.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub uuid: String,
    /// What the game wrote besides.
    #[serde(flatten)]
    pub more: Map<String, Value>,
}
/// Entries pass through with every field that the game wrote.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct PlayerLists { pub ops: Vec<Value>, pub whitelist: Vec<Value>, pub banned: Vec<Value> }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlayerList { Ops, Whitelist, Banned }
impl PlayerList {
    /// Before 1.7.6 each list was a plain text with one name per line, in lower case. Newer servers turn these files into their own by themselves.
    fn text_file(self) -> &'static str { match self { Self::Ops => "ops.txt", Self::Whitelist => "white-list.txt", Self::Banned => "banned-players.txt" } }
    fn file(self) -> &'static str { match self { Self::Ops => "ops.json", Self::Whitelist => "whitelist.json", Self::Banned => "banned-players.json" } }
}
pub fn valid_name(n: &str) -> bool { (1..=16).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') }

fn is_text(dir: &Path, mc: &str, l: PlayerList) -> bool { before(mc, "1.7.6") || (dir.join(l.text_file()).exists() && !dir.join(l.file()).exists()) }
/// The first field of each line. The ban list writes the reason and more after a bar.
fn names_in(text: &str) -> Vec<&str> { text.lines().map(|l| l.split('|').next().unwrap_or("").trim()).filter(|n| !n.is_empty() && !n.starts_with('#')).collect() }

pub async fn read_players(dir: &Path, mc: &str) -> PlayerLists {
    let get = |l: PlayerList| { let (file, text) = (dir.join(l.file()), is_text(dir, mc, l).then(|| dir.join(l.text_file()))); async move {
        if let Some(t) = text { return names_in(&tokio::fs::read_to_string(t).await.unwrap_or_default()).into_iter().map(|n| json!({ "name": n, "uuid": "", "reason": "" })).collect(); }
        match read_json(&file).await { Some(Value::Array(a)) => a, _ => Vec::new() } } };
    PlayerLists { ops: get(PlayerList::Ops).await, whitelist: get(PlayerList::Whitelist).await, banned: get(PlayerList::Banned).await }
}

/// Same id that Minecraft gives a player when the server does not check accounts.
pub fn offline_uuid(name: &str) -> String {
    let mut h: [u8; 16] = Md5::digest(format!("OfflinePlayer:{name}")).into();
    h[6] = h[6] & 0x0f | 0x30;
    h[8] = h[8] & 0x3f | 0x80;
    dashed(&hex::encode(h))
}
fn dashed(h: &str) -> String { [(0, 8), (8, 12), (12, 16), (16, 20), (20, usize::MAX)].map(|(a, b)| utf16_slice(h, a, b)).join("-") }

pub async fn lookup_player(http: &Http, name: &str, online_mode: bool) -> Result<PlayerEntry> {
    if !valid_name(name) { return Err(AppError::new("badPlayerName").with("name", name)); }
    if !online_mode { return Ok(PlayerEntry { name: name.into(), uuid: offline_uuid(name), ..PlayerEntry::default() }); }
    let r = http.json(&format!("https://api.mojang.com/users/profiles/minecraft/{name}"), Duration::from_secs(3600)).await;
    let r = r.map_err(|e| if e.is("notFound") { AppError::new("noSuchPlayer").with("name", name) } else { e })?;
    let text = |k: &str| r.get(k).and_then(Value::as_str).ok_or_else(|| AppError::unexpected(format!("no {k} for the player")));
    Ok(PlayerEntry { name: text("name")?.into(), uuid: dashed(text("id")?), ..PlayerEntry::default() })
}

/// Edits the list files directly. Only for stopped servers, because a running one keeps its own copy in memory.
pub async fn edit_list(dir: &Path, mc: &str, list: PlayerList, player: &PlayerEntry, add: bool) -> Result<()> {
    if is_text(dir, mc, list) {
        let (file, name) = (dir.join(list.text_file()), player.name.to_lowercase());
        let old = tokio::fs::read_to_string(&file).await.unwrap_or_default();
        let mut lines: Vec<&str> = old.lines().filter(|l| names_in(l).first().is_none_or(|n| n.to_lowercase() != name)).collect();
        if add { lines.push(&name); }
        return atomic_write(&file, lines.into_iter().map(|l| format!("{l}\n")).collect::<String>()).await;
    }
    let file = dir.join(list.file());
    let broken = || AppError::unexpected(format!("{} is not a list of players", list.file()));
    let old = match read_json(&file).await { None => Vec::new(), Some(Value::Array(a)) => a, Some(_) => return Err(broken()) };
    let mut cur = Vec::with_capacity(old.len() + 1);
    for p in old {
        if !player.uuid.is_empty() && p.get("uuid").and_then(Value::as_str) == Some(&player.uuid) { continue; }
        if p.get("name").and_then(Value::as_str).ok_or_else(broken)?.to_lowercase() != player.name.to_lowercase() { cur.push(p); }
    }
    if add {
        let Value::Object(mut p) = json!(player) else { return Err(broken()) };
        let more = match list {
            PlayerList::Ops => json!({ "level": 4, "bypassesPlayerLimit": false }),
            PlayerList::Whitelist => json!({}),
            PlayerList::Banned => json!({ "created": format!("{} +0000", utf16_slice(&iso_now(), 0, 19).replace('T', " ")), "source": "Server", "expires": "forever", "reason": "Banned by an operator." }),
        };
        if let Value::Object(more) = more { p.extend(more); }
        cur.push(Value::Object(p));
    }
    atomic_write(&file, pretty(&cur)).await
}
pub fn list_command(list: PlayerList, name: &str, add: bool) -> String {
    let verb = match (list, add) { (PlayerList::Ops, true) => "op", (PlayerList::Ops, false) => "deop", (PlayerList::Whitelist, true) => "whitelist add", (PlayerList::Whitelist, false) => "whitelist remove", (PlayerList::Banned, true) => "ban", (PlayerList::Banned, false) => "pardon" };
    format!("{verb} {name}")
}
