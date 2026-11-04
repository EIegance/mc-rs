//! `MCRS|Voice`, the control channel of proximity voice (PLAN section 2.2, slice V2), a plugin channel of the game connection (packet 250). Every message is
//! `[VERSION][type u8][body]`, big endian. A client lists the channel in its `REGISTER`; a server with voice on answers with the [`Hello`]; a server with voice
//! off sends nothing. The audio itself rides UDP ([`crate::wire`]) or, as the fallback, packet 248 on the same connection.
//!
//! | type | direction | body |
//! |---|---|---|
//! | 1 `Hello` | S2C | `[udp port u16][session u32][key 32][range u16][shout range u16][whisper range u16][max bitrate kbit/s u16]` |
//! | 2 `Ready` | C2S | `[flags u8]` the client built its end of the session (it will be sent voice from now on) |
//! | 3 `Transport` | C2S | `[tcp u8]` 1: this client's audio goes over the game connection (UDP does not get through), 0: UDP again |
//!
//! A message that does not decode is ignored (a vanilla client ignores the whole channel).

use crate::wire::KEY_LEN;

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Voice";
/// The first byte of every message.
pub const VERSION: u8 = 1;
/// A message is at most this long (the Hello is 55 bytes).
pub const MAX_PAYLOAD: usize = 256;

/// Whether a `REGISTER` payload (NUL-separated channel names) lists [`CHANNEL`].
pub fn registers(data: &[u8]) -> bool {
    data.len() <= 4096 && data.split(|b| *b == 0).any(|name| name == CHANNEL.as_bytes())
}

/// What the server tells a client when voice is on for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Hello {
    /// The UDP port of the server's voice socket; 0: the server has no UDP socket (TCP only).
    pub udp_port: u16,
    pub session: u32,
    pub key: [u8; KEY_LEN],
    /// The conversational range in blocks, the end of the shout tail, the whisper range.
    pub range: u16,
    pub shout_range: u16,
    pub whisper_range: u16,
    /// The most a client may encode at, kbit/s.
    pub max_bitrate_kbps: u16,
}

impl Hello {
    pub fn encode(&self) -> Vec<u8> {
        let mut v = vec![VERSION, 1];
        v.extend_from_slice(&self.udp_port.to_be_bytes());
        v.extend_from_slice(&self.session.to_be_bytes());
        v.extend_from_slice(&self.key);
        for n in [self.range, self.shout_range, self.whisper_range, self.max_bitrate_kbps] {
            v.extend_from_slice(&n.to_be_bytes());
        }
        v
    }
}

/// A decoded message.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Hello(Hello),
    Ready { flags: u8 },
    Transport { tcp: bool },
}

const HELLO_LEN: usize = 2 + 2 + 4 + KEY_LEN + 8;

/// Decodes a message; `None` for another version, an unknown type, a cut or over-long body.
pub fn decode(d: &[u8]) -> Option<Message> {
    if d.len() < 2 || d.len() > MAX_PAYLOAD || d[0] != VERSION {
        return None;
    }
    let body = &d[2..];
    match d[1] {
        1 => {
            if d.len() != HELLO_LEN {
                return None;
            }
            let u16_at = |i: usize| u16::from_be_bytes([body[i], body[i + 1]]);
            let mut key = [0u8; KEY_LEN];
            key.copy_from_slice(&body[6..6 + KEY_LEN]);
            let t = 6 + KEY_LEN;
            Some(Message::Hello(Hello {
                udp_port: u16_at(0),
                session: u32::from_be_bytes([body[2], body[3], body[4], body[5]]),
                key,
                range: u16_at(t),
                shout_range: u16_at(t + 2),
                whisper_range: u16_at(t + 4),
                max_bitrate_kbps: u16_at(t + 6),
            }))
        }
        2 if body.len() == 1 => Some(Message::Ready { flags: body[0] }),
        3 if body.len() == 1 && body[0] <= 1 => Some(Message::Transport { tcp: body[0] == 1 }),
        _ => None,
    }
}

pub fn encode_ready(flags: u8) -> Vec<u8> {
    vec![VERSION, 2, flags]
}

pub fn encode_transport(tcp: bool) -> Vec<u8> {
    vec![VERSION, 3, tcp as u8]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hello() -> Hello {
        Hello { udp_port: 25565, session: 0xCAFE_F00D, key: core::array::from_fn(|i| i as u8), range: 48, shout_range: 112, whisper_range: 8, max_bitrate_kbps: 48 }
    }

    #[test]
    fn every_message_round_trips() {
        let h = hello();
        assert_eq!(h.encode().len(), HELLO_LEN);
        assert_eq!(decode(&h.encode()), Some(Message::Hello(h)));
        assert_eq!(decode(&encode_ready(3)), Some(Message::Ready { flags: 3 }));
        assert_eq!(decode(&encode_transport(true)), Some(Message::Transport { tcp: true }));
        assert_eq!(decode(&encode_transport(false)), Some(Message::Transport { tcp: false }));
    }

    #[test]
    fn bad_messages_are_refused() {
        let good = hello().encode();
        assert_eq!(decode(&[]), None);
        assert_eq!(decode(&[1]), None);
        let mut other_version = good.clone();
        other_version[0] = 2;
        assert_eq!(decode(&other_version), None);
        assert_eq!(decode(&good[..good.len() - 1]), None, "cut");
        let mut long = good.clone();
        long.push(0);
        assert_eq!(decode(&long), None, "trailing byte");
        assert_eq!(decode(&[VERSION, 9, 0]), None, "unknown type");
        assert_eq!(decode(&[VERSION, 3, 2]), None, "transport must be 0 or 1");
        assert_eq!(decode(&[VERSION, 2]), None);
        assert_eq!(decode(&vec![VERSION; MAX_PAYLOAD + 1]), None);
    }

    #[test]
    fn the_register_list_names_the_channel() {
        assert!(registers(b"MCRS|Skin\0MCRS|Voice"));
        assert!(registers(CHANNEL.as_bytes()));
        assert!(!registers(b"MCRS|Voice2"));
        assert!(!registers(b""));
        assert!(CHANNEL.len() <= 20);
    }
}
