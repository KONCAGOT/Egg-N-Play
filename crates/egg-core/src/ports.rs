//! Addresses of this PC and free ports.
use crate::jsstr::js_num_text;
use serde::Serialize;
use std::{io::ErrorKind, net::{Ipv4Addr, TcpListener}};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocalAddress { pub address: String, pub label: String, #[serde(rename = "virtual")] pub is_virtual: bool }

const VIRTUAL: [&str; 16] = ["virtual", "vethernet", "vmware", "vbox", "hyper-v", "wsl", "docker", "tailscale", "zerotier", "hamachi", "radmin", "tap", "tun", "vpn", "wintun", "playit"];
/// IPv4 addresses that this PC really has right now. Real adapters come before virtual ones.
pub fn local_addresses() -> Vec<LocalAddress> { sort_addresses(adapters()) }
fn sort_addresses(all: Vec<(String, Ipv4Addr)>) -> Vec<LocalAddress> {
    let mut out: Vec<_> = all.into_iter().filter(|(_, a)| !a.is_loopback() && !a.is_link_local()).map(|(label, a)| {
        let low = label.to_ascii_lowercase();
        LocalAddress { is_virtual: VIRTUAL.iter().any(|v| low.contains(v)) || a.octets()[0] == 100, address: a.to_string(), label }
    }).collect();
    out.sort_by_key(|a| a.is_virtual);
    out
}
/// Name and address of every adapter in use, in the order of the system: the first real one is the address shown to friends.
#[cfg(windows)]
fn adapters() -> Vec<(String, Ipv4Addr)> {
    use windows::Win32::{
        Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS},
        NetworkManagement::{IpHelper::{GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH}, Ndis::IfOperStatusUp},
        Networking::WinSock::{AF_INET, SOCKADDR_IN},
    };
    let mut out = Vec::new();
    let mut size = 32 * 1024u32;
    for _ in 0..4 {
        // u64 keeps the alignment that the structures need.
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        let first = buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: `first` points to `size` writable bytes.
        let code = unsafe { GetAdaptersAddresses(u32::from(AF_INET.0), GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER, None, Some(first), &mut size) };
        if code == ERROR_BUFFER_OVERFLOW.0 { continue; }
        if code != ERROR_SUCCESS.0 { break; }
        // SAFETY: on success every pointer of the lists is null or points inside `buf`, which outlives this block.
        unsafe {
            let mut next = first.cast_const();
            while let Some(adapter) = next.as_ref() {
                next = adapter.Next;
                if adapter.OperStatus != IfOperStatusUp { continue; }
                let label = if adapter.FriendlyName.is_null() { String::new() } else { String::from_utf16_lossy(adapter.FriendlyName.as_wide()) };
                let mut unicast = adapter.FirstUnicastAddress.cast_const();
                while let Some(u) = unicast.as_ref() {
                    unicast = u.Next;
                    if u.Address.lpSockaddr.as_ref().is_some_and(|s| s.sa_family == AF_INET) {
                        let a = u.Address.lpSockaddr.cast::<SOCKADDR_IN>().read_unaligned();
                        out.push((label.clone(), Ipv4Addr::from(a.sin_addr.S_un.S_addr.to_ne_bytes())));
                    }
                }
            }
        }
        break;
    }
    out
}
#[cfg(not(windows))]
fn adapters() -> Vec<(String, Ipv4Addr)> {
    let Ok(all) = sysinfo::Networks::new_with_refreshed_list() else { return Vec::new() };
    let mut out: Vec<_> = all.iter().flat_map(|(name, n)| n.ip_networks().iter().filter_map(|i| match i.addr { std::net::IpAddr::V4(a) => Some((name.to_string_lossy().into_owned(), a)), _ => None })).collect();
    out.sort();
    out
}

pub fn is_ipv4(s: &str) -> bool { s.parse::<Ipv4Addr>().is_ok() }
fn listens_everywhere(ip: &str) -> bool { ip.is_empty() || ip == "0.0.0.0" }
pub fn owns_address(ip: &str) -> bool { listens_everywhere(ip) || ip.starts_with("127.") || local_addresses().iter().any(|a| a.address == ip) }

/// Two servers clash when they share a port and one of them listens everywhere or both use the same address.
/// Ports are JavaScript numbers here because a file may hold anything.
pub fn binds_overlap(a: (&str, f64), b: (&str, f64)) -> bool { a.1 == b.1 && (listens_everywhere(a.0) || listens_everywhere(b.0) || a.0 == b.0) }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Bind { Ok, InUse, NotMine }
pub async fn can_bind(ip: &str, port: u16) -> Bind {
    // One at a time: two of these questions about the same port would find each other, and say that another program has it.
    static ASKING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _turn = ASKING.lock().await;
    // The plain one of the system: on Windows, the one of tokio may keep the port for a moment after it is closed.
    match TcpListener::bind((if ip.is_empty() { "0.0.0.0" } else { ip }, port)) {
        Ok(_) => Bind::Ok,
        Err(e) if e.kind() == ErrorKind::AddrNotAvailable => Bind::NotMine,
        Err(_) => Bind::InUse,
    }
}
pub const DEFAULT_PORT: u16 = 25565;
/// First port from `start` that no server has and that can be opened.
pub async fn suggest_port(taken: &[f64], start: u16) -> u16 {
    for p in start..65535 { if !taken.contains(&f64::from(p)) && can_bind("", p).await == Bind::Ok { return p; } }
    start
}
/// What friends on the same network should type. None when the server only listens on this PC.
pub fn lan_address(ip: &str, port: f64) -> Option<String> {
    if ip.starts_with("127.") { return None; }
    let host = if listens_everywhere(ip) { local_addresses().into_iter().next()?.address } else { ip.to_owned() };
    Some(if port == f64::from(DEFAULT_PORT) { host } else { format!("{host}:{}", js_num_text(port)) })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test(flavor = "multi_thread")]
    async fn asking_twice_at_once() {
        // Below the ports that the system gives to any program, so no other test has it.
        let port = (21_000..30_000).find(|p| TcpListener::bind(("0.0.0.0", *p)).is_ok()).unwrap();
        let all: Vec<_> = (0..200).map(|_| tokio::spawn(async move { can_bind("", port).await })).collect();
        for a in all { assert_eq!(a.await.unwrap(), Bind::Ok); }
    }
    #[test]
    fn real_adapters_first() {
        let ip = |a, b, c, d| Ipv4Addr::new(a, b, c, d);
        let all = vec![("vEthernet (WSL)".into(), ip(172, 20, 0, 1)), ("Loopback".into(), ip(127, 0, 0, 1)), ("Wi-Fi".into(), ip(192, 168, 1, 5)), ("Ethernet".into(), ip(100, 64, 0, 3)), ("Ethernet 2".into(), ip(169, 254, 1, 1)), ("Ethernet 3".into(), ip(10, 0, 0, 2)), ("Tailscale".into(), ip(10, 9, 0, 2))];
        let got: Vec<_> = sort_addresses(all).into_iter().map(|a| (a.address, a.is_virtual)).collect();
        assert_eq!(got, [("192.168.1.5".into(), false), ("10.0.0.2".into(), false), ("172.20.0.1".into(), true), ("100.64.0.3".into(), true), ("10.9.0.2".into(), true)]);
    }
}
