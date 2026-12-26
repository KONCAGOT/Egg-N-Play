//! Shared by the net_* tests: the fake internet of the original tests, and a tiny server for answers written by hand.
#![allow(dead_code, clippy::unwrap_used)]
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub fn repo() -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("../..") }
/// Real server files, as in the original tests.
pub fn fx() -> PathBuf { std::env::var_os("EGG_FX").map_or_else(|| "no-real-files".into(), PathBuf::from) }
pub fn java() -> PathBuf { std::env::var_os("EGG_JAVA").map_or_else(|| "java".into(), PathBuf::from) }

pub struct Mock { pub base: String, child: Option<Child>, _one_at_a_time: Option<tokio::sync::MutexGuard<'static, ()>> }
impl Drop for Mock { fn drop(&mut self) { if let Some(c) = &mut self.child { let _ = c.kill(); let _ = c.wait(); } } }
/// Starts tests/mock-server.mjs, or uses the one at EGG_MOCK (there is no Node in Wine).
pub async fn mock() -> Mock {
    static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    if let Ok(base) = std::env::var("EGG_MOCK") {
        let m = Mock { base, child: None, _one_at_a_time: Some(LOCK.lock().await) };
        m.control("reset").await;
        return m;
    }
    let mut child = Command::new("node").arg(repo().join("tests/mock-server.mjs")).arg("--with-stdin").env("EGG_FX", fx()).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("these tests need node");
    let mut base = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut base).unwrap();
    Mock { base: base.trim().into(), child: Some(child), _one_at_a_time: None }
}
impl Mock {
    pub async fn control(&self, what: &str) -> serde_json::Value {
        let r = reqwest::Client::builder().no_proxy().build().unwrap().get(format!("{}/__/{what}", self.base)).send().await.unwrap();
        serde_json::from_slice(&r.bytes().await.unwrap()).unwrap()
    }
    pub async fn hits(&self, url: &str) -> u64 { self.control("counts").await.get(url).and_then(|n| n.as_u64()).unwrap_or(0) }
}

pub enum Reply { Send(Vec<u8>), /** Sends this and stays silent. */ Hang(Vec<u8>) }
pub fn ok(body: impl AsRef<[u8]>) -> Reply { Reply::Send([format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n", body.as_ref().len()).as_bytes(), body.as_ref()].concat()) }
pub fn json(v: serde_json::Value) -> Reply { ok(v.to_string()) }
pub fn status(n: u16) -> Reply { Reply::Send(format!("HTTP/1.1 {n} X\r\ncontent-length: 0\r\n\r\n").into_bytes()) }
#[derive(Clone)]
pub struct Site { pub base: String, pub asked: Arc<Mutex<Vec<String>>> }
impl Site {
    /// Answers `/host/path` with what the function says, and closes the connection.
    pub async fn new(answer: impl Fn(&str) -> Reply + Send + Sync + 'static) -> Self {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let site = Self { base: format!("http://{}", l.local_addr().unwrap()), asked: Arc::default() };
        let (asked, answer) = (site.asked.clone(), Arc::new(answer));
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let (asked, answer) = (asked.clone(), answer.clone());
                tokio::spawn(async move {
                    let (mut head, mut b) = (Vec::new(), [0u8; 4096]);
                    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                        match s.read(&mut b).await { Ok(n @ 1..) => head.extend_from_slice(&b[..n]), _ => return }
                    }
                    let path = String::from_utf8_lossy(&head).split(' ').nth(1).unwrap().to_owned();
                    asked.lock().unwrap().push(path.clone());
                    let (bytes, hang) = match answer(&path) { Reply::Send(b) => (b, false), Reply::Hang(b) => (b, true) };
                    let _ = s.write_all(&bytes).await;
                    if hang { while !matches!(s.read(&mut b).await, Ok(0) | Err(_)) {} }
                    let _ = s.shutdown().await;
                });
            }
        });
        site
    }
    pub fn hits(&self, path: &str) -> usize { self.asked.lock().unwrap().iter().filter(|p| *p == path).count() }
}
/// Names in a folder, sorted.
pub fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).map(|d| d.map(|e| e.unwrap().file_name().into_string().unwrap()).collect()).unwrap_or_default();
    v.sort();
    v
}
pub fn sha256(b: &[u8]) -> String { use sha2::Digest; hex::encode(sha2::Sha256::digest(b)) }
/// A small zip with these files.
pub fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, text) in files { z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap(); z.write_all(text.as_bytes()).unwrap(); }
    z.finish().unwrap().into_inner()
}
