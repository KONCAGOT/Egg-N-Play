//! Cache, tries, time limits and downloads.
#![cfg(feature = "test-hooks")]
#![allow(clippy::unwrap_used)]
mod net_support;
use egg_core::http::{Algorithm, Checksum, Download, Http, Limits, FRESH, USER_AGENT};
use egg_core::types::{CancellationToken, OnProgress, Progress};
use net_support::{names, ok, sha256, status, Reply, Site};
use serde_json::json;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

const QUICK: Limits = Limits { text: Duration::from_millis(400), stall: Duration::from_millis(300) };
fn client(dir: &Path, site: &Site) -> Http { Http::new(dir.join("cache"), USER_AGENT).unwrap().with_base(&site.base) }
fn short(size: usize, sent: usize) -> Vec<u8> { [format!("HTTP/1.1 200 OK\r\ncontent-length: {size}\r\n\r\n").into_bytes(), vec![b'x'; sent]].concat() }
fn age(http: &Http, url: &str, by: Duration) { std::fs::File::options().write(true).open(http.cache_file(url)).unwrap().set_modified(SystemTime::now() - by).unwrap(); }

#[tokio::test]
async fn cache_and_offline() {
    let (tmp, up, gone) = (tempfile::tempdir().unwrap(), Arc::new(AtomicBool::new(true)), Arc::new(AtomicBool::new(false)));
    let (u, g) = (up.clone(), gone.clone());
    let site = Site::new(move |p| match p {
        _ if g.load(Ordering::SeqCst) => status(404),
        _ if !u.load(Ordering::SeqCst) => Reply::Send(vec![]),
        "/a.test/bad" => ok("{no"),
        _ => ok("{\"ñ\":1}"),
    }).await;
    let http = client(tmp.path(), &site);
    let url = "https://a.test/list?x=1";
    assert_eq!(http.json(url, FRESH).await.unwrap(), json!({ "ñ": 1 }));
    // Same name, content and leftovers as the original.
    assert_eq!(http.cache_file("https://piston-meta.mojang.com/mc/game/version_manifest_v2.json").file_name().unwrap(), "8d52f11f50b848c491fb17b27bff394ff6ffbd16.txt");
    assert_eq!(std::fs::read_to_string(http.cache_file(url)).unwrap(), "{\"ñ\":1}");
    http.text(url, FRESH).await.unwrap();
    assert_eq!(site.hits("/a.test/list?x=1"), 1, "a fresh copy must not use the network");
    age(&http, url, Duration::from_secs(14 * 60));
    http.text(url, FRESH).await.unwrap();
    assert_eq!(site.hits("/a.test/list?x=1"), 1);
    age(&http, url, Duration::from_secs(16 * 60));
    http.text(url, FRESH).await.unwrap();
    http.text(url, Duration::ZERO).await.unwrap();
    assert_eq!(site.hits("/a.test/list?x=1"), 3);
    assert_eq!(names(&tmp.path().join("cache")).len(), 1, "no .bak and no .tmp");

    up.store(false, Ordering::SeqCst);
    age(&http, url, Duration::from_secs(9_000_000));
    assert!(!http.offline());
    assert_eq!(http.text(url, FRESH).await.unwrap(), "{\"ñ\":1}");
    assert!(http.offline());
    let e = http.text("https://a.test:8443/other", FRESH).await.unwrap_err();
    assert_eq!((e.code.as_str(), &e.params["host"]), ("noInternet", &json!("a.test:8443")));
    up.store(true, Ordering::SeqCst);
    http.text(url, FRESH).await.unwrap();
    assert!(!http.offline(), "a good answer clears it");
    let e = http.json("https://a.test/bad", FRESH).await.unwrap_err();
    assert_eq!((e.code.as_str(), &e.params["host"]), ("badAnswer", &json!("a.test")));
    // A 404 is an answer, so the old copy does not hide it.
    gone.store(true, Ordering::SeqCst);
    let e = http.text(url, Duration::ZERO).await.unwrap_err();
    assert_eq!((e.code.as_str(), e.detail.as_str()), ("notFound", url));
    assert_eq!(http.text("not an address", FRESH).await.unwrap_err().code, "unexpected");
}

#[tokio::test]
async fn user_agent() {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let http = Http::new(tmp.path(), USER_AGENT).unwrap().with_base(&format!("http://{}", l.local_addr().unwrap()));
    for (set, want) in [(None, USER_AGENT), (Some("Egg-N-Play/1.0.0 (yo@example.com)"), "Egg-N-Play/1.0.0 (yo@example.com)")] {
        if let Some(a) = set { http.set_user_agent(a); }
        let serve = async {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let (mut s, _) = l.accept().await.unwrap();
            let mut b = vec![0; 4096];
            let n = s.read(&mut b).await.unwrap();
            s.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").await.unwrap();
            String::from_utf8_lossy(&b[..n]).into_owned()
        };
        let (head, r) = tokio::join!(serve, http.text("https://a.test/", Duration::ZERO));
        r.unwrap();
        assert!(head.lines().any(|l| l.eq_ignore_ascii_case(&format!("user-agent: {want}"))), "{head}");
    }
}

#[tokio::test]
async fn text_time_limit() {
    let tmp = tempfile::tempdir().unwrap();
    let site = Site::new(|p| if p.ends_with("never") { Reply::Hang(vec![]) } else { Reply::Hang(short(100, 5)) }).await;
    let http = client(tmp.path(), &site).with_limits(QUICK);
    let start = Instant::now();
    assert_eq!(http.text("https://a.test/never", FRESH).await.unwrap_err().code, "noInternet");
    let e = http.text("https://a.test/half", FRESH).await.unwrap_err();
    assert_eq!((e.code.as_str(), e.detail.as_str()), ("unexpected", "The operation was aborted due to timeout"));
    std::fs::create_dir_all(tmp.path().join("cache")).unwrap();
    std::fs::write(http.cache_file("https://a.test/half"), "old").unwrap();
    assert_eq!((http.text("https://a.test/half", Duration::ZERO).await.unwrap(), http.offline()), ("old".into(), true));
    assert!(start.elapsed() < Duration::from_secs(4));
    let normal = Limits::default();
    assert_eq!((normal.text, normal.stall), (Duration::from_secs(20), Duration::from_secs(20)));
}

#[tokio::test]
async fn download_checks_the_hash_before_the_final_name() {
    let (tmp, body) = (tempfile::tempdir().unwrap(), "hola ".repeat(60_000));
    let b = body.clone();
    let site = Site::new(move |_| ok(&b)).await;
    let http = client(tmp.path(), &site);
    let dest = tmp.path().join("new/folder/server.jar");
    let seen: Arc<Mutex<Vec<Progress>>> = Arc::default();
    let (s, d) = (seen.clone(), dest.clone());
    let progress: OnProgress = Arc::new(move |p| { assert!(!d.exists(), "the final name appears only at the end"); s.lock().unwrap().push(p); });
    let sums = [(Algorithm::Md5, "D41D8CD98F00B204E9800998ECF8427E".to_owned()), (Algorithm::Sha256, sha256(body.as_bytes()).to_uppercase())];
    http.download("https://a.test/f", &dest, Download { checksum: Some(Checksum::new(sums[1].0, &*sums[1].1)), on_progress: Some(&progress), note: Some("Paper 1".into()), size: Some(7), ..Default::default() }).await.unwrap();
    assert_eq!(std::fs::read_to_string(&dest).unwrap(), body);
    let last = seen.lock().unwrap().last().cloned().unwrap();
    assert_eq!(last, Progress { stage: "downloading".into(), done: Some(300_000), total: Some(300_000), note: Some("Paper 1".into()) });

    let e = http.download("https://a.test/f", &dest, Download { checksum: Some(Checksum::new(sums[0].0, &*sums[0].1)), stage: "x", ..Default::default() }).await.unwrap_err();
    assert_eq!((e.code.as_str(), &e.params["file"]), ("badChecksum", &json!("server.jar")));
    assert_eq!(site.hits("/a.test/f"), 4, "a wrong hash is tried three times");
    assert_eq!(names(dest.parent().unwrap()), ["server.jar"]);
    assert_eq!(std::fs::read_to_string(&dest).unwrap(), body, "the good file stays");
}
#[tokio::test]
async fn every_algorithm() {
    let tmp = tempfile::tempdir().unwrap();
    let site = Site::new(|_| ok("abc")).await;
    let http = client(tmp.path(), &site);
    for (a, v) in [(Algorithm::Md5, "900150983cd24fb0d6963f7d28e17f72"), (Algorithm::Sha1, "a9993e364706816aba3e25717850c26c9cd0d89d"), (Algorithm::Sha256, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"), (Algorithm::Sha512, "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f")] {
        http.download("https://a.test/f", &tmp.path().join("f"), Download { checksum: Some(Checksum::new(a, v)), ..Default::default() }).await.unwrap();
    }
}
#[tokio::test]
async fn progress_without_a_size() {
    let tmp = tempfile::tempdir().unwrap();
    let site = Site::new(|_| Reply::Send(b"HTTP/1.1 200 OK\r\nconnection: close\r\n\r\nabc".to_vec())).await;
    for (size, total) in [(Some(9), Some(9)), (Some(0), None), (None, None)] {
        let seen: Arc<Mutex<Vec<Progress>>> = Arc::default();
        let s = seen.clone();
        let p: OnProgress = Arc::new(move |p| s.lock().unwrap().push(p));
        client(tmp.path(), &site).download("https://a.test/f", &tmp.path().join("f"), Download { size, on_progress: Some(&p), stage: "downloadingJava", ..Default::default() }).await.unwrap();
        assert_eq!(seen.lock().unwrap().last(), Some(&Progress { stage: "downloadingJava".into(), done: Some(3), total, note: None }));
    }
}
#[tokio::test]
async fn silence_and_cancel() {
    let tmp = tempfile::tempdir().unwrap();
    let site = Site::new(|_| Reply::Hang(short(100, 50))).await;
    let http = client(tmp.path(), &site).with_limits(QUICK);
    let dir = tmp.path().join("d");
    let e = http.download("https://a.test/f", &dir.join("f"), Download::default()).await.unwrap_err();
    assert_eq!((e.code.as_str(), &e.params["host"], site.hits("/a.test/f")), ("noInternet", &json!("a.test"), 3));
    assert_eq!(names(&dir), [""; 0]);

    let http = client(tmp.path(), &site);
    let go = CancellationToken::new();
    let stop = async { tokio::time::sleep(Duration::from_millis(300)).await; assert_eq!(names(&dir), ["f.parcial"]); go.cancel(); };
    let (start, dest) = (Instant::now(), dir.join("f"));
    let (r, ()) = tokio::join!(http.download("https://a.test/f", &dest, Download { signal: Some(&go), ..Default::default() }), stop);
    assert_eq!(r.unwrap_err().code, "cancelled");
    assert!(start.elapsed() < Duration::from_secs(2));
    assert_eq!((names(&dir), site.hits("/a.test/f")), (vec![], 4));
    // Cancelled before it began: nothing is asked.
    assert_eq!(http.download("https://a.test/f", &dir.join("f"), Download { signal: Some(&go), ..Default::default() }).await.unwrap_err().code, "cancelled");
    assert_eq!(site.hits("/a.test/f"), 4);
}

/// A connection that is cut every 100 KB. `ranges`: the site can go on from a place. `lie`: what it sends after that is another file.
async fn cut_site(body: Vec<u8>, ranges: bool, lie: bool) -> (String, Arc<Mutex<Vec<usize>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (base, asked) = (format!("http://{}", l.local_addr().unwrap()), Arc::<Mutex<Vec<usize>>>::default());
    let list = asked.clone();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            let (mut head, mut b) = (String::new(), [0u8; 4096]);
            while !head.contains("\r\n\r\n") { let n = s.read(&mut b).await.unwrap(); if n == 0 { break; } head += &String::from_utf8_lossy(&b[..n]); }
            let from: usize = head.to_lowercase().split("range: bytes=").nth(1).map_or(0, |t| t.split('-').next().unwrap().parse().unwrap());
            list.lock().unwrap().push(from);
            let from = if ranges { from } else { 0 };
            let mut rest = body[from..].to_vec();
            if lie && from > 0 { rest.fill(b'x'); }
            let first = if from > 0 { format!("HTTP/1.1 206 Partial Content\r\ncontent-range: bytes {from}-{}/{}\r\n", body.len() - 1, body.len()) } else { "HTTP/1.1 200 OK\r\n".into() };
            s.write_all(format!("{first}content-length: {}\r\n\r\n", rest.len()).as_bytes()).await.unwrap();
            let _ = s.write_all(&rest[..rest.len().min(100_000)]).await;
            let _ = s.shutdown().await;
        }
    });
    (base, asked)
}
#[tokio::test]
async fn a_bad_connection_goes_on_from_where_it_was() {
    let body: Vec<u8> = (0..650_000u32).map(|n| (n * 7 % 251) as u8).collect();
    let sum = sha256(&body);
    let get = async |ranges, lie, sum: Option<&str>| {
        let (base, asked) = cut_site(body.clone(), ranges, lie).await;
        let tmp = tempfile::tempdir().unwrap();
        let http = Http::new(tmp.path().join("cache"), "x").unwrap().with_base(&base);
        let seen: Arc<Mutex<Vec<(u64, u64)>>> = Arc::default();
        let s = seen.clone();
        let p: OnProgress = Arc::new(move |p| s.lock().unwrap().push((p.done.unwrap(), p.total.unwrap())));
        let r = http.download("https://a.test/f", &tmp.path().join("d/f"), Download { checksum: sum.map(|s| Checksum::new(Algorithm::Sha256, s)), on_progress: Some(&p), ..Default::default() }).await;
        let files = names(&tmp.path().join("d"));
        let got = std::fs::read(tmp.path().join("d/f")).ok();
        let (asked, seen) = (asked.lock().unwrap().clone(), seen.lock().unwrap().clone());
        (r.map_err(|e| e.code), files, got, asked, seen)
    };
    let (r, files, got, asked, seen) = get(true, false, Some(&sum)).await;
    assert_eq!((r, files), (Ok(()), vec!["f".to_owned()]));
    assert!(got.unwrap() == body);
    assert_eq!(asked, [0, 100_000, 200_000, 300_000, 400_000, 500_000, 600_000]);
    assert!(seen.windows(2).all(|w| w[0].0 < w[1].0) && seen.iter().all(|s| s.1 == 650_000), "the bar never goes back: {seen:?}");
    // The site sends it whole every time: a few tries and it ends.
    let (r, files, _, asked, _) = get(false, false, Some(&sum)).await;
    assert!(r.is_err() && files.is_empty() && asked.len() <= 5, "{asked:?}");
    // Pieces of another file never pass, and it ends too.
    let (r, files, _, asked, _) = get(true, true, Some(&sum)).await;
    assert_eq!((r.unwrap_err().as_str(), files.len()), ("badChecksum", 0));
    assert!(asked.len() <= 24, "{asked:?}");
    // Without a checksum nobody could tell if the pieces fit.
    let (r, _, _, asked, _) = get(true, false, None).await;
    assert!(r.is_err()); assert_eq!(asked, [0, 0, 0]);
}
#[tokio::test]
async fn redirects_never_leave_https() {
    let tmp = tempfile::tempdir().unwrap();
    let to = |l: &str| Reply::Send(format!("HTTP/1.1 302 X\r\nlocation: {l}\r\ncontent-length: 0\r\n\r\n").into_bytes());
    let site = Site::new(move |p| match p { "/a.test/down" => to("http://b.test/f"), "/a.test/down2" => to("/down"), "/a.test/up" => to("https://b.test/f"), "/a.test/relative" => to("//b.test/f"), "/a.test/file" => to("file:///etc/passwd"), "/b.test/f" => ok("yes"), _ => status(404) }).await;
    let http = client(tmp.path(), &site);
    for p in ["down", "down2", "file"] {
        let e = http.text(&format!("https://a.test/{p}"), Duration::ZERO).await.unwrap_err();
        assert_eq!((e.code.as_str(), &e.params["host"]), ("noInternet", &json!("a.test")));
        assert!(e.detail.contains("https"), "{}", e.detail);
    }
    assert_eq!((site.hits("/a.test/down"), site.hits("/b.test/f")), (2, 0), "it is not asked, and not tried again");
    assert_eq!(http.download("https://a.test/down", &tmp.path().join("f"), Download::default()).await.unwrap_err().code, "noInternet");
    for u in ["https://a.test/up", "https://a.test/relative", "http://a.test/up", "http://a.test/down"] { assert_eq!(http.text(u, Duration::ZERO).await.unwrap(), "yes", "{u}"); }
}

/// core B2: before, a full disk was an error that nobody caught, and the task waited for ever.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn fix_b2_full_disk() {
    let tmp = tempfile::tempdir().unwrap();
    let site = Site::new(|_| ok(vec![b'x'; 8_000_000])).await;
    let dest = tmp.path().join("server.jar");
    std::os::unix::fs::symlink("/dev/full", tmp.path().join("server.jar.parcial")).unwrap();
    let r = tokio::time::timeout(Duration::from_secs(5), client(tmp.path(), &site).download("https://a.test/f", &dest, Download { checksum: Some(Checksum::new(Algorithm::Sha1, "x")), ..Default::default() })).await;
    assert_eq!(r.expect("the task must end").unwrap_err().code, "diskFull");
    assert_eq!((names(tmp.path()), site.hits("/a.test/f")), (vec![], 1));
}
#[tokio::test]
async fn fix_b2_file_that_cannot_be_made() {
    let tmp = tempfile::tempdir().unwrap();
    let site = Site::new(|_| ok("x")).await;
    // The old code had the same problem for any error of the file. Here a file stands where the folder should be.
    std::fs::write(tmp.path().join("f"), "").unwrap();
    let r = tokio::time::timeout(Duration::from_secs(9), client(tmp.path(), &site).download("https://a.test/f", &tmp.path().join("f/server.jar"), Download::default())).await;
    assert_eq!(r.expect("the task must end").unwrap_err().code, "unexpected");
}

/// 300 KB that turn into 300 MB.
#[tokio::test]
async fn safe_a_compressed_bomb_is_refused() {
    use std::io::Write;
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    let zeros = vec![b' '; 1 << 20];
    for _ in 0..300 { z.write_all(&zeros).unwrap(); }
    let z = z.finish().unwrap();
    let site = Site::new(move |_| Reply::Send([format!("HTTP/1.1 200 OK\r\ncontent-encoding: gzip\r\ncontent-length: {}\r\n\r\n", z.len()).as_bytes(), &z].concat())).await;
    let tmp = tempfile::tempdir().unwrap();
    let e = client(tmp.path(), &site).text("https://a.test/x", Duration::ZERO).await.unwrap_err();
    assert_eq!((e.code.as_str(), e.detail.as_str()), ("badAnswer", "the answer is too long"));
}
