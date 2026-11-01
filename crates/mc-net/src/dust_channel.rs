//! `MCRS|Dust` (BP-DUST, `bp_dust_dots`): which redstone dust cells are crosses, so the client draws the full plus for them.
//!
//! server -> client `MCRS|Dust`: `[VERSION][x i32][y i32][z i32][cross u8]`, big endian; `cross` 1 makes the dust at the cell a cross, 0 puts it back
//! to the dot. Sent to the players that have the cell's chunk when a click (or a removal) changes the cell, and, one message per cross cell, right
//! after a chunk's packet is sent to a player. A client ignores a message it cannot decode.

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Dust";
/// The payload format.
pub const VERSION: u8 = 1;
/// The payload's length.
pub const LEN: usize = 1 + 12 + 1;

pub fn encode(x: i32, y: i32, z: i32, cross: bool) -> Vec<u8> {
    let mut v = Vec::with_capacity(LEN);
    v.push(VERSION);
    v.extend_from_slice(&x.to_be_bytes());
    v.extend_from_slice(&y.to_be_bytes());
    v.extend_from_slice(&z.to_be_bytes());
    v.push(u8::from(cross));
    v
}

/// `(x, y, z, cross)` of a payload; `None` for another length, VERSION or flag.
pub fn decode(d: &[u8]) -> Option<(i32, i32, i32, bool)> {
    if d.len() != LEN || d[0] != VERSION || d[13] > 1 {
        return None;
    }
    let int = |o: usize| i32::from_be_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]);
    Some((int(1), int(5), int(9), d[13] == 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_refuses_the_wrong_shape() {
        assert!(CHANNEL.len() <= 20);
        assert_eq!(decode(&encode(7, 64, -1234, true)), Some((7, 64, -1234, true)));
        assert_eq!(decode(&encode(-7, -3, 99, false)), Some((-7, -3, 99, false)));
        assert_eq!(decode(&[]), None);
        assert_eq!(decode(&encode(1, 2, 3, true)[..13]), None);
        let mut bad = encode(1, 2, 3, true);
        bad[13] = 2;
        assert_eq!(decode(&bad), None);
        bad[13] = 1;
        bad[0] = 9;
        assert_eq!(decode(&bad), None);
    }
}
