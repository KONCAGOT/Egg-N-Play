//! Tells when there is a newer version on GitHub. It only tells: nothing is downloaded or installed.
//! The address is `repository` in the main Cargo.toml. While it is empty, all of this is off.
use crate::app::VERSION;

type Version = (u32, u32, u32);
/// "v1.2.0" or "1.2". Trial versions, such as "1.2.0-beta", are nobody's update.
fn parse(tag: &str) -> Option<Version> {
    let mut parts = tag.trim().trim_start_matches(['v', 'V']).split('.').map(|p| p.parse::<u32>().ok().filter(|_| p.len() < 6 && p.bytes().all(|b| b.is_ascii_digit())));
    let v = (parts.next()??, parts.next()??, parts.next().unwrap_or(Some(0))?);
    parts.next().is_none().then_some(v)
}
/// The number to show, if the tag is newer than this program. It is written again from its digits, because the tag comes from outside.
pub fn newer(tag: &str) -> Option<String> { newer_than(tag, VERSION) }
fn newer_than(tag: &str, mine: &str) -> Option<String> { let (t, m) = (parse(tag)?, parse(mine)?); (t > m).then(|| format!("{}.{}.{}", t.0, t.1, t.2)) }

fn slug(address: &str) -> Option<&str> {
    let s = address.strip_prefix("https://github.com/")?.trim_end_matches('/').trim_end_matches(".git");
    let (owner, name) = s.split_once('/')?;
    let plain = |x: &str| !x.is_empty() && !x.starts_with('.') && x.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    (plain(owner) && plain(name)).then_some(s)
}
/// "owner/name", or nothing when this copy does not know where it is published.
pub fn repository() -> Option<String> {
    #[cfg(feature = "test-hooks")]
    if let Ok(r) = std::env::var("EGG_REPO") { return slug(&r).map(Into::into); }
    slug(env!("CARGO_PKG_REPOSITORY")).map(Into::into)
}
pub fn question(repo: &str) -> String { format!("https://api.github.com/repos/{repo}/releases/latest") }
/// Built here, never taken from the answer.
pub fn page(repo: &str) -> String { format!("https://github.com/{repo}/releases/latest") }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions() {
        for (tag, want) in [("v1.2.0", Some("1.2.0")), ("1.10.0", Some("1.10.0")), ("V2.0", Some("2.0.0")), ("v1.1.1", Some("1.1.1")), ("v1.1.0", None), ("v1.0.9", None), ("v0.99.99", None), ("v1.2.0-beta", None), ("v1.2.0.1", None), ("", None), ("v", None), ("latest", None), ("v+4.0.0", None), ("v4..0", None), ("v999999999.0.0", None), ("<b>9.0.0</b>", None), ("v9.0.0\n& calc", None)] {
            assert_eq!(newer_than(tag, "1.1.0").as_deref(), want, "{tag}");
        }
        assert!(parse(VERSION).is_some());
    }
    #[test]
    fn addresses() {
        assert_eq!(slug("https://github.com/farmer/some-app"), Some("farmer/some-app")); assert_eq!(slug("https://github.com/farmer/some.app.git"), Some("farmer/some.app"));
        for bad in ["", "http://github.com/a/b", "https://github.com.evil.test/a/b", "https://github.com/a", "https://github.com/a/b/c", "https://github.com/a/b?x=1", "https://github.com/../b", "https://evil.test/a/b", "https://github.com/a/b c"] { assert_eq!(slug(bad), None, "{bad}"); }
    }
}
