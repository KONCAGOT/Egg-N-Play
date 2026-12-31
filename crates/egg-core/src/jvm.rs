//! Java command line.
use crate::{error::{AppError, Result}, jsstr::is_js_space, types::LaunchSpec};

/// Splits a command line and respects double quotes.
pub fn split_args(s: &str) -> Vec<String> {
    let (mut out, mut cur, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
    for c in s.chars() {
        if c == '"' { quoted = !quoted; any = true; } else if is_js_space(c) && !quoted {
            if any || !cur.is_empty() { out.push(std::mem::take(&mut cur)); }
            any = false;
        } else { cur.push(c); }
    }
    if any || !cur.is_empty() { out.push(cur); }
    out
}
pub fn validate_jvm_args(s: &str) -> Result<()> {
    for a in split_args(s) {
        let low = a.to_ascii_lowercase();
        if low.starts_with("-xms") || low.starts_with("-xmx") { return Err(AppError::new("jvmRam").with("arg", a)); }
        if !a.starts_with('-') || ["-jar", "-cp", "-classpath"].contains(&low.as_str()) { return Err(AppError::new("jvmBad").with("arg", a)); }
    }
    Ok(())
}
/// The well-known preset by Aikar, with his larger regions for 12 GB or more.
pub fn aikar_flags(ram_max_mb: f64) -> Vec<String> {
    let [new, max_new, region, reserve, occupancy] = if ram_max_mb >= 12.0 * 1024.0 { [40, 50, 16, 15, 20] } else { [30, 40, 8, 20, 15] };
    let own = [format!("-XX:G1NewSizePercent={new}"), format!("-XX:G1MaxNewSizePercent={max_new}"), format!("-XX:G1HeapRegionSize={region}M"), format!("-XX:G1ReservePercent={reserve}")];
    let first = ["-XX:+UseG1GC", "-XX:+ParallelRefProcEnabled", "-XX:MaxGCPauseMillis=200", "-XX:+UnlockExperimentalVMOptions", "-XX:+DisableExplicitGC", "-XX:+AlwaysPreTouch"];
    let last = ["-XX:G1MixedGCLiveThresholdPercent=90", "-XX:G1RSetUpdatingPauseTimePercent=5", "-XX:SurvivorRatio=32", "-XX:+PerfDisableSharedMem", "-XX:MaxTenuringThreshold=1", "-Dusing.aikars.flags=https://mcflags.emc.gs", "-Daikars.new.flags=true"];
    first.map(String::from).into_iter().chain(own)
        .chain(["-XX:G1HeapWastePercent=5".into(), "-XX:G1MixedGCCountTarget=4".into(), format!("-XX:InitiatingHeapOccupancyPercent={occupancy}")])
        .chain(last.map(String::from)).collect()
}
/// What goes after the Java program. RAM in MB. In Java the last one wins, so nothing that the person writes turns off what is in `guard`.
pub fn build_args(ram_min: f64, ram_max: f64, aikar: bool, jvm_args: &str, guard: Vec<String>, launch: &LaunchSpec) -> Vec<String> {
    let mut out = vec![format!("-Xms{ram_min}M"), format!("-Xmx{ram_max}M")];
    out.extend(["-Dfile.encoding=UTF-8", "-Dstdout.encoding=UTF-8", "-Dstderr.encoding=UTF-8"].map(String::from));
    if aikar { out.extend(aikar_flags(ram_max)); }
    out.extend(split_args(jvm_args));
    out.extend(guard);
    match launch { LaunchSpec::Args { file } => out.push(format!("@{file}")), LaunchSpec::Jar { file } => out.extend(["-jar".into(), file.clone()]) }
    out.push("nogui".into());
    out
}
