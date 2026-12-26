//! Texts for what the page does not draw: the tray, notices and Windows dialogs. Same files as the page.
use serde_json::Value;
use std::sync::OnceLock;

pub const LANGS: [&str; 8] = ["en", "es", "es-PE", "fr", "pt", "ja", "it", "zh-CN"];
static FILES: OnceLock<Vec<Value>> = OnceLock::new();
fn files() -> &'static [Value] {
    FILES.get_or_init(|| {
        let mut all: Vec<Value> = [include_str!("../../locales/en.json"), include_str!("../../locales/es.json"), include_str!("../../locales/es-PE.json"), include_str!("../../locales/fr.json"), include_str!("../../locales/pt.json"), include_str!("../../locales/ja.json"), include_str!("../../locales/it.json"), include_str!("../../locales/zh-CN.json")].iter().map(|s| serde_json::from_str(s).unwrap_or(Value::Null)).collect();
        // A file with "base" only says what changes from that other language.
        for i in 0..all.len() {
            let Some(base) = all[i].get("base").and_then(Value::as_str).and_then(|b| LANGS.iter().position(|l| *l == b)) else { continue };
            let mut full = all[base].clone(); if let (Some(to), Some(from)) = (full.as_object_mut(), all[i].as_object()) { to.extend(from.clone()); } all[i] = full;
        }
        all
    })
}
#[derive(Clone, Copy)]
pub struct Texts(usize);
impl Texts {
    pub fn new(lang: &str) -> Self { Self(LANGS.iter().position(|l| *l == lang).unwrap_or(0)) }
    fn at(self, path: &str) -> &'static Value { let mut v = &files()[self.0]; for k in path.split('.') { v = v.get(k).unwrap_or(&Value::Null); } v }
    pub fn get(self, path: &str) -> &'static str { self.at(path).as_str().unwrap_or("") }
    pub fn item(self, path: &str, i: usize) -> &'static str { self.at(path).get(i).and_then(Value::as_str).unwrap_or("") }
    pub fn plural(self, path: &str, n: usize) -> String {
        // French and Brazilian Portuguese use the singular for zero too. Japanese and Chinese have one form.
        let one = match LANGS[self.0] { "fr" | "pt" => n < 2, "ja" | "zh-CN" => false, _ => n == 1 };
        let v = self.at(path); let s = if one { v.get("one") } else { None }.or_else(|| v.get("other")).and_then(Value::as_str).unwrap_or("");
        s.replace("{n}", &n.to_string())
    }
}
/// Picks the closest language to the ones that the computer uses. English when none matches. "es-PE" is a wink that only a person chooses, so "es" comes first.
pub fn detect(wanted: &[String]) -> &'static str {
    for w in wanted {
        let low = w.to_lowercase();
        if low.starts_with("zh") { return "zh-CN"; }
        if let Some(l) = LANGS.iter().find(|l| low == **l || low.starts_with(&format!("{l}-"))) { return l; }
    }
    "en"
}
/// The language chosen in the installer, saved as a Windows language number.
pub fn from_lcid(text: &str) -> Option<&'static str> { Some(match text.trim().parse::<u32>().ok()? { 1033 => "en", 3082 => "es", 1036 => "fr", 1046 => "pt", 1041 => "ja", 1040 => "it", 2052 => "zh-CN", _ => return None }) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plurals_and_fallbacks() {
        assert!(Texts::new("es").plural("tray.running", 1).contains('1')); assert_ne!(Texts::new("en").plural("tray.running", 1), Texts::new("en").plural("tray.running", 2).replace('2', "1"));
        for l in LANGS { let t = Texts::new(l); for k in ["app", "tray.open", "tray.stopAll", "tray.quit", "tray.hiddenTitle", "tray.hiddenBody", "quit.title", "quit.detail", "quit.confirm", "quit.stuck", "quit.stuckDetail", "quit.wait", "quit.force", "quit.busy", "quit.busyDetail", "quit.busyConfirm", "common.cancel", "first.label"] { assert!(!t.get(k).is_empty(), "{l} {k}"); } for c in ["online", "crashed", "crashedRestarting", "backupDone", "backupFailed"] { assert!(t.item(&format!("notices.{c}"), 1).len() > 2); } }
        let d = |x: &[&str]| detect(&x.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!((Texts::new("es-PE").get("app"), Texts::new("es-PE").get("tray.quit"), d(&["es-PE"])), ("Registra y ahuevate pe", Texts::new("es").get("tray.quit"), "es"));
        assert_eq!([d(&["es-MX"]), d(&["pt-PT"]), d(&["zh-TW"]), d(&["de-DE", "fr-CA"]), d(&["de"]), d(&[])], ["es", "pt", "zh-CN", "fr", "en", "en"]);
    }
}
