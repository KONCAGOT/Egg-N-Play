//! Only for automatic tests (feature `test-hooks`, never in a release): the same calls and events over a local port,
//! so that a scripted browser can use the page with this program behind it.
use crate::{api, app::App};
use serde_json::{json, Value};
use std::sync::{Arc, OnceLock};
use tokio::{io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader}, net::TcpListener, sync::broadcast};
/// What the next window to choose files answers, since nobody can click on it in the tests.
pub static PICK: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);

static OUT: OnceLock<broadcast::Sender<String>> = OnceLock::new();
fn out() -> &'static broadcast::Sender<String> { OUT.get_or_init(|| broadcast::channel(4096).0) }
pub fn push(name: &str, v: &Value) { let _ = out().send(json!({ "name": name, "value": v }).to_string()); }

pub fn listen(app: Arc<App>) {
    let Some(port) = std::env::var("EGG_TEST_PORT").ok().and_then(|p| p.parse::<u16>().ok()) else { return };
    tauri::async_runtime::spawn(async move {
        let Ok(l) = TcpListener::bind(("127.0.0.1", port)).await else { return };
        while let Ok((s, _)) = l.accept().await {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let mut s = BufReader::new(s); let (mut line, mut len) = (String::new(), 0usize); if s.read_line(&mut line).await.is_err() { return; }
                loop { let mut h = String::new(); if s.read_line(&mut h).await.unwrap_or(0) == 0 || h == "\r\n" { break; }
                    if let Some(n) = h.to_lowercase().strip_prefix("content-length:") { len = n.trim().parse().unwrap_or(0); } }
                if line.starts_with("GET /events") {
                    let mut rx = out().subscribe(); let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nAccess-Control-Allow-Origin: *\r\n\r\n").await;
                    while let Ok(e) = rx.recv().await { if s.write_all(format!("data: {e}\n\n").as_bytes()).await.is_err() { break; } } return;
                }
                let mut body = vec![0; len]; if s.read_exact(&mut body).await.is_err() { return; }
                let q: Value = serde_json::from_slice(&body).unwrap_or(Value::Null); let args = q["args"].as_array().cloned().unwrap_or_default();
                if q["name"] == "test:pick" { if let Ok(mut p) = PICK.lock() { *p = args.first().and_then(Value::as_str).map(Into::into); } }
                if q["name"] == "test:grant" { app.grant(&args.iter().filter_map(Value::as_str).map(Into::into).collect::<Vec<_>>()); }
                if q["name"] == "test:close" { app.close_asked(); }
                let r = if q["name"].as_str().is_some_and(|n| n.starts_with("test:")) { { if q["name"] == "test:show" { app.show_window(); } app.test_state() } } else { api::reply(&app, q["name"].as_str().unwrap_or(""), args).await }.to_string();
                let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{r}", r.len()).as_bytes()).await;
            });
        }
    });
}
