//! The seam between the game connection (`net_client`, game thread) and the voice thread (VOICE V2): the server's `MCRS|Voice` Hello arrives on the
//! connection and waits here for the voice engine; what the engine's link wants to send over the connection (control messages, the TCP fallback's frames)
//! waits here for the connection to take it, and the frames of packet 248 wait for the engine. Plain queues behind one mutex; the voice thread never touches
//! the connection and the connection never touches audio.

use mc_voice::control::{self, Hello, Message};
use std::net::IpAddr;
use std::sync::Mutex;

#[derive(Default)]
pub struct Bridge {
    /// The Hello of the connection's server and the address its voice socket shares with the game port.
    pub hello: Option<(Hello, IpAddr)>,
    /// Counts every new Hello and every reset, so the engine knows to rebuild its link.
    pub generation: u64,
    /// Packet 248 bodies (`Voice` payloads) from the server, for the link.
    pub tcp_in: Vec<Vec<u8>>,
    /// `MCRS|Voice` messages for the server.
    pub control_out: Vec<Vec<u8>>,
    /// `Mic` payloads for packet 248.
    pub tcp_out: Vec<Vec<u8>>,
}

pub static BRIDGE: Mutex<Bridge> = Mutex::new(Bridge { hello: None, generation: 0, tcp_in: Vec::new(), control_out: Vec::new(), tcp_out: Vec::new() });

/// A `MCRS|Voice` message from the server: the Hello starts a session (anything else is ignored; a message that does not decode too).
pub fn on_control(data: &[u8], server_ip: IpAddr) {
    if let Some(Message::Hello(h)) = control::decode(data) {
        let mut b = BRIDGE.lock().unwrap();
        b.hello = Some((h, server_ip));
        b.generation += 1;
        b.tcp_in.clear();
        b.control_out.clear();
        b.tcp_out.clear();
    }
}

/// A packet 248 from the server (a `Voice` payload).
pub fn on_tcp_voice(body: Vec<u8>) {
    let mut b = BRIDGE.lock().unwrap();
    // (only while a session exists, and never more than a second of frames per speaker piles up)
    if b.hello.is_some() && b.tcp_in.len() < 512 {
        b.tcp_in.push(body);
    }
}

/// The connection ended or a new one starts: the session is over.
pub fn reset() {
    let mut b = BRIDGE.lock().unwrap();
    if b.hello.is_some() {
        b.generation += 1;
    }
    *b = Bridge { generation: b.generation, ..Bridge::default() };
}

/// What the connection should send now: `(MCRS|Voice messages, Mic payloads for packet 248)`.
pub fn take_outgoing() -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
    let mut b = BRIDGE.lock().unwrap();
    (std::mem::take(&mut b.control_out), std::mem::take(&mut b.tcp_out))
}

/// Whether a session is waiting for (or served by) the engine.
pub fn has_session() -> bool {
    BRIDGE.lock().unwrap().hello.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hello() -> Hello {
        Hello { udp_port: 1234, session: 9, key: [1; 32], range: 48, shout_range: 112, whisper_range: 8, max_bitrate_kbps: 48 }
    }

    #[test]
    fn the_hello_starts_a_session_and_reset_ends_it_and_junk_changes_nothing() {
        // (one test: the bridge is a process-wide static)
        reset();
        let g0 = BRIDGE.lock().unwrap().generation;
        assert!(!has_session());
        on_control(&[1, 2, 3], "127.0.0.1".parse().unwrap());
        on_control(&control::encode_ready(0), "127.0.0.1".parse().unwrap());
        assert!(!has_session() && BRIDGE.lock().unwrap().generation == g0);
        on_tcp_voice(vec![1; 20]);
        assert!(BRIDGE.lock().unwrap().tcp_in.is_empty(), "no session: no frames kept");
        on_control(&hello().encode(), "10.0.0.5".parse().unwrap());
        assert!(has_session());
        assert_eq!(BRIDGE.lock().unwrap().generation, g0 + 1);
        on_tcp_voice(vec![1; 20]);
        assert_eq!(BRIDGE.lock().unwrap().tcp_in.len(), 1);
        BRIDGE.lock().unwrap().control_out.push(vec![7]);
        BRIDGE.lock().unwrap().tcp_out.push(vec![8]);
        assert_eq!(take_outgoing(), (vec![vec![7]], vec![vec![8]]));
        assert_eq!(take_outgoing(), (vec![], vec![]));
        for _ in 0..600 {
            on_tcp_voice(vec![0; 10]);
        }
        assert!(BRIDGE.lock().unwrap().tcp_in.len() <= 512);
        reset();
        assert!(!has_session());
        assert_eq!(BRIDGE.lock().unwrap().generation, g0 + 2);
        assert!(BRIDGE.lock().unwrap().tcp_in.is_empty());
    }
}
