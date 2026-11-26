//! `MCRS|Lod` v2 (LOD-SERVER-CACHE, LOD plan slice L5): the server sends distant-terrain sections (`mc-lod`) that it built from its save, so a
//! client does not build them itself. Our client + server only; the server answers only a client that said Hello, so a vanilla client or an
//! older Rust client is never sent anything, and a server without the channel is simply silent (the client then builds its own).
//!
//! The unit is the **column node**: the sections of one level over one `32 << level` block square (`level`, `x`, `z` are node coordinates, the
//! same as `mc_lod::select::Node`). The client asks for the nodes its view needs, with the column version of what its cache already holds
//! (`mc_lod::column::column_version`, 0 for nothing); the server answers per node with either `Same` or the sections followed by a `ColumnEnd`
//! that lists which y rows the column has (the client drops any other section of the node). Section payloads are the store's own bytes
//! (`mc_lod::codec`, deflated), so a client puts them in its cache unchanged; one that does not fit a plugin message is split into fragments.
//!
//! ```text
//! C->S Hello     [2][1][distance_chunks u16]
//! S->C Caps      [2][2][world_uid u64][max_distance_chunks u16][top_level u8]
//! C->S Want      [2][3][dim i8][n u16][(level u8, x i32, z i32, have u32) * n]
//! S->C Section   [2][4][key u64][frag u8][frags u8][bytes]
//! S->C ColumnEnd [2][5][dim i8][level u8][x i32][z i32][version u32][n u8][y i16 * n]
//! S->C Same      [2][6][dim i8][n u16][(level u8, x i32, z i32) * n]
//! S->C Dirty     [2][7][dim i8][n u16][(level u8, x i32, z i32) * n]
//! C->S Unwant    [2][8][dim i8][n u16][(level u8, x i32, z i32) * n]
//! ```
//! All big endian. Anything that does not decode is ignored.
//!
//! `Unwant` (LOD-MEM-E, the same payload VERSION): the client no longer needs these nodes (its view moved on); the server drops them from its queue and
//! from what it has not sent yet. It is a new message kind, so a peer from before it ignores it (an older server just answers the asks as before; an older
//! client never sends one): no version bump, nobody is cut off.

use std::collections::HashMap;

/// The channel's name (at most 20 characters).
pub const CHANNEL: &str = "MCRS|Lod";
/// The payload version, the first byte of every message. **Bump it with `mc_lod::codec::FORMAT`** (the section bytes are the store's own, so a
/// peer of another codec format must not be sent them: a peer of another VERSION ignores every message, the client then builds its own LOD
/// and the server sends it nothing). v2: codec FORMAT 2; v3: codec FORMAT 3 (LK-3 leaf fill); v4: the sections may be zstd frames (flag bit 3, ZSTD-WIRE), still FORMAT 3; v5: codec FORMAT 4 (known air, no-data biome 255); v6: codec FORMAT 5 (a water voxel takes its sky light from the bottom layer of the mip). v7: codec FORMAT 6 (V2-4: the fill plane, the mean-light mip). v8: codec FORMAT 7 (LOD-SNOWGRASS: plant marks at levels 1 and 2). v9: codec FORMAT 8 (LOD F1: the column plane of the sections of level >= 3).
pub const VERSION: u8 = 9;
/// The largest payload a plugin message carries (the length is a signed 16 bit number).
pub const MAX_PAYLOAD: usize = 32000;
/// The most nodes one `Want`, `Same` or `Dirty` lists.
pub const MAX_NODES: usize = 1024;
/// The most section bytes in one fragment.
pub const FRAGMENT: usize = 30000;
/// The most fragments of one section (a 32^3 section with 15 bit indices is about 100 kB before deflate).
pub const MAX_FRAGMENTS: usize = 8;
/// The most sections a column lists.
pub const MAX_ROWS: usize = 32;

const K_HELLO: u8 = 1;
const K_CAPS: u8 = 2;
const K_WANT: u8 = 3;
const K_SECTION: u8 = 4;
const K_END: u8 = 5;
const K_SAME: u8 = 6;
const K_DIRTY: u8 = 7;
const K_UNWANT: u8 = 8;

/// A column node: `(level, x, z)`.
pub type Node = (u8, i32, i32);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToServer {
    /// The client wants LOD up to this many chunks.
    Hello { distance_chunks: u16 },
    /// Nodes with the version of what the client has (0: nothing).
    Want { dim: i8, nodes: Vec<(Node, u32)> },
    /// Nodes asked for earlier that the client no longer needs (LOD-MEM-E).
    Unwant { dim: i8, nodes: Vec<Node> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToClient {
    Caps { world_uid: u64, max_distance_chunks: u16, top_level: u8 },
    /// One fragment of a section's bytes.
    Section { key: u64, frag: u8, frags: u8, bytes: Vec<u8> },
    /// The node's sections were all sent: these are its rows, and this is its version.
    ColumnEnd { dim: i8, node: Node, version: u32, rows: Vec<i16> },
    /// These nodes are as the client has them.
    Same { dim: i8, nodes: Vec<Node> },
    /// These nodes changed on the server since they were sent.
    Dirty { dim: i8, nodes: Vec<Node> },
}

fn put_nodes(v: &mut Vec<u8>, nodes: &[Node]) {
    let n = nodes.len().min(MAX_NODES);
    v.extend_from_slice(&(n as u16).to_be_bytes());
    for &(l, x, z) in &nodes[..n] {
        v.push(l);
        v.extend_from_slice(&x.to_be_bytes());
        v.extend_from_slice(&z.to_be_bytes());
    }
}

fn int(d: &[u8], o: usize) -> i32 {
    i32::from_be_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

/// The highest LOD level (`mc_lod::MAX_LEVEL`; this crate does not depend on `mc-lod`). A level past it would shift a section's size to zero
/// (`32 << level`) and divide by it in the client's selection (crash audit 1115 #8), so a message that names one is not decoded.
const MAX_LEVEL: u8 = 7;

fn get_nodes(d: &[u8], at: usize) -> Option<Vec<Node>> {
    let n = u16::from_be_bytes([*d.get(at)?, *d.get(at + 1)?]) as usize;
    if n > MAX_NODES || d.len() != at + 2 + n * 9 {
        return None;
    }
    let nodes: Vec<Node> = (0..n).map(|i| (d[at + 2 + i * 9], int(d, at + 3 + i * 9), int(d, at + 7 + i * 9))).collect();
    if nodes.iter().any(|n| n.0 > MAX_LEVEL) {
        return None;
    }
    Some(nodes)
}

impl ToServer {
    pub fn encode(&self) -> Vec<u8> {
        let mut v = vec![VERSION];
        match self {
            ToServer::Hello { distance_chunks } => {
                v.push(K_HELLO);
                v.extend_from_slice(&distance_chunks.to_be_bytes());
            }
            ToServer::Want { dim, nodes } => {
                v.push(K_WANT);
                v.push(*dim as u8);
                let n = nodes.len().min(MAX_NODES);
                v.extend_from_slice(&(n as u16).to_be_bytes());
                for &((l, x, z), have) in &nodes[..n] {
                    v.push(l);
                    v.extend_from_slice(&x.to_be_bytes());
                    v.extend_from_slice(&z.to_be_bytes());
                    v.extend_from_slice(&have.to_be_bytes());
                }
            }
            ToServer::Unwant { dim, nodes } => {
                v.push(K_UNWANT);
                v.push(*dim as u8);
                put_nodes(&mut v, nodes);
            }
        }
        v
    }

    /// Whether the payload is a `Want` or an `Unwant` (by its two header bytes; it may still not decode): the server counts these before decoding one.
    pub fn is_want(d: &[u8]) -> bool {
        d.len() >= 2 && d[0] == VERSION && (d[1] == K_WANT || d[1] == K_UNWANT)
    }

    pub fn decode(d: &[u8]) -> Option<ToServer> {
        if d.len() < 2 || d[0] != VERSION {
            return None;
        }
        match d[1] {
            K_HELLO if d.len() == 4 => Some(ToServer::Hello { distance_chunks: u16::from_be_bytes([d[2], d[3]]) }),
            K_WANT if d.len() >= 5 => {
                let n = u16::from_be_bytes([d[3], d[4]]) as usize;
                if n > MAX_NODES || d.len() != 5 + n * 13 {
                    return None;
                }
                let nodes: Vec<(Node, u32)> = (0..n)
                    .map(|i| {
                        let o = 5 + i * 13;
                        ((d[o], int(d, o + 1), int(d, o + 5)), u32::from_be_bytes([d[o + 9], d[o + 10], d[o + 11], d[o + 12]]))
                    })
                    .collect();
                if nodes.iter().any(|(n, _)| n.0 > MAX_LEVEL) {
                    return None;
                }
                Some(ToServer::Want { dim: d[2] as i8, nodes })
            }
            K_UNWANT if d.len() >= 5 => Some(ToServer::Unwant { dim: d[2] as i8, nodes: get_nodes(d, 3)? }),
            _ => None,
        }
    }
}

impl ToClient {
    pub fn encode(&self) -> Vec<u8> {
        let mut v = vec![VERSION];
        match self {
            ToClient::Caps { world_uid, max_distance_chunks, top_level } => {
                v.push(K_CAPS);
                v.extend_from_slice(&world_uid.to_be_bytes());
                v.extend_from_slice(&max_distance_chunks.to_be_bytes());
                v.push(*top_level);
            }
            ToClient::Section { key, frag, frags, bytes } => {
                v.push(K_SECTION);
                v.extend_from_slice(&key.to_be_bytes());
                v.push(*frag);
                v.push(*frags);
                v.extend_from_slice(bytes);
            }
            ToClient::ColumnEnd { dim, node, version, rows } => {
                v.push(K_END);
                v.push(*dim as u8);
                v.push(node.0);
                v.extend_from_slice(&node.1.to_be_bytes());
                v.extend_from_slice(&node.2.to_be_bytes());
                v.extend_from_slice(&version.to_be_bytes());
                let n = rows.len().min(MAX_ROWS);
                v.push(n as u8);
                for y in &rows[..n] {
                    v.extend_from_slice(&y.to_be_bytes());
                }
            }
            ToClient::Same { dim, nodes } => {
                v.push(K_SAME);
                v.push(*dim as u8);
                put_nodes(&mut v, nodes);
            }
            ToClient::Dirty { dim, nodes } => {
                v.push(K_DIRTY);
                v.push(*dim as u8);
                put_nodes(&mut v, nodes);
            }
        }
        v
    }

    pub fn decode(d: &[u8]) -> Option<ToClient> {
        if d.len() < 2 || d[0] != VERSION {
            return None;
        }
        match d[1] {
            K_CAPS if d.len() == 13 && d[12] <= MAX_LEVEL => Some(ToClient::Caps {
                world_uid: u64::from_be_bytes(d[2..10].try_into().ok()?),
                max_distance_chunks: u16::from_be_bytes([d[10], d[11]]),
                top_level: d[12],
            }),
            K_SECTION if d.len() >= 12 => {
                let (frag, frags) = (d[10], d[11]);
                if frags == 0 || frags as usize > MAX_FRAGMENTS || frag >= frags {
                    return None;
                }
                Some(ToClient::Section { key: u64::from_be_bytes(d[2..10].try_into().ok()?), frag, frags, bytes: d[12..].to_vec() })
            }
            K_END if d.len() >= 17 => {
                let n = d[16] as usize;
                if n > MAX_ROWS || d.len() != 17 + n * 2 || d[3] > MAX_LEVEL {
                    return None;
                }
                let rows = (0..n).map(|i| i16::from_be_bytes([d[17 + i * 2], d[18 + i * 2]])).collect();
                Some(ToClient::ColumnEnd { dim: d[2] as i8, node: (d[3], int(d, 4), int(d, 8)), version: u32::from_be_bytes([d[12], d[13], d[14], d[15]]), rows })
            }
            K_SAME if d.len() >= 5 => Some(ToClient::Same { dim: d[2] as i8, nodes: get_nodes(d, 3)? }),
            K_DIRTY if d.len() >= 5 => Some(ToClient::Dirty { dim: d[2] as i8, nodes: get_nodes(d, 3)? }),
            _ => None,
        }
    }
}

/// The payloads that carry one section's stored bytes: one, or fragments of at most [`FRAGMENT`] bytes. `None` when it would take more than
/// [`MAX_FRAGMENTS`] (such a section is not sent).
pub fn section_payloads(key: u64, bytes: &[u8]) -> Option<Vec<Vec<u8>>> {
    let frags = bytes.len().div_ceil(FRAGMENT).max(1);
    if frags > MAX_FRAGMENTS {
        return None;
    }
    Some(
        (0..frags)
            .map(|i| ToClient::Section { key, frag: i as u8, frags: frags as u8, bytes: bytes[i * FRAGMENT..((i + 1) * FRAGMENT).min(bytes.len())].to_vec() }.encode())
            .collect(),
    )
}

/// Puts a section's fragments back together (the connection is ordered, so fragments of one key follow each other; anything out of order starts over).
#[derive(Default)]
pub struct Fragments {
    open: HashMap<u64, (u8, Vec<u8>)>,
}

impl Fragments {
    /// The whole section once its last fragment arrived.
    pub fn push(&mut self, key: u64, frag: u8, frags: u8, bytes: Vec<u8>) -> Option<Vec<u8>> {
        if frags == 1 {
            self.open.remove(&key);
            return Some(bytes);
        }
        if frag == 0 {
            if self.open.len() >= 64 {
                self.open.clear();
            }
            self.open.insert(key, (1, bytes));
            return None;
        }
        let e = self.open.get_mut(&key)?;
        if e.0 != frag {
            self.open.remove(&key);
            return None;
        }
        e.0 += 1;
        e.1.extend_from_slice(&bytes);
        if e.0 == frags {
            return self.open.remove(&key).map(|(_, b)| b);
        }
        None
    }
}

/// How the sections of the surface-only send are costed against a player's budget: the bytes a payload takes on the wire.
pub fn wire_cost(payload: &[u8]) -> usize {
    payload.len() + 24 // (the packet's own header, the channel name, TCP)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_message_round_trips() {
        let c = ToServer::Hello { distance_chunks: 80 };
        assert_eq!(ToServer::decode(&c.encode()), Some(c));
        let w = ToServer::Want { dim: -1, nodes: vec![((0, -5, 7), 0), ((5, 100000, -2), 0xDEAD_BEEF)] };
        assert_eq!(ToServer::decode(&w.encode()), Some(w));
        let u = ToServer::Unwant { dim: 1, nodes: vec![(0, -5, 7), (7, 100, -100)] };
        assert_eq!(ToServer::decode(&u.encode()), Some(u));
        assert_eq!(ToServer::decode(&ToServer::Unwant { dim: 0, nodes: vec![] }.encode()), Some(ToServer::Unwant { dim: 0, nodes: vec![] }));
        for m in [
            ToClient::Caps { world_uid: 0x0123_4567_89AB_CDEF, max_distance_chunks: 80, top_level: 5 },
            ToClient::Section { key: u64::MAX, frag: 1, frags: 3, bytes: vec![1, 2, 3] },
            ToClient::ColumnEnd { dim: 1, node: (2, -9, 9), version: 77, rows: vec![-4, 0, 7] },
            ToClient::ColumnEnd { dim: 0, node: (0, 0, 0), version: 0, rows: vec![] },
            ToClient::Same { dim: 0, nodes: vec![(1, 2, 3), (4, -5, -6)] },
            ToClient::Dirty { dim: 0, nodes: vec![] },
        ] {
            assert_eq!(ToClient::decode(&m.encode()), Some(m.clone()), "{m:?}");
        }
    }

    /// Crash audit 1115 #8: a node level past `mc_lod::MAX_LEVEL` (7) is not decoded (ColumnEnd, Same, Dirty, Want, Caps).
    #[test]
    fn a_level_past_the_top_is_refused() {
        let end = |level: u8| ToClient::ColumnEnd { dim: 0, node: (level, 1, 2), version: 3, rows: vec![] }.encode();
        assert!(ToClient::decode(&end(7)).is_some());
        for level in [8u8, 27, 31, 255] {
            assert!(ToClient::decode(&end(level)).is_none(), "ColumnEnd level {level}");
            assert!(ToClient::decode(&ToClient::Same { dim: 0, nodes: vec![(level, 0, 0)] }.encode()).is_none());
            assert!(ToClient::decode(&ToClient::Dirty { dim: 0, nodes: vec![(1, 0, 0), (level, 0, 0)] }.encode()).is_none());
            assert!(ToClient::decode(&ToClient::Caps { world_uid: 1, max_distance_chunks: 8, top_level: level }.encode()).is_none());
            assert!(ToServer::decode(&ToServer::Want { dim: 0, nodes: vec![((level, 0, 0), 0)] }.encode()).is_none());
            assert!(ToServer::decode(&ToServer::Unwant { dim: 0, nodes: vec![(level, 0, 0)] }.encode()).is_none());
        }
    }

    #[test]
    fn bad_input_is_ignored() {
        assert_eq!(ToServer::decode(&[]), None);
        assert_eq!(ToServer::decode(&[VERSION + 1, 1, 0, 80]), None, "another version");
        // v1 peers (codec FORMAT 1) neither send nor are sent anything: their bytes do not decode here
        assert_eq!(ToServer::decode(&[1, 1, 0, 80]), None, "v1 Hello");
        assert_eq!(ToClient::decode(&[1, 2, 0, 0, 0, 0, 0, 0, 0, 1, 0, 80, 5]), None, "v1 Caps");
        assert_eq!(ToClient::decode(&[1, 6, 0, 0, 0]), None, "v1 Same");
        assert!(!ToServer::is_want(&[1, 3]), "a v1 Want is not counted");
        assert_eq!(ToServer::Hello { distance_chunks: 80 }.encode()[0], VERSION);
        assert_eq!(ToServer::decode(&[3, 1, 0, 80]), None, "v3 Hello");
        assert_eq!(ToServer::decode(&[VERSION, 9, 0, 80]), None, "another kind");
        assert_eq!(ToServer::decode(&[VERSION, 1, 0]), None, "short");
        let mut w = ToServer::Want { dim: 0, nodes: vec![((0, 1, 1), 5)] }.encode();
        w.push(0);
        assert_eq!(ToServer::decode(&w), None, "trailing byte");
        w.truncate(w.len() - 2);
        assert_eq!(ToServer::decode(&w), None, "cut");
        // a count that promises more than there is
        assert_eq!(ToServer::decode(&[VERSION, 3, 0, 255, 255]), None);
        assert_eq!(ToClient::decode(&[VERSION, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]), None, "zero fragments");
        assert_eq!(ToClient::decode(&[VERSION, 4, 0, 0, 0, 0, 0, 0, 0, 0, 3, 3]), None, "fragment past the count");
        assert_eq!(ToClient::decode(&[VERSION, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 200]), None, "too many rows");
        assert_eq!(ToClient::decode(&[VERSION, 6, 0, 0, 3]), None, "nodes missing");
        assert_eq!(ToServer::decode(&[VERSION, 8, 0, 0, 3]), None, "unwant nodes missing");
        assert!(ToServer::is_want(&ToServer::Unwant { dim: 0, nodes: vec![] }.encode()), "an Unwant counts like a Want");
        assert!(!ToServer::is_want(&ToServer::Hello { distance_chunks: 1 }.encode()));
    }

    #[test]
    fn a_big_section_is_split_and_put_back_in_order() {
        let bytes: Vec<u8> = (0..70_000u32).map(|i| (i % 251) as u8).collect();
        let parts = section_payloads(42, &bytes).expect("fits in the fragment limit");
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|p| p.len() <= MAX_PAYLOAD));
        let mut f = Fragments::default();
        let mut out = None;
        for p in &parts {
            let Some(ToClient::Section { key, frag, frags, bytes }) = ToClient::decode(p) else { panic!("a section") };
            out = f.push(key, frag, frags, bytes);
        }
        assert_eq!(out.as_deref(), Some(&bytes[..]));
        assert!(section_payloads(1, &vec![0; FRAGMENT * MAX_FRAGMENTS + 1]).is_none(), "too big to send");
        // one fragment: no state
        let one = section_payloads(7, &[1, 2, 3]).unwrap();
        assert_eq!(one.len(), 1);
    }

    #[test]
    fn fragments_out_of_order_start_over_and_never_panic() {
        let mut f = Fragments::default();
        assert_eq!(f.push(1, 1, 3, vec![9]), None, "a middle piece with no start");
        assert_eq!(f.push(1, 0, 3, vec![1]), None);
        assert_eq!(f.push(1, 2, 3, vec![3]), None, "a piece skipped: dropped");
        assert_eq!(f.push(1, 1, 3, vec![2]), None, "and it needs the start again");
        assert_eq!(f.push(1, 0, 2, vec![1]), None);
        assert_eq!(f.push(1, 1, 2, vec![2]), Some(vec![1, 2]));
    }

    #[test]
    fn the_channel_name_fits() {
        assert!(CHANNEL.len() <= 20);
    }
}
