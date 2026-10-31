//! Server addresses and their connections, shared by the update code (the launcher's check before Play, the download, the client's join-time
//! probe). A typed address is `host`, `host:port`, `ipv4`, `ipv4:port`, `[ipv6]`, `[ipv6]:port` or a bare IPv6 address; the port defaults to
//! [`DEFAULT_PORT`]. A hostname is resolved with the system resolver; IPv4 addresses are tried before IPv6 ones (as the client's join does,
//! `java.net.preferIPv6Addresses` false), each with its own timeout.

use std::io;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

/// The port of an address that names none.
pub const DEFAULT_PORT: u16 = 25565;

/// "host", "host:port", "[v6]" or "[v6]:port" to host and port (default 25565). A port that is not a number is the default too.
pub fn split_address(address: &str) -> (String, u16) {
    let a = address.trim();
    if let Some(rest) = a.strip_prefix('[') {
        if let Some(end) = rest.find(']') {
            let port = rest[end + 1..].strip_prefix(':').and_then(|p| p.trim().parse().ok()).unwrap_or(DEFAULT_PORT);
            return (rest[..end].to_string(), port);
        }
    }
    match a.rsplit_once(':') {
        // (more than one colon without brackets is a bare IPv6 address)
        Some((h, p)) if !h.contains(':') => (h.to_string(), p.trim().parse().unwrap_or(DEFAULT_PORT)),
        _ => (a.to_string(), DEFAULT_PORT),
    }
}

/// `InetAddress.getByName`: IPv4 addresses first, then IPv6 (stable within each). "localhost" resolves to `::1` and `127.0.0.1` on Windows,
/// and a server that listens on IPv4 only is not on `::1`.
pub fn ipv4_first(mut addrs: Vec<SocketAddr>) -> Vec<SocketAddr> {
    addrs.sort_by_key(|a| a.is_ipv6());
    addrs
}

/// The addresses of `host:port`, IPv4 first. An empty host means this machine. Fails when the name does not resolve.
pub fn resolve(host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    let lookup = if host.is_empty() { "127.0.0.1" } else { host };
    let addrs = ipv4_first((lookup, port).to_socket_addrs()?.collect());
    if addrs.is_empty() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "no address"));
    }
    Ok(addrs)
}

/// Connects to the first address that accepts, each one given `timeout`; the error is the first address's.
pub fn connect_first(addrs: &[SocketAddr], timeout: Duration) -> io::Result<TcpStream> {
    let mut first = None;
    for a in addrs {
        match TcpStream::connect_timeout(a, timeout) {
            Ok(s) => return Ok(s),
            Err(e) => {
                first.get_or_insert(e);
            }
        }
    }
    Err(first.unwrap_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no address")))
}

/// The human message for a server that could not be reached: "couldn't reach host:port: reason".
pub fn unreachable_message(host: &str, port: u16, reason: &io::Error) -> String {
    let text = reason.to_string();
    // (Windows and Linux both end the system messages with the OS error code: not for a player)
    let reason = match text.rfind(" (os error ") {
        Some(i) => text[..i].trim_end(),
        None => text.trim_end(),
    };
    let shown = if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") };
    format!("couldn't reach {shown}: {reason}")
}

/// Connects to the game port at `address` (see the module's address forms), trying each address with `timeout`. The error is the
/// [`unreachable_message`] for the address.
pub fn connect(address: &str, timeout: Duration) -> Result<TcpStream, String> {
    let (host, port) = split_address(address);
    let addrs = resolve(&host, port).map_err(|e| unreachable_message(&host, port, &e))?;
    connect_first(&addrs, timeout).map_err(|e| unreachable_message(&host, port, &e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr, TcpListener};

    #[test]
    fn every_address_form_splits_to_host_and_port() {
        assert_eq!(split_address("example.com"), ("example.com".into(), 25565), "a hostname without a port");
        assert_eq!(split_address("minecraft.boak.website:25570"), ("minecraft.boak.website".into(), 25570), "a hostname with a port");
        assert_eq!(split_address("192.168.1.20"), ("192.168.1.20".into(), 25565), "an IPv4 address without a port");
        assert_eq!(split_address("192.168.1.20:25570"), ("192.168.1.20".into(), 25570), "an IPv4 address with a port");
        assert_eq!(split_address("[::1]:25570"), ("::1".into(), 25570), "an IPv6 address in brackets with a port");
        assert_eq!(split_address("[::1]"), ("::1".into(), 25565), "an IPv6 address in brackets without a port");
        assert_eq!(split_address("::1"), ("::1".into(), 25565), "a bare IPv6 address has no port");
        assert_eq!(split_address("fe80::1:25570"), ("fe80::1:25570".into(), 25565), "a bare IPv6 address is not split at its colons");
        assert_eq!(split_address("  host:25570  "), ("host".into(), 25570), "spaces around it are not part of it");
        assert_eq!(split_address("host:bad"), ("host".into(), 25565), "a port that is not a number is the default");
        assert_eq!(split_address("host:"), ("host".into(), 25565));
    }

    #[test]
    fn ipv4_comes_before_ipv6() {
        let v6: SocketAddr = (Ipv6Addr::LOCALHOST, 25565).into();
        let v4: SocketAddr = (Ipv4Addr::LOCALHOST, 25565).into();
        let v4b: SocketAddr = (Ipv4Addr::new(10, 0, 0, 2), 25565).into();
        assert_eq!(ipv4_first(vec![v6, v4, v4b]), vec![v4, v4b, v6], "stable among the IPv4 ones");
    }

    #[test]
    fn localhost_with_a_port_resolves_and_connects_to_an_ipv4_listener() {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        let s = connect(&format!("localhost:{port}"), Duration::from_secs(5)).expect("the hostname reaches the listener");
        assert_eq!(s.peer_addr().unwrap().port(), port);
        let _accepted = l.accept().unwrap();
        let s = connect(&format!("127.0.0.1:{port}"), Duration::from_secs(5)).expect("the IPv4 form too");
        drop(s);
        // (a dead port: refused at once, and the message names the address without OS codes)
        let dead = {
            let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            l.local_addr().unwrap().port()
        };
        let e = connect(&format!("localhost:{dead}"), Duration::from_secs(5)).unwrap_err();
        assert!(e.starts_with(&format!("couldn't reach localhost:{dead}: ")), "{e}");
        assert!(!e.contains("os error"), "{e}");
    }

    #[test]
    fn a_dead_first_address_falls_through_to_the_next() {
        let live = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let dead_port = {
            let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            l.local_addr().unwrap().port()
        };
        let dead: SocketAddr = (Ipv4Addr::LOCALHOST, dead_port).into();
        let alive = live.local_addr().unwrap();
        assert!(connect_first(&[dead, alive], Duration::from_secs(5)).is_ok());
        assert_eq!(connect_first(&[dead, dead], Duration::from_secs(5)).unwrap_err().kind(), io::ErrorKind::ConnectionRefused);
        assert_eq!(connect_first(&[], Duration::from_secs(1)).unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn the_message_is_for_a_player() {
        let e = io::Error::new(io::ErrorKind::Other, "No such host is known. (os error 11001)");
        assert_eq!(unreachable_message("minecraft.boak.website", 25565, &e), "couldn't reach minecraft.boak.website:25565: No such host is known.");
        let e = io::Error::new(io::ErrorKind::TimedOut, "timed out");
        assert_eq!(unreachable_message("::1", 25570, &e), "couldn't reach [::1]:25570: timed out");
    }
}
