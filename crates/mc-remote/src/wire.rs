//! Framing: the clear prelude, length-prefixed handshake messages, and the encrypted transport frames
//! (`u8 kind | u32 BE stream | payload`, one Noise transport message each).

use crate::error::{Error, Result};
use serde_json::Value;
use snow::StatelessTransportState;
use std::io::{self, Read, Write};
use std::sync::Arc;

pub const MAGIC: [u8; 4] = *b"MCRA";
pub const MIN_VERSION: u16 = 1;
pub const MAX_VERSION: u16 = 1;
pub const MODE_PAIR: u8 = 1;
pub const MODE_SESSION: u8 = 2;

pub const MAX_NOISE_MSG: usize = 65535;
pub const TAG_LEN: usize = 16;
/// Largest plaintext of one transport message.
pub const MAX_PLAIN: usize = MAX_NOISE_MSG - TAG_LEN;
pub const FRAME_HEADER: usize = 5;
pub const MAX_PAYLOAD: usize = MAX_PLAIN - FRAME_HEADER;
/// Largest DATA payload.
pub const MAX_DATA: usize = 65_000;
/// Largest JSON payload (one frame, with room to spare).
pub const MAX_JSON: usize = 60 * 1024;
/// Initial per-stream flow-control credit (each direction).
pub const INITIAL_CREDIT: u64 = 1024 * 1024;

pub mod kind {
    pub const REQ: u8 = 1;
    pub const RES: u8 = 2;
    pub const EVENT: u8 = 3;
    pub const DATA: u8 = 4;
    pub const END: u8 = 5;
    pub const CANCEL: u8 = 6;
    pub const CREDIT: u8 = 7;
    pub const PING: u8 = 8;
    pub const PONG: u8 = 9;
}

/// The clear first message of the client; also (with the agent's answer) the Noise prologue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prelude {
    pub mode: u8,
    pub min: u16,
    pub max: u16,
}

impl Prelude {
    pub fn to_bytes(&self) -> [u8; 9] {
        let mut b = [0u8; 9];
        b[..4].copy_from_slice(&MAGIC);
        b[4] = self.mode;
        b[5..7].copy_from_slice(&self.min.to_be_bytes());
        b[7..9].copy_from_slice(&self.max.to_be_bytes());
        b
    }

    pub fn from_bytes(b: &[u8; 9]) -> Result<Prelude> {
        if b[..4] != MAGIC {
            return Err(Error::Protocol("bad magic".into()));
        }
        if b[4] != MODE_PAIR && b[4] != MODE_SESSION {
            return Err(Error::Protocol("bad mode".into()));
        }
        Ok(Prelude { mode: b[4], min: u16::from_be_bytes([b[5], b[6]]), max: u16::from_be_bytes([b[7], b[8]]) })
    }
}

/// The version both sides speak, or `None`.
pub fn choose_version(min: u16, max: u16) -> Option<u16> {
    let chosen = max.min(MAX_VERSION);
    (chosen >= min.max(MIN_VERSION)).then_some(chosen)
}

pub fn prologue(prelude: &[u8; 9], answer: &[u8; 6]) -> [u8; 15] {
    let mut p = [0u8; 15];
    p[..9].copy_from_slice(prelude);
    p[9..].copy_from_slice(answer);
    p
}

/// `u16 BE length` + bytes (a handshake message).
pub fn write_msg<W: Write>(w: &mut W, msg: &[u8]) -> io::Result<()> {
    if msg.len() > MAX_NOISE_MSG {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "message too long"));
    }
    let mut buf = Vec::with_capacity(2 + msg.len());
    buf.extend_from_slice(&(msg.len() as u16).to_be_bytes());
    buf.extend_from_slice(msg);
    w.write_all(&buf)
}

pub fn read_msg<R: Read>(r: &mut R) -> io::Result<Vec<u8>> {
    let mut l = [0u8; 2];
    r.read_exact(&mut l)?;
    let mut buf = vec![0u8; u16::from_be_bytes(l) as usize];
    r.read_exact(&mut buf)?;
    Ok(buf)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub kind: u8,
    pub stream: u32,
    pub payload: Vec<u8>,
}

impl Frame {
    pub fn new(kind: u8, stream: u32, payload: Vec<u8>) -> Frame {
        Frame { kind, stream, payload }
    }

    pub fn empty(kind: u8, stream: u32) -> Frame {
        Frame { kind, stream, payload: Vec::new() }
    }

    pub fn json(kind: u8, stream: u32, v: &Value) -> Result<Frame> {
        let payload = serde_json::to_vec(v)?;
        if payload.len() > MAX_JSON {
            return Err(Error::Protocol(format!("json payload of {} bytes exceeds {}", payload.len(), MAX_JSON)));
        }
        Ok(Frame { kind, stream, payload })
    }

    pub fn parse_json(&self) -> Result<Value> {
        Ok(serde_json::from_slice(&self.payload)?)
    }

    fn encode(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(FRAME_HEADER + self.payload.len());
        b.push(self.kind);
        b.extend_from_slice(&self.stream.to_be_bytes());
        b.extend_from_slice(&self.payload);
        b
    }

    fn decode(b: &[u8]) -> Result<Frame> {
        if b.len() < FRAME_HEADER {
            return Err(Error::Protocol("short frame".into()));
        }
        Ok(Frame { kind: b[0], stream: u32::from_be_bytes([b[1], b[2], b[3], b[4]]), payload: b[FRAME_HEADER..].to_vec() })
    }
}

/// Encrypts frames; the nonce is a counter, so a replayed or reordered message fails to decrypt on the other side.
pub struct Sealer {
    st: Arc<StatelessTransportState>,
    nonce: u64,
}

/// Decrypts frames (strictly in order).
pub struct Opener {
    st: Arc<StatelessTransportState>,
    nonce: u64,
}

pub fn split(st: StatelessTransportState) -> (Sealer, Opener) {
    let st = Arc::new(st);
    (Sealer { st: st.clone(), nonce: 0 }, Opener { st, nonce: 0 })
}

impl Sealer {
    /// The bytes to put on the wire: `u16 BE length` + the Noise transport message.
    pub fn seal(&mut self, f: &Frame) -> Result<Vec<u8>> {
        let plain = f.encode();
        if plain.len() > MAX_PLAIN {
            return Err(Error::Protocol("frame too large".into()));
        }
        let mut out = vec![0u8; 2 + plain.len() + TAG_LEN];
        let n = self.st.write_message(self.nonce, &plain, &mut out[2..])?;
        self.nonce += 1;
        out.truncate(2 + n);
        out[..2].copy_from_slice(&(n as u16).to_be_bytes());
        Ok(out)
    }
}

impl Opener {
    /// `ct` is the message without its length prefix. Any failure (tampered, replayed, out of order) is an error and the
    /// caller must close the connection.
    pub fn open(&mut self, ct: &[u8]) -> Result<Frame> {
        if ct.len() < TAG_LEN {
            return Err(Error::Crypto("short message".into()));
        }
        let mut buf = vec![0u8; ct.len()];
        let n = self.st.read_message(self.nonce, ct, &mut buf)?;
        self.nonce += 1;
        Frame::decode(&buf[..n])
    }
}
