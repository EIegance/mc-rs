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

/// `MCRS|Bite` (BP-6, `bp_fishing`): whether the fish at a modern bobber bites, so a client pulls the bobber down as the server does.
/// server -> client `[VERSION][bobber network id i32][biting u8]`, big endian; sent to the players tracking the bobber when the state changes and to a
/// player who starts tracking a biting bobber. A client ignores a message it cannot decode.
pub const BITE_CHANNEL: &str = "MCRS|Bite";
/// The payload's length.
pub const BITE_LEN: usize = 1 + 4 + 1;

pub fn encode_bite(bobber: i32, biting: bool) -> Vec<u8> {
    let mut v = Vec::with_capacity(BITE_LEN);
    v.push(VERSION);
    v.extend_from_slice(&bobber.to_be_bytes());
    v.push(u8::from(biting));
    v
}

/// `(bobber, biting)` of a payload; `None` for another length or VERSION.
pub fn decode_bite(d: &[u8]) -> Option<(i32, bool)> {
    if d.len() != BITE_LEN || d[0] != VERSION || d[5] > 1 {
        return None;
    }
    Some((i32::from_be_bytes([d[1], d[2], d[3], d[4]]), d[5] == 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bite_message_round_trips_and_refuses_the_wrong_shape() {
        assert!(BITE_CHANNEL.len() <= 20);
        assert_eq!(decode_bite(&encode_bite(7, true)), Some((7, true)));
        assert_eq!(decode_bite(&encode_bite(-3, false)), Some((-3, false)));
        assert_eq!(decode_bite(&[]), None);
        assert_eq!(decode_bite(&encode_bite(1, true)[..5]), None);
        let mut bad = encode_bite(1, true);
        bad[5] = 2;
        assert_eq!(decode_bite(&bad), None);
        bad[5] = 1;
        bad[0] = 9;
        assert_eq!(decode_bite(&bad), None);
    }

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
