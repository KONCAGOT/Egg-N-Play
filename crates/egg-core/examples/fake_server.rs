//! A tiny server that behaves like Minecraft for the manager's tests. It takes the place of Java, so it gets the same command line.
//!
//! It is tuned with JVM arguments: `-Dfake.late=<ms>` before it opens its port, `-Dfake.boot=<ms>` after, `-Dfake.nosave`, `-Dfake.stuck`, `-Dfake.slowstop=<ms>`, `-Dfake.tps=<answer>`, `-Dfake.args` to say its arguments, `-Dfake.rewrite` to be writing its settings when it says that it is ready.
use std::{collections::BTreeMap, fs, io::{BufRead, Write}, net::TcpListener, path::Path, process::exit, time::Duration};

const DEFAULTS: &[(&str, &str)] = &[
    ("allow-flight", "false"), ("difficulty", "easy"), ("gamemode", "survival"), ("hardcore", "false"), ("level-name", "world"), ("level-seed", ""), ("max-players", "20"), ("motd", "A Minecraft Server"),
    ("online-mode", "true"), ("server-ip", ""), ("server-port", "25565"), ("simulation-distance", "10"), ("spawn-protection", "16"), ("view-distance", "10"), ("white-list", "false"),
];
/// A server.jar that says "viejo" is one from before 1.7: no EULA question, another way of writing lines, and lists as text.
fn old() -> bool { fs::read_to_string("server.jar").is_ok_and(|t| t == "viejo") }
/// "medio" is one from 1.7.10 to 1.13: without the EULA it leaves an empty file. Seen in the real 1.7.10.
fn medium() -> bool { fs::read_to_string("server.jar").is_ok_and(|t| t == "medio") }
/// "pronto" is Forge for 1.12.2 and 1.13: it asks for the EULA before anything else, and leaves no settings at all.
fn early() -> bool { fs::read_to_string("server.jar").is_ok_and(|t| t == "pronto") }
fn say(s: &str) { if old() { println!("2013-09-19 10:00:00 [INFO] {s}"); } else { println!("[10:00:00] [Server thread/INFO]: {s}"); } let _ = std::io::stdout().flush(); }
fn fail(s: &str) -> ! { eprintln!("{s}"); exit(1) }
/// Known values plus the ones of the file. Like the game, it writes the file again from memory, but at once: the tests end it at any moment.
fn load() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = DEFAULTS.iter().map(|(a, b)| ((*a).into(), (*b).into())).collect();
    for l in fs::read_to_string("server.properties").unwrap_or_default().lines() {
        let Some((k, v)) = l.split_once('=').filter(|_| !l.starts_with('#')) else { continue };
        match out.iter_mut().find(|x| x.0 == k) { Some(x) => x.1 = v.into(), None => out.push((k.into(), v.into())) }
    }
    out
}
fn save(p: &[(String, String)]) { let _ = fs::write("server.properties.new", format!("#Minecraft server properties\n{}", p.iter().map(|(k, v)| format!("{k}={v}\n")).collect::<String>())); let _ = fs::rename("server.properties.new", "server.properties"); }
fn copy(from: &Path, to: &Path) {
    let _ = fs::create_dir_all(to);
    for e in fs::read_dir(from).into_iter().flatten().flatten() { let t = to.join(e.file_name()); if e.path().is_dir() { copy(&e.path(), &t); } else { let _ = fs::copy(e.path(), t); } }
}
/// Names of a list file, without a JSON library.
fn edit(file: &str, name: &str, add: bool) {
    let old = fs::read_to_string(file).unwrap_or_default();
    let mut names: BTreeMap<String, ()> = old.split("\"name\":\"").skip(1).chain(old.split("\"name\": \"").skip(1)).filter_map(|x| x.split('"').next()).map(|n| (n.into(), ())).collect();
    if add { names.insert(name.into(), ()); } else { names.remove(name); }
    let _ = fs::write(file, format!("[{}]", names.keys().map(|n| format!("{{\"uuid\":\"fake-{n}\",\"name\":\"{n}\"}}")).collect::<Vec<_>>().join(",")));
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x == a);
    let option = |k: &str| args.iter().find_map(|a| a.strip_prefix(&format!("-Dfake.{k}")).map(|v| v.trim_start_matches('=').to_owned()));
    let wait = |k: &str| std::thread::sleep(Duration::from_millis(option(k).and_then(|v| v.parse().ok()).unwrap_or(0)));
    if let Some(bad) = args.iter().find(|a| a.contains("NoExisteEsto")) { fail(&format!("Unrecognized VM option '{}'\nError: Could not create the Java Virtual Machine.", bad.trim_start_matches("-XX:+"))); }
    if has("--installServer") {
        let Some(from) = std::env::var_os("EGG_FAKE_FORGE") else { fail("no EGG_FAKE_FORGE") };
        copy(Path::new(&from), Path::new("."));
        return;
    }
    if option("sleepy").is_some() || Path::new("dormilon").exists() { std::thread::sleep(Duration::from_secs(60)); }
    let mut p = load();
    let _ = fs::create_dir_all("logs");
    let _ = fs::write("logs/latest.log", "log");
    if has("--initSettings") { save(&p); return; }
    let agreed = fs::read_to_string("eula.txt").is_ok_and(|t| t.lines().any(|l| l.trim() == "eula=true"));
    if early() && !agreed { fail("You need to agree to the EULA in order to run the server. Go to eula.txt for more info."); }
    if old() { for f in ["ops.txt", "white-list.txt", "banned-players.txt"] { if !Path::new(f).exists() { let _ = fs::write(f, ""); } } } else if !agreed { if medium() { let _ = fs::write("server.properties", "#Minecraft server properties\n#Mon Dec 28 13:02:01 CST 2026\n"); } else if !Path::new("terco").exists() { save(&p); } say("You need to agree to the EULA in order to run the server. Go to eula.txt for more info."); return; }
    let get = |p: &[(String, String)], k: &str| p.iter().find(|x| x.0 == k).map_or(String::new(), |x| x.1.clone());
    save(&p);
    say("Starting minecraft server version 26.3");
    if option("args").is_some() { say(&format!("args {}", args.join(" "))); }
    wait("late");
    let ip = get(&p, "server-ip");
    let Ok(_door) = TcpListener::bind((if ip.is_empty() { "0.0.0.0" } else { &ip }, get(&p, "server-port").parse().unwrap_or(0))) else { fail("**** FAILED TO BIND TO PORT!\njava.net.BindException: Address already in use") };
    wait("boot");
    let world = get(&p, "level-name");
    let _ = fs::create_dir_all(format!("{world}/data"));
    if !Path::new(&world).join("level.dat").exists() { let _ = fs::write(format!("{world}/level.dat"), format!("seed {}", get(&p, "level-seed"))); }
    let _ = fs::write(format!("{world}/session.lock"), "x");
    // Seen in the real 1.7.10: at this moment the file is empty, and then half written.
    if option("rewrite").is_some() {
        let whole = fs::read_to_string("server.properties").unwrap_or_default();
        let _ = fs::write("server.properties", "");
        std::thread::spawn(move || { for n in [whole.len() / 3, whole.len()] { std::thread::sleep(Duration::from_millis(400)); let _ = fs::write("server.properties", &whole[..n]); } });
    }
    if old() { say("Done (4211862000ns)! For help, type \"help\" or \"?\""); } else { say("Done (0.1s)! For help, type \"help\""); }
    let (mut paused, mut lines, mut asked) = (false, vec![], 0);
    let world_file = format!("{world}/data/blocks.txt");
    for c in std::io::stdin().lock().lines().map_while(Result::ok) {
        match c.split(' ').collect::<Vec<_>>()[..] {
            ["save-off"] => { paused = true; say("Automatic saving is now disabled"); }
            ["save-on"] => { paused = false; say("Automatic saving is now enabled"); }
            // Like the old ones, it says that it has ended while another thread is still writing.
            ["save-all"] if old() => {
                say("Forcing save..");
                let (_, region) = (fs::write(&world_file, lines.join("\n")), format!("{world}/region"));
                std::thread::spawn(move || {
                    let _ = fs::create_dir_all(&region);
                    for i in 1..=25u8 { std::thread::sleep(Duration::from_millis(100)); let _ = fs::write(format!("{region}/r.0.0.mca"), [i; 9000]); }
                });
                say("Save complete.");
            }
            ["login", n] => say(&format!("{n} [/127.0.0.1:50001] logged in with entity id 7 at ([world] 1.5, 64.0, 2.5)")),
            ["logout", n] => say(&format!("{n} lost connection: disconnect.quitting")),
            ["save-all", "flush"] => if option("nosave").is_none() { let _ = fs::write(&world_file, lines.join("\n")); say("Saved the game"); },
            ["build", what] => { lines.push(what.to_owned()); if !paused { let _ = fs::write(&world_file, lines.join("\n")); } }
            ["op", n] => { edit("ops.json", n, true); say(&format!("Made {n} a server operator")); }
            ["deop", n] => { edit("ops.json", n, false); say(&format!("Made {n} no longer a server operator")); }
            ["whitelist", "add", n] => { edit("whitelist.json", n, true); say(&format!("Added {n} to the whitelist")); }
            ["ban", _] => say("That player does not exist"),
            ["join", n] => say(&format!("{n} joined the game")),
            ["leave", n] => say(&format!("{n} left the game")),
            ["kick", n] => say(&format!("{n} left the game")),
            ["tps"] | ["forge", "tps"] => { asked += 1; let _ = fs::write("preguntas-tps", asked.to_string()); if let Some(t) = option("tps") { say(&if t.is_empty() { "Unknown or incomplete command, see below for error".into() } else { t.replace('_', " ") }); } }
            ["crash"] => {
                let _ = fs::create_dir_all("crash-reports");
                let _ = fs::write("crash-reports/crash-1.txt", "java.lang.OutOfMemoryError: Java heap space\n");
                eprintln!("java.lang.OutOfMemoryError: Java heap space");
                exit(3)
            }
            ["stop"] => {
                say("Stopping server");
                if option("stuck").is_some() { continue; }
                wait("slowstop");
                let _ = fs::write(&world_file, lines.join("\n"));
                if let Some(x) = p.iter_mut().find(|x| x.0 == "motd") { x.1 = x.1.trim().into(); }
                save(&p);
                return;
            }
            _ => say(&format!("cmd:{c}")),
        }
    }
}
