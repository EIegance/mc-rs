//! NIO-1: the framing half of a connection, split from the handling half (`docs/decisions/pending/net-io-off-tick.md` section 2.1).
//!
//! [`ConnCodec`] is a pure state machine: bytes in ([`ConnCodec::feed`], decrypted here), [`Event`]s out ([`ConnCodec::next`]). It reads no server
//! state; the only things it needs from the tick are the answers at a *gate* (the codec stops framing there until [`ConnCodec::resume`]):
//! an id the login state does not handle ([`Event::Unparsed`]), the key reply 252 (the decryptor switch) and the 255 of a leaving player. So a
//! later transport may run the codec on a reader thread; the inline transport (`Listener::poll_at`) feeds it from the non-blocking socket and
//! applies each event at once, which is the behaviour the port had before the split.

use super::{C2S, LOGIN_IDS};
use mc_net::cfb8::Cfb8;
use mc_net::{In, NetError};
use rsa::{Pkcs1v15Encrypt, RsaPrivateKey};
use std::time::{Duration, Instant};

/// A connection's state as far as framing goes (`State::Login` / `State::Play` of the handler).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Login,
    Play,
}

/// The two RSA private-key decryptions of the key reply (252), done where the packet is framed (vanilla: on the reader thread).
/// `nonce` is only decrypted when the secret was good (a bad secret closes the connection before the nonce is looked at).
#[derive(Debug, PartialEq, Eq)]
pub struct RsaResult {
    pub secret: Result<[u8; 16], ()>,
    pub nonce: Option<Result<Vec<u8>, ()>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    /// A whole packet: `raw` is the id and then the body. `at` is when the poll that read it began (the keep-alive stamp). `rsa` is set for a
    /// 252 framed in the login phase before the key was switched on. A 252 (login phase) and a 255 are gates.
    Frame { id: u8, raw: Vec<u8>, at: Instant, rsa: Option<RsaResult> },
    /// A packet id the login state does not handle: the tick answers "Protocol error", the body is not parsed. A gate.
    Unparsed { id: u8 },
    /// The reader's exception (a bad packet id, a string too long ...): the connection closes with no packet. Terminal.
    Fail(String),
    /// The SRV-UPDATE download request (the bytes of `mc_update::proto::REQUEST_LEN`): the connection goes to the download thread. Terminal.
    ToUpdater(Vec<u8>),
}

/// What the tick tells the codec at a gate.
#[derive(Debug)]
pub enum Control {
    /// Go on in `phase`; `decrypt` is the secret the stream continues in (what is already buffered was read in the clear and is decrypted now).
    Resume { phase: Phase, decrypt: Option<[u8; 16]> },
    /// The connection is closing: nothing more is framed (what is read is only thrown away by the transport).
    Stop,
    /// NIO-2 (threaded transport): the tick moved the connection to `phase` (the login finished) while the codec runs ahead of it on a reader thread.
    /// Not an answer to a gate: a gated codec stays gated.
    SetPhase(Phase),
}

pub struct ConnCodec {
    /// Decrypted bytes read and not yet framed.
    rbuf: Vec<u8>,
    dec: Option<Cfb8>,
    phase: Phase,
    /// A handshake (2) was framed in the login phase (replaces the handler's `name.is_none()` for the SRV-UPDATE check).
    saw_handshake: bool,
    /// When bytes last arrived (the 30 s read timeout; a ping that stops in the middle is given up after 1.5 s).
    last_data: Instant,
    /// Framing waits for a [`Control`].
    gated: bool,
    /// The gate is an [`Event::Unparsed`] (the id was not framed: it can be framed again in another phase).
    gate_unparsed: bool,
    stopped: bool,
}

impl ConnCodec {
    pub fn new(now: Instant) -> Self {
        Self { rbuf: Vec::new(), dec: None, phase: Phase::Login, saw_handshake: false, last_data: now, gated: false, gate_unparsed: false, stopped: false }
    }

    /// The decrypted bytes that wait unframed.
    pub fn buffered(&self) -> usize {
        self.rbuf.len()
    }

    pub fn last_data(&self) -> Instant {
        self.last_data
    }

    /// Whether framing is waiting for the tick.
    pub fn is_gated(&self) -> bool {
        self.gated
    }

    pub fn set_phase(&mut self, phase: Phase) {
        self.phase = phase;
    }

    /// Bytes read from the socket: decrypted when the stream is, appended, and the read time noted.
    pub fn feed(&mut self, bytes: &[u8], now: Instant) {
        self.last_data = now;
        let n = self.rbuf.len();
        self.rbuf.extend_from_slice(bytes);
        if let Some(d) = &mut self.dec {
            d.decrypt(&mut self.rbuf[n..]);
        }
    }

    pub fn resume(&mut self, c: Control) {
        match c {
            Control::Resume { phase, decrypt } => {
                self.phase = phase;
                if let Some(secret) = decrypt {
                    let mut d = Cfb8::new(&secret);
                    d.decrypt(&mut self.rbuf);
                    self.dec = Some(d);
                }
                self.gated = false;
                self.gate_unparsed = false;
            }
            Control::Stop => self.stopped = true,
            Control::SetPhase(phase) => {
                self.phase = phase;
                // (an id the login state did not handle is framed again by the play state: the login that moved the phase answers that gate)
                if phase == Phase::Play && self.gate_unparsed {
                    self.gated = false;
                    self.gate_unparsed = false;
                }
            }
        }
    }

    /// How much longer a ping that arrived in pieces is waited for (None: nothing waits; the threaded reader's read timeout).
    pub fn ping_wait(&self, now: Instant) -> Option<Duration> {
        if self.gated || self.stopped || self.rbuf.first() != Some(&254) || ping_complete(&self.rbuf[1..]) {
            return None;
        }
        Duration::from_millis(1500).checked_sub(now.saturating_duration_since(self.last_data))
    }

    /// The next event of the buffered bytes, or None when more bytes (or the tick's [`Control`]) are needed. `key` is the RSA key of the
    /// listener (for the 252 of the login phase), `updates` whether SRV-UPDATE is on.
    pub fn next(&mut self, now: Instant, key: &RsaPrivateKey, updates: bool) -> Option<Event> {
        if self.gated || self.stopped || self.rbuf.is_empty() {
            return None;
        }
        let id = self.rbuf[0];
        // (the original's reader blocks for the rest of a ping that arrived in pieces, 1.5 s at most (`setSoTimeout(1500)`), then reads what it
        // has: `PingHostPacket.read` swallows the failure)
        if id == 254 && !ping_complete(&self.rbuf[1..]) && now.saturating_duration_since(self.last_data) < Duration::from_millis(1500) {
            return None;
        }
        // SRV-UPDATE: a client that wants the server's update asks for it before any handshake; the connection goes to the download thread
        if id == mc_update::proto::PACKET_ID && self.phase == Phase::Login && !self.saw_handshake && self.dec.is_none() && updates {
            if self.rbuf.len() < mc_update::proto::REQUEST_LEN {
                return None;
            }
            let request = self.rbuf[..mc_update::proto::REQUEST_LEN].to_vec();
            self.rbuf.clear();
            self.stopped = true;
            return Some(Event::ToUpdater(request));
        }
        if !C2S.contains(&id) {
            return Some(self.fail(format!("java.io.IOException: Bad packet id {id}")));
        }
        // (a state's unknown id is `handleUnknownPacket`: the login state does not parse what it will not use)
        if self.phase == Phase::Login && !LOGIN_IDS.contains(&id) {
            self.gated = true;
            self.gate_unparsed = true;
            return Some(Event::Unparsed { id });
        }
        let Some(mut p) = mc_net::create(id) else {
            return Some(self.fail(format!("java.io.IOException: Bad packet id {id}")));
        };
        let mut r = In::new(&self.rbuf[1..]);
        match p.read(&mut r) {
            Err(NetError::Eof) => return None,
            Err(e) => return Some(self.fail(format!("{e:?}"))),
            Ok(()) => {}
        }
        let used = self.rbuf.len() - r.remaining();
        let raw: Vec<u8> = self.rbuf[..used].to_vec();
        self.rbuf.drain(..used);
        let mut rsa = None;
        if self.phase == Phase::Login {
            match id {
                2 => self.saw_handshake = true,
                // the key reply: the secret is answered once (a second one, with the stream already encrypted, costs no RSA); the tick says
                // "Protocol error" to it
                252 => {
                    self.gated = true;
                    if self.dec.is_none() {
                        rsa = Some(decrypt_reply(key, &raw));
                    }
                }
                _ => {}
            }
        } else if id == 255 {
            self.gated = true;
        }
        Some(Event::Frame { id, raw, at: now, rsa })
    }

    fn fail(&mut self, why: String) -> Event {
        self.stopped = true;
        Event::Fail(why)
    }
}

/// The RSA half of the key reply: the secret (an RSA block that is a 16-byte AES key), then the nonce.
fn decrypt_reply(key: &RsaPrivateKey, raw: &[u8]) -> RsaResult {
    use mc_net::packets::ClientReply;
    use mc_net::Packet;
    let mut r = ClientReply::default();
    r.read(&mut In::new(&raw[1..])).expect("framed once already");
    let secret = match key.decrypt(Pkcs1v15Encrypt, &r.reply) {
        Ok(s) if s.len() == 16 => {
            let mut a = [0u8; 16];
            a.copy_from_slice(&s);
            Ok(a)
        }
        _ => Err(()),
    };
    if secret.is_err() {
        return RsaResult { secret, nonce: None };
    }
    let nonce = key.decrypt(Pkcs1v15Encrypt, &r.nonce).map_err(|_| ());
    RsaResult { secret, nonce: Some(nonce) }
}

/// Whether `PingHost.read` has all the bytes it reads (`body`: after the id): a short buffer is the original blocking for more.
pub(super) fn ping_complete(body: &[u8]) -> bool {
    let mut r = In::new(body);
    let mut all = || -> Result<(), NetError> {
        r.byte()?;
        r.byte()?;
        r.string(255)?;
        r.short()?;
        if r.byte()? >= 73 {
            r.string(255)?;
            r.int()?;
        }
        Ok(())
    };
    !matches!(all(), Err(NetError::Eof))
}

#[cfg(test)]
mod tests;
