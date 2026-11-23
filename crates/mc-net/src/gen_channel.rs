//! `MCRS|Gen` (SEEDGEN-LOD S3, playtest 1115 L4): the plugin channel (packet 250, extension, not a vanilla one) on which a Rust server tells a Rust client how
//! its overworld is generated (the seed, the world's bounds and the generator config of the active version), so that the client can make the distant terrain
//! of land nobody has seen from the world's seed itself (`mc_core::lod_seed`, the client builds LODs even on a server).
//!
//! Same convention as the other `MCRS|` channels: the client lists the channel in its `REGISTER` message; a server with `lod-share-worldgen=false`, or a
//! world without a seed generator (superflat), sends nothing at all, and a vanilla client or server never sees the channel. The client then keeps building
//! its distant terrain from the chunks it is sent, as before.
//!
//! * server -> client `Info`: `[VERSION][1][serial u32][index u16][count u16][bytes]`, one fragment of the world's wire form (`SeedInfo::to_wire` in
//!   `mc-core`: seed, bounds, engine and sampler versions, the deflated config), at most [`FRAGMENT`] bytes each, in order. A new `serial` starts a
//!   new message (a config published while the client is in the world, or a new world): the client drops what it held of the old one.
//!
//!   The whole message may end with the world identity stamp (LOD world id, COMPAT 44): the marker `WID1` and a u64, the id the server saved in its world folder. A
//!   client keys its client-built LOD cache by it, so a world reset with the same seed and config is a fresh cache; an older client ignores the bytes after the
//!   deflated config, and a server that sends none (an older one) leaves the key as it was.
//!
//!   The stamps the config refers to (sculpted peaks, stamp carvers; WORLDGEN-FIX-A, COMPAT 48) ride between the deflated config and the world id: `[u32 len][stamp
//!   bytes]` for each, then the section's length and `STP1`. A client puts them in its stamp library (checked by their sha) and makes terrain from the seed only
//!   when every stamp the config names is there (`SeedInfo::missing_stamps`); an older client ignores the bytes, an older server sends none and the client then
//!   needs the pack's copies (`MCRS|Content`) before it builds anything from the seed.
//!
//! A payload of an unknown VERSION or kind, a truncated one, a fragment out of order, or one with a value out of range is ignored by the client.

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Gen";
/// The payload format.
pub const VERSION: u8 = 1;
/// The most bytes of the world's wire form in one fragment (the whole payload stays under a plugin message's 32000).
pub const FRAGMENT: usize = 30000;
/// The most fragments of one message (about 8.4 MB: a config with every pack's worldgen part is far below).
pub const MAX_FRAGMENTS: usize = 280;
/// A `REGISTER` payload over this is not looked at.
pub const MAX_REGISTER: usize = 16 * 1024;

const KIND_INFO: u8 = 1;
const HEADER: usize = 2 + 4 + 2 + 2;

/// Whether a `REGISTER` message lists this channel (NUL separated names).
pub fn registers(data: &[u8]) -> bool {
    data.len() <= MAX_REGISTER && data.split(|b| *b == 0).any(|name| name == CHANNEL.as_bytes())
}

/// The payloads (plugin message bodies) that carry `data` as message `serial`. Empty for data that would need more than [`MAX_FRAGMENTS`].
pub fn encode(serial: u32, data: &[u8]) -> Vec<Vec<u8>> {
    let count = data.len().div_ceil(FRAGMENT).max(1);
    if count > MAX_FRAGMENTS {
        return Vec::new();
    }
    (0..count)
        .map(|i| {
            let part = &data[(i * FRAGMENT).min(data.len())..((i + 1) * FRAGMENT).min(data.len())];
            let mut v = Vec::with_capacity(HEADER + part.len());
            v.push(VERSION);
            v.push(KIND_INFO);
            v.extend_from_slice(&serial.to_be_bytes());
            v.extend_from_slice(&(i as u16).to_be_bytes());
            v.extend_from_slice(&(count as u16).to_be_bytes());
            v.extend_from_slice(part);
            v
        })
        .collect()
}

/// One decoded fragment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fragment<'a> {
    pub serial: u32,
    pub index: u16,
    pub count: u16,
    pub bytes: &'a [u8],
}

/// `None` for anything that is not a well-formed `Info` fragment.
pub fn decode(d: &[u8]) -> Option<Fragment<'_>> {
    if d.len() < HEADER || d.len() > HEADER + FRAGMENT || d[0] != VERSION || d[1] != KIND_INFO {
        return None;
    }
    let (serial, index, count) = (u32::from_be_bytes([d[2], d[3], d[4], d[5]]), u16::from_be_bytes([d[6], d[7]]), u16::from_be_bytes([d[8], d[9]]));
    if count == 0 || count as usize > MAX_FRAGMENTS || index >= count {
        return None;
    }
    Some(Fragment { serial, index, count, bytes: &d[HEADER..] })
}

/// The client's side: puts the fragments of a message back together.
#[derive(Debug, Default)]
pub struct Assembler {
    serial: Option<u32>,
    count: u16,
    next: u16,
    data: Vec<u8>,
}

impl Assembler {
    /// Takes one payload; returns the whole message when this was its last fragment. A fragment of a new serial starts over (only its first one is
    /// taken); one that is not the next of the message in progress drops the message.
    pub fn push(&mut self, payload: &[u8]) -> Option<Vec<u8>> {
        let f = decode(payload)?;
        if self.serial != Some(f.serial) {
            *self = Assembler::default();
            if f.index != 0 {
                return None;
            }
            self.serial = Some(f.serial);
            self.count = f.count;
        }
        if f.index != self.next || f.count != self.count {
            *self = Assembler::default();
            return None;
        }
        self.data.extend_from_slice(f.bytes);
        self.next += 1;
        if self.next == self.count {
            self.serial = None;
            return Some(std::mem::take(&mut self.data));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_finds_the_name_among_others() {
        assert!(registers(b"MCRS|Lod\0MCRS|Gen\0MCRS|Art"));
        assert!(registers(b"MCRS|Gen"));
        assert!(!registers(b"MCRS|Lod\0MCRS|Generic"));
        assert!(!registers(&vec![b'a'; MAX_REGISTER + 1]));
        assert!(CHANNEL.len() <= 20);
    }

    #[test]
    fn a_message_of_any_size_comes_back_whole() {
        for len in [0usize, 1, 29_999, 30_000, 30_001, 95_000] {
            let data: Vec<u8> = (0..len).map(|i| (i * 7) as u8).collect();
            let parts = encode(9, &data);
            assert_eq!(parts.len(), len.div_ceil(FRAGMENT).max(1));
            assert!(parts.iter().all(|p| p.len() <= 32000));
            let mut a = Assembler::default();
            let mut got = None;
            for (i, p) in parts.iter().enumerate() {
                let r = a.push(p);
                assert_eq!(r.is_some(), i + 1 == parts.len());
                got = got.or(r);
            }
            assert_eq!(got.as_deref(), Some(&data[..]), "{len}");
        }
    }

    #[test]
    fn a_new_serial_replaces_a_message_in_progress_and_gaps_drop_it() {
        let data = vec![1u8; 70_000];
        let old = encode(1, &data);
        let new = encode(2, &data);
        let mut a = Assembler::default();
        assert!(a.push(&old[0]).is_none());
        // a new message starts: the old one is gone, the new one comes whole
        let mut got = None;
        for p in &new {
            got = got.or(a.push(p));
        }
        assert_eq!(got.map(|g| g.len()), Some(70_000));
        // a fragment missing: the message is dropped, never delivered short
        let mut a = Assembler::default();
        assert!(a.push(&new[0]).is_none());
        assert!(a.push(&new[2]).is_none());
        assert!(a.push(&new[1]).is_none(), "the message was dropped at the gap");
        // a message that starts in the middle is ignored
        let mut a = Assembler::default();
        assert!(a.push(&new[1]).is_none() && a.push(&new[2]).is_none());
        // the same fragment twice does not deliver twice
        let mut a = Assembler::default();
        let one = encode(3, &[5u8; 10]);
        assert_eq!(a.push(&one[0]).map(|g| g.len()), Some(10));
        assert!(a.push(&one[0]).is_some(), "a message that is sent again is read again");
    }

    #[test]
    fn garbage_is_ignored() {
        let mut a = Assembler::default();
        for bad in [&[][..], &[1], &[1, 1], &[2, 1, 0, 0, 0, 0, 0, 0, 0, 1], &[1, 9, 0, 0, 0, 0, 0, 0, 0, 1], &[1, 1, 0, 0, 0, 0, 0, 1, 0, 1], &[1, 1, 0, 0, 0, 0, 0, 0, 0, 0]] {
            assert!(decode(bad).is_none(), "{bad:?}");
            assert!(a.push(bad).is_none());
        }
        let too_many = {
            let mut v = vec![VERSION, 1, 0, 0, 0, 0, 0, 0];
            v.extend_from_slice(&((MAX_FRAGMENTS + 1) as u16).to_be_bytes());
            v
        };
        assert!(decode(&too_many).is_none());
        assert!(encode(1, &vec![0u8; FRAGMENT * MAX_FRAGMENTS + 1]).is_empty());
        let mut big = vec![VERSION, 1, 0, 0, 0, 0, 0, 0, 0, 1];
        big.extend(std::iter::repeat_n(0u8, FRAGMENT + 1));
        assert!(decode(&big).is_none());
    }
}
