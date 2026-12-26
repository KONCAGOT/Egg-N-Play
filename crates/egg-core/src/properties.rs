//! server.properties reader and writer. Untouched lines (comments, unknown keys, order) stay byte for byte the same.
use crate::jsstr::is_js_space;
use serde_json::{Map, Value};

#[derive(Debug, Clone)]
struct Line { raw: String, entry: Option<(String, String)> }
#[derive(Debug, Clone)]
pub struct Properties { lines: Vec<Line>, eol: &'static str }

fn unescape(s: &str) -> String {
    // A pair of \uXXXX makes one emoji, so the text is put together as UTF-16.
    let mut out: Vec<u16> = Vec::with_capacity(s.len());
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        rest = rest.get(c.len_utf8()..).unwrap_or_default();
        let mut c = c;
        if c == '\\' {
            if let Some(code) = rest.strip_prefix('u').and_then(|h| h.get(..4)).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit())).and_then(|h| u16::from_str_radix(h, 16).ok()) {
                out.push(code);
                rest = rest.get(5..).unwrap_or_default();
                continue;
            }
            if let Some(x) = rest.chars().next() {
                rest = rest.get(x.len_utf8()..).unwrap_or_default();
                c = match x { 'n' => '\n', 'r' => '\r', 't' => '\t', 'f' => '\u{C}', x => x };
            }
        }
        out.extend_from_slice(c.encode_utf16(&mut [0; 2]));
    }
    String::from_utf16_lossy(&out)
}
fn escape(s: &str, is_key: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for (i, c) in s.chars().enumerate() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ' ' if is_key || i == 0 => out.push_str("\\ "),
            '=' | ':' | '#' | '!' => { out.push('\\'); out.push(c); }
            ' '..='~' => out.push(c),
            // Old versions read the file as Latin-1, so every accent is written as \uXXXX, which all versions understand.
            _ => for unit in c.encode_utf16(&mut [0; 2]) { out.push_str(&format!("\\u{unit:04X}")); },
        }
    }
    out
}
fn is_comment(line: &str) -> bool { matches!(line.trim_start_matches(is_js_space).chars().next(), None | Some('#' | '!')) }
fn continues(line: &str) -> bool { line.bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 1 }
/// Key and value as written, still escaped.
fn split(line: &str) -> (&str, &str) {
    let text = line.trim_start_matches(is_js_space);
    let mut end = text.len();
    let mut chars = text.char_indices();
    while let Some((i, c)) = chars.next() {
        if c == '\\' {
            // The file ends with a lone `\`. With spaces before it, all is the value of an empty key, as always.
            // Without them the first version failed and then no server was shown: now it is part of the key.
            if chars.next().is_none() && text.len() < line.len() { return ("", text); }
        } else if c == '=' || c == ':' || is_js_space(c) { end = i; break; }
    }
    let (key, rest) = text.split_at(end);
    let rest = rest.trim_start_matches(is_js_space);
    (key, rest.strip_prefix(['=', ':']).map_or(rest, |v| v.trim_start_matches(is_js_space)))
}

impl Properties {
    pub fn parse(text: &str) -> Self {
        let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let mut src: Vec<&str> = text.strip_prefix('\u{FEFF}').unwrap_or(text).split('\n').collect();
        let last = src.len() - 1;
        for (i, l) in src.iter_mut().enumerate() { if i < last { *l = l.strip_suffix('\r').unwrap_or(l); } }
        if src.last() == Some(&"") { src.pop(); }
        let mut lines = Vec::with_capacity(src.len());
        let mut rest = src.into_iter().peekable();
        while let Some(first) = rest.next() {
            let mut raw = first.to_owned();
            if is_comment(first) { lines.push(Line { raw, entry: None }); continue; }
            let mut logical = raw.clone();
            while continues(&logical) {
                let Some(next) = rest.next() else { break };
                raw.push_str(eol);
                raw.push_str(next);
                logical.pop();
                logical.push_str(next.trim_start_matches(is_js_space));
            }
            let (key, value) = split(&logical);
            lines.push(Line { raw, entry: Some((unescape(key), unescape(value))) });
        }
        Self { lines, eol }
    }
    pub fn get(&self, key: &str) -> Option<&str> {
        self.lines.iter().rev().find_map(|l| l.entry.as_ref().filter(|(k, _)| k == key).map(|(_, v)| v.as_str()))
    }
    /// Changes the last line with this key, or adds one at the end.
    pub fn set(&mut self, key: &str, value: &str) {
        let line = Line { raw: format!("{}={}", escape(key, true), escape(value, false)), entry: Some((key.into(), value.into())) };
        match self.lines.iter_mut().rev().find(|l| l.entry.as_ref().is_some_and(|(k, _)| k == key)) {
            None => self.lines.push(line),
            Some(old) => if old.entry != line.entry { *old = line; },
        }
    }
    pub fn delete(&mut self, key: &str) { self.lines.retain(|l| l.entry.as_ref().is_none_or(|(k, _)| k != key)); }
    /// Each key once, in the order in which they first appear.
    pub fn keys(&self) -> Vec<String> { self.to_object().into_iter().map(|(k, _)| k).collect() }
    pub fn to_object(&self) -> Map<String, Value> {
        let mut out = Map::new();
        for (k, v) in self.lines.iter().filter_map(|l| l.entry.as_ref()) { out.insert(k.clone(), v.as_str().into()); }
        out
    }
}
impl std::fmt::Display for Properties {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, l) in self.lines.iter().enumerate() { if i > 0 { f.write_str(self.eol)?; } f.write_str(&l.raw)?; }
        f.write_str(self.eol)
    }
}
