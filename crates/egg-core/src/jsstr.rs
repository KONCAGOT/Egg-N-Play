//! Text, number and date behavior of JavaScript that files and messages depend on.
use icu_collator::{options::CollatorOptions, preferences::CollationNumericOrdering, CollatorBorrowed, CollatorPreferences};
use jiff::{civil, tz::TimeZone, Timestamp};
use serde_json::{Map, Number, Value};
use std::{cmp::Ordering, sync::LazyLock, time::SystemTime};

/// What `\s` matches in JavaScript, to put inside a regex class: `[{JS_S}]`, `[^{JS_S}]`.
/// Rust's own `\s` includes U+0085 and leaves out U+FEFF.
pub const JS_S: &str = r"\t\n\x0B\x0C\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}";

pub fn is_js_space(c: char) -> bool {
    matches!(c, '\t'..='\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FEFF}')
}
/// `s.trim()`
pub fn js_trim(s: &str) -> &str { s.trim_matches(is_js_space) }

/// `s.length`
pub fn utf16_len(s: &str) -> usize { s.encode_utf16().count() }
/// `s.slice(start, end)` with positions counted from the start. Half of a cut emoji becomes U+FFFD, which is what Node writes to disk for it.
pub fn utf16_slice(s: &str, start: usize, end: usize) -> String {
    let units: Vec<u16> = s.encode_utf16().skip(start).take(end.saturating_sub(start)).collect();
    String::from_utf16_lossy(&units)
}

/// Length of the longest decimal number at the start (digits, point, exponent, sign), or 0.
fn decimal_prefix(s: &str) -> usize {
    let b = s.as_bytes();
    let digits = |mut i: usize| { while b.get(i).is_some_and(u8::is_ascii_digit) { i += 1; } i };
    let start = usize::from(matches!(b.first(), Some(b'+' | b'-')));
    if s.get(start..).is_some_and(|r| r.starts_with("Infinity")) { return start + 8; }
    let int = digits(start);
    let mut end = int;
    let mut any = int > start;
    if b.get(int) == Some(&b'.') {
        let frac = digits(int + 1);
        if any || frac > int + 1 { end = frac; any = true; }
    }
    if !any { return 0; }
    if matches!(b.get(end), Some(b'e' | b'E')) {
        let sign = end + 1 + usize::from(matches!(b.get(end + 1), Some(b'+' | b'-')));
        let exp = digits(sign);
        if exp > sign { end = exp; }
    }
    end
}
fn decimal(s: &str) -> f64 {
    match s.trim_start_matches(['+', '-']) {
        "Infinity" => if s.starts_with('-') { f64::NEG_INFINITY } else { f64::INFINITY },
        _ => s.parse().unwrap_or(f64::NAN),
    }
}
/// Digits in a base that is a power of two, rounded once like JavaScript does.
fn radix(s: &str, bits: u32) -> f64 {
    if s.is_empty() { return f64::NAN; }
    let (mut top, mut dropped, mut rest) = (0u64, 0i32, false);
    for c in s.chars() {
        let Some(d) = c.to_digit(1 << bits) else { return f64::NAN };
        for i in (0..bits).rev() {
            let bit = u64::from(d >> i & 1);
            if top >> 63 == 0 { top = top << 1 | bit; } else { dropped = dropped.saturating_add(1); rest |= bit == 1; }
        }
    }
    (top | u64::from(rest)) as f64 * 2f64.powi(dropped)
}
/// `Number(s)`
pub fn js_number(s: &str) -> f64 {
    let t = js_trim(s);
    if t.is_empty() { return 0.0; }
    match t.get(..2) {
        Some("0x" | "0X") => return radix(&t[2..], 4),
        Some("0o" | "0O") => return radix(&t[2..], 3),
        Some("0b" | "0B") => return radix(&t[2..], 1),
        _ => {}
    }
    if decimal_prefix(t) == t.len() { decimal(t) } else { f64::NAN }
}
/// `parseInt(s, 10)`
pub fn js_parse_int(s: &str) -> f64 {
    let t = js_trim(s);
    let sign = usize::from(t.starts_with(['+', '-']));
    let digits = t.bytes().skip(sign).take_while(u8::is_ascii_digit).count();
    if digits == 0 { f64::NAN } else { decimal(&t[..sign + digits]) }
}
/// `parseFloat(s)`
pub fn js_parse_float(s: &str) -> f64 {
    let t = js_trim(s);
    match decimal_prefix(t) { 0 => f64::NAN, n => decimal(&t[..n]) }
}
/// `Math.round(x)`
pub fn js_round(x: f64) -> f64 {
    let down = x.floor();
    if x - down >= 0.5 { down + 1.0 } else { down }
}
/// `x.toFixed(1)`. Exact halves go up; Rust would round them to even.
pub fn to_fixed1(x: f64) -> String {
    if !x.is_finite() || x.abs() >= 1e21 { return js_num_text(x); }
    let a = x.abs();
    let text = match a.fract() { 0.25 => format!("{}.3", a.floor()), 0.75 => format!("{}.8", a.floor()), _ => format!("{a:.1}") };
    if x < 0.0 { format!("-{text}") } else { text }
}
/// `String(x)` for a number.
pub fn js_num_text(x: f64) -> String {
    if x.is_nan() { return "NaN".into(); }
    if x.is_infinite() { return if x > 0.0 { "Infinity".into() } else { "-Infinity".into() }; }
    if x == 0.0 { return "0".into(); }
    if (1e-6..1e21).contains(&x.abs()) { return x.to_string(); }
    let e = format!("{x:e}");
    if x.abs() >= 1.0 { e.replace('e', "e+") } else { e }
}
/// A number as JSON.stringify writes it: whole ones have no `.0`, and those that JSON cannot hold become null.
pub fn json_number(x: f64) -> Value {
    if x.fract() == 0.0 && x.abs() <= 9_007_199_254_740_991.0 { Value::from(x as i64) } else { Number::from_f64(x).map_or(Value::Null, Value::Number) }
}
/// `JSON.parse(s)`. None when it would throw. Whole numbers lose their `.0`, as they would when written again.
pub fn json_parse(s: &str) -> Option<Value> {
    fn tidy(v: Value) -> Value {
        match v {
            Value::Number(n) if n.is_f64() => n.as_f64().map_or(Value::Number(n), json_number),
            Value::Array(a) => Value::Array(a.into_iter().map(tidy).collect()),
            Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, tidy(v))).collect::<Map<_, _>>()),
            v => v,
        }
    }
    serde_json::from_str(s).or_else(|_| serde_json::from_str(&whole_surrogates(s))).ok().map(tidy)
}
/// JavaScript accepts half of a surrogate pair in a JSON text and Rust strings cannot hold it.
fn whole_surrogates(s: &str) -> String {
    let unit = |i: usize| s.get(i..i + 6).filter(|e| e.starts_with("\\u")).and_then(|e| e.get(2..)).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit())).and_then(|h| u16::from_str_radix(h, 16).ok());
    let (mut out, mut i) = (String::with_capacity(s.len()), 0);
    while let Some(c) = s.get(i..).and_then(|r| r.chars().next()) {
        let step = match (c, unit(i)) {
            ('\\', Some(0xD800..=0xDBFF)) if matches!(unit(i + 6), Some(0xDC00..=0xDFFF)) => 12,
            ('\\', Some(0xD800..=0xDFFF)) => { out.push_str("\\ufffd"); i += 6; continue; }
            ('\\', None) => 1 + s.get(i + 1..).and_then(|r| r.chars().next()).map_or(0, char::len_utf8),
            ('\\', Some(_)) => 6,
            _ => c.len_utf8(),
        };
        out.push_str(&s[i..i + step]);
        i += step;
    }
    out
}
/// `encodeURIComponent(s)`
pub fn encode_uri_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) { out.push(char::from(b)); } else { out.push_str(&format!("%{b:02X}")); }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang { En, Es }
type Coll = Option<CollatorBorrowed<'static>>;
fn collator(lang: Lang, numeric: bool) -> Coll {
    let locale = match lang { Lang::En => icu_locale_core::locale!("en"), Lang::Es => icu_locale_core::locale!("es") };
    let mut prefs = CollatorPreferences::from(&locale);
    if numeric { prefs.numeric_ordering = Some(CollationNumericOrdering::True); }
    CollatorBorrowed::try_new(prefs, CollatorOptions::default()).ok()
}
static EN: LazyLock<Coll> = LazyLock::new(|| collator(Lang::En, false));
static EN_NUM: LazyLock<Coll> = LazyLock::new(|| collator(Lang::En, true));
static ES: LazyLock<Coll> = LazyLock::new(|| collator(Lang::Es, false));
static ES_NUM: LazyLock<Coll> = LazyLock::new(|| collator(Lang::Es, true));
/// `a.localeCompare(b, lang, { numeric })`. Where the original gave no language, use `En`: those texts are digits, `_` and `-`.
pub fn locale_compare(a: &str, b: &str, lang: Lang, numeric: bool) -> Ordering {
    let c = match (lang, numeric) { (Lang::En, false) => &EN, (Lang::En, true) => &EN_NUM, (Lang::Es, false) => &ES, (Lang::Es, true) => &ES_NUM };
    c.as_ref().map_or_else(|| a.cmp(b), |c| c.compare(a, b))
}

const DAY: i64 = 86_400_000;
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, doy - (153 * mp + 2) / 5 + 1)
}
/// `new Date(ms).toISOString()`
pub fn iso_from(ms: i64) -> String {
    let (y, m, d) = civil_from_days(ms.div_euclid(DAY));
    let t = ms.rem_euclid(DAY);
    let year = if (0..=9999).contains(&y) { format!("{y:04}") } else { format!("{}{:06}", if y < 0 { '-' } else { '+' }, y.abs()) };
    format!("{year}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", t / 3_600_000, t / 60_000 % 60, t / 1000 % 60, t % 1000)
}
/// `Date.now()`
pub fn now_ms() -> i64 { SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64) }
/// A file time in whole milliseconds, rounded to the nearest one as Node does.
pub fn system_ms(t: SystemTime) -> i64 {
    let ns = t.duration_since(SystemTime::UNIX_EPOCH).map_or_else(|e| -(e.duration().as_nanos() as i128), |d| d.as_nanos() as i128);
    i64::try_from((ns + 500_000).div_euclid(1_000_000)).unwrap_or(i64::MAX)
}
/// `new Date().toISOString()`
pub fn iso_now() -> String { iso_from(now_ms()) }
/// `Date.parse(s)` for ISO dates with a zone, the only ones that the app stores. None is NaN.
pub fn iso_parse(s: &str) -> Option<i64> { s.parse::<Timestamp>().ok().map(Timestamp::as_millisecond) }

/// `new Date(y, mo - 1, d, h, mi, s).getTime()`: local time, numbers out of range roll over, years 0 to 99 mean 19xx.
pub fn local_ms(y: i64, mo: i64, d: i64, h: i64, mi: i64, s: i64) -> i64 {
    let y = if (0..=99).contains(&y) { y + 1900 } else { y } + (mo - 1).div_euclid(12);
    let secs = (days_from_civil(y, (mo - 1).rem_euclid(12) + 1, 1) + d - 1) * 86_400 + h * 3600 + mi * 60 + s;
    let wall = civil::date(1970, 1, 1).at(0, 0, 0, 0).checked_add(jiff::SignedDuration::from_secs(secs));
    wall.ok().and_then(|w| TimeZone::system().to_ambiguous_timestamp(w).compatible().ok()).map_or(secs * 1000, Timestamp::as_millisecond)
}
/// Local year, month, day, hour, minute and second of a moment.
pub fn local_parts(ms: i64) -> [i64; 6] {
    let c = TimeZone::system().to_datetime(Timestamp::from_millisecond(ms).unwrap_or(Timestamp::UNIX_EPOCH));
    [c.year().into(), c.month().into(), c.day().into(), c.hour().into(), c.minute().into(), c.second().into()]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbers() {
        for (s, n) in [("", 0.0), (" 5 ", 5.0), ("0x10", 16.0), ("0b11", 3.0), ("+.5", 0.5), ("5.", 5.0), ("1e3", 1000.0), ("-Infinity", f64::NEG_INFINITY)] { assert_eq!(js_number(s), n, "{s}"); }
        for s in ["abc", "1 2", "inf", "nan", "infinity", "0x", "-0x10", "1_0", ".", "+", "1e", "٣"] { assert!(js_number(s).is_nan(), "{s}"); }
        assert_eq!(js_parse_int(" 12ab"), 12.0);
        assert!(js_parse_int("a1").is_nan());
        assert_eq!(js_parse_float("19.8, x"), 19.8);
        for (x, s) in [(1.25, "1.3"), (0.75, "0.8"), (0.25, "0.3"), (1.05, "1.1"), (1.45, "1.4"), (2.0, "2.0"), (-0.04, "-0.0"), (-1.25, "-1.3"), (0.0, "0.0"), (99.95, "100.0")] { assert_eq!(to_fixed1(x), s, "{x}"); }
        assert_eq!([js_round(2.5), js_round(-2.5), js_round(0.499_999_999_999_999_94)], [3.0, -2.0, 0.0]);
        assert_eq!(json_number(12.0).to_string(), "12");
    }
    #[test]
    fn texts() {
        assert_eq!(js_trim("\u{FEFF}\u{A0} a\u{85}\n"), "a\u{85}");
        assert_eq!((utf16_len("a😀"), utf16_slice("a😀b", 0, 3)), (3, "a😀".into()));
        assert_eq!(utf16_slice("a😀b", 0, 2), "a\u{FFFD}");
        assert_eq!(json_parse(r#"{"b":1.0,"a":"\ud83d x \\ud83d \ud83d\ude00"}"#).map(|v| v.to_string()).as_deref(), Some("{\"b\":1,\"a\":\"\u{FFFD} x \\\\ud83d 😀\"}"));
        assert_eq!((json_parse("\u{FEFF}{}"), json_parse("{"), json_parse("\"\\ud8\"")), (None, None, None));
        assert_eq!(encode_uri_component("a b/ñ'"), "a%20b%2F%C3%B1'");
    }
    #[test]
    fn order_and_dates() {
        let mut v = vec!["zeta", "ñu", "nube", "Oso", "Ábaco", "abaco", "ab", "a-b", "A", "a", "2", "10", "1", "_x"];
        v.sort_by(|a, b| locale_compare(a, b, Lang::Es, false));
        assert_eq!(v, ["_x", "1", "10", "2", "a", "A", "a-b", "ab", "abaco", "Ábaco", "nube", "ñu", "Oso", "zeta"]);
        assert_eq!(locale_compare("beta.2", "beta.10", Lang::En, true), Ordering::Less);
        assert_eq!([iso_from(0), iso_from(-1), iso_from(253_402_300_800_000)], ["1970-01-01T00:00:00.000Z", "1969-12-31T23:59:59.999Z", "+010000-01-01T00:00:00.000Z"]);
        assert_eq!(iso_parse("2026-12-24T05:35:12.345Z").map(iso_from).as_deref(), Some("2026-12-24T05:35:12.345Z"));
        let now = now_ms();
        let p = local_parts(now);
        assert_eq!(local_ms(p[0], p[1], p[2], p[3], p[4], p[5]), now / 1000 * 1000);
    }
}
