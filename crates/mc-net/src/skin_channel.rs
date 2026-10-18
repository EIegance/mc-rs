//! `MCRS|Skin`: the Rust port's own plugin channel (packet 250, extension, not a vanilla one) that carries a player's skin to the
//! other Rust clients. 1.6.4 downloads a skin by name from a skin server, which an offline name never has; the launcher profile's
//! skin therefore only reached the local body. Vanilla clients and servers ignore an unknown plugin channel, and the server sends
//! this one only to a client that announced it with a `REGISTER` message (the Bukkit / Forge plugin-channel convention: the
//! channel names separated by NUL), so a vanilla client never sees a byte of it.
//!
//! The skin is sent as the raw RGBA of the 64x32 sheet the player model indexes (8192 bytes), not as a PNG: the receiver needs no
//! decoder (nothing to crash on bad data: the length is the whole validation), and it always fits the 16-bit length of packet 250.
//!
//! - client -> server `REGISTER`: `MCRS|Skin` (NUL separated list; other channels may be listed too).
//! - client -> server `MCRS|Skin`: `[VERSION][RGBA 64x32]`, the sender's own skin.
//! - server -> client `MCRS|Skin`: `[VERSION][name length][name UTF-8][RGBA 64x32]`, the skin of the named player, relayed to every
//!   registered client and sent to a client at its registration for the players already there.
//!
//! This is the pattern the mod channel follows (planned, item 3): one channel, `MCRS|Mod`, announced with `REGISTER`
//! and sent only to clients that announced it, with mod sub-channels multiplexed inside it. Vanilla peers never see it.

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Skin";
/// The channel a client uses to announce the channels it listens on.
pub const REGISTER: &str = "REGISTER";
/// The payload format.
pub const VERSION: u8 = 1;
/// The sheet: 64x32 pixels, 4 bytes each.
pub const SHEET_WIDTH: usize = 64;
pub const SHEET_HEIGHT: usize = 32;
pub const SHEET_BYTES: usize = SHEET_WIDTH * SHEET_HEIGHT * 4;
/// The longest player name in bytes the relay carries (`Handshake` names are 16 characters).
pub const MAX_NAME_BYTES: usize = 48;
/// A payload over this is refused before it is looked at (the real ones are 8.2 KB).
pub const MAX_PAYLOAD: usize = 16 * 1024;

/// Why a payload was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkinError {
    TooBig,
    Version,
    Length,
    Name,
}

/// The `REGISTER` message that announces this channel.
pub fn register_payload() -> Vec<u8> {
    CHANNEL.as_bytes().to_vec()
}

/// Whether a `REGISTER` message lists this channel.
pub fn registers(data: &[u8]) -> bool {
    data.len() <= MAX_PAYLOAD && data.split(|b| *b == 0).any(|name| name == CHANNEL.as_bytes())
}

/// The client's upload: its own skin sheet.
pub fn encode_upload(rgba: &[u8]) -> Result<Vec<u8>, SkinError> {
    if rgba.len() != SHEET_BYTES {
        return Err(SkinError::Length);
    }
    let mut out = Vec::with_capacity(1 + SHEET_BYTES);
    out.push(VERSION);
    out.extend_from_slice(rgba);
    Ok(out)
}

/// The sheet of a client's upload.
pub fn decode_upload(data: &[u8]) -> Result<&[u8], SkinError> {
    if data.len() > MAX_PAYLOAD {
        return Err(SkinError::TooBig);
    }
    match data.split_first() {
        Some((&VERSION, rest)) if rest.len() == SHEET_BYTES => Ok(rest),
        Some((&VERSION, _)) | None => Err(SkinError::Length),
        Some(_) => Err(SkinError::Version),
    }
}

/// Whether a name can be relayed: 1 to [`MAX_NAME_BYTES`] bytes, no control characters.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_NAME_BYTES && !name.chars().any(|c| c.is_control())
}

/// The server's relay of `name`'s skin.
pub fn encode_relay(name: &str, rgba: &[u8]) -> Result<Vec<u8>, SkinError> {
    if !valid_name(name) {
        return Err(SkinError::Name);
    }
    if rgba.len() != SHEET_BYTES {
        return Err(SkinError::Length);
    }
    let mut out = Vec::with_capacity(2 + name.len() + SHEET_BYTES);
    out.push(VERSION);
    out.push(name.len() as u8);
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(rgba);
    Ok(out)
}

/// The name and the sheet of a relayed skin.
pub fn decode_relay(data: &[u8]) -> Result<(String, Vec<u8>), SkinError> {
    if data.len() > MAX_PAYLOAD {
        return Err(SkinError::TooBig);
    }
    let [version, len, rest @ ..] = data else { return Err(SkinError::Length) };
    if *version != VERSION {
        return Err(SkinError::Version);
    }
    let len = *len as usize;
    if rest.len() != len + SHEET_BYTES {
        return Err(SkinError::Length);
    }
    let name = std::str::from_utf8(&rest[..len]).map_err(|_| SkinError::Name)?;
    if !valid_name(name) {
        return Err(SkinError::Name);
    }
    Ok((name.to_string(), rest[len..].to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(seed: u8) -> Vec<u8> {
        (0..SHEET_BYTES).map(|i| (i as u8).wrapping_mul(seed)).collect()
    }

    #[test]
    fn the_channel_name_fits_packet_250() {
        const { assert!(CHANNEL.len() <= 20 && REGISTER.len() <= 20) };
        assert_eq!(SHEET_BYTES, 8192);
        const { assert!(1 + 1 + MAX_NAME_BYTES + SHEET_BYTES < 32767) };
    }

    #[test]
    fn an_upload_round_trips() {
        let s = sheet(7);
        let d = encode_upload(&s).unwrap();
        assert_eq!(d.len(), 1 + SHEET_BYTES);
        assert_eq!(decode_upload(&d).unwrap(), &s[..]);
    }

    #[test]
    fn an_upload_of_the_wrong_size_or_version_is_refused() {
        assert_eq!(encode_upload(&[0; 10]), Err(SkinError::Length));
        assert_eq!(decode_upload(&[]), Err(SkinError::Length));
        assert_eq!(decode_upload(&[VERSION]), Err(SkinError::Length));
        let mut d = encode_upload(&sheet(1)).unwrap();
        d.push(0);
        assert_eq!(decode_upload(&d), Err(SkinError::Length), "one byte too many");
        d.pop();
        d.pop();
        assert_eq!(decode_upload(&d), Err(SkinError::Length), "one byte too few");
        d.push(0);
        d[0] = 2;
        assert_eq!(decode_upload(&d), Err(SkinError::Version));
        assert_eq!(decode_upload(&vec![VERSION; MAX_PAYLOAD + 1]), Err(SkinError::TooBig));
        assert_eq!(decode_upload(&vec![VERSION; MAX_PAYLOAD]), Err(SkinError::Length), "at the limit it is looked at, and is the wrong size");
    }

    #[test]
    fn a_relay_round_trips_with_the_name() {
        let s = sheet(3);
        let d = encode_relay("Steve_9", &s).unwrap();
        assert_eq!(d.len(), 2 + 7 + SHEET_BYTES);
        let (name, got) = decode_relay(&d).unwrap();
        assert_eq!((name.as_str(), got), ("Steve_9", s));
        // a non-ASCII name is carried as UTF-8
        let (name, _) = decode_relay(&encode_relay("J\u{f6}rg", &sheet(2)).unwrap()).unwrap();
        assert_eq!(name, "J\u{f6}rg");
    }

    #[test]
    fn a_relay_with_a_bad_name_or_size_is_refused() {
        // (the longest name still goes)
        let longest = "n".repeat(MAX_NAME_BYTES);
        assert_eq!(decode_relay(&encode_relay(&longest, &sheet(1)).unwrap()).unwrap().0, longest);
        assert_eq!(encode_relay("", &sheet(1)), Err(SkinError::Name));
        assert_eq!(encode_relay(&"a".repeat(MAX_NAME_BYTES + 1), &sheet(1)), Err(SkinError::Name));
        assert_eq!(encode_relay("a\nb", &sheet(1)), Err(SkinError::Name));
        assert_eq!(encode_relay("a", &sheet(1)[1..]), Err(SkinError::Length));
        let mut d = encode_relay("abc", &sheet(1)).unwrap();
        d[1] = 4; // the name length no longer matches
        assert_eq!(decode_relay(&d), Err(SkinError::Length));
        d[1] = 0;
        assert_eq!(decode_relay(&d), Err(SkinError::Length));
        let mut d = encode_relay("abc", &sheet(1)).unwrap();
        d[2] = 0xFF; // invalid UTF-8
        assert_eq!(decode_relay(&d), Err(SkinError::Name));
        d[2] = b'\n';
        assert_eq!(decode_relay(&d), Err(SkinError::Name));
        let mut d = encode_relay("abc", &sheet(1)).unwrap();
        d[0] = 9;
        assert_eq!(decode_relay(&d), Err(SkinError::Version));
        assert_eq!(decode_relay(&[VERSION]), Err(SkinError::Length));
        assert_eq!(decode_relay(&vec![VERSION; MAX_PAYLOAD + 1]), Err(SkinError::TooBig));
    }

    #[test]
    fn register_lists_are_nul_separated() {
        assert!(registers(&register_payload()));
        assert!(registers(b"MC|Other\0MCRS|Skin\0Third"));
        assert!(registers(b"MCRS|Skin\0"));
        assert!(!registers(b"MCRS|Skin2"));
        assert!(!registers(b"xMCRS|Skin"));
        assert!(!registers(b""));
        assert!(!registers(&vec![b'a'; MAX_PAYLOAD + 1]));
        let mut at_limit = b"MCRS|Skin\0".to_vec();
        at_limit.resize(MAX_PAYLOAD, b'a');
        assert!(registers(&at_limit), "a list of exactly the limit is looked at");
        at_limit.push(b'a');
        assert!(!registers(&at_limit));
    }
}
