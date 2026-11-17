//! `MCRS|Day` (the F3 day counter): the world's played time, the ticks it ran with a player online (a slept-through night counts). Vanilla's
//! time packet carries the world age, which also runs on an empty server and barely moves when a night is skipped, so the day shown on F3 comes
//! from this channel. A Rust client lists the channel in its `REGISTER`; the server then sends the counter with every time sync (once a second),
//! at the login and after a dimension change. A client without the message counts the world age.
//!
//! server -> client `[VERSION][played i64]`, big endian. Anything else is ignored.

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Day";
/// The payload format.
pub const VERSION: u8 = 1;

/// The payload for `played` ticks.
pub fn encode(played: i64) -> Vec<u8> {
    let mut v = Vec::with_capacity(9);
    v.push(VERSION);
    v.extend_from_slice(&played.to_be_bytes());
    v
}

/// The ticks a payload carries; None when it does not decode (a newer version, a short or a long message).
pub fn decode(data: &[u8]) -> Option<i64> {
    if data.len() != 9 || data[0] != VERSION {
        return None;
    }
    Some(i64::from_be_bytes(data[1..9].try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_payload_round_trips_and_a_bad_one_is_ignored() {
        for t in [0, 1, 24000 * 5 + 7, i64::MAX] {
            assert_eq!(decode(&encode(t)), Some(t));
        }
        assert_eq!(decode(&[]), None);
        assert_eq!(decode(&[2, 0, 0, 0, 0, 0, 0, 0, 1]), None);
        assert_eq!(decode(&[1, 0, 0]), None);
        assert_eq!(decode(&[1, 0, 0, 0, 0, 0, 0, 0, 1, 9]), None);
    }
}
