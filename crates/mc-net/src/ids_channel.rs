//! `MCRS|Ids` (FALLBACKS, `docs/extensions/fallbacks/SPEC.md` section 4): a client tells the server which ids it knows, so the server sends every block, item and
//! entity that client lacks as its vanilla stand-in (`mc_core::fallback`).
//!
//! client -> server, big endian, once right after the client's `REGISTER`: `[VERSION u8 = 1][level u32]`, where `level` is the client's `mc_update::COMPAT`.
//! A client that does not send it is inferred from its `REGISTER` (`mc_core::fallback::client_level`: `MCRS|Sonar` -> 31, `MCRS|Ext` -> 30, nothing -> 0). A payload
//! of another VERSION or length is ignored (never a kick). The server sends nothing back on this channel.

use crate::{ext_channel, sonar_channel};

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Ids";
/// The payload format.
pub const VERSION: u8 = 1;
/// The payload length: version and level.
pub const LEN: usize = 5;
/// A `REGISTER` over this is refused before it is looked at (the same limit as the other channels).
pub const MAX_PAYLOAD: usize = 16 * 1024;

/// Whether a `REGISTER` message lists this channel (NUL separated names).
pub fn registers(data: &[u8]) -> bool {
    data.len() <= MAX_PAYLOAD && data.split(|b| *b == 0).any(|name| name == CHANNEL.as_bytes())
}

/// The announcement of a client of this level.
pub fn encode(level: u32) -> Vec<u8> {
    let mut v = vec![VERSION];
    v.extend_from_slice(&level.to_be_bytes());
    v
}

/// The announced level; `None` for another VERSION or length.
pub fn decode(data: &[u8]) -> Option<u32> {
    if data.len() != LEN || data[0] != VERSION {
        return None;
    }
    Some(u32::from_be_bytes([data[1], data[2], data[3], data[4]]))
}

/// The level of a client from its `REGISTER` channel list and what it announced (`announced`: the last decoded `MCRS|Ids` payload, if any).
pub fn level(register_data: &[u8], announced: Option<u32>) -> u32 {
    mc_core::fallback::client_level(announced, ext_channel::registers(register_data), crate::vox_channel::registers(register_data), sonar_channel::registers(register_data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::fallback;

    #[test]
    fn round_trip() {
        for l in [0, 30, 31, 32, u32::MAX] {
            assert_eq!(decode(&encode(l)), Some(l));
        }
        assert_eq!(encode(32), [1, 0, 0, 0, 32]);
    }

    #[test]
    fn foreign_payloads_are_ignored() {
        assert_eq!(decode(&[]), None);
        assert_eq!(decode(&[1, 0, 0, 0]), None);
        assert_eq!(decode(&[2, 0, 0, 0, 32]), None);
        assert_eq!(decode(&[1, 0, 0, 0, 32, 0]), None);
    }

    #[test]
    fn register_lists_the_channel() {
        assert!(registers(b"MCRS|Ext\0MCRS|Ids"));
        assert!(!registers(b"MCRS|Ext\0MCRS|Idsx"));
        assert!(!registers(&vec![b'a'; MAX_PAYLOAD + 1]));
        assert!(CHANNEL.len() <= 20);
    }

    #[test]
    fn level_inference_from_register() {
        assert_eq!(level(b"MCRS|Ext\0MCRS|Sonar", None), fallback::SONAR_LEVEL);
        assert_eq!(level(b"MCRS|Ext", None), fallback::VANILLA_LEVEL, "an early Rust client: no VOX blocks");
        assert_eq!(level(b"MCRS|Ext\0MCRS|Vox", None), fallback::LEGACY_LEVEL);
        assert_eq!(level(b"", None), fallback::VANILLA_LEVEL);
        assert_eq!(level(b"MCRS|Ext\0MCRS|Ids", Some(fallback::FLOOR_LEVEL)), fallback::FLOOR_LEVEL);
    }

    /// The table never promises a level this build does not have (F1's `since <= COMPAT` rule).
    #[test]
    fn every_row_is_at_most_this_builds_compat() {
        let compat = mc_update::COMPAT;
        assert!(fallback::max_since() <= compat, "a row's `since` is above mc_update::COMPAT");
        assert!(fallback::FLOOR_LEVEL <= compat);
        for r in &fallback::BLOCKS {
            assert!(r.since <= compat, "{}", r.key);
        }
        for r in &fallback::ITEMS {
            assert!(r.since <= compat, "{}", r.key);
        }
    }
}
