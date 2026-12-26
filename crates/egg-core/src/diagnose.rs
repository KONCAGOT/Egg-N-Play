//! Looks for well-known causes in what a server wrote. The texts for each code live in the language files.
use crate::error::{AppError, At, Result};
use crate::jsstr::{js_num_text, js_number, js_trim, utf16_slice, JS_S};
use crate::types::Finding;
use fancy_regex::{Captures, Regex};
use serde_json::{Map, Value};
use std::{borrow::Cow, fs, io::{Read, Seek, SeekFrom}, path::{Path, PathBuf}, sync::LazyLock, time::UNIX_EPOCH};

/// A regular expression written for JavaScript (without the `u` flag), with its meaning: ASCII `\w` and `\d`, its own
/// `\s`, and a `.` that also stops at `\r`, U+2028 and U+2029. No `\b`, `\S` inside a class, look-around or flag `m`.
pub struct JsRe(Option<Regex>);
impl JsRe {
    pub fn new(pattern: &str) -> Self { Self::build(pattern, false) }
    /// With the flag `i`, which in JavaScript never joins ASCII letters with others (`ſ` is not `s`).
    pub fn ignore_case(pattern: &str) -> Self { Self::build(pattern, true) }
    fn build(pattern: &str, any_case: bool) -> Self {
        let (mut out, mut class, mut chars) = (String::new(), false, pattern.chars());
        while let Some(c) = chars.next() {
            match (c, class) {
                ('\\', _) => match (chars.next(), class) {
                    (Some('d'), true) => out.push_str("0-9"),
                    (Some('d'), false) => out.push_str("[0-9]"),
                    (Some('w'), true) => out.push_str("A-Za-z0-9_"),
                    (Some('w'), false) => out.push_str("[A-Za-z0-9_]"),
                    (Some('s'), true) => out.push_str(JS_S),
                    (Some('s'), false) => { out.push('['); out.push_str(JS_S); out.push(']'); }
                    (Some('S'), false) => { out.push_str("[^"); out.push_str(JS_S); out.push(']'); }
                    (Some(e), _) => { if e != '/' { out.push('\\'); } out.push(e); }
                    (None, _) => out.push('\\'),
                },
                ('[', true) => out.push_str("\\["),
                ('[', false) => { class = true; out.push('['); }
                (']', true) => { class = false; out.push(']'); }
                ('.', false) => out.push_str("[^\\n\\r\\u{2028}\\u{2029}]"),
                (c, false) if any_case && c.is_ascii_alphabetic() => { out.push('['); out.push(c.to_ascii_lowercase()); out.push(c.to_ascii_uppercase()); out.push(']'); }
                (c, _) => out.push(c),
            }
        }
        // A pattern that is not valid never matches. The tests check that all of ours are.
        Self(Regex::new(&out).ok())
    }
    pub fn exec<'t>(&self, text: &'t str) -> Option<Captures<'t, str>> { self.0.as_ref()?.captures(text).ok()? }
    pub fn test(&self, text: &str) -> bool { self.0.as_ref().is_some_and(|r| r.is_match(text).unwrap_or(false)) }
    /// Group `n` of the first match, if it took part in it.
    pub fn group<'t>(&self, text: &'t str, n: usize) -> Option<&'t str> { self.exec(text)?.get(n).map(|m| m.as_str()) }
    pub fn all<'t>(&self, text: &'t str) -> Vec<Captures<'t, str>> { self.0.as_ref().map_or(vec![], |r| r.captures_iter(text).filter_map(|c| c.ok()).collect()) }
    /// `text.replace(/pattern/g, '')`
    pub fn remove_all<'t>(&self, text: &'t str) -> Cow<'t, str> { match &self.0 { Some(r) if self.test(text) => r.replace_all(text, ""), _ => Cow::Borrowed(text) } }
}
fn cap<'t>(c: &Captures<'t, str>, n: usize) -> &'t str { c.get(n).map_or("", |m| m.as_str()) }
/// What follows byte `from`, up to `units` UTF-16 units: how JavaScript counts `[\s\S]{0,units}`.
fn ahead(text: &str, from: usize, units: usize) -> &str {
    let rest = text.get(from..).unwrap_or_default();
    let mut left = units;
    let end = rest.char_indices().find(|(_, c)| match left.checked_sub(c.len_utf16()) { Some(l) => { left = l; false } None => true }).map_or(rest.len(), |(i, _)| i);
    rest.get(..end).unwrap_or_default()
}

macro_rules! patterns { ($($name:ident = $make:ident $re:literal;)*) => {
    $(static $name: LazyLock<JsRe> = LazyLock::new(|| JsRe::$make($re));)*
    #[cfg(test)] static ALL: &[(&str, &LazyLock<JsRe>)] = &[$((stringify!($name), &$name)),*];
} }
patterns! {
    PORT = ignore_case r"FAILED TO BIND TO PORT|Address already in use|BindException";
    NO_ADDRESS = ignore_case r"Cannot assign requested address";
    CLASS_VERSION = new r"class file version (\d+)(?:\.\d+)?";
    UP_TO = new r"up to (\d+)";
    CLASS_ERROR = new r"UnsupportedClassVersionError";
    BAD_OPTION = ignore_case r"Unrecognized (VM )?option|Unrecognized option:|Could not create the Java Virtual Machine";
    NO_SPACE = ignore_case r"reserve enough space";
    OPTION_NAME = ignore_case r"Unrecognized (?:VM )?option:? '?([^'\s]+)";
    HEAP = ignore_case r"java\.lang\.OutOfMemoryError";
    PC_MEMORY = ignore_case r"Could not reserve enough space|insufficient memory for the Java Runtime|os::commit_memory";
    EULA = ignore_case r"You need to agree to the EULA";
    LOCKED = ignore_case r"session\.lock|DirectoryLock|already locked \(possibly by other Minecraft instance";
    NEWER = ignore_case r"newer version of (the game|Minecraft)|saved with a newer version|Attempted to load (?:chunk|level) saved with newer version|DataVersion.*newer";
    FORGE_DEP = new r"Mod ID: '([^']+)', Requested by: '([^']+)', Expected range: '([^']+)', Actual version: '([^']+)'";
    OR_ABOVE = new r"Mod (\S+) requires (\S+) ([^\n]*?) or above";
    PLATFORM = new r"^(minecraft|forge|neoforge)$";
    FABRIC_MISSING = new r"[Mm]od '([^']+)' \([^)]+\) \S+ requires (?:any version|version \S+|[^\n]*?) of (?:mod )?'?([\w-]+)'?[^\n]*which is missing";
    FABRIC_GAME = new r"[Mm]od '([^']+)' \([^)]+\) \S+ requires ([^\n]*?) of 'Minecraft' \(minecraft\)";
    CLIENT_ONLY = new r"Attempted to load class net\/minecraft\/client|invalid dist DEDICATED_SERVER";
    CLIENT_LINE = new r"[^\n]*invalid dist[^\n]*";
    CLIENT_MOD = new r"(?:from|for) ([\w-]+(?:\.jar)?)";
    DUPLICATE = ignore_case r"Found duplicate mods?|DuplicateModsFoundException|Duplicate mod";
    PLUGIN = new r"Could not load '?plugins[\\/]([^'\n]+?\.jar)'?";
    PROPERTIES = new r"Failed to load properties from file";
    NOT_NUMBER = new r"NumberFormatException";
    DISK = ignore_case r"There is not enough space on the disk|No space left on device";
    WATCHDOG = ignore_case r"A single server tick took|ServerHangWatchdog|Considering it to be crashed";
    SUSPECTED = ignore_case r"Suspected Mods?:\s*([^\n]+)";
    NOBODY = ignore_case r"NONE|unknown";
}

pub fn analyze(text: &str) -> Vec<Finding> {
    let mut out: Vec<Finding> = vec![];
    let mut add = |code: &str, params: &[(&str, &str)]| {
        let f = Finding { code: code.into(), params: params.iter().map(|(k, v)| ((*k).to_owned(), Value::from(*v))).collect::<Map<_, _>>() };
        if !out.contains(&f) { out.push(f); }
    };

    if PORT.test(text) { add(if NO_ADDRESS.test(text) { "badIp" } else { "portInUse" }, &[]); }
    let versions = CLASS_VERSION.all(text).into_iter().find_map(|c| UP_TO.group(near_up_to(text, &c), 1).map(|have| (cap(&c, 1), have)));
    if let Some((need, have)) = versions { add("wrongJava", &[("need", &class_to_java(need)), ("have", &class_to_java(have))]); }
    else if CLASS_ERROR.test(text) { add("wrongJava", &[("need", "?"), ("have", "?")]); }
    if BAD_OPTION.test(text) && !NO_SPACE.test(text) { add("badJvmArg", &[("arg", OPTION_NAME.group(text, 1).unwrap_or(""))]); }
    if HEAP.test(text) { add("outOfMemory", &[]); }
    if PC_MEMORY.test(text) { add("pcOutOfMemory", &[]); }
    if EULA.test(text) { add("eula", &[]); }
    if LOCKED.test(text) { add("worldLocked", &[]); }
    if NEWER.test(text) { add("newerWorld", &[]); }

    // Forge and NeoForge: "Mod ID: 'x', Requested by: 'y', Expected range: '[1,)', Actual version: '[MISSING]'"
    for d in FORGE_DEP.all(text) {
        let (needs, by, range) = (cap(&d, 1), cap(&d, 2), cap(&d, 3));
        if PLATFORM.test(needs) { add("modWrongVersion", &[("mod", by), ("needs", &format!("{needs} {range}"))]); }
        else { add(if cap(&d, 4).contains("MISSING") { "missingMod" } else { "modDependencyVersion" }, &[("mod", by), ("needs", needs), ("range", range)]); }
    }
    for d in OR_ABOVE.all(text) { add(if PLATFORM.test(cap(&d, 2)) { "modWrongVersion" } else { "missingMod" }, &[("mod", cap(&d, 1)), ("needs", cap(&d, 2)), ("range", cap(&d, 3))]); }
    // Fabric: "Mod 'A' (a) 1.0 requires any version of b, which is missing!"
    for d in FABRIC_MISSING.all(text) { add("missingMod", &[("mod", cap(&d, 1)), ("needs", cap(&d, 2)), ("range", "")]); }
    for d in FABRIC_GAME.all(text) { add("modWrongVersion", &[("mod", cap(&d, 1)), ("needs", &format!("Minecraft {}", cap(&d, 2)))]); }
    if CLIENT_ONLY.test(text) { add("clientOnlyMod", &[("mod", CLIENT_LINE.group(text, 0).and_then(|l| CLIENT_MOD.group(l, 1)).unwrap_or(""))]); }
    if DUPLICATE.test(text) { add("duplicateMod", &[]); }
    if let Some(m) = PLUGIN.group(text, 1) { add("badPlugin", &[("mod", m)]); }
    let wrong_number = || NOT_NUMBER.all(text).iter().filter_map(|c| c.get(0)).any(|m| ahead(text, m.end(), 300 + "Settings".len()).contains("Settings"));
    if PROPERTIES.test(text) || wrong_number() { add("badProperties", &[]); }
    if DISK.test(text) { add("diskFull", &[]); }
    if WATCHDOG.test(text) { add("watchdog", &[]); }
    if let Some(m) = SUSPECTED.group(text, 1).filter(|m| !NOBODY.test(m)) { add("suspectedMod", &[("mod", &utf16_slice(js_trim(m), 0, 120))]); }
    out
}
fn class_to_java(v: &str) -> String { js_num_text(js_number(v) - 44.0) }
/// Where the second version may start: at most 160 units after the first. All its digits count, however many.
fn near_up_to<'t>(text: &'t str, first: &Captures<'t, str>) -> &'t str {
    let Some(end) = first.get(0).map(|m| m.end()) else { return "" };
    let start = end + ahead(text, end, 160 + "up to ".len()).len();
    let more = text.get(start..).map_or(0, |r| r.bytes().take_while(u8::is_ascii_digit).count());
    text.get(end..start + more).unwrap_or_default()
}

struct Newest { file: PathBuf, name: String, at: f64 }
fn newest_report(dir: &Path) -> Result<Option<Newest>> {
    let mut best: Option<Newest> = None;
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".txt") { continue; }
        let file = e.path();
        let at = fs::metadata(&file).and_then(|m| m.modified()).at(&file)?.duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0);
        if best.as_ref().is_none_or(|b| at > b.at) { best = Some(Newest { file, name, at }); }
    }
    Ok(best)
}
fn tail(file: &Path) -> Result<String> {
    const MAX: u64 = 400_000;
    let Ok(mut h) = fs::File::open(file) else { return Ok(String::new()) };
    let size = h.metadata().at(file)?.len();
    h.seek(SeekFrom::Start(size.saturating_sub(MAX))).at(file)?;
    let mut b = vec![];
    h.take(MAX).read_to_end(&mut b).at(file)?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Diagnosis { pub findings: Vec<Finding>, pub report: Option<String> }
/// Reads the console, the crash report of this run (`since` in milliseconds) and, if the console is empty, the log file.
pub async fn diagnose(dir: &Path, console: String, since: u64) -> Result<Diagnosis> {
    let dir = dir.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let report = newest_report(&dir.join("crash-reports"))?.filter(|c| c.at >= since as f64 - 5000.0);
        let crash = report.as_ref().map_or(Ok(String::new()), |c| tail(&c.file))?;
        let log = if console.is_empty() { tail(&dir.join("logs").join("latest.log"))? } else { String::new() };
        Ok(Diagnosis { findings: analyze(&[console, crash, log].join("\n")), report: report.map(|c| c.name) })
    }).await.map_err(AppError::unexpected)?
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;
    fn found(text: &str) -> Value { serde_json::to_value(analyze(text)).unwrap() }
    fn codes(text: &str) -> Vec<String> { analyze(text).into_iter().map(|f| f.code).collect() }

    #[test]
    fn every_pattern_is_valid() { for (name, re) in ALL { assert!(re.0.is_some(), "{name}"); } }
    #[test]
    fn javascript_meaning() {
        assert!(JsRe::new(r"^\s$").test("\u{FEFF}") && !JsRe::new(r"^\s$").test("\u{85}") && !JsRe::new(r"^\w$").test("ñ") && !JsRe::new(r"^\d$").test("٣"));
        assert!(!JsRe::new("a.b").test("a\u{2028}b") && !JsRe::new("a.b").test("a\rb") && JsRe::new("a.b").test("a\u{85}b"));
        assert!(JsRe::ignore_case("lock").test("LOCK") && !JsRe::ignore_case("lock").test("LOC\u{212A}"));
        assert_eq!(ahead("a🥚b", 0, 2), "a");
        assert_eq!(ahead("a🥚b", 0, 3), "a🥚");
    }
    #[test]
    fn common_causes() {
        assert_eq!(codes("**** FAILED TO BIND TO PORT!\njava.net.BindException: Address already in use"), ["portInUse"]);
        assert_eq!(codes("java.net.BindException: Cannot assign requested address: bind"), ["badIp"]);
        assert_eq!(found("UnsupportedClassVersionError: x has been compiled by a more recent version of the Java Runtime (class file version 69.0), this version of the Java Runtime only recognizes class file versions up to 65.0"), json!([{"code": "wrongJava", "params": {"need": "25", "have": "21"}}]));
        assert_eq!(found("java.lang.UnsupportedClassVersionError"), json!([{"code": "wrongJava", "params": {"need": "?", "have": "?"}}]));
        assert_eq!(found("Unrecognized VM option 'NoExiste'\nError: Could not create the Java Virtual Machine."), json!([{"code": "badJvmArg", "params": {"arg": "NoExiste"}}]));
        assert_eq!(codes("Error occurred during initialization of VM\nCould not reserve enough space for 8388608KB object heap\nError: Could not create the Java Virtual Machine."), ["pcOutOfMemory"]);
        assert_eq!(codes("java.lang.OutOfMemoryError: Java heap space"), ["outOfMemory"]);
        assert_eq!(codes("You need to agree to the EULA in order to run the server"), ["eula"]);
        assert_eq!(codes("net.minecraft.util.DirectoryLock$LockException: /w/session.lock: already locked"), ["worldLocked"]);
        assert_eq!(codes("This world was saved with a newer version"), ["newerWorld"]);
        assert_eq!(codes("[Server thread/INFO]: Done (3.6s)! For help, type \"help\""), Vec::<String>::new());
    }
    #[test]
    fn mods() {
        assert_eq!(found("Mod ID: 'geckolib', Requested by: 'monstruos', Expected range: '[4,)', Actual version: '[MISSING]'"), json!([{"code": "missingMod", "params": {"mod": "monstruos", "needs": "geckolib", "range": "[4,)"}}]));
        assert_eq!(found("Mod ID: 'minecraft', Requested by: 'x', Expected range: '[1.20,1.21)', Actual version: '26.3'"), json!([{"code": "modWrongVersion", "params": {"mod": "x", "needs": "minecraft [1.20,1.21)"}}]));
        assert_eq!(codes("Mod ID: 'a', Requested by: 'x', Expected range: '[2,)', Actual version: '1'"), ["modDependencyVersion"]);
        assert_eq!(found("Mod §eexamplemod requires forge 40.1 or above\nMod b requires jei 9 or above"), json!([{"code": "modWrongVersion", "params": {"mod": "§eexamplemod", "needs": "forge", "range": "40.1"}}, {"code": "missingMod", "params": {"mod": "b", "needs": "jei", "range": "9"}}]));
        assert_eq!(found("- Mod 'Sodio Extra' (sodium-extra) 0.5 requires any version of fabric-api, which is missing!"), json!([{"code": "missingMod", "params": {"mod": "Sodio Extra", "needs": "fabric-api", "range": ""}}]));
        assert_eq!(found("Mod 'A' (a) 1 requires version 1.21 of 'Minecraft' (minecraft), but only"), json!([{"code": "modWrongVersion", "params": {"mod": "A", "needs": "Minecraft version 1.21"}}]));
        assert_eq!(found("Caused by: Attempted to load class net/minecraft/client/X for invalid dist DEDICATED_SERVER from oculus.jar"), json!([{"code": "clientOnlyMod", "params": {"mod": "invalid"}}]));
        assert_eq!(codes("Found duplicate mods: a"), ["duplicateMod"]);
        assert_eq!(found("Could not load 'plugins\\Ess X.jar' in folder"), json!([{"code": "badPlugin", "params": {"mod": "Ess X.jar"}}]));
        assert_eq!(found("Suspected Mods: Create (create) \r\n"), json!([{"code": "suspectedMod", "params": {"mod": "Create (create)"}}]));
        assert_eq!(codes("Suspected Mods: NONE"), Vec::<String>::new());
    }
    #[test]
    fn the_rest_and_no_repeats() {
        assert_eq!(codes(&format!("NumberFormatException{}Settings", "x".repeat(300))), ["badProperties"]);
        assert_eq!(codes(&format!("NumberFormatException{}Settings", "x".repeat(301))), Vec::<String>::new());
        assert_eq!(codes(&format!("class file version 69.0{}up to 65", "x".repeat(160))), ["wrongJava"]);
        assert_eq!(codes(&format!("class file version 69.0{}up to 65", "x".repeat(161))), Vec::<String>::new());
        assert_eq!(codes("No space left on device\nA single server tick took 60.00 seconds\nNo space left on device"), ["diskFull", "watchdog"]);
        assert_eq!(codes(&"- Mod 'A' (a) 1 requires any version of b, which is missing!\n".repeat(3)), ["missingMod"]);
    }
    #[tokio::test]
    async fn report_only_if_recent_and_log_only_if_the_console_is_empty() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        assert_eq!(diagnose(p, String::new(), 0).await.unwrap(), Diagnosis::default());
        fs::create_dir_all(p.join("crash-reports")).unwrap(); fs::create_dir_all(p.join("logs")).unwrap();
        fs::write(p.join("logs/latest.log"), "java.lang.OutOfMemoryError").unwrap();
        fs::write(p.join("crash-reports/otro.log"), "x").unwrap();
        fs::write(p.join("crash-reports/crash.txt"), format!("No space left on device{}Suspected Mods: ñu\n", "é".repeat(200_000))).unwrap();
        let now = crate::native::now_ms();
        let a = diagnose(p, "hola".into(), now).await.unwrap();
        assert_eq!((a.report.as_deref(), a.findings.iter().map(|f| f.code.as_str()).collect::<Vec<_>>()), (Some("crash.txt"), vec!["suspectedMod"]), "only the last 400,000 bytes");
        let b = diagnose(p, "hola".into(), now + 60_000).await.unwrap();
        assert_eq!(b, Diagnosis::default());
        let c = diagnose(p, String::new(), now + 60_000).await.unwrap();
        assert_eq!(c.findings[0].code, "outOfMemory");
    }
}
