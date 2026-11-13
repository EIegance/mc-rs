//! `MCRS|Sort`: the plugin channel (packet 250, extension, not a vanilla one) of the inventory sorting's one-step path (EXT-SORT-8,
//! docs/extensions/inventory-sorting-design.md 9). Same convention as `MCRS|Ench`: a Rust client lists the channel in its `REGISTER`; a Rust
//! server with `sort-assist` on answers `Hello`; a vanilla server, or a Rust server with the switch off, sends nothing.
//!
//! Every message is `[type u8][body]`:
//!
//! | type | direction | body |
//! |---|---|---|
//! | 0 Hello | S->C | `version u8`, `flags u8` (bit 0: the player section may be sorted) |
//! | 1 Apply | C->S | `txn u16`, `window i8`, `n u8`, `slots [u8; n]`, `before u64`, then `n` x (`src u8` (255 empty), `count u8`) |
//! | 2 Done | S->C | `txn u16` |
//! | 3 Refused | S->C | `txn u16`, `reason u8` ([`mc_core::inv_sort::assist::Reason`]) |

use mc_core::inv_sort::assist::{Entry, Reason, MAX_SLOTS};

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Sort";
/// The payload format of `Hello`.
pub const VERSION: u8 = 1;
/// Bit 0 of `Hello`'s flags.
pub const FLAG_PLAYER: u8 = 1;
/// A payload over this is refused before it is looked at (an Apply is at most 6 + 3 x 254 + 8 bytes).
pub const MAX_PAYLOAD: usize = 1024;

pub const MSG_HELLO: u8 = 0;
pub const MSG_APPLY: u8 = 1;
pub const MSG_DONE: u8 = 2;
pub const MSG_REFUSED: u8 = 3;

/// A decoded message of the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToClient {
    Hello { version: u8, flags: u8 },
    Done { txn: u16 },
    Refused { txn: u16, reason: u8 },
}

/// A decoded Apply (the client's only message).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Apply {
    pub txn: u16,
    pub window: i8,
    pub slots: Vec<u8>,
    pub before: u64,
    pub entries: Vec<Entry>,
}

/// Why a payload was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortError {
    TooBig,
    Length,
    Kind(u8),
}

/// Whether a `REGISTER` message lists this channel.
pub fn registers(data: &[u8]) -> bool {
    data.len() <= 16 * 1024 && data.split(|b| *b == 0).any(|name| name == CHANNEL.as_bytes())
}

pub fn encode_hello(flags: u8) -> Vec<u8> {
    vec![MSG_HELLO, VERSION, flags]
}

pub fn encode_done(txn: u16) -> Vec<u8> {
    let t = txn.to_be_bytes();
    vec![MSG_DONE, t[0], t[1]]
}

pub fn encode_refused(txn: u16, reason: Reason) -> Vec<u8> {
    let t = txn.to_be_bytes();
    vec![MSG_REFUSED, t[0], t[1], reason as u8]
}

/// The client's Apply; `None` when it names more than [`MAX_SLOTS`] slots or the lists differ in length.
pub fn encode_apply(a: &Apply) -> Option<Vec<u8>> {
    if a.slots.len() > MAX_SLOTS || a.slots.len() != a.entries.len() {
        return None;
    }
    let mut out = vec![MSG_APPLY];
    out.extend_from_slice(&a.txn.to_be_bytes());
    out.push(a.window as u8);
    out.push(a.slots.len() as u8);
    out.extend_from_slice(&a.slots);
    out.extend_from_slice(&a.before.to_be_bytes());
    for e in &a.entries {
        out.push(e.src);
        out.push(e.count);
    }
    Some(out)
}

/// A message of the server (the client reads these).
pub fn decode_to_client(data: &[u8]) -> Result<ToClient, SortError> {
    if data.len() > MAX_PAYLOAD {
        return Err(SortError::TooBig);
    }
    match data {
        [MSG_HELLO, version, flags] => Ok(ToClient::Hello { version: *version, flags: *flags }),
        [MSG_DONE, a, b] => Ok(ToClient::Done { txn: u16::from_be_bytes([*a, *b]) }),
        [MSG_REFUSED, a, b, reason] => Ok(ToClient::Refused { txn: u16::from_be_bytes([*a, *b]), reason: *reason }),
        [MSG_HELLO | MSG_DONE | MSG_REFUSED, ..] => Err(SortError::Length),
        [k, ..] => Err(SortError::Kind(*k)),
        [] => Err(SortError::Length),
    }
}

/// The client's Apply (the server reads it).
pub fn decode_apply(data: &[u8]) -> Result<Apply, SortError> {
    if data.len() > MAX_PAYLOAD {
        return Err(SortError::TooBig);
    }
    let [kind, t0, t1, window, n, rest @ ..] = data else { return Err(SortError::Length) };
    if *kind != MSG_APPLY {
        return Err(SortError::Kind(*kind));
    }
    let n = *n as usize;
    if n > MAX_SLOTS || rest.len() != n + 8 + 2 * n {
        return Err(SortError::Length);
    }
    let (slots, rest) = rest.split_at(n);
    let (before, rest) = rest.split_at(8);
    let entries = rest.as_chunks::<2>().0.iter().map(|c| Entry { src: c[0], count: c[1] }).collect();
    Ok(Apply { txn: u16::from_be_bytes([*t0, *t1]), window: *window as i8, slots: slots.to_vec(), before: u64::from_be_bytes(before.try_into().unwrap()), entries })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_channel_name_fits_packet_250() {
        const { assert!(CHANNEL.len() <= 20) };
    }

    #[test]
    fn an_apply_round_trips() {
        let a = Apply {
            txn: 513,
            window: -1,
            slots: vec![0, 1, 2, 90],
            before: 0x0123_4567_89ab_cdef,
            entries: vec![Entry { src: 3, count: 64 }, Entry { src: 255, count: 0 }, Entry { src: 0, count: 1 }, Entry { src: 1, count: 7 }],
        };
        let d = encode_apply(&a).unwrap();
        assert_eq!(d.len(), 1 + 2 + 1 + 1 + 4 + 8 + 8);
        assert_eq!(decode_apply(&d), Ok(a));
        let empty = Apply { txn: 0, window: 0, slots: vec![], before: 0, entries: vec![] };
        assert_eq!(decode_apply(&encode_apply(&empty).unwrap()), Ok(empty));
    }

    #[test]
    fn the_largest_apply_fits_and_a_longer_one_is_not_made() {
        let n = MAX_SLOTS;
        let a = Apply { txn: 1, window: 3, slots: (0..n).map(|i| i as u8).collect(), before: 7, entries: vec![Entry { src: 255, count: 0 }; n] };
        let d = encode_apply(&a).unwrap();
        assert!(d.len() <= MAX_PAYLOAD);
        assert_eq!(decode_apply(&d).unwrap().slots.len(), n);
        let long = Apply { slots: vec![0; n + 1], entries: vec![Entry { src: 255, count: 0 }; n + 1], ..a.clone() };
        assert!(encode_apply(&long).is_none());
        let uneven = Apply { entries: vec![], ..a };
        assert!(encode_apply(&uneven).is_none());
    }

    #[test]
    fn server_messages_round_trip() {
        assert_eq!(decode_to_client(&encode_hello(FLAG_PLAYER)), Ok(ToClient::Hello { version: VERSION, flags: 1 }));
        assert_eq!(decode_to_client(&encode_done(65535)), Ok(ToClient::Done { txn: 65535 }));
        assert_eq!(decode_to_client(&encode_refused(9, Reason::Stale)), Ok(ToClient::Refused { txn: 9, reason: 1 }));
    }

    #[test]
    fn malformed_payloads_are_refused() {
        assert_eq!(decode_to_client(&[]), Err(SortError::Length));
        assert_eq!(decode_to_client(&[MSG_DONE, 1]), Err(SortError::Length));
        assert_eq!(decode_to_client(&[9, 0, 0]), Err(SortError::Kind(9)));
        assert_eq!(decode_to_client(&vec![0; MAX_PAYLOAD + 1]), Err(SortError::TooBig));
        assert_eq!(decode_apply(&[MSG_APPLY, 0, 0, 0]), Err(SortError::Length));
        assert_eq!(decode_apply(&[MSG_DONE, 0, 0, 0, 0]), Err(SortError::Kind(MSG_DONE)));
        let mut d = encode_apply(&Apply { txn: 1, window: 1, slots: vec![4], before: 2, entries: vec![Entry { src: 0, count: 1 }] }).unwrap();
        d.push(0);
        assert_eq!(decode_apply(&d), Err(SortError::Length), "one byte too many");
        d.pop();
        d.pop();
        assert_eq!(decode_apply(&d), Err(SortError::Length), "one byte too few");
    }

    #[test]
    fn register_lists_are_nul_separated() {
        assert!(registers(b"MCRS|Skin\0MCRS|Sort"));
        assert!(registers(CHANNEL.as_bytes()));
        assert!(!registers(b"MCRS|Sort2"));
        assert!(!registers(b"MCRS|Ench"));
    }
}
