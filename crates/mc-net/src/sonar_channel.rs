//! `MCRS|Sonar` (SPAWN-SONAR, `docs/extensions/spawn-sonar/PLAN.md` section 3): the dark spawnable pockets one Sonar ping found, coarse blobs only.
//!
//! server -> client, big endian, `[VERSION u8][kind u8]...`; a client ignores anything it cannot decode. One ping is `Begin`, any number of `Blobs`, `Pockets`, `End`.
//!
//! | kind | payload |
//! |---|---|
//! | 0 `Begin` | ping id u16, x y z i32, radius u8, ring ms u16, show ms u16 |
//! | 1 `Blobs` | ping id u16, bin size u8 (4 or 8), count u16, then per blob: bx by bz i8, centroid x y z u8 (blocks inside the bin), fill u8 (255 = a bin of light-0 cells), flags u8 (bit 0: inner), pocket u16 |
//! | 2 `Pockets` | ping id u16, count u16, then per pocket: weight u32 (the sum of its cells' weights in eighths) |
//! | 3 `End` | ping id u16, bins u16, skipped chunks u16 |

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Sonar";
/// The payload format.
pub const VERSION: u8 = 1;
/// The most bytes a packet 250 carries.
pub const MAX_PAYLOAD: usize = 32767;
/// One blob's size on the wire, and how many a `Blobs` message holds (2000 blobs = 24 KB, inside the packet limit).
pub const BLOB_LEN: usize = 12;
pub const MAX_BLOBS: usize = 2000;
/// The most pockets one `Pockets` message holds.
pub const MAX_POCKETS: usize = 6000;

/// Whether a `REGISTER` message lists this channel.
pub fn registers(data: &[u8]) -> bool {
    data.len() <= 16 * 1024 && data.split(|b| *b == 0).any(|name| name == CHANNEL.as_bytes())
}

/// One blob: a bin of the result, relative to the sonar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blob {
    pub bx: i8,
    pub by: i8,
    pub bz: i8,
    pub centroid: (u8, u8, u8),
    pub fill: u8,
    pub inner: bool,
    pub pocket: u16,
}

/// A decoded message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Msg {
    Begin { id: u16, x: i32, y: i32, z: i32, radius: u8, ring_ms: u16, show_ms: u16 },
    Blobs { id: u16, bin: u8, blobs: Vec<Blob> },
    Pockets { id: u16, weights: Vec<u32> },
    End { id: u16, bins: u16, skipped: u16 },
}

/// The payload of a message, or `None` when it does not fit (too many blobs or pockets, a bin size other than 4 or 8).
pub fn encode(m: &Msg) -> Option<Vec<u8>> {
    let mut v = vec![VERSION];
    match m {
        Msg::Begin { id, x, y, z, radius, ring_ms, show_ms } => {
            v.push(0);
            v.extend_from_slice(&id.to_be_bytes());
            for c in [x, y, z] {
                v.extend_from_slice(&c.to_be_bytes());
            }
            v.push(*radius);
            v.extend_from_slice(&ring_ms.to_be_bytes());
            v.extend_from_slice(&show_ms.to_be_bytes());
        }
        Msg::Blobs { id, bin, blobs } => {
            if !matches!(bin, 4 | 8) || blobs.len() > MAX_BLOBS {
                return None;
            }
            v.push(1);
            v.extend_from_slice(&id.to_be_bytes());
            v.push(*bin);
            v.extend_from_slice(&(blobs.len() as u16).to_be_bytes());
            for b in blobs {
                v.extend_from_slice(&[b.bx as u8, b.by as u8, b.bz as u8, b.centroid.0, b.centroid.1, b.centroid.2, b.fill, u8::from(b.inner)]);
                v.extend_from_slice(&b.pocket.to_be_bytes());
                // (two reserved bytes keep a record at BLOB_LEN for a later field)
                v.extend_from_slice(&[0, 0]);
            }
        }
        Msg::Pockets { id, weights } => {
            if weights.len() > MAX_POCKETS {
                return None;
            }
            v.push(2);
            v.extend_from_slice(&id.to_be_bytes());
            v.extend_from_slice(&(weights.len() as u16).to_be_bytes());
            for w in weights {
                v.extend_from_slice(&w.to_be_bytes());
            }
        }
        Msg::End { id, bins, skipped } => {
            v.push(3);
            v.extend_from_slice(&id.to_be_bytes());
            v.extend_from_slice(&bins.to_be_bytes());
            v.extend_from_slice(&skipped.to_be_bytes());
        }
    }
    (v.len() <= MAX_PAYLOAD).then_some(v)
}

/// The message in a payload; `None` for a wrong VERSION, an unknown kind or a wrong length.
pub fn decode(d: &[u8]) -> Option<Msg> {
    if d.len() < 4 || d[0] != VERSION {
        return None;
    }
    let u16_at = |o: usize| u16::from_be_bytes([d[o], d[o + 1]]);
    let i32_at = |o: usize| i32::from_be_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]);
    let id = u16_at(2);
    match d[1] {
        0 => {
            if d.len() != 2 + 2 + 12 + 1 + 2 + 2 {
                return None;
            }
            Some(Msg::Begin { id, x: i32_at(4), y: i32_at(8), z: i32_at(12), radius: d[16], ring_ms: u16_at(17), show_ms: u16_at(19) })
        }
        1 => {
            if d.len() < 7 {
                return None;
            }
            let (bin, n) = (d[4], usize::from(u16_at(5)));
            if !matches!(bin, 4 | 8) || n > MAX_BLOBS || d.len() != 7 + n * BLOB_LEN {
                return None;
            }
            let mut blobs = Vec::with_capacity(n);
            for i in 0..n {
                let o = 7 + i * BLOB_LEN;
                if d[o + 7] > 1 {
                    return None;
                }
                blobs.push(Blob {
                    bx: d[o] as i8,
                    by: d[o + 1] as i8,
                    bz: d[o + 2] as i8,
                    centroid: (d[o + 3], d[o + 4], d[o + 5]),
                    fill: d[o + 6],
                    inner: d[o + 7] == 1,
                    pocket: u16_at(o + 8),
                });
            }
            Some(Msg::Blobs { id, bin, blobs })
        }
        2 => {
            if d.len() < 6 {
                return None;
            }
            let n = usize::from(u16_at(4));
            if n > MAX_POCKETS || d.len() != 6 + n * 4 {
                return None;
            }
            Some(Msg::Pockets { id, weights: (0..n).map(|i| i32_at(6 + i * 4) as u32).collect() })
        }
        3 => (d.len() == 8).then(|| Msg::End { id, bins: u16_at(4), skipped: u16_at(6) }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blob(i: i32) -> Blob {
        Blob { bx: (i % 60 - 30) as i8, by: (i % 17 - 8) as i8, bz: (-i % 50) as i8, centroid: ((i % 4) as u8, (i % 3) as u8, 1), fill: (i % 256) as u8, inner: i % 5 == 0, pocket: (i % 300) as u16 }
    }

    #[test]
    fn every_kind_round_trips() {
        assert!(CHANNEL.len() <= 20);
        let msgs = [
            Msg::Begin { id: 7, x: -1234, y: 12, z: 99_999, radius: 128, ring_ms: 2000, show_ms: 8000 },
            Msg::Blobs { id: 7, bin: 4, blobs: (0..50).map(blob).collect() },
            Msg::Blobs { id: 65535, bin: 8, blobs: vec![] },
            Msg::Pockets { id: 7, weights: vec![0, 5, 4_000_000_000] },
            Msg::End { id: 7, bins: 6000, skipped: 12 },
        ];
        for m in msgs {
            let bytes = encode(&m).expect("fits");
            assert_eq!(decode(&bytes), Some(m.clone()), "{m:?}");
            assert!(bytes.len() <= MAX_PAYLOAD);
        }
    }

    #[test]
    fn a_full_blob_message_fits_one_packet() {
        let m = Msg::Blobs { id: 1, bin: 4, blobs: (0..MAX_BLOBS as i32).map(blob).collect() };
        let bytes = encode(&m).expect("2000 blobs fit");
        assert!(bytes.len() <= MAX_PAYLOAD, "{}", bytes.len());
        assert_eq!(decode(&bytes), Some(m));
        assert!(encode(&Msg::Blobs { id: 1, bin: 4, blobs: (0..MAX_BLOBS as i32 + 1).map(blob).collect() }).is_none());
        assert!(encode(&Msg::Pockets { id: 1, weights: vec![1; MAX_POCKETS] }).expect("fits").len() <= MAX_PAYLOAD);
        assert!(encode(&Msg::Pockets { id: 1, weights: vec![1; MAX_POCKETS + 1] }).is_none());
    }

    #[test]
    fn refuses_the_wrong_shape() {
        let good = encode(&Msg::Blobs { id: 3, bin: 4, blobs: (0..3).map(blob).collect() }).unwrap();
        assert!(decode(&[]).is_none());
        assert!(decode(&good[..good.len() - 1]).is_none());
        let mut v = good.clone();
        v.push(0);
        assert!(decode(&v).is_none());
        let mut v = good.clone();
        v[0] = 9;
        assert!(decode(&v).is_none());
        let mut v = good.clone();
        v[1] = 9;
        assert!(decode(&v).is_none());
        let mut v = good.clone();
        v[4] = 5;
        assert!(decode(&v).is_none(), "a bin size other than 4 or 8");
        let mut v = good.clone();
        v[7 + 7] = 2;
        assert!(decode(&v).is_none(), "a flag other than 0 or 1");
        let begin = encode(&Msg::Begin { id: 1, x: 0, y: 0, z: 0, radius: 1, ring_ms: 1, show_ms: 1 }).unwrap();
        assert!(decode(&begin[..begin.len() - 1]).is_none());
        let end = encode(&Msg::End { id: 1, bins: 1, skipped: 0 }).unwrap();
        assert!(decode(&end[..end.len() - 1]).is_none());
        let pockets = encode(&Msg::Pockets { id: 1, weights: vec![1, 2] }).unwrap();
        assert!(decode(&pockets[..pockets.len() - 2]).is_none());
    }
}
