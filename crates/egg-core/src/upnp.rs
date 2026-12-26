//! Asks the router to let friends in, with UPnP. Only the router of this network is spoken to, and only while a server is online.
use crate::ports::{is_ipv4, local_addresses};
use igd_next::{aio::{tokio::{search_gateway, Tokio}, Gateway}, AddPortError, PortMappingProtocol::TCP, RemovePortError, SearchOptions};
use serde::Serialize;
use std::{net::{IpAddr, Ipv4Addr, SocketAddr}, time::Duration};

/// The router forgets the port after this many seconds, so it closes even if this app ends badly.
const LEASE: u32 = 3600;
pub const RENEW: Duration = Duration::from_secs(20 * 60);
const SEARCH: Duration = Duration::from_secs(5);
/// How many outside ports are tried when another device already has the usual one.
const PORTS: u16 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Fail {
    /// No router answered: UPnP is off or does not exist there.
    NoRouter,
    /// It answered, and said no.
    Refused,
    /// The router has no public address of its own (CG-NAT, or a router behind another). Opening a port there helps nobody.
    Shared,
    /// The server only listens on this PC.
    LocalOnly,
}
/// A port that is open now.
#[derive(Debug, Clone)]
pub struct Door { gateway: Gateway<Tokio>, local: SocketAddr, outside: SocketAddr, lease: u32 }

fn is_public(a: Ipv4Addr) -> bool {
    let o = a.octets();
    !(a.is_private() || a.is_loopback() || a.is_link_local() || a.is_unspecified() || a.is_broadcast() || a.is_multicast() || o[0] == 0 || (o[0] == 100 && (64..128).contains(&o[1])))
}
/// The addresses of this PC from which a router may be reached.
fn from_here(ip: &str) -> Vec<Ipv4Addr> {
    #[cfg(feature = "test-hooks")]
    if std::env::var_os("EGG_UPNP").is_some() { return vec![Ipv4Addr::LOCALHOST]; }
    if is_ipv4(ip) && ip != "0.0.0.0" { return ip.parse().into_iter().collect(); }
    let all = local_addresses();
    let real: Vec<_> = all.iter().filter(|a| !a.is_virtual).collect();
    (if real.is_empty() { all.iter().collect() } else { real }).into_iter().filter_map(|a| a.address.parse().ok()).collect()
}
async fn find(ip: &str) -> Option<(Gateway<Tokio>, Ipv4Addr)> {
    let asks = from_here(ip).into_iter().map(|me| Box::pin(async move {
        let mut o = SearchOptions::default();
        o.bind_addr = (me, 0).into(); o.timeout = Some(SEARCH); o.single_search_timeout = Some(SEARCH);
        #[cfg(feature = "test-hooks")]
        if let Some(at) = std::env::var("EGG_UPNP").ok().and_then(|a| a.parse().ok()) { o.broadcast_address = at; o.allowed_gateway_ips = vec![Ipv4Addr::LOCALHOST.into()]; }
        search_gateway(o).await.map(|g| (g, me)).map_err(drop)
    }));
    let asks: Vec<_> = asks.collect();
    if asks.is_empty() { return None; }
    futures_util::future::select_ok(asks).await.ok().map(|x| x.0)
}

/// Opens the port of a server. Nothing stays open when it fails.
pub async fn open(ip: &str, port: u16) -> Result<Door, Fail> {
    if ip.starts_with("127.") && !cfg!(feature = "test-hooks") { return Err(Fail::LocalOnly); }
    let (gateway, me) = find(ip).await.ok_or(Fail::NoRouter)?;
    let public = match gateway.get_external_ip().await { Ok(IpAddr::V4(a)) if is_public(a) => a, Ok(_) => return Err(Fail::Shared), Err(_) => return Err(Fail::Refused) };
    let local = SocketAddr::from((me, port));
    let mut lease = LEASE;
    for outside in port..=port.saturating_add(PORTS) {
        loop {
            match gateway.add_port(TCP, outside, local, lease, "Egg-N-Play").await {
                Ok(()) => return Ok(Door { gateway, local, outside: (public, outside).into(), lease }),
                // Some routers cannot forget by themselves. Then this app closes the port, or the next start does.
                Err(AddPortError::OnlyPermanentLeasesSupported) if lease != 0 => lease = 0,
                Err(AddPortError::PortInUse) => break,
                Err(_) => return Err(Fail::Refused),
            }
        }
    }
    Err(Fail::Refused)
}
/// A port that the router no longer has is also closed.
async fn remove(g: &Gateway<Tokio>, port: u16) -> bool { matches!(g.remove_port(TCP, port).await, Ok(()) | Err(RemovePortError::NoSuchPortMapping)) }
impl Door {
    /// What friends type.
    pub fn address(&self) -> String { if self.outside.port() == 25565 { self.outside.ip().to_string() } else { self.outside.to_string() } }
    /// The outside port, when the router would keep it for ever.
    pub fn permanent(&self) -> Option<u16> { (self.lease == 0).then(|| self.outside.port()) }
    /// False when the router no longer agrees or its address is another one.
    pub async fn renew(&self) -> bool {
        self.gateway.get_external_ip().await.is_ok_and(|a| a == self.outside.ip()) && self.gateway.add_port(TCP, self.outside.port(), self.local, self.lease, "Egg-N-Play").await.is_ok()
    }
    pub async fn close(&self) -> bool { remove(&self.gateway, self.outside.port()).await }
}
/// Closes a port that an earlier start left open.
pub async fn close_left(ip: &str, port: u16) -> bool { match find(ip).await { Some((g, _)) => remove(&g, port).await, None => false } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn addresses_that_friends_can_reach() {
        for good in ["8.8.8.8", "189.203.1.2", "100.63.0.1", "100.128.0.1", "172.32.0.1"] { assert!(good.parse().is_ok_and(is_public), "{good}"); }
        for bad in ["192.168.1.1", "10.0.0.1", "172.16.0.1", "100.64.0.1", "100.127.255.255", "127.0.0.1", "0.0.0.0", "169.254.1.1", "255.255.255.255"] { assert!(!bad.parse().is_ok_and(is_public), "{bad}"); }
    }
}
