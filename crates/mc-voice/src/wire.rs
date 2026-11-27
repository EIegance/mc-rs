//! The voice datagram (PLAN section 2.1, VOICE slice V2): `[0x56 'V'][ver u8][type u8][session u32][counter u64][ChaCha20-Poly1305(payload) + 16 B tag]`, all
//! numbers big endian. The nonce is the direction (0 client to server, 1 server to client), three zero bytes and the counter; the header is the AAD.
//!
//! - **Authentication is the encryption**: a datagram whose tag does not verify under the session's key is dropped without a reply (no amplification).
//! - **Replay**: a 64-entry sliding window per direction ([`ReplayWindow`]); the window moves only after the tag verified, so a forger cannot push it.
//! - The key (32 random bytes) and the session id are handed over the encrypted game connection ([`crate::control`]); they die with that connection.
//!
//! Payloads (before sealing): `Ping` / `Pong` `[nonce u64]`; `Mic` (client to server) `[seq u32][flags u8][opus...]`; `Voice` (server to client)
//! `[speaker i32][seq u32][flags u8][opus...]`. The TCP fallback carries the same `Mic` / `Voice` bodies in packet 248 (not sealed again: the game connection is
//! encrypted already).

use chacha20poly1305::aead::{AeadInPlace, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce, Tag};

pub const MAGIC: u8 = 0x56;
pub const VERSION: u8 = 1;
/// `magic, version, type, session, counter`.
pub const HEADER_LEN: usize = 1 + 1 + 1 + 4 + 8;
pub const TAG_LEN: usize = 16;
/// The largest datagram either side sends or accepts (under a typical MTU).
pub const MAX_DATAGRAM: usize = 1200;
/// The largest Opus packet a frame may carry (a sealed `Voice` stays under [`MAX_DATAGRAM`]).
pub const MAX_OPUS: usize = 1000;
pub const KEY_LEN: usize = 32;

/// The frame flags beyond [`crate::jitter::FLAG_END`] (bit 0): bit 1 marks a whisper (V4, set by the speaker's client).
pub const FLAG_WHISPER: u8 = 2;
/// Bit 2, set by the **server** on a copy for a listener who hears the speaker only because they share a group (out of the proximity range or in another
/// dimension): the listener plays it centred, as the speaker's place does not matter. A client's own bit 2 is ignored (the relay clears it).
pub const FLAG_GROUP: u8 = 4;

/// The type byte of a datagram.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ping = 1,
    Pong = 2,
    Mic = 3,
    Voice = 4,
}

impl Kind {
    fn from_byte(b: u8) -> Option<Kind> {
        match b {
            1 => Some(Kind::Ping),
            2 => Some(Kind::Pong),
            3 => Some(Kind::Mic),
            4 => Some(Kind::Voice),
            _ => None,
        }
    }
}

/// Which way a datagram goes (the first byte of the nonce, so the two directions never reuse a nonce under one key).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    ToServer = 0,
    ToClient = 1,
}

impl Dir {
    fn other(self) -> Dir {
        match self {
            Dir::ToServer => Dir::ToClient,
            Dir::ToClient => Dir::ToServer,
        }
    }
}

/// Why a datagram was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireError {
    /// Shorter than a header and a tag, longer than [`MAX_DATAGRAM`], or not ours (magic / version).
    Malformed,
    /// Another session id than this one's.
    WrongSession,
    /// The tag did not verify (a tampered, forged or wrongly keyed datagram).
    BadTag,
    /// A counter already seen, or too old for the window.
    Replay,
    /// A type byte this version does not know.
    UnknownKind,
}

/// The sliding window of counters seen (RFC 4303 style, 64 entries).
#[derive(Clone, Debug, Default)]
pub struct ReplayWindow {
    newest: u64,
    bits: u64,
    any: bool,
}

impl ReplayWindow {
    /// Whether `counter` is new (not yet accepted and not older than the window).
    pub fn check(&self, counter: u64) -> bool {
        if !self.any || counter > self.newest {
            return true;
        }
        let behind = self.newest - counter;
        behind < 64 && self.bits & (1u64 << behind) == 0
    }

    /// Marks `counter` seen (call after [`ReplayWindow::check`] and the tag).
    pub fn accept(&mut self, counter: u64) {
        if !self.any {
            self.any = true;
            self.newest = counter;
            self.bits = 1;
        } else if counter > self.newest {
            let shift = counter - self.newest;
            self.bits = if shift >= 64 { 0 } else { self.bits << shift };
            self.bits |= 1;
            self.newest = counter;
        } else {
            let behind = self.newest - counter;
            if behind < 64 {
                self.bits |= 1u64 << behind;
            }
        }
    }
}

/// The session id of a datagram (before its key is known: the server looks the session up by it), or `None` if it is not one of ours.
pub fn peek_session(d: &[u8]) -> Option<u32> {
    if d.len() < HEADER_LEN + TAG_LEN || d.len() > MAX_DATAGRAM || d[0] != MAGIC || d[1] != VERSION {
        return None;
    }
    Some(u32::from_be_bytes([d[3], d[4], d[5], d[6]]))
}

/// One end of a voice session: the key, the session id, the direction this end sends, the send counter and the receive window.
pub struct Session {
    pub id: u32,
    cipher: ChaCha20Poly1305,
    send: Dir,
    counter: u64,
    window: ReplayWindow,
}

fn nonce(dir: Dir, counter: u64) -> Nonce {
    let mut n = [0u8; 12];
    n[0] = dir as u8;
    n[4..].copy_from_slice(&counter.to_be_bytes());
    *Nonce::from_slice(&n)
}

impl Session {
    /// `send` is the direction this end's datagrams go: the client's [`Dir::ToServer`], the server's [`Dir::ToClient`].
    pub fn new(id: u32, key: &[u8; KEY_LEN], send: Dir) -> Session {
        Session { id, cipher: ChaCha20Poly1305::new(Key::from_slice(key)), send, counter: 0, window: ReplayWindow::default() }
    }

    /// A session that continues at send counter `counter` (a rebuilt link of a session the server still holds: counters are never reused under one key).
    pub fn with_counter(id: u32, key: &[u8; KEY_LEN], send: Dir, counter: u64) -> Session {
        Session { counter, ..Session::new(id, key, send) }
    }

    /// The datagram for `payload` appended to `out` (header, ciphertext, tag). The counter increases by one per datagram.
    pub fn seal(&mut self, kind: Kind, payload: &[u8], out: &mut Vec<u8>) {
        let counter = self.counter;
        self.counter += 1;
        let start = out.len();
        out.push(MAGIC);
        out.push(VERSION);
        out.push(kind as u8);
        out.extend_from_slice(&self.id.to_be_bytes());
        out.extend_from_slice(&counter.to_be_bytes());
        let header_end = out.len();
        out.extend_from_slice(payload);
        let (head, body) = out[start..].split_at_mut(header_end - start);
        let tag = self.cipher.encrypt_in_place_detached(&nonce(self.send, counter), head, body).expect("a datagram is far below the AEAD limit");
        out.extend_from_slice(&tag);
    }

    /// Verifies and opens a datagram into `payload` (replaced). The replay window moves only when the tag verified.
    pub fn open(&mut self, d: &[u8], payload: &mut Vec<u8>) -> Result<Kind, WireError> {
        let id = peek_session(d).ok_or(WireError::Malformed)?;
        if id != self.id {
            return Err(WireError::WrongSession);
        }
        let kind = Kind::from_byte(d[2]).ok_or(WireError::UnknownKind)?;
        let counter = u64::from_be_bytes(d[7..15].try_into().expect("8 bytes"));
        if !self.window.check(counter) {
            return Err(WireError::Replay);
        }
        let (head, rest) = d.split_at(HEADER_LEN);
        let (body, tag) = rest.split_at(rest.len() - TAG_LEN);
        payload.clear();
        payload.extend_from_slice(body);
        self.cipher
            .decrypt_in_place_detached(&nonce(self.send.other(), counter), head, payload, Tag::from_slice(tag))
            .map_err(|_| WireError::BadTag)?;
        self.window.accept(counter);
        Ok(kind)
    }

    /// The counter the next datagram carries.
    pub fn next_counter(&self) -> u64 {
        self.counter
    }
}

/// `Mic` payload (client to server): `[seq u32][flags u8][opus]`.
pub fn mic_payload(seq: u32, flags: u8, opus: &[u8], out: &mut Vec<u8>) {
    out.clear();
    out.extend_from_slice(&seq.to_be_bytes());
    out.push(flags);
    out.extend_from_slice(opus);
}

/// Parses a `Mic` payload: `(seq, flags, opus)`.
pub fn parse_mic(p: &[u8]) -> Option<(u32, u8, &[u8])> {
    if p.len() < 6 || p.len() - 5 > MAX_OPUS {
        return None;
    }
    Some((u32::from_be_bytes([p[0], p[1], p[2], p[3]]), p[4], &p[5..]))
}

/// `Voice` payload (server to client): `[speaker i32][seq u32][flags u8][opus]`.
pub fn voice_payload(speaker: i32, seq: u32, flags: u8, opus: &[u8], out: &mut Vec<u8>) {
    out.clear();
    out.extend_from_slice(&speaker.to_be_bytes());
    out.extend_from_slice(&seq.to_be_bytes());
    out.push(flags);
    out.extend_from_slice(opus);
}

/// One voice frame as the listener receives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceIn {
    pub speaker: i32,
    pub seq: u32,
    pub flags: u8,
    pub data: Vec<u8>,
}

/// Parses a `Voice` payload.
pub fn parse_voice(p: &[u8]) -> Option<VoiceIn> {
    if p.len() < 10 || p.len() - 9 > MAX_OPUS {
        return None;
    }
    Some(VoiceIn { speaker: i32::from_be_bytes([p[0], p[1], p[2], p[3]]), seq: u32::from_be_bytes([p[4], p[5], p[6], p[7]]), flags: p[8], data: p[9..].to_vec() })
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u8; 32] = [7; 32];

    fn pair() -> (Session, Session) {
        (Session::new(0xA1B2_C3D4, &KEY, Dir::ToServer), Session::new(0xA1B2_C3D4, &KEY, Dir::ToClient))
    }

    #[test]
    fn a_datagram_round_trips_in_both_directions() {
        let (mut client, mut server) = pair();
        let mut d = Vec::new();
        client.seal(Kind::Mic, b"hello voice", &mut d);
        assert_eq!(d.len(), HEADER_LEN + 11 + TAG_LEN);
        assert_eq!(peek_session(&d), Some(0xA1B2_C3D4));
        let mut p = Vec::new();
        assert_eq!(server.open(&d, &mut p), Ok(Kind::Mic));
        assert_eq!(p, b"hello voice");
        let mut back = Vec::new();
        server.seal(Kind::Voice, b"reply", &mut back);
        assert_eq!(client.open(&back, &mut p), Ok(Kind::Voice));
        assert_eq!(p, b"reply");
    }

    #[test]
    fn a_resumed_session_continues_the_counter_and_never_reuses_a_nonce() {
        let (mut client, mut server) = pair();
        let (mut d, mut p) = (Vec::new(), Vec::new());
        for _ in 0..100 {
            d.clear();
            client.seal(Kind::Mic, b"x", &mut d);
            assert_eq!(server.open(&d, &mut p), Ok(Kind::Mic));
        }
        let mut again = Session::with_counter(0xA1B2_C3D4, &KEY, Dir::ToServer, client.next_counter());
        assert_eq!(again.next_counter(), 100);
        d.clear();
        again.seal(Kind::Mic, b"y", &mut d);
        assert_eq!(server.open(&d, &mut p), Ok(Kind::Mic), "the server's window takes the continued counter");
        let mut restarted = Session::new(0xA1B2_C3D4, &KEY, Dir::ToServer);
        d.clear();
        restarted.seal(Kind::Mic, b"z", &mut d);
        assert_eq!(server.open(&d, &mut p), Err(WireError::Replay), "counter 0 again is a replay");
    }

    #[test]
    fn the_payload_is_encrypted_on_the_wire() {
        let (mut client, _) = pair();
        let mut d = Vec::new();
        client.seal(Kind::Mic, &[0u8; 64], &mut d);
        assert!(d[HEADER_LEN..d.len() - TAG_LEN].iter().any(|b| *b != 0), "a run of zeros would show the plaintext");
        // the same payload twice differs (the counter is in the nonce)
        let mut d2 = Vec::new();
        client.seal(Kind::Mic, &[0u8; 64], &mut d2);
        assert_ne!(d[HEADER_LEN..], d2[HEADER_LEN..]);
    }

    #[test]
    fn a_tampered_datagram_is_rejected_whatever_byte_changed() {
        let (mut client, mut server) = pair();
        let mut d = Vec::new();
        client.seal(Kind::Mic, b"some opus bytes here", &mut d);
        let mut p = Vec::new();
        for i in 0..d.len() {
            let mut bad = d.clone();
            bad[i] ^= 0x01;
            let r = server.open(&bad, &mut p);
            assert!(r.is_err(), "byte {i} flipped was accepted");
        }
        // the original still opens: a failed attempt moved nothing
        assert_eq!(server.open(&d, &mut p), Ok(Kind::Mic));
    }

    #[test]
    fn a_wrong_key_does_not_open_and_a_wrong_direction_neither() {
        let (mut client, _) = pair();
        let mut d = Vec::new();
        client.seal(Kind::Ping, &[1, 2, 3, 4, 5, 6, 7, 8], &mut d);
        let mut other = Session::new(0xA1B2_C3D4, &[8; 32], Dir::ToClient);
        let mut p = Vec::new();
        assert_eq!(other.open(&d, &mut p), Err(WireError::BadTag));
        // a client's own datagram reflected back at it (same direction nonce) is refused
        let mut client2 = Session::new(0xA1B2_C3D4, &KEY, Dir::ToServer);
        assert_eq!(client2.open(&d, &mut p), Err(WireError::BadTag));
        let mut wrong_session = Session::new(1, &KEY, Dir::ToClient);
        assert_eq!(wrong_session.open(&d, &mut p), Err(WireError::WrongSession));
    }

    #[test]
    fn a_replayed_datagram_is_dropped_but_reordering_inside_the_window_is_fine() {
        let (mut client, mut server) = pair();
        let ds: Vec<Vec<u8>> = (0..5)
            .map(|i| {
                let mut d = Vec::new();
                client.seal(Kind::Mic, &[i], &mut d);
                d
            })
            .collect();
        let mut p = Vec::new();
        for i in [2usize, 0, 4, 1, 3] {
            assert_eq!(server.open(&ds[i], &mut p), Ok(Kind::Mic), "datagram {i}");
            assert_eq!(p, [i as u8]);
        }
        for d in &ds {
            assert_eq!(server.open(d, &mut p), Err(WireError::Replay));
        }
    }

    #[test]
    fn a_counter_older_than_the_window_is_dropped() {
        let (mut client, mut server) = pair();
        let first = {
            let mut d = Vec::new();
            client.seal(Kind::Mic, b"x", &mut d);
            d
        };
        let mut p = Vec::new();
        for _ in 0..70 {
            let mut d = Vec::new();
            client.seal(Kind::Mic, b"y", &mut d);
            assert!(server.open(&d, &mut p).is_ok());
        }
        assert_eq!(server.open(&first, &mut p), Err(WireError::Replay));
    }

    #[test]
    fn the_window_does_not_move_for_a_forged_datagram() {
        let (mut client, mut server) = pair();
        let mut d = Vec::new();
        client.seal(Kind::Mic, b"real", &mut d);
        // a forgery with a huge counter (header only changed): the tag fails, the window stays
        let mut forged = d.clone();
        forged[7..15].copy_from_slice(&(1u64 << 40).to_be_bytes());
        let mut p = Vec::new();
        assert_eq!(server.open(&forged, &mut p), Err(WireError::BadTag));
        assert_eq!(server.open(&d, &mut p), Ok(Kind::Mic));
    }

    #[test]
    fn garbage_and_short_datagrams_are_malformed_not_a_panic() {
        let (_, mut server) = pair();
        let mut p = Vec::new();
        let cases: Vec<Vec<u8>> = vec![vec![], vec![0x56], vec![0x56, 1, 3], vec![0u8; 40], vec![0x56; 31], vec![0x56; 2000]];
        for d in &cases {
            assert!(server.open(d, &mut p).is_err());
        }
        let mut wrong_version = vec![0x56, 9, 3];
        wrong_version.extend_from_slice(&[0; 40]);
        assert_eq!(peek_session(&wrong_version), None);
        // an unknown type byte with a good session
        let (mut client, _) = pair();
        let mut d = Vec::new();
        client.seal(Kind::Mic, b"abc", &mut d);
        d[2] = 99;
        assert_eq!(server.open(&d, &mut p), Err(WireError::UnknownKind));
    }

    #[test]
    fn the_replay_window_unit() {
        let mut w = ReplayWindow::default();
        assert!(w.check(0));
        w.accept(10);
        assert!(!w.check(10) && w.check(11) && w.check(9) && w.check(0));
        w.accept(9);
        assert!(!w.check(9));
        w.accept(200);
        assert!(!w.check(10), "out of the window now");
        assert!(w.check(199) && !w.check(200));
        // a jump of 64 or more clears the bitmap
        w.accept(264);
        assert!(w.check(263) && !w.check(264) && !w.check(200));
    }

    #[test]
    fn payload_codecs_round_trip_and_refuse_junk() {
        let mut b = Vec::new();
        mic_payload(0xDEAD_BEEF, 3, b"opus", &mut b);
        assert_eq!(parse_mic(&b), Some((0xDEAD_BEEF, 3, &b"opus"[..])));
        assert_eq!(parse_mic(&b[..5]), None, "no opus bytes");
        voice_payload(-7, 42, FLAG_WHISPER, b"zz", &mut b);
        assert_eq!(parse_voice(&b), Some(VoiceIn { speaker: -7, seq: 42, flags: 2, data: b"zz".to_vec() }));
        assert_eq!(parse_voice(&b[..9]), None);
        assert_eq!(parse_voice(&[]), None);
        assert_eq!(parse_mic(&vec![0; 5 + MAX_OPUS + 1]), None);
    }

    /// RFC 8439 section 2.8.2 test vector: the AEAD construction itself (our nonce layout is a different thing; this guards the crate's wiring).
    #[test]
    fn the_cipher_is_chacha20_poly1305() {
        let key: [u8; 32] = core::array::from_fn(|i| 0x80 + i as u8);
        let nonce_bytes: [u8; 12] = [0x07, 0, 0, 0, 0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47];
        let aad = [0x50, 0x51, 0x52, 0x53, 0xc0, 0xc1, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7];
        let mut buf = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.".to_vec();
        let c = ChaCha20Poly1305::new(Key::from_slice(&key));
        let tag = c.encrypt_in_place_detached(Nonce::from_slice(&nonce_bytes), &aad, &mut buf).unwrap();
        assert_eq!(&buf[..8], &[0xd3, 0x1a, 0x8d, 0x34, 0x64, 0x8e, 0x60, 0xdb]);
        assert_eq!(tag.as_slice(), &[0x1a, 0xe1, 0x0b, 0x59, 0x4f, 0x09, 0xe2, 0x6a, 0x7e, 0x90, 0x2e, 0xcb, 0xd0, 0x60, 0x06, 0x91]);
    }
}
