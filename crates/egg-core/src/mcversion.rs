//! Minecraft and loader versions.
use crate::jsstr::{js_parse_int, locale_compare, Lang};
use std::cmp::Ordering;

/// 1.7.10 < 1.21.11 < 26.1 < 26.4.1, and betas come before releases.
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let split = |v: &str| {
        let mut parts = v.split(['-', '+']);
        let nums: Vec<f64> = parts.next().unwrap_or("").split('.').map(js_parse_int).map(|n| if n.is_nan() { 0.0 } else { n }).collect();
        (nums, parts.collect::<Vec<_>>().join("-"))
    };
    let ((x, x_pre), (y, y_pre)) = (split(a), split(b));
    for i in 0..x.len().max(y.len()) {
        let at = |v: &[f64]| v.get(i).copied().unwrap_or(0.0);
        match at(&x).partial_cmp(&at(&y)) { Some(Ordering::Equal) | None => {} Some(o) => return o }
    }
    match (x_pre.is_empty(), y_pre.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        _ => locale_compare(&x_pre, &y_pre, Lang::En, true),
    }
}
fn all_digits(s: &str) -> bool { !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) }
pub fn is_release(v: &str) -> bool { v.contains('.') && v.split('.').all(all_digits) }
pub fn at_least(v: &str, min: &str) -> bool { !is_release(v) || compare_versions(v, min).is_ge() }

/// The release that each weekly test version was leading to, by year and week of the first one.
const WEEKS: [(u32, &str); 16] = [(1215, "1.3"), (1232, "1.4"), (1301, "1.5"), (1316, "1.6"), (1336, "1.7"), (1402, "1.8"), (1531, "1.9"), (1620, "1.10"), (1632, "1.11"), (1706, "1.12"), (1743, "1.13"), (1843, "1.14"), (1934, "1.15"), (2006, "1.16"), (2045, "1.17"), (2137, "1.18")];
fn weekly(v: &str) -> Option<u32> {
    let (year, rest) = v.split_once('w')?;
    let week = rest.get(..2)?;
    (year.len() == 2 && all_digits(year) && all_digits(week)).then(|| format!("{year}{week}").parse().ok())?
}
/// Also understands test versions such as 13w41a or 1.7.6-pre1. A name that says nothing counts as new.
pub fn before(v: &str, min: &str) -> bool {
    if let Some(w) = weekly(v) { return WEEKS.iter().rev().find(|x| w >= x.0).map_or(w < 1215, |x| w < 2211 && compare_versions(x.1, min).is_lt()); }
    v.contains('.') && v.starts_with(|c: char| c.is_ascii_digit()) && compare_versions(v, min).is_lt()
}

/// Used only when Mojang's data for a version does not say which Java it needs.
pub fn fallback_java(mc: &str) -> u32 {
    if !is_release(mc) { return 25; }
    [("26.1", 25), ("1.20.5", 21), ("1.17", 17)].iter().find(|(v, _)| compare_versions(mc, v).is_ge()).map_or(8, |(_, java)| *java)
}

/// NeoForge 20.2.x is Minecraft 1.20.2, 21.1.x is 1.21.1, and since 26.1 the first three numbers are the game version.
pub fn neoforge_to_mc(v: &str) -> Option<String> {
    if v.contains("snapshot") || v.contains("craftmine") || v.contains('+') { return None; }
    let (mut nums, mut rest) = (Vec::new(), v);
    while nums.len() < 4 {
        let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        if end == 0 { break; }
        let (n, tail) = rest.split_at(end);
        nums.push(n);
        match tail.strip_prefix('.') { Some(t) => rest = t, None => break }
    }
    let (&[a, b, c], fourth) = (nums.first_chunk::<3>()?, nums.get(3)) ;
    if a == "0" { return None; }
    if js_parse_int(a) >= 26.0 { fourth?; return Some(if c == "0" { format!("{a}.{b}") } else { format!("{a}.{b}.{c}") }); }
    Some(if b == "0" { format!("1.{a}") } else { format!("1.{a}.{b}") })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_test_versions() {
        for (v, min) in [("1.2.5", "1.7"), ("1.6.4", "1.7"), ("13w16a", "1.7"), ("12w15a", "1.7.6"), ("1.7.6-pre1", "1.7.6"), ("1.7.5", "1.7.6"), ("13w41a", "1.12"), ("20w51a", "1.18.1"), ("21w44a", "1.18.1"), ("1.18.1-pre1", "1.18.1"), ("1.14 Pre-Release 1", "1.17")] { assert!(before(v, min), "{v} < {min}"); }
        for (v, min) in [("1.7.10", "1.7"), ("1.7", "1.7"), ("13w41a", "1.7"), ("1.7.6", "1.7.6"), ("1.18.1", "1.18.1"), ("22w11a", "1.18.1"), ("25w14craftmine", "1.18.1"), ("26.3", "1.18.1"), ("26.5-snapshot-1", "1.18.1"), ("algo", "1.7"), ("", "1.7"), ("xxwyy", "1.7"), ("1ñw22", "1.7")] { assert!(!before(v, min), "{v} >= {min}"); }
    }
}
