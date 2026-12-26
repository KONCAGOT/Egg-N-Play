//! One Minecraft server process. It knows nothing about any other server.
//!
//! Everything that JavaScript did in one uninterrupted step happens here under one lock, so state, players, lines and
//! events always agree. Events wait in a queue that the manager reads in order.
use crate::diagnose::JsRe;
use crate::error::{AppError, Result};
use crate::jsstr::{is_js_space, js_parse_float, js_trim};
use crate::native::{now_ms, Job};
use crate::types::{ConsoleLine, Level, ServerState, ServerType};
use std::{
    borrow::Cow, collections::VecDeque, future::Future, io, path::{Path, PathBuf}, process::Stdio,
    sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError}, time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt}, process::{ChildStdin, Command}, runtime::Handle,
    sync::{mpsc, oneshot, Notify}, time::{sleep_until, timeout_at, Instant},
};

const MAX_LINES: usize = 4000;
const BATCH: Duration = Duration::from_millis(80);
/// How much of the console the diagnosis reads.
const DIAGNOSED_LINES: usize = 1500;

static READY: LazyLock<JsRe> = LazyLock::new(|| JsRe::new(r"(?:^|[^\w])Done \([\d.,]+\s?n?s\)!"));
static CHAT: LazyLock<JsRe> = LazyLock::new(|| JsRe::new(r"<[^>]+>"));
static JOINED: LazyLock<JsRe> = LazyLock::new(|| JsRe::new(r"(?:\]:?|INFO\]:?)\s(?:System chat: )?([.*\w]{1,32})(?: \(formerly known as [^)]+\))? joined the game\s*$"));
static LEFT: LazyLock<JsRe> = LazyLock::new(|| JsRe::new(r"(?:\]:?|INFO\]:?)\s(?:System chat: )?([.*\w]{1,32}) left the game\s*$"));
/// Before 1.7 the lines about joining and leaving had colors or were not written at all, but these always were.
static CAME: LazyLock<JsRe> = LazyLock::new(|| JsRe::new(r"INFO\]:?\s(\w{1,16}) ?\[/[^\]]*\] logged in with entity id"));
static WENT: LazyLock<JsRe> = LazyLock::new(|| JsRe::new(r"INFO\]:?\s(\w{1,16}) lost connection:"));
static ANSI: LazyLock<JsRe> = LazyLock::new(|| JsRe::new("\u{1b}\\[[0-9;?]*[A-Za-z]|\u{1b}[=>]"));
static TAG: LazyLock<JsRe> = LazyLock::new(|| JsRe::new(r"[/ [](INFO|WARN|WARNING|ERROR|FATAL|SEVERE|DEBUG)\]"));
static TPS_NOISE: LazyLock<JsRe> = LazyLock::new(|| JsRe::new(r"TPS|Mean tick time|Unknown (?:or incomplete )?command|<--\[HERE\]|^\s*$"));
static TPS_FORGE: LazyLock<JsRe> = LazyLock::new(|| JsRe::new(r"Overall\s*:.*?(?:Mean TPS:\s*([\d.,]+)|([\d.,]+)\s*TPS)"));
static TPS_PAPER: LazyLock<JsRe> = LazyLock::new(|| JsRe::new(r"TPS from last 1m, 5m, 15m:\s*\*?(\d+(?:[.,]\d+)?)"));

/// What to run. The environment is this app's own, unchanged.
#[derive(Debug, Clone)]
pub struct StartOptions { pub java: PathBuf, pub args: Vec<String>, pub cwd: PathBuf }

#[derive(Debug, Clone, PartialEq)]
pub struct ExitInfo {
    /// Which start this belongs to (see `ServerProcess::run`): the server may already run again when the event is read.
    pub run: u64,
    pub started_at: u64,
    pub code: Option<i64>,
    pub expected: bool,
    pub was_ready: bool,
    pub forced: bool,
    /// The end of the console, for the diagnosis. Empty when the exit was expected.
    pub last_lines: String,
}
#[derive(Debug, Clone)]
pub enum ProcEvent {
    State(ServerState),
    /// Everybody online, in order of arrival.
    Players(Vec<String>),
    Lines(Vec<ConsoleLine>),
    /// Always after the last `Lines` and `State` of its run.
    Exit(ExitInfo),
}

#[derive(Default)]
struct Queue { items: Mutex<(VecDeque<ProcEvent>, bool)>, ready: Notify }
impl Queue {
    /// Joins what nobody has read yet, so a slow reader costs no memory. The page keeps 4000 lines, so it misses nothing.
    fn push(&self, e: ProcEvent) {
        let mut g = lock(&self.items);
        let q = &mut g.0;
        match (q.back_mut(), e) {
            (Some(ProcEvent::Players(old)), ProcEvent::Players(new)) => *old = new,
            (Some(ProcEvent::Lines(old)), ProcEvent::Lines(new)) => old.extend(new),
            (_, e) => q.push_back(e),
        }
        let mut room = MAX_LINES;
        for e in q.iter_mut().rev() {
            if let ProcEvent::Lines(l) = e { l.drain(..l.len().saturating_sub(room)); room = room.saturating_sub(l.len()); }
        }
        q.retain(|e| !matches!(e, ProcEvent::Lines(l) if l.is_empty()));
        drop(g);
        self.ready.notify_one();
    }
}
/// Reads the events of one server, in order. Only one reader makes sense.
pub struct ProcEvents(Arc<Queue>);
impl ProcEvents {
    /// `None` when the `ServerProcess` is gone and everything has been read.
    pub async fn next(&mut self) -> Option<ProcEvent> {
        loop {
            {
                let mut g = lock(&self.0.items);
                if let Some(e) = g.0.pop_front() { return Some(e); }
                if g.1 { return None; }
            }
            self.0.ready.notified().await;
        }
    }
}

struct Running { pid: u32, stdin: mpsc::UnboundedSender<String>, kill: Arc<Notify> }
/// Looks at each line and says whether to hide it from the console.
struct Watcher { id: u64, until: Instant, ends_with_server: bool, see: Box<dyn FnMut(&str) -> bool + Send> }
struct Inner {
    state: ServerState, started_at: u64, run: u64, players: Vec<String>, lines: VecDeque<ConsoleLine>, child: Option<Running>,
    n: u64, last_level: Level, watchers: Vec<Watcher>, next_watcher: u64,
    /// Lines not sent yet, and a number that changes with each delivery so an old timer does nothing.
    batch: VecDeque<ConsoleLine>, batch_no: u64,
    ready: bool, forced: bool, exit_waiters: Vec<oneshot::Sender<()>>, rt: Option<Handle>,
}
struct Shared { inner: Mutex<Inner>, queue: Arc<Queue> }
impl Drop for Shared { fn drop(&mut self) { lock(&self.queue.items).1 = true; self.queue.ready.notify_one(); } }

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(PoisonError::into_inner) }

/// A handle to one server. Clones are the same server.
#[derive(Clone)]
pub struct ServerProcess(Arc<Shared>);

impl ServerProcess {
    pub fn new() -> (Self, ProcEvents) {
        let queue = Arc::new(Queue::default());
        let inner = Inner {
            state: ServerState::Stopped, started_at: 0, run: 0, players: vec![], lines: VecDeque::new(), child: None, n: 0, last_level: Level::Info, watchers: vec![], next_watcher: 0,
            batch: VecDeque::new(), batch_no: 0, ready: false, forced: false, exit_waiters: vec![], rt: None,
        };
        (Self(Arc::new(Shared { inner: Mutex::new(inner), queue: queue.clone() })), ProcEvents(queue))
    }
    fn lock(&self) -> MutexGuard<'_, Inner> { lock(&self.0.inner) }

    pub fn state(&self) -> ServerState { self.lock().state }
    /// True until the program has ended and all its output has been read.
    pub fn running(&self) -> bool { self.lock().child.is_some() }
    pub fn pid(&self) -> Option<u32> { self.lock().child.as_ref().map(|c| c.pid) }
    /// Milliseconds since 1970 of the last start, or 0.
    pub fn started_at(&self) -> u64 { self.lock().started_at }
    /// Number of the last start: 1, 2, 3...
    pub fn run(&self) -> u64 { self.lock().run }
    pub fn players(&self) -> Vec<String> { self.lock().players.clone() }
    pub fn lines(&self) -> Vec<ConsoleLine> { self.lock().lines.iter().cloned().collect() }

    /// Returns when the program has started, not when the server is online. It must be called inside a tokio runtime.
    ///
    /// If the program cannot be started there is also an `Exit` event, as there always was.
    pub async fn start(&self, o: StartOptions, job: &Job) -> Result<()> {
        let mut i = self.lock();
        if i.child.is_some() { return Err(AppError::unexpected("already running")); }
        let rt = Handle::current();
        i.rt = Some(rt.clone());
        i.ready = false; i.forced = false;
        i.players.clear(); i.lines.clear();
        i.started_at = now_ms(); i.run += 1;
        self.set_state(&mut i, ServerState::Starting);
        let mut cmd = Command::new(&o.java);
        cmd.args(&o.args).current_dir(&o.cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = match job.spawn(&mut cmd) {
            Ok(c) => c,
            Err(e) => {
                if let Some(code) = node_exit_code(&e, &o.java) { self.set_state(&mut i, ServerState::Error); self.closed(&mut i, Some(code)); }
                return Err(AppError::io(e, &o.java));
            }
        };
        let (stdin, commands) = mpsc::unbounded_channel();
        let kill = Arc::new(Notify::new());
        i.child = Some(Running { pid: child.id().unwrap_or_default(), stdin, kill: kill.clone() });
        if let Some(s) = child.stdin.take() { rt.spawn(write_commands(s, commands)); }
        let out = child.stdout.take().map(|s| rt.spawn(self.clone().read(s)));
        let err = child.stderr.take().map(|s| rt.spawn(self.clone().read(s)));
        let me = self.clone();
        rt.spawn(async move {
            let status = loop {
                tokio::select! { s = child.wait() => break s, () = kill.notified() => { let _ = child.start_kill(); } }
            };
            // The last lines can arrive after the end of the program.
            for r in [out, err].into_iter().flatten() { let _ = r.await; }
            me.closed(&mut me.lock(), status.ok().and_then(|s| s.code()).map(|c| if cfg!(windows) { i64::from(c as u32) } else { i64::from(c) }));
        });
        Ok(())
    }

    async fn read(self, mut from: impl AsyncRead + Unpin) {
        let (mut buf, mut lines) = (vec![0; 65_536], Splitter::default());
        while let Ok(n @ 1..) = from.read(&mut buf).await {
            let mut i = self.lock();
            lines.feed(buf.get(..n).unwrap_or_default(), |t| self.on_text(&mut i, t));
        }
        if let Some(t) = lines.finish() { self.on_text(&mut self.lock(), &t); }
    }

    fn set_state(&self, i: &mut Inner, s: ServerState) { if s != i.state { i.state = s; self.0.queue.push(ProcEvent::State(s)); } }

    fn closed(&self, i: &mut Inner, code: Option<i64>) {
        i.child = None;
        let expected = i.state == ServerState::Stopping || i.forced || (i.ready && code == Some(0));
        i.players.clear();
        self.flush(i);
        self.set_state(i, if expected { ServerState::Stopped } else { ServerState::Error });
        let skip = if expected { i.lines.len() } else { i.lines.len().saturating_sub(DIAGNOSED_LINES) };
        let last_lines = i.lines.iter().skip(skip).map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n");
        self.0.queue.push(ProcEvent::Exit(ExitInfo { run: i.run, started_at: i.started_at, code, expected, was_ready: i.ready, forced: i.forced, last_lines }));
        i.watchers.retain(|w| !w.ends_with_server);
        for w in i.exit_waiters.drain(..) { let _ = w.send(()); }
    }

    fn on_text(&self, i: &mut Inner, raw: &str) {
        let text = clean(raw);
        let now = Instant::now();
        i.watchers.retain(|w| w.until > now);
        let mut hidden = false;
        for w in &mut i.watchers { hidden |= (w.see)(&text); }
        if !i.ready && READY.test(&text) && !CHAT.test(&text) {
            i.ready = true;
            if i.state == ServerState::Starting { self.set_state(i, ServerState::Online); }
        }
        if let Some(name) = JOINED.group(&text, 1) {
            if !i.players.iter().any(|p| p == name) { i.players.push(name.to_owned()); }
            self.0.queue.push(ProcEvent::Players(i.players.clone()));
        } else if let Some(name) = LEFT.group(&text, 1) {
            i.players.retain(|p| p != name);
            self.0.queue.push(ProcEvent::Players(i.players.clone()));
        }
        if let Some(name) = CAME.group(&text, 1) {
            if !i.players.iter().any(|p| p == name) { i.players.push(name.to_owned()); self.0.queue.push(ProcEvent::Players(i.players.clone())); }
        } else if let Some(name) = WENT.group(&text, 1) {
            let n = i.players.len(); i.players.retain(|p| p != name);
            if i.players.len() != n { self.0.queue.push(ProcEvent::Players(i.players.clone())); }
        }
        if hidden { return; }
        match TAG.group(&text, 1) {
            Some("WARN" | "WARNING") => i.last_level = Level::Warn,
            Some("INFO" | "DEBUG") => i.last_level = Level::Info,
            Some(_) => i.last_level = Level::Error,
            None => {}
        }
        let level = i.last_level;
        self.push(i, text.into_owned(), level);
    }

    fn push(&self, i: &mut Inner, text: String, level: Level) {
        i.n += 1;
        let line = ConsoleLine { n: i.n, text, level };
        for list in [&mut i.lines, &mut i.batch] { if list.len() >= MAX_LINES { list.pop_front(); } }
        i.lines.push_back(line.clone());
        i.batch.push_back(line);
        if i.batch.len() > 1 { return; }
        let (me, no) = (self.clone(), i.batch_no);
        if let Some(rt) = &i.rt {
            rt.spawn(async move { tokio::time::sleep(BATCH).await; let mut i = me.lock(); if i.batch_no == no { me.flush(&mut i); } });
        }
    }
    fn flush(&self, i: &mut Inner) {
        i.batch_no += 1;
        if !i.batch.is_empty() { self.0.queue.push(ProcEvent::Lines(i.batch.drain(..).collect())); }
    }

    /// Writes one command. Line breaks are removed so one entry can never become two commands.
    pub fn send(&self, command: &str) -> bool { self.write(command, true) }
    fn write(&self, command: &str, echo: bool) -> bool {
        let one = command.split(['\r', '\n']).enumerate().filter(|(n, p)| *n == 0 || !p.is_empty()).map(|(_, p)| p).collect::<Vec<_>>().join(" ");
        let c = js_trim(&one);
        let mut i = self.lock();
        if i.child.is_none() || c.is_empty() { return false; }
        if echo { self.push(&mut i, format!("> {c}"), Level::Cmd); }
        if let Some(child) = &i.child { let _ = child.stdin.send(format!("{c}\n")); }
        true
    }

    fn watch(&self, until: Instant, ends_with_server: bool, see: impl FnMut(&str) -> bool + Send + 'static) -> u64 {
        let mut i = self.lock();
        i.next_watcher += 1;
        let id = i.next_watcher;
        i.watchers.push(Watcher { id, until, ends_with_server, see: Box::new(see) });
        id
    }

    /// The first line for which `find` gives something, or `None` after the timeout or if the server closes.
    /// It watches from the moment of the call, before the result is awaited: call it first, then send the command.
    pub fn wait_for<T: Send + 'static>(&self, mut find: impl FnMut(&str) -> Option<T> + Send + 'static, timeout: Duration) -> impl Future<Output = Option<T>> + Send + 'static {
        let until = Instant::now() + timeout;
        let (tx, rx) = oneshot::channel();
        let mut tx = Some(tx);
        let id = self.watch(until, true, move |t| { if tx.is_some() { if let Some(v) = find(t) { if let Some(tx) = tx.take() { let _ = tx.send(v); } } } false });
        let watching = Watching(self.clone(), id);
        async move { let _watching = watching; timeout_at(until, rx).await.ok()?.ok() }
    }

    /// Asks something on the app's behalf and keeps both the question and the answer out of the console.
    /// It always takes the whole time given, and the last answer wins. The question is sent at the moment of the call.
    pub fn quiet_query<T: Send + 'static>(&self, command: &str, hide: impl Fn(&str) -> bool + Send + 'static, mut answer: impl FnMut(&str) -> Option<T> + Send + 'static, time: Duration) -> impl Future<Output = Option<T>> + Send + 'static {
        let until = Instant::now() + time;
        let found = Arc::new(Mutex::new(None));
        let put = found.clone();
        // It ends by time only: the answer must stay hidden even if nobody waits for it any more.
        self.watch(until, false, move |t| { if let Some(v) = answer(t) { *lock(&put) = Some(v); } hide(t) });
        let sent = self.write(command, false);
        async move { if !sent { return None; } sleep_until(until).await; let v = lock(&found).take(); v }
    }

    /// Ticks per second, up to 20. `None` when there was no answer, and at once for the types that cannot say it.
    pub fn query_tps(&self, kind: ServerType) -> impl Future<Output = Option<f64>> + Send + 'static {
        let ask = tps_command(kind).map(|c| self.quiet_query(c, |t| TPS_NOISE.test(t), move |t| find_tps(kind, t), Duration::from_millis(2500)));
        async move { ask?.await }
    }

    fn until_exit(i: &mut Inner) -> oneshot::Receiver<()> { let (tx, rx) = oneshot::channel(); i.exit_waiters.push(tx); rx }

    /// Asks the server to save and close, at the moment of the call. True when it closed within the time given.
    pub fn stop(&self, timeout: Duration) -> impl Future<Output = bool> + Send + 'static {
        let until = Instant::now() + timeout;
        let mut i = self.lock();
        let closed = i.child.is_some().then(|| { self.set_state(&mut i, ServerState::Stopping); Self::until_exit(&mut i) });
        drop(i);
        if closed.is_some() { self.send("stop"); }
        async move { match closed { Some(c) => timeout_at(until, c).await.is_ok(), None => true } }
    }

    /// Ends the process at once. Unsaved chunks are lost, so the page always confirms first.
    pub fn kill(&self) -> impl Future<Output = ()> + Send + 'static {
        let mut i = self.lock();
        let kill = i.child.as_ref().map(|c| c.kill.clone());
        let closed = kill.map(|k| { i.forced = true; k.notify_one(); Self::until_exit(&mut i) });
        async move { if let Some(c) = closed { let _ = c.await; } }
    }
}

/// Stops looking at lines when dropped.
struct Watching(ServerProcess, u64);
impl Drop for Watching { fn drop(&mut self) { let id = self.1; self.0.lock().watchers.retain(|w| w.id != id); } }

async fn write_commands(mut to: ChildStdin, mut commands: mpsc::UnboundedReceiver<String>) {
    // A server that is closing refuses to read. That is not a failure of the command's sender.
    while let Some(c) = commands.recv().await { if to.write_all(c.as_bytes()).await.is_err() || to.flush().await.is_err() { return; } }
}

/// Server types that can say their speed, and how to ask.
pub fn tps_command(kind: ServerType) -> Option<&'static str> {
    match kind { ServerType::Forge => Some("forge tps"), ServerType::Neoforge => Some("neoforge tps"), ServerType::Paper | ServerType::Purpur => Some("tps"), ServerType::Vanilla | ServerType::Fabric => None }
}
fn find_tps(kind: ServerType, text: &str) -> Option<f64> {
    let re = if matches!(kind, ServerType::Forge | ServerType::Neoforge) { &TPS_FORGE } else { &TPS_PAPER };
    let n = js_parse_float(&re.group(text, 1).or_else(|| re.group(text, 2))?.replacen(',', ".", 1));
    Some(if n > 20.0 { 20.0 } else { n })
}

/// Removes colors, and the `>` prompt when a normal line follows it.
fn clean(raw: &str) -> Cow<'_, str> {
    let text = ANSI.remove_all(raw);
    let skip = match text.strip_prefix('>') {
        Some(r) if r.starts_with('[') => 1,
        Some(r) => { let mut c = r.chars(); match (c.next(), c.next()) { (Some(s), Some('[')) if is_js_space(s) => 1 + s.len_utf8(), _ => 0 } }
        None => 0,
    };
    if skip == 0 { text } else { Cow::Owned(text.get(skip..).unwrap_or_default().to_owned()) }
}

/// What Node reported when a program could not be started, as a negative number. `None` for the errors that it threw
/// at once: those never reached the part that sets the state to `error`.
fn node_exit_code(e: &io::Error, program: &Path) -> Option<i64> {
    if cfg!(windows) && program.is_dir() { return Some(-4058); }
    let n = e.raw_os_error()?;
    if cfg!(windows) {
        match n { 2 | 3 | 15 | 123 | 126 | 161 | 203 | 267 => Some(-4058), 740 | 998 | 1920 => Some(-4092), 4 => Some(-4066), _ => None }
    } else {
        matches!(n, 2 | 11 | 13 | 23 | 24).then_some(-i64::from(n))
    }
}

/// Splits bytes into lines at `\n` or `\r\n`. Characters cut between two reads are put together again.
#[derive(Default)]
struct Splitter { rest: Vec<u8> }
impl Splitter {
    fn feed(&mut self, bytes: &[u8], mut line: impl FnMut(&str)) {
        let mut parts = bytes.split(|b| *b == b'\n');
        let last = parts.next_back().unwrap_or_default();
        for p in parts {
            let whole = if self.rest.is_empty() { p } else { self.rest.extend_from_slice(p); &self.rest };
            line(&String::from_utf8_lossy(whole.strip_suffix(b"\r").unwrap_or(whole)));
            self.rest.clear();
        }
        self.rest.extend_from_slice(last);
    }
    /// What was left without a line break. Half a character at the very end is dropped.
    fn finish(self) -> Option<String> {
        let b = &self.rest;
        let tail = b.iter().rev().take(3).position(|c| c & 0xC0 != 0x80).map_or(0, |after| {
            let need = match b.get(b.len() - 1 - after).copied().unwrap_or(0) { 0xC0..=0xDF => 2, 0xE0..=0xEF => 3, 0xF0..=0xF7 => 4, _ => 0 };
            if after + 1 < need { after + 1 } else { 0 }
        });
        let b = b.get(..b.len() - tail)?;
        (!b.is_empty()).then(|| String::from_utf8_lossy(b).into_owned())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    fn split(chunks: &[&[u8]]) -> Vec<String> {
        let (mut s, mut out) = (Splitter::default(), vec![]);
        for c in chunks { s.feed(c, |t| out.push(t.to_owned())); }
        out.extend(s.finish());
        out
    }
    #[test]
    fn lines_do_not_depend_on_where_the_reads_cut() {
        let text = "uno\r\ndos ñ 日本語 🥚\n\nx\r\r\nfin".as_bytes();
        let whole = split(&[text]);
        assert_eq!(whole, ["uno", "dos ñ 日本語 🥚", "", "x\r", "fin"]);
        for a in 0..=text.len() { for b in a..=text.len() { assert_eq!(split(&[&text[..a], &text[a..b], &text[b..]]), whole, "{a} {b}"); } }
        assert_eq!(split(&["a🥚".as_bytes().split_last().unwrap().1]), ["a"], "half a character at the end is dropped");
        assert_eq!(split(&[b"\xF0\x9F"]), Vec::<String>::new());
        assert_eq!(split(&[b"a\xFFb\xE3\x81\nz\r"]), ["a\u{FFFD}b\u{FFFD}", "z\r"]);
    }
    #[test]
    fn colors_and_prompt() {
        assert_eq!(clean("\u{1b}[1;31mrojo\u{1b}[m \u{1b}>x\u{1b}[?25l"), "rojo x");
        assert_eq!(clean(">[10:00:00]"), "[10:00:00]");
        assert_eq!(clean("> [10:00:00]"), "[10:00:00]");
        assert_eq!(clean(">\u{FEFF}[x"), "[x");
        for same in [">  [x", "> hola", ">", "", ">\u{85}[x"] { assert_eq!(clean(same), same); }
    }
    #[test]
    fn tps_answers() {
        use ServerType::*;
        assert_eq!(find_tps(Forge, "System chat: Overall: Mean tick time: 0.2 ms. Mean TPS: 19,500"), Some(19.5));
        assert_eq!(find_tps(Neoforge, "Overall: 20.000 TPS (0.4 ms/tick)"), Some(20.0));
        assert_eq!(find_tps(Paper, "TPS from last 1m, 5m, 15m: *20.05, 19.9, 20.0"), Some(20.0));
        assert_eq!(find_tps(Purpur, "TPS from last 1m, 5m, 15m: 7,5, 1.0, 1.0"), Some(7.5));
        assert_eq!(find_tps(Paper, "Overall: Mean TPS: 19"), None);
        assert_eq!(find_tps(Forge, "minecraft:overworld: Mean TPS: 19"), None);
        assert_eq!([Vanilla, Fabric].map(tps_command), [None, None]);
    }
    #[tokio::test]
    async fn unread_events_stay_small_and_in_order() {
        let (p, mut ev) = ServerProcess::new();
        {
            let mut i = p.lock();
            for _ in 0..50_000 {
                p.push(&mut i, "x".into(), Level::Info);
                if i.n % 3000 == 0 { p.flush(&mut i); }
                if i.n % 9000 == 0 { p.0.queue.push(ProcEvent::Players(vec![])); }
            }
            p.flush(&mut i);
            assert_eq!(i.lines.len(), 4000);
        }
        drop(p);
        let (mut seen, mut events) = (vec![], 0);
        while let Some(e) = ev.next().await { events += 1; if let ProcEvent::Lines(l) = e { seen.extend(l.iter().map(|l| l.n)); } }
        assert_eq!(seen, (46_001..=50_000).collect::<Vec<_>>());
        assert!(events < 20, "{events}");
    }
}
