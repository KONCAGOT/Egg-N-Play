//! configuracion.json
use egg_core::{error::Result, fsutil, jsstr, types::pretty};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

pub const FARM: &str = "Egg-N-Play";
pub const MARK: &str = ".egg-n-play";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WindowPrefs { pub mode: String, pub w: f64, pub h: f64 }
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub v: u8, pub root: Option<String>, pub lang: String, pub animate_logo: bool, pub animations: bool, pub sounds: bool, pub volume: f64, pub scale: f64, pub window: WindowPrefs, pub on_close: String,
    /// Ask what to do every time that the window is closed.
    pub ask_close: bool, pub contact: String, pub last_player: String,
    /// Tell when there is a newer version, except this one.
    pub update_check: bool, pub skip_version: String,
    /// The person already read that a mod is a program.
    pub mods_notice: bool,
}
fn num(v: Option<&Value>, lo: f64, hi: f64, d: f64) -> f64 { v.and_then(Value::as_f64).filter(|x| x.is_finite()).map_or(d, |x| x.clamp(lo, hi)) }
fn whole(v: f64) -> Value { json!(v.round() as i64) }
impl AppSettings {
    /// Reads saved values one by one, so a damaged or edited file can never break the app.
    pub fn clean(x: &Map<String, Value>) -> Self {
        let w = x.get("window"); let wk = |k: &str| w.and_then(|w| w.get(k)); let on = |k: &str| x.get(k) != Some(&Value::Bool(false));
        let text = |k: &str, max: usize| match x.get(k) { Some(Value::String(s)) => jsstr::utf16_slice(s, 0, max), Some(Value::Number(n)) => jsstr::utf16_slice(&n.to_string(), 0, max), _ => String::new() };
        let mode = wk("mode").and_then(Value::as_str).filter(|m| ["normal", "maximized", "fullscreen"].contains(m)).unwrap_or("normal");
        Self {
            v: 1, root: x.get("root").and_then(Value::as_str).map(Into::into), lang: x.get("lang").and_then(Value::as_str).filter(|l| crate::i18n::LANGS.contains(l)).unwrap_or("en").into(),
            animate_logo: on("animateLogo"), animations: on("animations"), sounds: on("sounds"), volume: num(x.get("volume"), 0.0, 1.0, 0.6), scale: num(x.get("scale"), 0.8, 2.0, 1.0),
            window: WindowPrefs { mode: mode.into(), w: num(wk("w"), 800.0, 7680.0, 1320.0).round(), h: num(wk("h"), 500.0, 4320.0, 840.0).round() },
            on_close: if x.get("onClose").and_then(Value::as_str) == Some("quit") { "quit" } else { "background" }.into(), ask_close: on("askClose"), contact: text("contact", 120), last_player: text("lastPlayer", 16), mods_notice: x.get("modsNotice") == Some(&Value::Bool(true)), update_check: on("updateCheck"), skip_version: text("skipVersion", 20),
        }
    }
    pub fn to_value(&self) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or_default();
        v["window"]["w"] = whole(self.window.w); v["window"]["h"] = whole(self.window.h);
        for k in ["volume", "scale"] { if let Some(n) = v[k].as_f64() { if n.fract() == 0.0 { v[k] = whole(n); } } }
        v
    }
    /// Applies what the page sent. The farm folder and the window have their own calls.
    pub fn merged(&self, patch: &Map<String, Value>) -> Self {
        let Value::Object(mut all) = self.to_value() else { return self.clone() };
        for (k, v) in patch { if !["root", "window", "v"].contains(&k.as_str()) { all.insert(k.clone(), v.clone()); } }
        Self::clean(&all)
    }
}
pub struct Loaded { pub settings: AppSettings, pub first_launch: bool }
fn read(p: &Path) -> Option<Map<String, Value>> { match serde_json::from_slice(&std::fs::read(p).ok()?).ok()? { Value::Object(m) => Some(m), _ => None } }
/// A damaged file must not look like a first launch, as if the farm were gone: its last good copy is used.
pub fn load(file: &Path) -> Loaded {
    let bak = PathBuf::from(format!("{}.bak", file.display()));
    let Some(saved) = read(file).or_else(|| read(&bak)) else { return Loaded { settings: AppSettings::clean(&Map::new()), first_launch: true } };
    Loaded { settings: AppSettings::clean(&saved), first_launch: false }
}
pub async fn save(file: &Path, s: &AppSettings) -> Result<()> { fsutil::atomic_write(file, pretty(&s.to_value()).as_bytes()).await }

pub fn looks_like_cloud(p: &str) -> bool {
    let low = p.to_lowercase().replace('\\', "/");
    let under = |r: String| { let r = r.to_lowercase().replace('\\', "/"); let r = r.trim_end_matches('/'); !r.is_empty() && (low == r || low.starts_with(&format!("{r}/"))) };
    ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"].iter().filter_map(|k| std::env::var(k).ok()).any(under)
        || low.split('/').skip(1).any(|s| s.starts_with("onedrive") || matches!(s, "dropbox" | "google drive" | "icloud drive" | "iclouddrive" | "mega"))
}
/// Where the farm would really be for a chosen folder.
pub fn farm_for(chosen: &Path) -> PathBuf { if chosen.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase() == FARM.to_lowercase()) { chosen.into() } else { chosen.join(FARM) } }
/// Deletes for good what this app made in a farm. Links to other folders are removed, and what they lead to stays. Anything else there belongs to the person.
pub async fn remove_farm(root: &Path) -> Result<()> {
    if !root.is_absolute() || !root.join(MARK).is_file() { return Err(egg_core::error::AppError::new("badFolder")); }
    for n in ["servidores", "respaldos", "java", "cache", "temporal"] { fsutil::remove_tree(&root.join(n)).await?; }
    fsutil::remove_tree(&root.join(MARK)).await?;
    let _ = std::fs::remove_dir(root); Ok(())
}
/// The uninstaller removes the program folder, so a farm must never be inside it. Looks at the final folder, not only at the chosen one.
pub fn inside_program(root: &Path, program: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().to_lowercase().replace('/', "\\").trim_end_matches('\\').to_string();
    let (r, p) = (norm(root), norm(program)); r == p || r.starts_with(&format!("{p}\\"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn obj(s: &str) -> Map<String, Value> { serde_json::from_str(s).unwrap() }
    #[test]
    fn damaged_values_never_matter() {
        let s = AppSettings::clean(&obj(r#"{"root":5,"lang":"xx","volume":"a","scale":99,"window":{"mode":"odd","w":-5,"h":1e9},"onClose":7,"contact":12,"lastPlayer":"abcdefghijklmnopqrstuvwxyz"}"#));
        assert_eq!((s.root.clone(), s.lang.as_str(), s.volume, s.scale), (None, "en", 0.6, 2.0)); assert_eq!((s.window.mode.as_str(), s.window.w, s.window.h), ("normal", 800.0, 4320.0)); assert_eq!((s.contact.as_str(), s.last_player.as_str(), s.on_close.as_str(), s.ask_close), ("12", "abcdefghijklmnop", "background", true));
    }
    #[test]
    fn a_damaged_file_uses_its_copy() {
        let d = tempfile::tempdir().unwrap(); let f = d.path().join("configuracion.json");
        std::fs::write(&f, r#"{"root":"C:\\Granja","lang":"es","sounds":false,"lastPlayer":"Ana"}"#).unwrap(); let l = load(&f); assert!(!l.first_launch && !l.settings.sounds && l.settings.lang == "es" && l.settings.root.as_deref() == Some("C:\\Granja"));
        std::fs::rename(&f, d.path().join("configuracion.json.bak")).unwrap(); std::fs::write(&f, "{\"root\":").unwrap(); let l = load(&f); assert!(!l.first_launch && l.settings.root.is_some());
        std::fs::remove_dir_all(d.path()).unwrap(); assert!(load(&f).first_launch);
    }
    #[test]
    fn how_it_is_written() {
        let s = AppSettings::clean(&obj(r#"{"v":1,"root":"C:\\x","lang":"es"}"#));
        assert_eq!(pretty(&s.to_value()), "{\n  \"v\": 1,\n  \"root\": \"C:\\\\x\",\n  \"lang\": \"es\",\n  \"animateLogo\": true,\n  \"animations\": true,\n  \"sounds\": true,\n  \"volume\": 0.6,\n  \"scale\": 1,\n  \"window\": {\n    \"mode\": \"normal\",\n    \"w\": 1320,\n    \"h\": 840\n  },\n  \"onClose\": \"background\",\n  \"askClose\": true,\n  \"contact\": \"\",\n  \"lastPlayer\": \"\",\n  \"updateCheck\": true,\n  \"skipVersion\": \"\",\n  \"modsNotice\": false\n}");
        let m = s.merged(&obj(r#"{"root":"D:\\evil","window":{"w":900},"v":9,"lang":"ja","scale":1.25}"#)); assert_eq!((m.root.as_deref(), m.lang.as_str(), m.scale, m.window.w), (Some("C:\\x"), "ja", 1.25, 1320.0));
    }
    /// The uninstaller of NSIS went through links and emptied the folders behind them.
    #[tokio::test]
    async fn removing_the_farm_never_goes_through_a_link() {
        let d = tempfile::tempdir().unwrap(); let (farm, disk) = (d.path().join("Egg-N-Play"), d.path().join("otro disco"));
        for (p, t) in [(farm.join("servidores/a/server.jar"), "x"), (farm.join("respaldos/b/c.zip"), "x"), (farm.join("mis fotos/1.png"), "foto"), (disk.join("mundo/level.dat"), "mundo")] { std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, t).unwrap(); }
        for (from, link) in [(disk.join("mundo"), farm.join("servidores/a/world")), (disk.clone(), farm.join("java"))] {
            #[cfg(unix)] std::os::unix::fs::symlink(&from, &link).unwrap();
            // What people use for this, and it needs no permission. It takes a "/" in a path for an option.
            #[cfg(windows)] {
                let plain = |p: &Path| p.to_string_lossy().replace('/', "\\");
                let o = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(plain(&link)).arg(plain(&from)).output().unwrap();
                assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            }
        }
        assert!(remove_farm(&farm).await.is_err() && farm.join("servidores/a").exists(), "without its mark it is not a farm");
        std::fs::write(farm.join(MARK), "").unwrap(); remove_farm(&farm).await.unwrap();
        assert_eq!(std::fs::read_to_string(disk.join("mundo/level.dat")).unwrap(), "mundo"); assert_eq!(std::fs::read_dir(&farm).unwrap().map(|e| e.unwrap().file_name()).collect::<Vec<_>>(), ["mis fotos"]);
        assert!(remove_farm(Path::new("x")).await.is_err());
    }
    #[test]
    fn farm_never_inside_the_program() {
        let program = Path::new(r"C:\Users\a\AppData\Local\Programs\Egg-N-Play");
        assert!(inside_program(Path::new(r"c:\users\a\appdata\local\programs\egg-n-play"), program)); assert!(inside_program(Path::new(r"C:\Users\a\AppData\Local\Programs\Egg-N-Play\x"), program)); assert!(!inside_program(Path::new(r"C:\Users\a\AppData\Local\Programs\Egg-N-Play 2"), program));
        assert!(looks_like_cloud("C:\\Users\\a\\OneDrive - Escuela\\x") && looks_like_cloud("D:/Dropbox") && !looks_like_cloud("C:\\Users\\a\\Granja"));
    }
}
