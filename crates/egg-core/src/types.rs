//! Types that cross to the page. Names and shapes are a contract with `ui/core/types.ts`.
use crate::error::{AppError, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::sync::Arc;
pub use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ServerType { Vanilla, Forge, Neoforge, Fabric, Paper, Purpur }
impl ServerType {
    pub const ALL: [Self; 6] = [Self::Vanilla, Self::Forge, Self::Neoforge, Self::Fabric, Self::Paper, Self::Purpur];
    pub fn as_str(self) -> &'static str { match self { Self::Vanilla => "vanilla", Self::Forge => "forge", Self::Neoforge => "neoforge", Self::Fabric => "fabric", Self::Paper => "paper", Self::Purpur => "purpur" } }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ServerState { Stopped, Starting, Online, Stopping, Error }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum LaunchSpec { Jar { file: String }, Args { file: String } }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupPolicy { pub enabled: bool, pub every_hours: f64, pub keep: f64 }
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rules { #[serde(skip_serializing_if = "Option::is_none")] pub pvp: Option<bool>, #[serde(skip_serializing_if = "Option::is_none")] pub command_blocks: Option<bool> }
#[derive(Debug, Clone, Serialize)]
pub struct GameVersion { pub id: String, pub stable: bool }
#[derive(Debug, Clone, Serialize)]
pub struct BuildInfo { pub id: String, pub stable: bool, #[serde(skip_serializing_if = "Option::is_none")] pub recommended: Option<bool>,
    /// Its maker never closed Log4Shell in this one. This app does it when it starts.
    #[serde(rename = "oldLog", skip_serializing_if = "std::ops::Not::not")] pub old_log: bool }
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Progress { pub stage: String, #[serde(skip_serializing_if = "Option::is_none")] pub done: Option<u64>, #[serde(skip_serializing_if = "Option::is_none")] pub total: Option<u64>, #[serde(skip_serializing_if = "Option::is_none")] pub note: Option<String> }
impl Progress { pub fn stage(s: &str) -> Self { Self { stage: s.into(), ..Self::default() } } }
pub type OnProgress = Arc<dyn Fn(Progress) + Send + Sync>;
pub fn no_progress() -> OnProgress { Arc::new(|_| {}) }
#[derive(Debug, Clone)]
pub struct InstallResult { pub launch: LaunchSpec, pub java_major: u32, pub build: String, pub supported_keys: Vec<String> }
#[derive(Debug, Clone, Default, Serialize)]
pub struct LiveStats { pub cpu: f64, pub ram: u64, pub uptime: u64, pub players: Vec<String>, pub tps: Option<f64> }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level { Info, Warn, Error, Cmd, App }
#[derive(Debug, Clone, Serialize)]
pub struct ConsoleLine { pub n: u64, pub text: String, pub level: Level }
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Finding { pub code: String, pub params: Map<String, Value> }

/// granja.json. The parsed object itself is kept, so fields that this version does not know and their order survive.
#[derive(Debug, Clone, PartialEq)]
pub struct Meta(pub Map<String, Value>);
impl Meta {
    pub fn str(&self, k: &str) -> &str { self.0.get(k).and_then(Value::as_str).unwrap_or("") }
    pub fn num(&self, k: &str) -> f64 { self.0.get(k).and_then(Value::as_f64).unwrap_or(0.0) }
    pub fn flag(&self, k: &str) -> bool { self.0.get(k).and_then(Value::as_bool).unwrap_or(false) }
    pub fn set(&mut self, k: &str, v: impl Into<Value>) { self.0.insert(k.into(), v.into()); }
    /// Removes one field without moving the others.
    pub fn unset(&mut self, k: &str) { self.0.shift_remove(k); }
    pub fn typed<T: serde::de::DeserializeOwned>(&self, k: &str) -> Result<T> { serde_json::from_value(self.0.get(k).cloned().unwrap_or(Value::Null)).map_err(|e| AppError::unexpected(format!("granja.json {k}: {e}"))) }
}
/// Text exactly as JSON.stringify(x, null, 2) writes it: two spaces, no final line break.
pub fn pretty(v: &impl Serialize) -> String { serde_json::to_string_pretty(v).unwrap_or_default() }
