//! Log4Shell (CVE-2021-44228): in servers from 1.7 to 1.18, whoever could write in the chat could run programs in this PC.
//! Those servers always start with these arguments, and with our own logging file unless their maker already closed it.
use crate::{error::Result, fsutil::atomic_write, mcversion::{before, compare_versions}, types::ServerType};
use std::path::Path;

pub const FILE: &str = "egg-n-play-log.xml";
const TEXT: &str = include_str!("../assets/safe-log.xml");

pub fn affected(mc: &str) -> bool { !before(mc, "1.7") && before(mc, "1.18.1") }

/// True when the maker of this build already closed it. Otherwise only this app does, and the person is told.
/// From the notices of Forge, Fabric and Paper of December 2021.
pub fn fixed_by_its_maker(kind: ServerType, mc: &str, build: &str) -> bool {
    let from = |table: &[(&str, &str)]| table.iter().any(|(v, first)| *v == mc && compare_versions(build, first).is_ge());
    !affected(mc) || (kind == ServerType::Vanilla || build != mc) && match kind {
        // Mojang asks for a logging file, and that is what this app gives it.
        ServerType::Vanilla | ServerType::Neoforge => true,
        ServerType::Forge => from(&[("1.12.2", "14.23.5.2857"), ("1.13.2", "25.0.222"), ("1.14.4", "28.2.25"), ("1.15.2", "31.2.56"), ("1.16.5", "36.2.20"), ("1.17.1", "37.1.1"), ("1.18", "38.0.17")]),
        ServerType::Fabric => compare_versions(build, FABRIC_FIXED).is_ge(),
        ServerType::Paper => from(&[("1.12.2", "1619"), ("1.13.2", "656"), ("1.14.4", "244"), ("1.15.2", "392"), ("1.16.5", "792"), ("1.18", "64")]),
        ServerType::Purpur => false,
    }
}
/// The first Fabric Loader with the fix. It works with every version of the game, so older ones are not offered.
pub const FABRIC_FIXED: &str = "0.12.12";

fn needs_file(kind: ServerType, mc: &str, build: &str) -> bool { affected(mc) && (kind == ServerType::Vanilla || !fixed_by_its_maker(kind, mc, build)) }
/// They go after the arguments of the person, because in Java the last one wins.
pub fn arguments(kind: ServerType, mc: &str, build: &str) -> Vec<String> {
    if !affected(mc) { return vec![]; }
    let mut out = vec!["-Dlog4j2.formatMsgNoLookups=true".into()];
    // The same setting has two names, and the newer one would win.
    if needs_file(kind, mc, build) { out.extend(["log4j", "log4j2"].map(|p| format!("-D{p}.configurationFile={FILE}"))); }
    // Second wall: even if a text were looked up, Java does not build anything that comes from outside.
    out.extend(["com.sun.jndi.ldap.object.trustURLCodebase=false", "com.sun.jndi.rmi.object.trustURLCodebase=false", "com.sun.jndi.cosnaming.object.trustURLCodebase=false", "com.sun.jndi.ldap.object.trustSerialData=false", "jdk.jndi.object.factoriesFilter=!*"].map(|p| format!("-D{p}")));
    out
}
/// Written before every start, so nobody can leave another one with the same name.
pub async fn put_file(dir: &Path, kind: ServerType, mc: &str, build: &str) -> Result<()> { if needs_file(kind, mc, build) { atomic_write(&dir.join(FILE), TEXT).await } else { Ok(()) } }

#[cfg(test)]
mod tests {
    use super::*;
    use ServerType::{Fabric, Forge, Neoforge, Paper, Purpur, Vanilla};
    #[test]
    fn which_versions() {
        for (v, want) in [("1.2.5", false), ("1.6.4", false), ("1.7", true), ("1.7.2", true), ("13w41a", true), ("1.12.2", true), ("1.16.5", true), ("1.17.1", true), ("1.18", true), ("1.18.1", false), ("1.20.1", false), ("26.3", false)] { assert_eq!((affected(v), arguments(Vanilla, v, v).is_empty()), (want, !want), "{v}"); }
        for (k, v, b, want) in [(Forge, "1.7.10", "10.13.4.1614", false), (Forge, "1.12.2", "14.23.5.2855", false), (Forge, "1.12.2", "14.23.5.2860", true), (Forge, "1.16.5", "36.2.19", false), (Forge, "1.16.5", "36.2.42", true), (Forge, "1.16.4", "35.1.37", false), (Forge, "1.20.1", "47.4.10", true), (Fabric, "1.16.5", "0.12.11", false), (Fabric, "1.16.5", "0.16.10", true), (Paper, "1.8.8", "445", false), (Paper, "1.16.5", "794", true), (Paper, "1.16.5", "9", false), (Purpur, "1.16.5", "1171", false), (Purpur, "26.3", "1", true), (Fabric, "1.16.5", "1.16.5", false), (Forge, "26.3", "26.3", true), (Neoforge, "26.3", "1", true), (Vanilla, "1.12.2", "1.12.2", true)] { assert_eq!(fixed_by_its_maker(k, v, b), want, "{v} {b}"); }
        let file = |k, v, b| arguments(k, v, b).iter().filter(|a| a.ends_with(FILE)).count();
        assert_eq!([file(Vanilla, "1.16.5", "1.16.5"), file(Forge, "1.7.10", "10.13.4.1614"), file(Forge, "1.12.2", "14.23.5.2860"), file(Forge, "1.20.1", "47.4.10")], [2, 2, 0, 0]);
    }
    /// The file refuses every message with `${`, writes the rest, and never looks anything up.
    #[test]
    fn the_file() {
        assert!(TEXT.contains(r#"<RegexFilter regex="(?s).*\$\{.*" onMatch="DENY" onMismatch="NEUTRAL"/>"#) && TEXT.matches("%msg{nolookups}%n").count() == 2 && TEXT.matches("%msg").count() == 2 && !TEXT.contains("${"));
    }
}
