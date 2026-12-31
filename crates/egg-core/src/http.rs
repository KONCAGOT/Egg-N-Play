//! Every request of the app: texts with a disk cache, and downloads that get their final name only after their hash is checked.
use crate::error::{AppError, At, Result};
use crate::fsutil::{atomic_write, base_name, blocking, move_dir, remove_tree, with_suffix};
use crate::jsstr::{js_num_text, json_parse, now_ms, system_ms};
use crate::types::{CancellationToken, OnProgress, Progress};
use reqwest::header::{ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_RANGE, LOCATION, RANGE, USER_AGENT as AGENT_HEADER};
use reqwest::{Client, Response, Url};
use serde_json::Value;
use sha2::Digest;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{PoisonError, RwLock};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::bytes::Bytes;
use tokio::time::{sleep, timeout, timeout_at, Instant};

pub const USER_AGENT: &str = concat!("Egg-N-Play/", env!("CARGO_PKG_VERSION"));
/// How long a saved answer is good for, unless the caller says something else.
pub const FRESH: Duration = Duration::from_secs(15 * 60);
const MAX_REDIRECTS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algorithm { Sha1, Sha256, Sha512, Md5 }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checksum { pub algorithm: Algorithm, pub value: String }
impl Checksum {
    pub fn new(algorithm: Algorithm, value: impl Into<String>) -> Self { Self { algorithm, value: value.into() } }
}
#[derive(Default)]
pub struct Download<'a> {
    pub checksum: Option<Checksum>,
    pub on_progress: Option<&'a OnProgress>,
    /// `downloading` when empty.
    pub stage: &'a str,
    pub note: Option<String>,
    pub signal: Option<&'a CancellationToken>,
    /// Only for the progress, when the answer does not say its size.
    pub size: Option<u64>,
}
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// For a text: all tries and the answer together.
    pub text: Duration,
    /// For a download: time without any data.
    pub stall: Duration,
}
impl Default for Limits { fn default() -> Self { Self { text: Duration::from_secs(20), stall: Duration::from_secs(20) } } }

pub struct Http {
    cache_dir: PathBuf,
    client: Client,
    agent: RwLock<String>,
    offline: AtomicBool,
    limits: Limits,
    #[cfg(feature = "test-hooks")]
    base: Option<String>,
}

/// What has to arrive in one try to believe that a bad connection still goes on.
const ENOUGH: u64 = 64 << 10;
/// The longest real list is under 10 MB. A small compressed answer could otherwise fill the memory.
const MOST_TEXT: usize = 64 << 20;

impl Http {
    pub fn new(cache_dir: impl Into<PathBuf>, user_agent: &str) -> Result<Self> {
        // Redirects are followed here, so each step can be checked. Node had the same limits for connecting and for the first bytes.
        let client = Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).connect_timeout(Duration::from_secs(10)).build().map_err(AppError::unexpected)?;
        Ok(Self {
            cache_dir: cache_dir.into(), client, agent: RwLock::new(user_agent.into()), offline: AtomicBool::new(false), limits: Limits::default(),
            #[cfg(feature = "test-hooks")]
            base: None,
        })
    }
    /// Sends `https://host/path` to `<base>/host/path`, so tests never touch the internet.
    #[cfg(feature = "test-hooks")]
    pub fn with_base(mut self, base: &str) -> Self { self.base = Some(base.trim_end_matches('/').into()); self }
    #[cfg(feature = "test-hooks")]
    pub fn with_limits(mut self, limits: Limits) -> Self { self.limits = limits; self }

    /// True when the last answer came from disk because the network failed.
    pub fn offline(&self) -> bool { self.offline.load(Ordering::Relaxed) }
    pub fn set_user_agent(&self, agent: &str) { *self.agent.write().unwrap_or_else(PoisonError::into_inner) = agent.into(); }
    pub fn cache_file(&self, url: &str) -> PathBuf { self.cache_dir.join(format!("{}.txt", hex::encode(sha1::Sha1::digest(url)))) }

    /// Gets text with a disk cache. When the network fails, an old copy is better than nothing.
    pub async fn text(&self, url: &str, max_age: Duration) -> Result<String> {
        let file = self.cache_file(url);
        let saved = tokio::fs::metadata(&file).await.ok().and_then(|m| m.modified().ok());
        let old = async || Ok(String::from_utf8_lossy(&tokio::fs::read(&file).await.at(&file)?).into_owned());
        if saved.is_some_and(|t| !max_age.is_zero() && now_ms() - system_ms(t) < max_age.as_millis() as i64) { return old().await; }
        match self.fetch_text(url, &file).await {
            Ok(body) => { self.offline.store(false, Ordering::Relaxed); Ok(body) }
            Err(e) if e.is("notFound") || saved.is_none() => Err(e),
            Err(_) => { self.offline.store(true, Ordering::Relaxed); old().await }
        }
    }
    async fn fetch_text(&self, url: &str, file: &Path) -> Result<String> {
        let (_, host) = parse(url)?;
        let end = Instant::now() + self.limits.text;
        let mut res = timeout_at(end, self.request(url, "gzip", 0)).await.map_err(|_| no_internet(&host))??;
        let mut out = Decoder::new(&res, Vec::new());
        let read = async {
            while let Some(b) = res.chunk().await.map_err(cut)? {
                out.write_all(&b).map_err(cut)?;
                if out.get_ref().len() > MOST_TEXT { return Err(AppError::new("badAnswer").with("host", host.clone()).detail("the answer is too long")); }
            }
            Ok::<_, AppError>(())
        };
        timeout_at(end, read).await.map_err(|_| AppError::unexpected("The operation was aborted due to timeout"))??;
        let bytes = out.finish().map_err(cut)?;
        let body = String::from_utf8_lossy(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes)).into_owned();
        atomic_write(file, body.as_bytes()).await?;
        remove_tree(&with_suffix(file, ".bak")).await?;
        Ok(body)
    }
    pub async fn json(&self, url: &str, max_age: Duration) -> Result<Value> {
        let body = self.text(url, max_age).await?;
        json_parse(&body).ok_or_else(|| AppError::new("badAnswer").with("host", parse(url).map(|u| u.1).unwrap_or_default()))
    }

    async fn request(&self, url: &str, encoding: &str, from: u64) -> Result<Response> {
        let (target, host) = parse(url)?;
        let mut last = no_internet(&host);
        for i in 1..=3 {
            match self.send(&target, encoding, from).await {
                Ok(r) if r.status().is_success() => return Ok(r),
                Ok(r) if r.status() == 404 => return Err(AppError::new("notFound").with("host", host).detail(url)),
                Ok(r) => {
                    let status = r.status().as_u16();
                    last = AppError::new("serverAnswer").with("host", host.clone()).with("status", status).detail(url);
                    if status < 500 && status != 429 { return Err(last); }
                }
                Err(Failure::Insecure(to)) => return Err(no_internet(&host).detail(format!("refused to leave https: {to}"))),
                Err(Failure::Network(detail)) => last = no_internet(&host).detail(detail),
            }
            sleep(Duration::from_millis(500 * i)).await;
        }
        Err(last)
    }
    async fn send(&self, url: &Url, encoding: &str, from: u64) -> std::result::Result<Response, Failure> {
        let mut url = url.clone();
        let agent = self.agent.read().unwrap_or_else(PoisonError::into_inner).clone();
        for _ in 0..=MAX_REDIRECTS {
            let mut request = self.client.get(self.actual(&url)).header(AGENT_HEADER, &agent).header(ACCEPT_ENCODING, encoding);
            if from > 0 { request = request.header(RANGE, format!("bytes={from}-")); }
            let r = timeout(Duration::from_secs(300), request.send()).await.map_err(|_| Failure::Network("no answer".into()))?.map_err(|e| Failure::Network(chain(&e)))?;
            let to = match r.status().as_u16() { 301 | 302 | 303 | 307 | 308 => r.headers().get(LOCATION), _ => None };
            let Some(to) = to else { return Ok(r) };
            let to = url.join(&String::from_utf8_lossy(to.as_bytes())).map_err(|e| Failure::Network(e.to_string()))?;
            if url.scheme() == "https" && to.scheme() != "https" { return Err(Failure::Insecure(to.into())); }
            url = to;
        }
        Err(Failure::Network("too many redirects".into()))
    }
    #[cfg(feature = "test-hooks")]
    fn actual(&self, url: &Url) -> String {
        let Some(base) = &self.base else { return url.as_str().into() };
        format!("{base}/{}", url.as_str().split_once("://").map_or("", |x| x.1))
    }
    #[cfg(not(feature = "test-hooks"))]
    fn actual<'a>(&self, url: &'a Url) -> &'a str { url.as_str() }

    /// Downloads to a partial file, checks the checksum, then moves it into place. With a bad connection it goes on from where it was
    /// cut, as long as something arrives. The checksum of the whole file says at the end if the pieces fit.
    pub async fn download(&self, url: &str, dest: &Path, o: Download<'_>) -> Result<()> {
        let part = with_suffix(dest, ".parcial");
        if let Some(d) = dest.parent() { tokio::fs::create_dir_all(d).await.at(d)?; }
        let never = CancellationToken::new();
        let signal = o.signal.unwrap_or(&never);
        let (mut from, mut attempt, mut wrong) = (0, 1, 0);
        loop {
            let mut kept = false;
            let e = match self.attempt(url, dest, &part, &o, signal, from, &mut kept).await { Ok(()) => return Ok(()), Err(e) => e };
            let got = if kept && !signal.is_cancelled() { tokio::fs::metadata(&part).await.map_or(0, |m| m.len()) } else { 0 };
            if got == 0 { remove_tree(&part).await?; }
            // Pieces that did not fit deserve another try from the start.
            if e.is("badChecksum") { wrong += 1; if from > 0 { attempt = wrong; } } else if got >= from + ENOUGH { attempt = 0; }
            from = got;
            // A full disk stays full, and trying again would only fill it again.
            if signal.is_cancelled() || attempt >= 3 || e.is("notFound") || e.is("diskFull") { remove_tree(&part).await?; return Err(e); }
            attempt += 1;
            let _ = signal.run_until_cancelled(sleep(Duration::from_millis(800 * attempt))).await;
        }
    }
    /// `kept` tells if what arrived can be used to go on.
    #[allow(clippy::too_many_arguments)]
    async fn attempt(&self, url: &str, dest: &Path, part: &Path, o: &Download<'_>, signal: &CancellationToken, from: u64, kept: &mut bool) -> Result<()> {
        let mut res = match signal.run_until_cancelled(self.request(url, "identity", from)).await.ok_or_else(AppError::cancelled)? {
            Ok(r) => r,
            // Without internet for a moment, what there was is still good.
            Err(e) => { *kept = from > 0 && e.is("noInternet"); return Err(e); }
        };
        if res.status() == 204 { return Err(odd("empty")); }
        // The server may also answer with the whole file again.
        let from = if res.status() == 206 && res.headers().get(CONTENT_RANGE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.starts_with(&format!("bytes {from}-"))) { from } else { 0 };
        if from == 0 && res.status() == 206 { return Err(odd("range")); }
        let declared = res.headers().get(CONTENT_LENGTH).and_then(|v| v.to_str().ok()?.parse::<u64>().ok()).filter(|n| *n > 0).map(|n| n + from);
        let plain = !res.headers().contains_key(CONTENT_ENCODING);
        let exact = declared.filter(|_| plain);
        let mut file = File { file: std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(from == 0).open(part).at(part)?, hash: o.checksum.as_ref().map(|c| Hash::new(c.algorithm)) };
        if from > 0 { file = blocking({ let part = part.to_owned(); move || { file.go_on(from).at(&part)?; Ok(file) } }).await?; }
        let (tx, mut rx) = mpsc::channel::<Bytes>(16);
        let mut out = Decoder::new(&res, file);
        // Hashing and writing would hold up the rest of the app, so they have their own thread. It ends when `tx` is dropped.
        let writer = tokio::task::spawn_blocking(move || {
            while let Some(b) = rx.blocking_recv() { out.write_all(&b)?; }
            out.finish()
        });
        let read = async {
            let mut done = from;
            loop {
                let b = timeout(self.limits.stall, res.chunk()).await.map_err(|_| no_internet(&host_of(url)))?.map_err(cut)?;
                let Some(b) = b else { break };
                done += b.len() as u64;
                // The writer only stops early when it failed, and its own error says more.
                if tx.send(b).await.is_err() { return Ok(()); }
                if let Some(p) = o.on_progress { p(Progress { stage: if o.stage.is_empty() { "downloading" } else { o.stage }.into(), done: Some(done), total: declared.or(o.size.filter(|n| *n > 0)), note: o.note.clone() }); }
            }
            if exact.is_some_and(|n| n != done) { return Err(no_internet(&host_of(url)).detail("incomplete download")); }
            Ok(())
        };
        let read = signal.run_until_cancelled(read).await.unwrap_or_else(|| Err(AppError::cancelled()));
        drop(tx);
        let written = writer.await.map_err(AppError::unexpected)?;
        *kept = read.is_err() && written.is_ok() && plain && o.checksum.is_some();
        read?;
        let hash = written.at(part)?.hash;
        if let (Some(h), Some(c)) = (hash, &o.checksum) {
            if h.hex() != c.value.to_lowercase() { return Err(AppError::new("badChecksum").with("file", base_name(dest))); }
        }
        if signal.is_cancelled() { return Err(AppError::cancelled()); }
        move_dir(part, dest).await
    }
}

enum Failure { Network(String), Insecure(String) }

/// The address and its `host`, with the port when it is not the usual one.
fn parse(url: &str) -> Result<(Url, String)> {
    let u = Url::parse(url).map_err(|_| AppError::unexpected("Invalid URL"))?;
    let host = u.port().map_or_else(|| u.host_str().unwrap_or_default().to_owned(), |p| format!("{}:{p}", u.host_str().unwrap_or_default()));
    Ok((u, host))
}
fn host_of(url: &str) -> String { parse(url).map(|u| u.1).unwrap_or_default() }
fn no_internet(host: &str) -> AppError { AppError::new("noInternet").with("host", host) }
/// The connection was lost after the answer began.
fn cut(e: impl std::error::Error) -> AppError { AppError::unexpected(format!("terminated: {}", chain(&e))) }
/// reqwest keeps the useful part of a message in its causes.
fn chain(e: &dyn std::error::Error) -> String {
    let (mut out, mut at) = (e.to_string(), e.source());
    while let Some(s) = at { out = format!("{out}: {s}"); at = s.source(); }
    out
}

// ---- Reading answers. The sites are trusted to be right, but not to be complete. ----
pub(crate) fn odd(what: &str) -> AppError { AppError::unexpected(format!("unexpected answer: {what}")) }
/// It is a program that this PC will run, and nobody says how to know that it is the right one.
pub(crate) fn no_checksum(url: &str) -> AppError { AppError::new("noChecksum").with("file", url.rsplit('/').next().unwrap_or(url)) }
pub(crate) fn field<'a>(v: &'a Value, key: &str) -> &'a str { v.get(key).and_then(Value::as_str).unwrap_or("") }
/// `!!v`
pub(crate) fn js_truthy(v: &Value) -> bool {
    match v { Value::Null => false, Value::Bool(b) => *b, Value::Number(n) => n.as_f64() != Some(0.0), Value::String(s) => !s.is_empty(), _ => true }
}
/// `String(v)`
pub(crate) fn js_text(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.as_f64().map_or_else(|| n.to_string(), js_num_text),
        Value::String(s) => s.clone(),
        Value::Array(a) => js_join(a, ","),
        Value::Object(_) => "[object Object]".into(),
    }
}
/// `a.join(between)`
pub(crate) fn js_join(a: &[Value], between: &str) -> String { a.iter().map(|x| if x.is_null() { String::new() } else { js_text(x) }).collect::<Vec<_>>().join(between) }

enum Hash { Sha1(sha1::Sha1), Sha256(sha2::Sha256), Sha512(sha2::Sha512), Md5(md5::Md5) }
impl Hash {
    fn new(a: Algorithm) -> Self {
        match a { Algorithm::Sha1 => Self::Sha1(Digest::new()), Algorithm::Sha256 => Self::Sha256(Digest::new()), Algorithm::Sha512 => Self::Sha512(Digest::new()), Algorithm::Md5 => Self::Md5(Digest::new()) }
    }
    fn update(&mut self, b: &[u8]) {
        match self { Self::Sha1(h) => h.update(b), Self::Sha256(h) => h.update(b), Self::Sha512(h) => h.update(b), Self::Md5(h) => h.update(b) }
    }
    fn hex(self) -> String {
        match self { Self::Sha1(h) => hex::encode(h.finalize()), Self::Sha256(h) => hex::encode(h.finalize()), Self::Sha512(h) => hex::encode(h.finalize()), Self::Md5(h) => hex::encode(h.finalize()) }
    }
}
struct File { file: std::fs::File, hash: Option<Hash> }
impl File {
    /// Reads again the piece that is already there, for the checksum, and leaves the file ready to go on after it. Blocks.
    fn go_on(&mut self, from: u64) -> io::Result<()> {
        let (mut b, mut left) = (vec![0; 64 << 10], from);
        while left > 0 {
            let n = self.file.read(&mut b)?;
            if n == 0 { return Err(io::ErrorKind::UnexpectedEof.into()); }
            if let Some(h) = &mut self.hash { h.update(b.get(..n).unwrap_or_default()); }
            left = left.saturating_sub(n as u64);
        }
        Ok(())
    }
}
impl Write for File {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let n = self.file.write(b)?;
        if let Some(h) = &mut self.hash { h.update(b.get(..n).unwrap_or_default()); }
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> { self.file.flush() }
}
/// Undoes the compression of the answer. Some sites send gzip even when it was not asked for.
enum Decoder<W: Write> { Plain(W), Gzip(Box<flate2::write::MultiGzDecoder<W>>) }
impl<W: Write> Decoder<W> {
    fn new(r: &Response, out: W) -> Self {
        let gzip = r.headers().get(CONTENT_ENCODING).is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"gzip"));
        if gzip { Self::Gzip(Box::new(flate2::write::MultiGzDecoder::new(out))) } else { Self::Plain(out) }
    }
    fn write_all(&mut self, b: &[u8]) -> io::Result<()> { match self { Self::Plain(w) => w.write_all(b), Self::Gzip(w) => w.write_all(b) } }
    fn get_ref(&self) -> &W { match self { Self::Plain(w) => w, Self::Gzip(w) => w.get_ref() } }
    fn finish(self) -> io::Result<W> { match self { Self::Plain(mut w) => { w.flush()?; Ok(w) } Self::Gzip(w) => w.finish() } }
}
