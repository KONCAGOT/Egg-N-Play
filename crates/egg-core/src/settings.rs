//! Settings that the app shows with their own control. Anything else is reachable in the raw editor.
use crate::{error::{AppError, Result}, jsstr::js_number, ports::{is_ipv4, owns_address}};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropKind { Bool, Int { min: u32, max: u32 }, Text, Enum(&'static [&'static str]) }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PropDef { pub key: &'static str, pub kind: PropKind }
use PropKind::{Bool, Enum, Int, Text};
const fn def(key: &'static str, kind: PropKind) -> PropDef { PropDef { key, kind } }
pub const PROP_DEFS: [PropDef; 16] = [
    def("motd", Text),
    def("max-players", Int { min: 1, max: 500 }),
    def("difficulty", Enum(&["peaceful", "easy", "normal", "hard"])),
    def("gamemode", Enum(&["survival", "creative", "adventure", "spectator"])),
    def("hardcore", Bool),
    def("pvp", Bool),
    def("level-seed", Text),
    def("online-mode", Bool),
    def("white-list", Bool),
    def("allow-flight", Bool),
    def("spawn-protection", Int { min: 0, max: 1000 }),
    def("enable-command-block", Bool),
    def("view-distance", Int { min: 3, max: 32 }),
    def("simulation-distance", Int { min: 3, max: 32 }),
    def("server-ip", Text),
    def("server-port", Int { min: 1, max: 65535 }),
];
pub fn prop_def(key: &str) -> Option<&'static PropDef> { static DEFS: [PropDef; 16] = PROP_DEFS; DEFS.iter().find(|d| d.key == key) }

fn digit(s: &str) -> Option<usize> { match s.as_bytes() { [b @ b'0'..=b'9'] => Some(usize::from(b - b'0')), _ => None } }
/// Before 1.14 the difficulty and game mode were numbers. The file that the server wrote tells which style it uses.
pub fn to_file_value(def: &PropDef, value: &str, current: Option<&str>) -> String {
    match def.kind {
        Enum(options) if current.and_then(digit).is_some() => options.iter().position(|o| *o == value).map_or_else(|| "-1".into(), |i| i.to_string()),
        _ => value.into(),
    }
}
pub fn from_file_value(def: &PropDef, value: &str) -> String {
    match (def.kind, digit(value)) {
        (Enum(options), Some(i)) => options.get(i).or(options.first()).copied().unwrap_or(value).into(),
        _ => value.into(),
    }
}

pub fn validate_prop(key: &str, value: &str) -> Result<()> {
    if key == "server-ip" {
        if value.is_empty() { return Ok(()); }
        return if !is_ipv4(value) { Err(AppError::new("ipFormat").with("ip", value)) } else if !owns_address(value) { Err(AppError::new("ipNotMine").with("ip", value)) } else { Ok(()) };
    }
    let Some(d) = prop_def(key) else { return Ok(()) };
    let good = match d.kind {
        Text => true,
        Bool => value == "true" || value == "false",
        Enum(options) => options.contains(&value),
        Int { min, max } => {
            let n = js_number(value);
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) || n < f64::from(min) || n > f64::from(max) {
                return Err(AppError::new(if key == "server-port" { "portRange" } else { "numberRange" }).with("key", key).with("value", value).with("min", min).with("max", max));
            }
            true
        }
    };
    if good { Ok(()) } else { Err(AppError::new("badValue").with("key", key).with("value", value)) }
}
