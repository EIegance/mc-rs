//! Asking a server whether it offers an update, with the ordinary server-list ping (`0xFE`, as 1.6 sends it), and nothing else: no game
//! dependencies, so the launcher can do it before the game starts. The client keeps its own full server-list code for the screen.
//! The answer is not trusted (see [`crate::announce`]); it only decides whether to ask the player.

use crate::addr;
use crate::announce::Announce;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

/// How long the probe waits for the server before the game starts without it.
pub const TIMEOUT: Duration = Duration::from_millis(2500);

/// The bytes of the 1.6 server-list ping: `0xFE 0x01 0xFA "MC|PingHost" <len> <protocol 78> <host> <port>`.
pub fn request_bytes(host: &str, port: u16) -> Vec<u8> {
    fn string(out: &mut Vec<u8>, s: &str) {
        let units: Vec<u16> = s.encode_utf16().collect();
        out.extend_from_slice(&(units.len() as i16).to_be_bytes());
        for u in units {
            out.extend_from_slice(&u.to_be_bytes());
        }
    }
    let mut out = vec![254u8, 1, 250];
    string(&mut out, "MC|PingHost");
    out.extend_from_slice(&((3 + 2 * host.encode_utf16().count() + 4) as i16).to_be_bytes());
    out.push(78);
    string(&mut out, host);
    out.extend_from_slice(&i32::from(port).to_be_bytes());
    out
}

/// The text of the server's answer (the `0xFF` kick), or None when it does not answer like a Minecraft server.
pub fn fetch_text(address: &str, timeout: Duration) -> Option<String> {
    let (host, port) = addr::split_address(address);
    let addrs = addr::resolve(&host, port).ok()?;
    let mut s: TcpStream = addr::connect_first(&addrs, timeout).ok()?;
    let _ = s.set_nodelay(true);
    let _ = s.set_read_timeout(Some(timeout));
    s.write_all(&request_bytes(&host, port)).ok()?;
    let mut head = [0u8; 3];
    s.read_exact(&mut head).ok()?;
    let n = i16::from_be_bytes([head[1], head[2]]);
    if head[0] != 255 || !(0..=256).contains(&n) {
        return None;
    }
    let mut raw = vec![0u8; n as usize * 2];
    s.read_exact(&mut raw).ok()?;
    Some(raw.chunks(2).map(|c| char::from_u32(u16::from_be_bytes([c[0], c[1]]) as u32).unwrap_or('?')).collect())
}

/// The announcement in a server-list answer, if it is a 1.6 answer that has one.
pub fn announce_from_text(text: &str) -> Option<Announce> {
    let rest = text.strip_prefix('\u{a7}')?;
    let parts: Vec<String> = rest.split('\0').map(String::from).collect();
    if parts.first().map(String::as_str) != Some("1") {
        return None;
    }
    Announce::from_parts(parts.get(6..)?)
}

/// Whether the server at `address` offers an update that a build of compat `own_compat` needs.
pub fn probe(address: &str, own_compat: u32, timeout: Duration) -> Option<Announce> {
    announce_from_text(&fetch_text(address, timeout)?).filter(|a| a.needed_by(own_compat))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn answer(text: &str) -> Vec<u8> {
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut v = vec![255u8];
        v.extend_from_slice(&(units.len() as i16).to_be_bytes());
        for u in units {
            v.extend_from_slice(&u.to_be_bytes());
        }
        v
    }

    /// A server that answers one ping with `reply`; returns its address and the request bytes it saw.
    fn fake_server(reply: Vec<u8>) -> (String, std::thread::JoinHandle<Vec<u8>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let port = l.local_addr().unwrap().port();
        let h = std::thread::spawn(move || {
            let (mut st, _) = l.accept().unwrap();
            st.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut got = vec![0u8; request_bytes("127.0.0.1", port).len()];
            st.read_exact(&mut got).unwrap();
            st.write_all(&reply).unwrap();
            got
        });
        (addr, h)
    }

    #[test]
    fn a_hostname_is_probed_like_an_ip() {
        // (the launcher asks the address it saved: a hostname, with or without a port)
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let a = Announce { compat: 3, version: "0.6.24".into(), size: 5 << 20, sha256: [9; 32] };
        let reply = answer(&format!("\u{a7}1\u{0}78\u{0}1.6.4\u{0}motd\u{0}2\u{0}20{}", a.ping_suffix()));
        let h = std::thread::spawn(move || {
            let (mut st, _) = l.accept().unwrap();
            let mut got = vec![0u8; request_bytes("localhost", port).len()];
            st.read_exact(&mut got).unwrap();
            st.write_all(&reply).unwrap();
        });
        assert_eq!(probe(&format!("localhost:{port}"), 2, Duration::from_secs(5)), Some(a));
        h.join().unwrap();
    }

    #[test]
    fn the_request_is_the_1_6_ping() {
        let r = request_bytes("localhost", 25565);
        assert_eq!(&r[..3], &[254, 1, 250]);
        assert_eq!(&r[3..5], &[0, 11], "MC|PingHost is 11 characters");
        let tail = &r[5 + 22..];
        assert_eq!(i16::from_be_bytes([tail[0], tail[1]]), 3 + 18 + 4);
        assert_eq!(tail[2], 78);
        assert_eq!(&r[r.len() - 4..], &25565i32.to_be_bytes());
    }

    #[test]
    fn a_server_that_needs_a_newer_build_is_found_and_a_vanilla_one_is_not() {
        let a = Announce { compat: 3, version: "0.6.23".into(), size: 5 << 20, sha256: [7; 32] };
        let (addr, h) = fake_server(answer(&format!("\u{a7}1\u{0}78\u{0}1.6.4\u{0}motd\u{0}2\u{0}20{}", a.ping_suffix())));
        assert_eq!(probe(&addr, 2, Duration::from_secs(5)), Some(a.clone()));
        assert!(h.join().unwrap().starts_with(&[254, 1, 250]));
        // the same server for a build that is current: nothing to update
        let (addr, h) = fake_server(answer(&format!("\u{a7}1\u{0}78\u{0}1.6.4\u{0}motd\u{0}2\u{0}20{}", a.ping_suffix())));
        assert_eq!(probe(&addr, 3, Duration::from_secs(5)), None);
        h.join().unwrap();
        let (addr, h) = fake_server(answer("\u{a7}1\u{0}78\u{0}1.6.4\u{0}motd\u{0}2\u{0}20"));
        assert_eq!(probe(&addr, 1, Duration::from_secs(5)), None, "a vanilla answer announces nothing");
        h.join().unwrap();
    }

    #[test]
    fn a_dead_or_foreign_server_is_no_update() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        drop(l);
        assert_eq!(probe(&addr, 1, Duration::from_millis(500)), None, "nothing listens");
        let (addr, h) = fake_server(b"HTTP/1.1 400 nope".to_vec());
        assert_eq!(probe(&addr, 1, Duration::from_millis(500)), None);
        h.join().unwrap();
        assert_eq!(announce_from_text("motd\u{a7}2\u{a7}20"), None, "the legacy answer has none");
    }
}
