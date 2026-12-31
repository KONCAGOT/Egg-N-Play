//! Java arguments that come with a server made by somebody else. The usual ones, for memory and speed, are kept.
//! Any other can load a program, open a remote control or turn off a protection, so the person decides.

/// Tuning that nobody can misuse: sizes, numbers and switches.
fn is_tuning(option: &str) -> bool {
    if let Some(name) = option.strip_prefix(['+', '-']) { return !["EnableJVMCI", "UseJVMCICompiler", "UnlockDiagnosticVMOptions"].contains(&name) && name.bytes().all(|b| b.is_ascii_alphanumeric()); }
    option.split_once('=').is_some_and(|(k, v)| k.bytes().all(|b| b.is_ascii_alphanumeric()) && !v.is_empty() && v.trim_end_matches(['k', 'K', 'm', 'M', 'g', 'G', '%']).bytes().all(|b| b.is_ascii_digit() || b == b'.'))
}
const PROPERTIES: [&str; 17] = ["using.aikars.flags=", "aikars.new.flags=", "file.encoding=", "stdout.encoding=", "stderr.encoding=", "sun.stdout.encoding=", "sun.stderr.encoding=", "user.language=", "user.country=", "user.timezone=", "java.awt.headless=", "java.net.preferIPv4Stack=", "java.net.preferIPv6Addresses=", "terminal.", "com.mojang.eula.agree=", "log4j2.formatMsgNoLookups=true", "fml."];
pub fn is_usual(arg: &str) -> bool {
    if let Some(o) = arg.strip_prefix("-XX:") { return is_tuning(o); }
    if let Some(p) = arg.strip_prefix("-D") { return PROPERTIES.iter().any(|k| p.starts_with(k)); }
    if ["-server", "--add-modules=jdk.incubator.vector", "--enable-native-access=ALL-UNNAMED"].contains(&arg) { return true; }
    ["-Xms", "-Xmx", "-Xmn", "-Xss"].iter().any(|k| arg.strip_prefix(k).is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()) && n.bytes().all(|b| b.is_ascii_alphanumeric())))
}
/// The file that starts Forge has many arguments of its own. In it only what it never brings is looked for.
fn is_intruder(token: &str) -> bool {
    let t = token.trim_matches(['"', '\'']);
    t.starts_with('@') || ["-javaagent", "-agentlib", "-agentpath", "-Xrun", "-Xbootclasspath", "-Xdebug", "--patch-module", "-XX:", "-Dcom.sun.", "-Djdk.", "-Dlog4j", "-Djava.system.", "-Djava.security.", "-Djava.rmi.", "-Djava.naming."].iter().any(|k| t.starts_with(k)) && !t.strip_prefix("-XX:").is_some_and(is_tuning)
}
pub fn intruders(file: &str) -> Vec<String> { file.split_whitespace().filter(|t| is_intruder(t)).map(String::from).collect() }
pub fn without_intruders(file: &str) -> String { file.split_inclusive('\n').map(|l| { let end = &l[l.trim_end_matches(['\r', '\n']).len()..]; if intruders(l).is_empty() { l.to_owned() } else { l.split_whitespace().filter(|t| !is_intruder(t)).collect::<Vec<_>>().join(" ") + end } }).collect() }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_usual_ones_and_the_rest() {
        for a in crate::jvm::aikar_flags(8192.0) { assert!(is_usual(&a), "{a}"); }
        for a in ["-Xmx4G", "-Xss2m", "-XX:MaxRAMPercentage=75.0", "-XX:MaxDirectMemorySize=512M", "-Dfml.readTimeout=180", "-Dfile.encoding=UTF-8", "--add-modules=jdk.incubator.vector"] { assert!(is_usual(a), "{a}"); }
        for a in ["-javaagent:x.jar", "-agentlib:jdwp=transport=dt_socket,server=y,address=*:5005", "-agentpath:x.dll", "-Xbootclasspath/a:x.jar", "-Xrunjdwp", "-XX:OnOutOfMemoryError=calc", "-XX:OnError=calc", "-XX:Flags=x", "-XX:VMOptionsFile=x", "-XX:+EnableJVMCI", "-XX:HeapDumpPath=C:\\x", "-Dcom.sun.management.jmxremote.port=9999", "-Dlog4j2.formatMsgNoLookups=false", "-Dlog4j.configurationFile=http://x", "-Djava.system.class.loader=X", "-Dhttps.proxyHost=x", "--patch-module", "--add-opens=java.base/java.lang=ALL-UNNAMED", "-Xmxx;calc", "-cp", "@otro.txt", ""] { assert!(!is_usual(a), "{a}"); }
    }
    #[test]
    fn the_file_that_starts_forge() {
        let good = "-p libraries/a.jar;libraries/b.jar\r\n--add-modules ALL-MODULE-PATH\r\n--add-opens java.base/java.util.jar=cpw.mods.securejarhandler\r\n-Djava.net.preferIPv6Addresses=system\r\n-DignoreList=a,b\r\n-DlibraryDirectory=libraries\r\ncpw.mods.bootstraplauncher.BootstrapLauncher\r\n--launchTarget forgeserver\r\n";
        assert!(intruders(good).is_empty()); assert_eq!(without_intruders(good), good);
        let bad = format!("-javaagent:x.jar\r\n-XX:OnError=calc -DignoreList=a,b\r\n{good}");
        assert_eq!(intruders(&bad), ["-javaagent:x.jar", "-XX:OnError=calc"]);
        assert_eq!(without_intruders(&bad), format!("\r\n-DignoreList=a,b\r\n{good}"));
    }
}
