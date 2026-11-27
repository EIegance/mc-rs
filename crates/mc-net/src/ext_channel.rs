//! `MCRS|Ext`: the plugin channel (packet 250, extension, not a vanilla one) on which a Rust server announces the switches of its
//! extensions that change what a client predicts. Today that is one flag, `modern-trapdoors` (a trapdoor places on a floor or a
//! ceiling and needs no support): a client predicts that placement only when its server says so. A vanilla server never says so,
//! and neither does a Rust server with the switch off, so those clients predict vanilla.
//!
//! Same convention as `MCRS|Ench`: a Rust client announces the channel in its `REGISTER` message; the server answers once per
//! REGISTER with `[VERSION][flags]`. A server with the switch off sends nothing at all. A payload of an unknown VERSION or of
//! another length is ignored by the client, which then predicts vanilla.
//!
//! VERSION 2 (the backports, BP-1) is `[2][flags][u32 backport flags, big endian]`: the same first byte, then one bit per backport the client
//! predicts or draws (`mc_backports::Feature::flag_bit`). A server sends it only when a backport with a bit is on; with none on it still sends
//! VERSION 1 (or nothing), byte for byte as before.

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Ext";
/// The payload format.
pub const VERSION: u8 = 1;
/// Bit 0: the server runs `modern-trapdoors`.
pub const FLAG_MODERN_TRAPDOORS: u8 = 1;
/// Bit 1: the server moves a shift-click of an inventory stack into a crafting table's grid when the client asks for it (window click mode 1,
/// button 2; `craft_shift_into_grid`). A client asks only when this bit came.
pub const FLAG_CRAFT_SHIFT_GRID: u8 = 2;
/// Bit 2: the server runs `sonar-block` (the Sonar block is craftable and listed in the creative tabs).
pub const FLAG_SONAR: u8 = 4;
/// Bit 3: the server runs `illumination-enchant` (the Illumination books are listed in the creative tabs; the helmet cones show).
/// An older client ignores bits it does not know.
pub const FLAG_ILLUMINATION: u8 = 8;
/// Bit 4: the server runs `ragdoll-physics` (RAGDOLL V2: it simulates a collapse sent on `MCRS|Ragdoll` and streams the body; without it the
/// ragdoll key is the client's own RD-1 collapse).
pub const FLAG_RAGDOLL: u8 = 16;
/// The payload format of the announcement that carries the backports' bits.
///
/// Forward compatibility: later versions only APPEND bytes after the v2 prefix and never reuse a bit. Builds from before this rule decode
/// v2 exactly (6 bytes) and refuse a longer payload, so a server may send the longer form only to a client whose `MCRS|Ids` COMPAT is new
/// enough to know it (`fb_announced`), and the v2 form to the rest.
pub const VERSION_2: u8 = 2;
/// A `REGISTER` over this is refused before it is looked at (the same limit as the other channels).
pub const MAX_PAYLOAD: usize = 16 * 1024;

/// Whether a `REGISTER` message lists this channel (NUL separated names).
pub fn registers(data: &[u8]) -> bool {
    data.len() <= MAX_PAYLOAD && data.split(|b| *b == 0).any(|name| name == CHANNEL.as_bytes())
}

/// The server's announcement: `[VERSION][flags]`.
pub fn encode(flags: u8) -> Vec<u8> {
    vec![VERSION, flags]
}

/// The VERSION 2 announcement: `[2][flags][backport flags]`.
pub fn encode_v2(flags: u8, backports: u32) -> Vec<u8> {
    let b = backports.to_be_bytes();
    vec![VERSION_2, flags, b[0], b[1], b[2], b[3]]
}

/// The announcement a server with these switches sends, or `None` when it has nothing to say (no `modern-trapdoors`, no backport bit).
pub fn announcement(flags: u8, backports: u32) -> Option<Vec<u8>> {
    if backports != 0 {
        Some(encode_v2(flags, backports))
    } else if flags != 0 {
        Some(encode(flags))
    } else {
        None
    }
}

/// The flags of a payload (VERSION 1 or 2); `None` for a payload of another length or VERSION.
pub fn decode(data: &[u8]) -> Option<u8> {
    decode_all(data).map(|(flags, _)| flags)
}

/// The flags and the backport flags of a payload; a VERSION 1 payload has no backports (0).
pub fn decode_all(data: &[u8]) -> Option<(u8, u32)> {
    match data {
        [VERSION, flags] => Some((*flags, 0)),
        // Append-only: a later version (or a longer v2) keeps this prefix and only adds bytes after it; an older build reads the prefix and
        // ignores the tail instead of dropping the whole announcement.
        [v, flags, a, b, c, d, ..] if *v >= VERSION_2 => Some((*flags, u32::from_be_bytes([*a, *b, *c, *d]))),
        _ => None,
    }
}

/// Whether the flags say `modern-trapdoors` is on.
pub fn modern_trapdoors(flags: u8) -> bool {
    flags & FLAG_MODERN_TRAPDOORS != 0
}

/// Whether the flags say the server moves the grid shift-click (`FLAG_CRAFT_SHIFT_GRID`).
pub fn craft_shift_grid(flags: u8) -> bool {
    flags & FLAG_CRAFT_SHIFT_GRID != 0
}

/// Whether the flags say the server runs `sonar-block` (`FLAG_SONAR`).
pub fn sonar(flags: u8) -> bool {
    flags & FLAG_SONAR != 0
}

/// Whether the flags say the server runs `illumination-enchant` (`FLAG_ILLUMINATION`).
pub fn illumination(flags: u8) -> bool {
    flags & FLAG_ILLUMINATION != 0
}

/// Whether the flags say the server runs `ragdoll-physics` (`FLAG_RAGDOLL`).
pub fn ragdoll(flags: u8) -> bool {
    flags & FLAG_RAGDOLL != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_announcement_round_trips_and_only_the_known_version_counts() {
        assert_eq!(decode(&encode(FLAG_MODERN_TRAPDOORS)), Some(FLAG_MODERN_TRAPDOORS));
        assert!(modern_trapdoors(decode(&encode(FLAG_MODERN_TRAPDOORS)).unwrap()));
        assert!(!modern_trapdoors(decode(&encode(0)).unwrap()));
        assert_eq!(decode(&[VERSION_2 + 1, FLAG_MODERN_TRAPDOORS]), None, "an unknown VERSION is ignored");
        assert_eq!(decode(&[VERSION]), None);
        assert_eq!(decode(&[VERSION, 1, 0]), None);
        assert_eq!(decode(&[]), None);
    }

    #[test]
    fn the_backport_bits_travel_in_version_2_and_nothing_changes_without_them() {
        let bytes = encode_v2(FLAG_MODERN_TRAPDOORS, 0x0003_0001);
        assert_eq!(bytes, [2, 1, 0, 3, 0, 1]);
        assert_eq!(decode_all(&bytes), Some((FLAG_MODERN_TRAPDOORS, 0x0003_0001)));
        assert_eq!(decode(&bytes), Some(FLAG_MODERN_TRAPDOORS));
        assert_eq!(decode_all(&encode(1)), Some((1, 0)));
        assert_eq!(decode_all(&[2, 1, 0, 3]), None);
        // a longer or later payload keeps the v2 prefix and the tail is ignored
        assert_eq!(decode_all(&[3, 1, 0, 0, 0, 1, 7, 7]), Some((1, 1)));
        assert_eq!(decode_all(&[2, 1, 0, 0, 0, 1, 9]), Some((1, 1)));
        assert_eq!(decode_all(&[1, 1]), Some((1, 0)));
        assert_eq!(decode_all(&[1, 1, 0]), None);
        assert_eq!(decode_all(&[2, 1, 0]), None);
        assert_eq!(decode_all(&[]), None);
        // a server with no backport on sends today's bytes (or nothing)
        assert_eq!(announcement(1, 0), Some(vec![1, 1]));
        assert_eq!(announcement(0, 0), None);
        assert_eq!(announcement(0, 8), Some(vec![2, 0, 0, 0, 0, 8]));
    }

    #[test]
    fn the_grid_shift_bit_is_its_own_flag() {
        let f = FLAG_CRAFT_SHIFT_GRID | FLAG_MODERN_TRAPDOORS;
        assert!(craft_shift_grid(f) && modern_trapdoors(f));
        assert!(!craft_shift_grid(FLAG_MODERN_TRAPDOORS) && !craft_shift_grid(0));
        assert_eq!(decode(&encode(FLAG_CRAFT_SHIFT_GRID)), Some(FLAG_CRAFT_SHIFT_GRID));
    }

    #[test]
    fn the_sonar_and_illumination_bits_are_their_own_flags() {
        let f = FLAG_SONAR | FLAG_CRAFT_SHIFT_GRID;
        assert!(sonar(f) && craft_shift_grid(f) && !illumination(f) && !modern_trapdoors(f));
        assert!(illumination(FLAG_ILLUMINATION) && !sonar(FLAG_ILLUMINATION));
        assert_eq!(decode(&encode(FLAG_SONAR | FLAG_ILLUMINATION)), Some(12));
        assert_eq!(announcement(FLAG_ILLUMINATION, 0), Some(vec![1, 8]));
    }

    #[test]
    fn a_register_lists_the_channel_among_others() {
        assert!(registers(CHANNEL.as_bytes()));
        assert!(registers(b"MCRS|Skin\0MCRS|Ench\0MCRS|Ext"));
        assert!(!registers(b"MCRS|Ext2"));
        assert!(!registers(b"xMCRS|Ext"));
        assert!(!registers(&vec![b'a'; MAX_PAYLOAD + 1]));
    }
}
