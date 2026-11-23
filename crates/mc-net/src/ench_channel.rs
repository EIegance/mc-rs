//! `MCRS|Ench`: the plugin channel (packet 250, extension, not a vanilla one) of the enchanting rework (docs/extensions/
//! enchanting-rework-design.md 1.3 / 2.1). Same convention as `MCRS|Skin`: a Rust client announces it in its `REGISTER` message;
//! the server (with `enchanting-rework` on) answers with its configuration; vanilla clients never register and never see a byte.
//!
//! Every message is `[VERSION][kind][body]`:
//!
//! | direction | kind | body |
//! |---|---|---|
//! | server -> client | 0 `Config` | `[u16 len][UTF-8 text]`: `EnchConfig::to_text()`, sent once in reply to the `REGISTER` |
//! | server -> client | 1 `Notice` | `[u8 code][u16 len][UTF-8 text]`: the reason a table / anvil operation was refused |
//! | client -> server | 2 `Ack` | empty; the VERSION byte is the config version the client understood |
//!
//! A client that does not understand the Config's VERSION ignores it and does not acknowledge: the server then treats it as a
//! vanilla client (inventory lapis, no quote panel). Only an acknowledged player is "ext-capable" (the table window with the
//! lapis slot).

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Ench";
/// The channel a client uses to announce the channels it listens on.
pub const REGISTER: &str = "REGISTER";
/// The payload format. Bumped whenever a rule the client previews changes (2: the flat `anvil.rename-cost`, hoe repair,
/// `table.unbreaking-any`, the merge's carried repair debt): an older client ignores the Config, does not acknowledge, and is
/// treated as a vanilla client, so it never shows a wrong preview.
pub const VERSION: u8 = 2;
/// A payload over this is refused before it is looked at (the real Config is about 3 KB).
pub const MAX_PAYLOAD: usize = 16 * 1024;
/// The longest text a message carries (packet 250 holds 32 767 bytes).
pub const MAX_TEXT: usize = 16 * 1024 - 8;

pub const KIND_CONFIG: u8 = 0;
pub const KIND_NOTICE: u8 = 1;
pub const KIND_ACK: u8 = 2;

/// Notice codes (what was refused): defined next to the table that raises them.
pub use mc_core::ench_ext::notice::{BOOK as NOTICE_BOOK, LAPIS as NOTICE_LAPIS, LEVELS as NOTICE_LEVELS, OTHER as NOTICE_OTHER};

/// A decoded message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    Config { text: String },
    Notice { code: u8, text: String },
    /// The VERSION the client acknowledges.
    Ack { version: u8 },
}

/// Why a payload was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnchError {
    TooBig,
    /// An unknown VERSION (the receiver behaves as if the extension were off).
    Version(u8),
    Length,
    Kind(u8),
    Text,
}

/// The `REGISTER` message that announces this channel alone.
pub fn register_payload() -> Vec<u8> {
    CHANNEL.as_bytes().to_vec()
}

/// A `REGISTER` message listing several channels (NUL separated).
pub fn register_list(channels: &[&str]) -> Vec<u8> {
    channels.join("\0").into_bytes()
}

/// Whether a `REGISTER` message lists this channel.
pub fn registers(data: &[u8]) -> bool {
    data.len() <= MAX_PAYLOAD && data.split(|b| *b == 0).any(|name| name == CHANNEL.as_bytes())
}

fn text_message(kind: u8, code: Option<u8>, text: &str) -> Result<Vec<u8>, EnchError> {
    if text.len() > MAX_TEXT {
        return Err(EnchError::TooBig);
    }
    let mut out = Vec::with_capacity(6 + text.len());
    out.push(VERSION);
    out.push(kind);
    out.extend(code);
    out.extend_from_slice(&(text.len() as u16).to_be_bytes());
    out.extend_from_slice(text.as_bytes());
    Ok(out)
}

/// The server's Config message.
pub fn encode_config(text: &str) -> Result<Vec<u8>, EnchError> {
    text_message(KIND_CONFIG, None, text)
}

/// The server's Notice message.
pub fn encode_notice(code: u8, text: &str) -> Result<Vec<u8>, EnchError> {
    text_message(KIND_NOTICE, Some(code), text)
}

/// The client's acknowledgement of the Config it understood.
pub fn encode_ack() -> Vec<u8> {
    vec![VERSION, KIND_ACK]
}

/// The message of a payload. An unknown VERSION is reported before the rest is looked at.
pub fn decode(data: &[u8]) -> Result<Message, EnchError> {
    if data.len() > MAX_PAYLOAD {
        return Err(EnchError::TooBig);
    }
    let [version, kind, rest @ ..] = data else { return Err(EnchError::Length) };
    if *version != VERSION {
        return Err(EnchError::Version(*version));
    }
    let text = |rest: &[u8]| -> Result<String, EnchError> {
        let [h, l, body @ ..] = rest else { return Err(EnchError::Length) };
        if body.len() != u16::from_be_bytes([*h, *l]) as usize {
            return Err(EnchError::Length);
        }
        String::from_utf8(body.to_vec()).map_err(|_| EnchError::Text)
    };
    match *kind {
        KIND_CONFIG => Ok(Message::Config { text: text(rest)? }),
        KIND_NOTICE => {
            let [code, rest @ ..] = rest else { return Err(EnchError::Length) };
            Ok(Message::Notice { code: *code, text: text(rest)? })
        }
        KIND_ACK if rest.is_empty() => Ok(Message::Ack { version: *version }),
        KIND_ACK => Err(EnchError::Length),
        k => Err(EnchError::Kind(k)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_channel_name_fits_packet_250() {
        const { assert!(CHANNEL.len() <= 20 && REGISTER.len() <= 20) };
        const { assert!(MAX_TEXT + 8 <= MAX_PAYLOAD && MAX_PAYLOAD < 32767) };
    }

    #[test]
    fn a_config_round_trips() {
        let text = "table.cost.min=1\ntable.cost.max=10\n";
        let d = encode_config(text).unwrap();
        assert_eq!(&d[..4], &[VERSION, KIND_CONFIG, 0, text.len() as u8]);
        assert_eq!(decode(&d), Ok(Message::Config { text: text.to_string() }));
        // an empty text and a non-ASCII one
        assert_eq!(decode(&encode_config("").unwrap()), Ok(Message::Config { text: String::new() }));
        assert_eq!(decode(&encode_config("\u{e9}").unwrap()), Ok(Message::Config { text: "\u{e9}".into() }));
    }

    #[test]
    fn a_notice_round_trips_with_its_code() {
        let d = encode_notice(NOTICE_LAPIS, "Not enough lapis lazuli: this option needs 3.").unwrap();
        assert_eq!(&d[..3], &[VERSION, KIND_NOTICE, NOTICE_LAPIS]);
        assert_eq!(decode(&d), Ok(Message::Notice { code: NOTICE_LAPIS, text: "Not enough lapis lazuli: this option needs 3.".into() }));
    }

    #[test]
    fn an_ack_is_two_bytes() {
        assert_eq!(encode_ack(), vec![VERSION, 2]);
        assert_eq!(decode(&encode_ack()), Ok(Message::Ack { version: VERSION }));
        assert_eq!(decode(&[VERSION, KIND_ACK, 0]), Err(EnchError::Length));
    }

    #[test]
    fn a_version_1_client_and_a_version_2_server_part_as_vanilla_peers() {
        // the three rule changes of version 2: a v1 payload is an unknown version here (a v1 client ignores ours the same way)
        assert_eq!(VERSION, 2);
        assert_eq!(decode(&[1, KIND_CONFIG, 0, 0]), Err(EnchError::Version(1)));
        assert_eq!(decode(&[1, KIND_ACK]), Err(EnchError::Version(1)));
    }

    #[test]
    fn malformed_payloads_are_refused() {
        assert_eq!(decode(&[]), Err(EnchError::Length));
        assert_eq!(decode(&[VERSION]), Err(EnchError::Length));
        assert_eq!(decode(&[9, KIND_CONFIG, 0, 0]), Err(EnchError::Version(9)), "the version is looked at first");
        assert_eq!(decode(&[9]), Err(EnchError::Length));
        assert_eq!(decode(&[VERSION, 7]), Err(EnchError::Kind(7)));
        let mut d = encode_config("abc").unwrap();
        d.push(b'd');
        assert_eq!(decode(&d), Err(EnchError::Length), "one byte too many");
        d.pop();
        d.pop();
        assert_eq!(decode(&d), Err(EnchError::Length), "one byte too few");
        let mut d = encode_config("abc").unwrap();
        d[4] = 0xFF;
        assert_eq!(decode(&d), Err(EnchError::Text), "invalid UTF-8");
        assert_eq!(decode(&[VERSION, KIND_NOTICE]), Err(EnchError::Length), "no code");
        assert_eq!(decode(&[VERSION, KIND_NOTICE, 1, 0]), Err(EnchError::Length), "half a length");
        assert_eq!(decode(&vec![VERSION; MAX_PAYLOAD + 1]), Err(EnchError::TooBig));
        assert_eq!(encode_config(&"x".repeat(MAX_TEXT + 1)), Err(EnchError::TooBig));
        assert!(decode(&encode_config(&"x".repeat(MAX_TEXT)).unwrap()).is_ok(), "the longest text still goes");
    }

    #[test]
    fn register_lists_are_nul_separated() {
        assert!(registers(&register_payload()));
        assert!(registers(b"MCRS|Skin\0MCRS|Ench"));
        assert!(registers(&register_list(&["MCRS|Skin", CHANNEL])));
        assert!(registers(b"MC|Other\0MCRS|Ench\0Third"));
        assert!(!registers(b"MCRS|Ench2"));
        assert!(!registers(b"MCRS|Skin"));
        assert!(!registers(&vec![b'a'; MAX_PAYLOAD + 1]));
    }
}
