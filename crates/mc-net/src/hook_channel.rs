//! `MCRS|Hook` (BP-5, `bp_rod_pull`): which entity a fishing bobber is hooked to, so the client can draw the bobber glued to that entity's interpolated
//! render position instead of following the server's position packets (which arrive every 3 ticks and make the bobber lag behind a moving mob).
//!
//! server -> client `MCRS|Hook`: `[VERSION][bobber network id i32][hooked entity network id i32]`, big endian; the hooked id is -1 when the bobber hooks
//! nothing any more. Sent to the players tracking the bobber when its state changes and to a player who starts tracking a hooked bobber. A client
//! ignores a message it cannot decode.

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Hook";
/// The payload format.
pub const VERSION: u8 = 1;
/// The payload's length.
pub const LEN: usize = 1 + 4 + 4;

pub fn encode(bobber: i32, hooked: i32) -> Vec<u8> {
    let mut v = Vec::with_capacity(LEN);
    v.push(VERSION);
    v.extend_from_slice(&bobber.to_be_bytes());
    v.extend_from_slice(&hooked.to_be_bytes());
    v
}

/// `(bobber, hooked)` of a payload; `None` for another length or VERSION.
pub fn decode(d: &[u8]) -> Option<(i32, i32)> {
    if d.len() != LEN || d[0] != VERSION {
        return None;
    }
    let int = |o: usize| i32::from_be_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]);
    Some((int(1), int(5)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_refuses_the_wrong_shape() {
        assert!(CHANNEL.len() <= 20);
        assert_eq!(decode(&encode(7, 1234)), Some((7, 1234)));
        assert_eq!(decode(&encode(7, -1)), Some((7, -1)));
        assert_eq!(decode(&[]), None);
        assert_eq!(decode(&encode(1, 2)[..8]), None);
        let mut bad = encode(1, 2);
        bad[0] = 9;
        assert_eq!(decode(&bad), None);
    }
}
