//! `MCRS|Pick` (BP-3, `bp_pick_nbt`): a creative client that Ctrl+middle-clicks a block asks the server to put the block entity's data on
//! the stack it just picked. The client does not know a chest's contents, so the server builds the data (`mc_core::bp_ext::pick_nbt`).
//!
//! client -> server `MCRS|Pick`: `[VERSION][x i32][y i32][z i32][flags u8][slot u8]`, all big endian. `slot` is the hotbar slot (0..=8) that holds
//! the plain picked stack (the client sent it with the creative slot packet just before); `flags` bit 0 is "with data". A server with the
//! switch off, a player who is not in creative mode or a message that does not decode is ignored.

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Pick";
/// The payload format.
pub const VERSION: u8 = 1;
/// Bit 0 of the flags: the block's data is wanted.
pub const FLAG_DATA: u8 = 1;
/// The payload's length.
pub const LEN: usize = 1 + 12 + 1 + 1;

/// One pick message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pick {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub flags: u8,
    pub slot: u8,
}

impl Pick {
    pub fn with_data(&self) -> bool {
        self.flags & FLAG_DATA != 0
    }
}

pub fn encode(p: &Pick) -> Vec<u8> {
    let mut v = Vec::with_capacity(LEN);
    v.push(VERSION);
    v.extend_from_slice(&p.x.to_be_bytes());
    v.extend_from_slice(&p.y.to_be_bytes());
    v.extend_from_slice(&p.z.to_be_bytes());
    v.push(p.flags);
    v.push(p.slot);
    v
}

/// The message of a payload; `None` for another length, another VERSION or a slot above 8.
pub fn decode(d: &[u8]) -> Option<Pick> {
    if d.len() != LEN || d[0] != VERSION {
        return None;
    }
    let int = |o: usize| i32::from_be_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]);
    let p = Pick { x: int(1), y: int(5), z: int(9), flags: d[13], slot: d[14] };
    (p.slot <= 8).then_some(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pick_round_trips_and_a_bad_payload_is_refused() {
        let p = Pick { x: -5, y: 64, z: 1 << 20, flags: FLAG_DATA, slot: 4 };
        assert_eq!(decode(&encode(&p)), Some(p));
        assert!(p.with_data());
        assert_eq!(encode(&p).len(), LEN);
        assert_eq!(decode(&[]), None);
        assert_eq!(decode(&encode(&p)[..LEN - 1]), None);
        let mut bad = encode(&p);
        bad[0] = 2;
        assert_eq!(decode(&bad), None, "an unknown VERSION");
        let mut bad = encode(&p);
        bad[14] = 9;
        assert_eq!(decode(&bad), None, "a slot beyond the hotbar");
    }
}
