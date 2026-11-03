//! `MCRS|Spec` (SPECTATOR, the extension `spectator-mode`): who is a spectator, so the tab list can show them last and in grey.
//!
//! server -> client `[VERSION][count u16][name: len u8, UTF-8 bytes] ...`, big endian: the names of all spectators online, sent to every
//! player whenever the set changes (a game mode switch, a login, a leaving) and to a player who joins while there is one. Nothing is sent
//! while no player has ever been a spectator. A vanilla client ignores the channel; a client ignores a message it cannot decode.

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Spec";
/// The payload format.
pub const VERSION: u8 = 1;
/// A name is at most this long (a player name's limit).
pub const MAX_NAME: usize = 16;

/// The payload for these names (those longer than a player name are left out).
pub fn encode(names: &[String]) -> Vec<u8> {
    let names: Vec<&String> = names.iter().filter(|n| n.len() <= MAX_NAME).take(u16::MAX as usize).collect();
    let mut v = vec![VERSION];
    v.extend_from_slice(&(names.len() as u16).to_be_bytes());
    for n in names {
        v.push(n.len() as u8);
        v.extend_from_slice(n.as_bytes());
    }
    v
}

/// The names of a payload; `None` for another VERSION, a cut payload, a name over [`MAX_NAME`] or one that is not UTF-8.
pub fn decode(d: &[u8]) -> Option<Vec<String>> {
    if d.len() < 3 || d[0] != VERSION {
        return None;
    }
    let count = u16::from_be_bytes([d[1], d[2]]) as usize;
    let mut at = 3;
    let mut out = Vec::with_capacity(count.min(64));
    for _ in 0..count {
        let len = *d.get(at)? as usize;
        if len > MAX_NAME {
            return None;
        }
        let name = std::str::from_utf8(d.get(at + 1..at + 1 + len)?).ok()?;
        out.push(name.to_string());
        at += 1 + len;
    }
    (at == d.len()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        let names = vec!["Steve".to_string(), "Alex_the_long_nm".to_string()];
        assert_eq!(decode(&encode(&names)), Some(names));
        assert_eq!(decode(&encode(&[])), Some(Vec::new()));
    }

    #[test]
    fn a_bad_payload_is_refused() {
        assert_eq!(decode(&[]), None);
        assert_eq!(decode(&[2, 0, 0]), None, "another version");
        assert_eq!(decode(&[1, 0, 1, 5, b'a']), None, "cut");
        assert_eq!(decode(&[1, 0, 0, 7]), None, "trailing bytes");
        let mut long = vec![1, 0, 1, 17];
        long.extend_from_slice(&[b'a'; 17]);
        assert_eq!(decode(&long), None, "a name too long");
    }
}
