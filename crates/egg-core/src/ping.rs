//! Asks an address for its status, exactly as the game's server list does. Nothing is sent about the person or the PC.
use crate::error::{AppError, Result};
use crate::http::{js_text, js_truthy};
use crate::jsstr::{js_number, json_number, js_trim, json_parse, utf16_slice};
use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::Value;
use std::io;
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

pub const TIMEOUT: Duration = Duration::from_secs(8);
const MAX_ANSWER: usize = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PingFailure { Dns, Refused, Timeout, NotMinecraft }
#[derive(Debug, Clone, PartialEq)]
pub enum PingResult { Up { version: String, players: f64, max: f64, ms: u64 }, Down(PingFailure) }
impl Serialize for PingResult {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(None)?;
        match self {
            Self::Up { version, players, max, ms } => {
                m.serialize_entry("ok", &true)?;
                m.serialize_entry("version", version)?;
                m.serialize_entry("players", &json_number(*players))?;
                m.serialize_entry("max", &json_number(*max))?;
                m.serialize_entry("ms", ms)?;
            }
            Self::Down(reason) => { m.serialize_entry("ok", &false)?; m.serialize_entry("reason", reason)?; }
        }
        m.end()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address { pub host: String, pub port: Option<u16> }

/// Splits "host" or "host:port" and refuses anything that is not a plain address.
pub fn parse_address(s: &str) -> Result<Address> {
    split_address(js_trim(s)).ok_or_else(|| AppError::new("badAddress"))
}
fn split_address(s: &str) -> Option<Address> {
    let s = match s.split_once("://") { Some((scheme, rest)) if !scheme.is_empty() && scheme.bytes().all(|b| b.is_ascii_alphabetic()) => rest, _ => s };
    let s = s.strip_suffix('/').unwrap_or(s);
    let (host, port) = match s.split_once(':') { Some((h, p)) => (h, Some(p)), None => (s, None) };
    let port = match port {
        Some(p) if (1..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()) => Some(p.parse::<u16>().ok().filter(|p| *p > 0)?),
        Some(_) => return None,
        None => None,
    };
    let (b, edge) = (host.as_bytes(), |c: Option<&u8>| c.is_some_and(u8::is_ascii_alphanumeric));
    let good = b.len() <= 252 && edge(b.first()) && edge(b.last()) && b.contains(&b'.') && b.iter().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(c));
    good.then(|| Address { host: host.to_ascii_lowercase(), port })
}

fn varint(out: &mut Vec<u8>, n: i32) {
    let mut n = n as u32;
    loop {
        let low = (n & 127) as u8;
        n >>= 7;
        if n == 0 { out.push(low); return; }
        out.push(low | 128);
    }
}
fn packet(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    varint(&mut out, body.len() as i32);
    out.extend_from_slice(body);
    out
}
enum VarInt { Value(i32, usize), Short, Bad }
fn read_varint(b: &[u8], at: usize) -> VarInt {
    let mut v = 0u32;
    for i in 0..5 {
        let Some(x) = b.get(at + i) else { return VarInt::Short };
        v |= u32::from(x & 127) << (7 * i);
        if x & 128 == 0 { return VarInt::Value(v as i32, at + i + 1); }
    }
    VarInt::Bad
}
/// The two packets of a status question: who is asked, and "what is your status?".
fn question(host: &str, port: u16) -> Vec<u8> {
    let mut hello = Vec::new();
    varint(&mut hello, 0);
    varint(&mut hello, -1);
    varint(&mut hello, host.len() as i32);
    hello.extend_from_slice(host.as_bytes());
    hello.extend_from_slice(&port.to_be_bytes());
    varint(&mut hello, 1);
    let mut out = packet(&hello);
    out.extend(packet(&[0]));
    out
}

/// None while more data is needed.
fn answer(buf: &[u8]) -> Option<std::result::Result<(String, f64, f64), PingFailure>> {
    const STRANGE: Option<std::result::Result<(String, f64, f64), PingFailure>> = Some(Err(PingFailure::NotMinecraft));
    if buf.len() > MAX_ANSWER { return STRANGE; }
    let (len, start) = match read_varint(buf, 0) { VarInt::Value(n, at) => (n, at), VarInt::Short => return None, VarInt::Bad => return STRANGE };
    let Some(len) = usize::try_from(len).ok().filter(|n| (3..=MAX_ANSWER).contains(n)) else { return STRANGE };
    if buf.len() < start + len { return None; }
    let status = || {
        let VarInt::Value(_, at) = read_varint(buf, start) else { return None };
        let VarInt::Value(size, at) = read_varint(buf, at) else { return None };
        let end = at.saturating_add(usize::try_from(size).ok()?).min(buf.len());
        let json = json_parse(&String::from_utf8_lossy(buf.get(at..end)?))?;
        let version = json.get("version").filter(|v| js_truthy(v))?;
        let players = |k: &str| json.get("players").and_then(|p| p.get(k)).map_or(0.0, number);
        Some((version.get("name").filter(|v| !v.is_null()).map_or("?".into(), |v| utf16_slice(&js_text(v), 0, 40)), players("online"), players("max")))
    };
    Some(status().ok_or(PingFailure::NotMinecraft))
}
/// `Number(v ?? 0)`
fn number(v: &Value) -> f64 {
    match v { Value::Null => 0.0, Value::Bool(b) => f64::from(u8::from(*b)), Value::Number(n) => n.as_f64().unwrap_or(f64::NAN), v => js_number(&js_text(v)) }
}

/// The question that servers before 1.7 understand, and their answer: 0xFF, the length, and texts in UTF-16.
async fn ask_old(host: &str, port: u16) -> std::result::Result<(String, f64, f64), PingFailure> {
    let failed = |e: io::Error| if e.kind() == io::ErrorKind::TimedOut { PingFailure::Timeout } else { PingFailure::Refused };
    let found: Vec<_> = tokio::net::lookup_host((host, port)).await.map_err(|_| PingFailure::Dns)?.collect();
    let mut s = TcpStream::connect(found.as_slice()).await.map_err(failed)?;
    s.write_all(&[0xFE, 1]).await.map_err(failed)?;
    let mut buf = Vec::new();
    // Closing at once is how these servers end, and Windows may call that an error.
    let _ = (&mut s).take(2048).read_to_end(&mut buf).await;
    if buf.is_empty() { return Err(PingFailure::Refused); }
    old_answer(&buf).ok_or(PingFailure::NotMinecraft)
}
fn old_answer(b: &[u8]) -> Option<(String, f64, f64)> {
    let size = usize::from(u16::from_be_bytes([*b.get(1)?, *b.get(2)?]));
    if *b.first()? != 0xFF { return None; }
    let units: Vec<u16> = b.get(3..3 + size * 2)?.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
    let text = String::from_utf16_lossy(&units);
    let (version, players, max) = if let Some(new) = text.strip_prefix("\u{a7}1\0") {
        let p: Vec<&str> = new.split('\0').collect();
        (*p.get(1)?, *p.get(3)?, *p.get(4)?)
    } else { let mut p = text.rsplit('\u{a7}'); let (max, players) = (p.next()?, p.next()?); ("", players, max) };
    Some((utf16_slice(version, 0, 40), players.parse().ok()?, max.parse().ok()?))
}

/// Only a wrong address is an error. Everything that can happen on the network is a result.
pub async fn ping(address: &str, limit: Duration, old: bool) -> Result<PingResult> {
    let a = parse_address(address)?;
    let (mut host, mut port) = (a.host.clone(), a.port.unwrap_or(25565));
    if a.port.is_none() && host.parse::<Ipv4Addr>().is_err() {
        // The game also looks for this record. Many tunnels use it to hide the port number.
        if let Some(srv) = srv::lookup(format!("_minecraft._tcp.{host}")).await { (host, port) = srv; }
    }
    let started = Instant::now();
    Ok(match tokio::time::timeout(limit, async { if old { ask_old(&host, port).await } else { ask(&host, port, &a.host).await } }).await {
        Ok(Ok((version, players, max))) => PingResult::Up { version, players, max, ms: started.elapsed().as_millis() as u64 },
        Ok(Err(reason)) => PingResult::Down(reason),
        Err(_) => PingResult::Down(PingFailure::Timeout),
    })
}
async fn ask(host: &str, port: u16, shown: &str) -> std::result::Result<(String, f64, f64), PingFailure> {
    let failed = |e: io::Error| if e.kind() == io::ErrorKind::TimedOut { PingFailure::Timeout } else { PingFailure::Refused };
    let found: Vec<_> = tokio::net::lookup_host((host, port)).await.map_err(|_| PingFailure::Dns)?.collect();
    let mut s = TcpStream::connect(found.as_slice()).await.map_err(failed)?;
    s.write_all(&question(shown, port)).await.map_err(failed)?;
    let (mut buf, mut piece) = (Vec::new(), vec![0u8; 65_536]);
    loop {
        let n = s.read(&mut piece).await.map_err(failed)?;
        if n == 0 { return Err(if buf.is_empty() { PingFailure::Refused } else { PingFailure::NotMinecraft }); }
        buf.extend_from_slice(piece.get(..n).unwrap_or_default());
        if let Some(r) = answer(&buf) { return r; }
    }
}

#[cfg(windows)]
mod srv {
    use windows::core::PCWSTR;
    use windows::Win32::NetworkManagement::Dns::{DnsFree, DnsFreeRecordList, DnsQuery_W, DNS_QUERY_TREAT_AS_FQDN, DNS_RECORDA, DNS_RECORDW, DNS_TYPE_SRV};

    /// The first record of the answer, or `None` for any failure. Priority and weight are not looked at.
    pub async fn lookup(name: String) -> Option<(String, u16)> {
        tokio::task::spawn_blocking(move || {
            let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
            let mut list: *mut DNS_RECORDA = std::ptr::null_mut();
            // SAFETY: the name ends in 0 and lives until the end, and `list` is a valid place for the result.
            let status = unsafe { DnsQuery_W(PCWSTR(name.as_ptr()), DNS_TYPE_SRV, DNS_QUERY_TREAT_AS_FQDN, None, &mut list, None) };
            if list.is_null() { return None; }
            let mut found = None;
            let mut at: *const DNS_RECORDW = list.cast();
            while status.is_ok() && found.is_none() && !at.is_null() {
                // SAFETY: Windows made this list of wide records, and it is freed only after the loop. `Srv` is the member for this type.
                unsafe {
                    let r = &*at;
                    if r.wType == DNS_TYPE_SRV.0 {
                        let d = r.Data.Srv;
                        if !d.pNameTarget.is_null() { found = Some((d.pNameTarget.to_string().unwrap_or_default(), d.wPort)); }
                    }
                    at = r.pNext;
                }
            }
            // SAFETY: the list came from DnsQuery_W and nothing points into it any more.
            unsafe { DnsFree(Some(list.cast_const().cast()), DnsFreeRecordList) };
            found
        }).await.ok().flatten()
    }
}
/// Only for development and tests, so it asks the servers of /etc/resolv.conf over UDP and nothing more.
#[cfg(not(windows))]
mod srv {
    use std::{net::{IpAddr, SocketAddr}, time::Duration};

    pub async fn lookup(name: String) -> Option<(String, u16)> {
        let conf = tokio::fs::read_to_string("/etc/resolv.conf").await.ok()?;
        let servers = conf.lines().filter_map(|l| l.trim().strip_prefix("nameserver")?.trim().parse::<IpAddr>().ok());
        for server in servers {
            for _ in 0..2 {
                if let Ok(Some(r)) = tokio::time::timeout(Duration::from_secs(2), ask(SocketAddr::new(server, 53), &name)).await { return r; }
            }
        }
        None
    }
    /// The outer `None` means that this server did not answer.
    pub async fn ask(server: SocketAddr, name: &str) -> Option<Option<(String, u16)>> {
        let id: [u8; 2] = rand::random();
        let mut q = vec![id[0], id[1], 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        for label in name.split('.') {
            q.push(u8::try_from(label.len()).ok().filter(|n| (1..64).contains(n))?);
            q.extend_from_slice(label.as_bytes());
        }
        q.extend_from_slice(&[0, 0, 33, 0, 1]);
        let s = tokio::net::UdpSocket::bind(if server.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }).await.ok()?;
        s.connect(server).await.ok()?;
        s.send(&q).await.ok()?;
        let mut buf = vec![0u8; 4096];
        loop {
            let n = s.recv(&mut buf).await.ok()?;
            let b = buf.get(..n)?;
            if b.get(..2) == Some(&id) { return Some(first(b)); }
        }
    }
    fn u16_at(b: &[u8], at: usize) -> Option<usize> { Some(usize::from(*b.get(at)?) << 8 | usize::from(*b.get(at + 1)?)) }
    /// A name and the position after it. Names can point back to an earlier part of the packet.
    fn name_at(b: &[u8], mut at: usize) -> Option<(String, usize)> {
        let (mut out, mut after) = (Vec::new(), None);
        for _ in 0..128 {
            let n = usize::from(*b.get(at)?);
            if n == 0 { return Some((out.join("."), after.unwrap_or(at + 1))); }
            if n >= 192 { after = after.or(Some(at + 2)); at = u16_at(b, at)? & 0x3FFF; continue; }
            out.push(String::from_utf8_lossy(b.get(at + 1..at + 1 + n)?).into_owned());
            at += 1 + n;
        }
        None
    }
    fn first(b: &[u8]) -> Option<(String, u16)> {
        let mut at = 12;
        for _ in 0..u16_at(b, 4)? { at = name_at(b, at)?.1 + 4; }
        for _ in 0..u16_at(b, 6)? {
            at = name_at(b, at)?.1;
            let (kind, size) = (u16_at(b, at)?, u16_at(b, at + 8)?);
            if kind == 33 { return Some((name_at(b, at + 16)?.0, u16::try_from(u16_at(b, at + 14)?).ok()?)); }
            at += 10 + size;
        }
        None
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn tunnel_addresses() {
        let a = |s: &str| parse_address(s).map(|a| (a.host, a.port));
        assert_eq!(a(" survival.joinmc.link "), Ok(("survival.joinmc.link".into(), None)));
        assert_eq!(a("https://A.b.ply.gg:1234/"), Ok(("a.b.ply.gg".into(), Some(1234))));
        assert_eq!(a("a.b:00080"), Ok(("a.b".into(), Some(80))));
        for x in ["", "hello", "a b.c", "x.y:0", "x.y:70000", "x.y:99999", "x.y/../z", "-a.b", "a.b-", "a.b:1:2", "a.b:", "$(x).y", "x1://a.b", "://a.b", "a.b//", "ñ.b", "a.b:000001", "[::1]"] { assert_eq!(a(x), Err(AppError::new("badAddress")), "{x}"); }
        assert!(a(&format!("{}.b", "a".repeat(250))).is_ok());
        assert!(a(&format!("{}.b", "a".repeat(251))).is_err());
    }
    #[test]
    fn question_has_the_written_host_and_version_minus_one() {
        assert_eq!(question("a.b", 25565), [&[13, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F, 3][..], b"a.b", &[0x63, 0xDD, 1, 1, 0]].concat());
    }
    #[test]
    fn answers_from_before_1_7() {
        let b = |t: &str| { let u: Vec<u16> = t.encode_utf16().collect(); [vec![0xFF], (u.len() as u16).to_be_bytes().to_vec(), u.iter().flat_map(|x| x.to_be_bytes()).collect()].concat() };
        assert_eq!(old_answer(&b("\u{a7}1\x0078\x001.6.4\0Mi \u{a7} servidor\x002\x0020")), Some(("1.6.4".into(), 2.0, 20.0)));
        assert_eq!(old_answer(&b("Hola\u{a7}3\u{a7}10")), Some((String::new(), 3.0, 10.0)));
        for bad in [&b("x")[..], &[], &[0xFF], &[0xFF, 0, 9, 0], b"HTTP/1.1 400"] { assert_eq!(old_answer(bad), None); }
    }
    #[test]
    fn result_shape() {
        let up = PingResult::Up { version: "26.3".into(), players: 2.0, max: 10.0, ms: 5 };
        assert_eq!(serde_json::to_string(&up).unwrap(), r#"{"ok":true,"version":"26.3","players":2,"max":10,"ms":5}"#);
        assert_eq!(serde_json::to_string(&PingResult::Down(PingFailure::NotMinecraft)).unwrap(), r#"{"ok":false,"reason":"notMinecraft"}"#);
        assert_eq!(serde_json::to_string(&PingResult::Down(PingFailure::Dns)).unwrap(), r#"{"ok":false,"reason":"dns"}"#);
    }
    #[cfg(not(windows))]
    #[tokio::test]
    async fn srv_record() {
        let s = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let at = s.local_addr().unwrap();
        let serve = async {
            let mut b = [0u8; 512];
            let (n, from) = s.recv_from(&mut b).await.unwrap();
            let q = &b[..n];
            assert_eq!(&q[12..n - 4], b"\x0a_minecraft\x04_tcp\x04play\x07example\0");
            // An answer for someone else, then a CNAME, two SRV records and names that point back.
            s.send_to(&[q[0] ^ 1, q[1], 0], from).await.unwrap();
            let mut r = vec![q[0], q[1], 0x81, 0x80, 0, 1, 0, 3, 0, 0, 0, 0];
            r.extend_from_slice(&q[12..]);
            r.extend_from_slice(&[0xC0, 12, 0, 5, 0, 1, 0, 0, 0, 9, 0, 2, 0xC0, 12]);
            r.extend_from_slice(&[0xC0, 12, 0, 33, 0, 1, 0, 0, 0, 9, 0, 11, 0, 9, 0, 0, 0x1F, 0x90, 2, b'g', b'1', 0xC0, 28]);
            r.extend_from_slice(&[0xC0, 12, 0, 33, 0, 1, 0, 0, 0, 9, 0, 9, 0, 1, 0, 0, 0, 7, 0xC0, 28]);
            s.send_to(&r, from).await.unwrap();
        };
        let (_, r) = tokio::join!(serve, srv::ask(at, "_minecraft._tcp.play.example"));
        assert_eq!(r, Some(Some(("g1.play.example".into(), 8080))));
    }
}
