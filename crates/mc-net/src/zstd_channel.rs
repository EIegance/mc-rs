//! `MCRS|Zstd` (ZSTD-WIRE): a Rust client that can inflate zstd lists the channel in its `REGISTER` message. A server that knows it (and has zstd on) then
//! compresses the chunk data of that player's packets (51, 56, and the band sections of protocol v2) as a zstd frame instead of a zlib stream. The
//! channel carries no payload of its own: the registration is the announcement. Nothing needs to tell the client which codec a packet uses: a zstd
//! frame starts with `mc_core::compression::ZSTD_MAGIC`, which no zlib stream can, so the client reads whatever arrives.
//!
//! Fallbacks, both ways: a client that never registered (vanilla, an older Rust client) is sent zlib exactly as before; a server that does not know the
//! channel ignores the registration and sends zlib, which the new client reads as well.

/// The channel's name (at most 20 characters).
pub const CHANNEL: &str = "MCRS|Zstd";
/// A `REGISTER` over this is refused before it is looked at (the same limit as the other channels).
pub const MAX_PAYLOAD: usize = 16 * 1024;

/// Whether a `REGISTER` message lists this channel (NUL separated names).
pub fn registers(data: &[u8]) -> bool {
    data.len() <= MAX_PAYLOAD && data.split(|b| *b == 0).any(|name| name == CHANNEL.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_registration_is_found_among_other_names() {
        assert!(registers(b"MCRS|Skin\0MCRS|Zstd\0MCRS|Far"));
        assert!(registers(CHANNEL.as_bytes()));
        assert!(!registers(b"MCRS|Skin\0MCRS|Far"));
        assert!(!registers(b"MCRS|Zstdx"));
        assert!(!registers(&vec![b'a'; MAX_PAYLOAD + 1]));
    }
}
