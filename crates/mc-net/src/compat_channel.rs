//! `MCRS|Compat`: the join-time version check between two builds of our own game (extension, not a vanilla channel).
//!
//! [`mc_update::COMPAT`] says when a client and a server must be the same build (a new block, a new or changed packet, a changed world
//! format). Until now it traveled only in the server-list answer, which a client may skip, a LAN or integrated server never gives and an old
//! build never looks at. So a Rust client sends `[VERSION][u32 compat]` on this channel **before** its `REGISTER` message, and the server (the
//! network listener) compares at once:
//!
//! - a peer that lists any `MCRS|` channel in its `REGISTER` without having sent its compat (a build from before this check) is "outdated";
//! - a compat below the server's is "Outdated client", above it "Outdated server"; the kick text names the version to update to.
//!
//! A vanilla client sends no `REGISTER` with `MCRS|` channels and no compat, so it is never checked (vanilla-protocol peers join as before).

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Compat";
/// The payload format.
pub const VERSION: u8 = 1;

/// `[VERSION][u32 compat, big endian]`.
pub fn encode(compat: u32) -> Vec<u8> {
    let c = compat.to_be_bytes();
    vec![VERSION, c[0], c[1], c[2], c[3]]
}

/// The compat of a payload; `None` for another length or VERSION.
pub fn decode(data: &[u8]) -> Option<u32> {
    match data {
        [VERSION, a, b, c, d] => Some(u32::from_be_bytes([*a, *b, *c, *d])),
        _ => None,
    }
}

/// Whether a `REGISTER` message lists any channel of ours (`MCRS|...`): the sender is a build of this game, not a vanilla client.
pub fn registers_ours(data: &[u8]) -> bool {
    data.len() <= 16 * 1024 && data.split(|b| *b == 0).any(|name| name.starts_with(b"MCRS|"))
}

/// The kick text for a peer of our protocol whose compat is `client` (`None`: it never said) on a server of compat `server` running
/// `version` (what to update to; empty when the server does not know it). `None` when they match.
pub fn kick_reason(server: u32, client: Option<u32>, version: &str) -> Option<String> {
    let to = if version.is_empty() { format!("the server's version (compat {server})") } else { format!("{version} (compat {server})") };
    match client {
        Some(c) if c == server => None,
        Some(c) if c > server => Some(format!("Outdated server: the server is older than your game (compat {c}), ask the host to update it")),
        _ => Some(format!("Outdated client: please update to {to}")),
    }
}

/// What a connection that has said `seen` so far does on this play-state payload: the new `seen`, and the kick text when the payload
/// ends the join.
pub fn on_payload(server: u32, version: &str, seen: Option<u32>, channel: &str, data: &[u8]) -> (Option<u32>, Option<String>) {
    if channel == CHANNEL {
        // (a payload that does not decode counts as no compat)
        return match decode(data) {
            Some(c) => (Some(c), kick_reason(server, Some(c), version)),
            None => (seen, kick_reason(server, None, version)),
        };
    }
    if channel == "REGISTER" && registers_ours(data) && seen.is_none() {
        return (seen, kick_reason(server, None, version));
    }
    (seen, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_bad_lengths() {
        assert_eq!(decode(&encode(27)), Some(27));
        assert_eq!(decode(&[VERSION, 0, 0, 1]), None);
        assert_eq!(decode(&[2, 0, 0, 0, 1]), None);
        assert!(CHANNEL.len() <= 20);
    }

    #[test]
    fn only_a_build_of_ours_is_checked() {
        // a vanilla client sends no REGISTER at all; another mod's REGISTER lists no MCRS channel
        assert_eq!(on_payload(27, "0.7.9", None, "MC|Brand", b"vanilla"), (None, None));
        assert_eq!(on_payload(27, "0.7.9", None, "REGISTER", b"FML|HS\0Other|Ch"), (None, None));
    }

    #[test]
    fn matching_compat_joins_and_a_missing_one_is_outdated() {
        let (seen, kick) = on_payload(27, "0.7.9", None, CHANNEL, &encode(27));
        assert_eq!((seen, kick), (Some(27), None));
        assert_eq!(on_payload(27, "0.7.9", Some(27), "REGISTER", b"MCRS|Skin"), (Some(27), None));
        // an older build: REGISTER with no compat before it
        let (_, kick) = on_payload(27, "0.7.9", None, "REGISTER", b"MCRS|Skin\0MCRS|Ext");
        assert_eq!(kick.as_deref(), Some("Outdated client: please update to 0.7.9 (compat 27)"));
    }

    #[test]
    fn lower_and_higher_compat_are_kicked_with_a_clear_text() {
        let (_, kick) = on_payload(27, "0.7.9", None, CHANNEL, &encode(26));
        assert!(kick.unwrap().starts_with("Outdated client: please update to 0.7.9"));
        let (_, kick) = on_payload(27, "", None, CHANNEL, &encode(28));
        assert!(kick.unwrap().starts_with("Outdated server"));
        let (_, kick) = on_payload(27, "", None, CHANNEL, &[1]);
        assert!(kick.unwrap().contains("please update to the server's version (compat 27)"));
    }
}
