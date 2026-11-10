//! LOD-SERVER-CACHE, the client's side of `MCRS|Lod` (`mc_net::lod_channel`; **not vanilla**, an extension; needs `lod` and the Vulkan renderer): the protocol
//! state of one connection and dimension, without any I/O. [`Session`] turns the server's messages into what the cache must do ([`Inbound`]) and the nodes the
//! view needs into `Want` messages, at most [`IN_FLIGHT`] nodes outstanding (the client paces itself, as the chunk pacer does). Sections are put in the cache on the
//! ingest's worker (`LodIngest::submit_remote`), never on the frame thread.

use mc_core::lod_ingest::RemoteItem;
use mc_net::lod_channel as lc;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Nodes asked for and not answered yet, at most.
pub const IN_FLIGHT: usize = 96;
/// A node not answered after this long is asked for again.
pub const ASK_TIMEOUT: Duration = Duration::from_secs(20);
/// A server that has not answered the Hello after this long has no LOD service: the client builds its own.
pub const CAPS_WAIT: Duration = Duration::from_secs(4);

pub type Node = (u8, i32, i32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caps {
    pub world_uid: u64,
    pub max_distance_chunks: u16,
    pub top_level: u8,
}

/// What a message of the server asks of the client.
#[derive(Debug, PartialEq)]
pub enum Inbound {
    Caps(Caps),
    /// Section bytes and node ends for the cache's worker.
    Items(Vec<RemoteItem>),
    /// These nodes changed on the server: ask again.
    Dirty(Vec<Node>),
    /// Nothing to do (a fragment that is not the last, a message that does not decode).
    Nothing,
}

/// Counters (the debug line, the measurements).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub wants_sent: u64,
    pub nodes_asked: u64,
    pub sections: u64,
    pub section_bytes: u64,
    pub columns: u64,
    pub same: u64,
    pub dirty: u64,
    pub timeouts: u64,
}

pub struct Session {
    dim: i8,
    asked: HashMap<Node, Instant>,
    frags: lc::Fragments,
    pub stats: Stats,
}

impl Session {
    pub fn new(dim: i8) -> Session {
        Session { dim, asked: HashMap::new(), frags: lc::Fragments::default(), stats: Stats::default() }
    }

    pub fn dim(&self) -> i8 {
        self.dim
    }

    pub fn in_flight(&self) -> usize {
        self.asked.len()
    }

    pub fn is_asked(&self, n: Node) -> bool {
        self.asked.contains_key(&n)
    }

    /// The `Hello` for a distance in chunks.
    pub fn hello(distance_chunks: u32) -> Vec<u8> {
        lc::ToServer::Hello { distance_chunks: distance_chunks.min(u16::MAX as u32) as u16 }.encode()
    }

    /// A message of the server's.
    pub fn message(&mut self, data: &[u8]) -> Inbound {
        match lc::ToClient::decode(data) {
            Some(lc::ToClient::Caps { world_uid, max_distance_chunks, top_level }) => Inbound::Caps(Caps { world_uid, max_distance_chunks, top_level }),
            Some(lc::ToClient::Section { key, frag, frags, bytes }) => {
                let Some(whole) = self.frags.push(key, frag, frags, bytes) else { return Inbound::Nothing };
                self.stats.sections += 1;
                self.stats.section_bytes += whole.len() as u64;
                Inbound::Items(vec![RemoteItem::Section { key: mc_lod::SectionKey::from_raw(key), bytes: whole }])
            }
            Some(lc::ToClient::ColumnEnd { dim, node, rows, .. }) => {
                if dim != self.dim {
                    return Inbound::Nothing;
                }
                self.asked.remove(&node);
                self.stats.columns += 1;
                Inbound::Items(vec![RemoteItem::ColumnEnd { dim, level: node.0, x: node.1, z: node.2, rows }])
            }
            Some(lc::ToClient::Same { dim, nodes }) => {
                if dim != self.dim {
                    return Inbound::Nothing;
                }
                self.stats.same += nodes.len() as u64;
                Inbound::Items(
                    nodes
                        .into_iter()
                        .map(|n| {
                            self.asked.remove(&n);
                            RemoteItem::Same { dim, level: n.0, x: n.1, z: n.2 }
                        })
                        .collect(),
                )
            }
            Some(lc::ToClient::Dirty { dim, nodes }) => {
                if dim != self.dim {
                    return Inbound::Nothing;
                }
                self.stats.dirty += nodes.len() as u64;
                for n in &nodes {
                    self.asked.remove(n);
                }
                Inbound::Dirty(nodes)
            }
            None => Inbound::Nothing,
        }
    }

    /// Forgets the asks that were not answered in time (they are asked again).
    pub fn purge(&mut self, now: Instant) {
        let before = self.asked.len();
        self.asked.retain(|_, at| now.duration_since(*at) < ASK_TIMEOUT);
        self.stats.timeouts += (before - self.asked.len()) as u64;
    }

    /// The `Want` messages for these nodes (with the version the cache holds of each); they count as asked.
    pub fn wants(&mut self, nodes: Vec<(Node, u32)>, now: Instant) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for part in nodes.chunks(lc::MAX_NODES) {
            for (n, _) in part {
                self.asked.insert(*n, now);
            }
            self.stats.nodes_asked += part.len() as u64;
            self.stats.wants_sent += 1;
            out.push(lc::ToServer::Want { dim: self.dim, nodes: part.to_vec() }.encode());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t0() -> Instant {
        Instant::now()
    }

    #[test]
    fn wants_count_as_asked_until_answered_and_an_answer_for_another_dimension_is_ignored() {
        let mut s = Session::new(0);
        let now = t0();
        let msgs = s.wants(vec![((0, 1, 2), 0), ((1, 0, 0), 7)], now);
        assert_eq!(msgs.len(), 1);
        assert_eq!(lc::ToServer::decode(&msgs[0]), Some(lc::ToServer::Want { dim: 0, nodes: vec![((0, 1, 2), 0), ((1, 0, 0), 7)] }));
        assert_eq!(s.in_flight(), 2);
        assert!(s.is_asked((0, 1, 2)));
        let other = lc::ToClient::Same { dim: 1, nodes: vec![(0, 1, 2)] }.encode();
        assert_eq!(s.message(&other), Inbound::Nothing);
        assert_eq!(s.in_flight(), 2, "an answer for the Nether is not ours");
        let same = lc::ToClient::Same { dim: 0, nodes: vec![(0, 1, 2)] }.encode();
        let Inbound::Items(v) = s.message(&same) else { panic!("items") };
        assert!(matches!(v[..], [RemoteItem::Same { dim: 0, level: 0, x: 1, z: 2 }]));
        assert_eq!(s.in_flight(), 1);
        let end = lc::ToClient::ColumnEnd { dim: 0, node: (1, 0, 0), version: 9, rows: vec![0, 1] }.encode();
        let Inbound::Items(v) = s.message(&end) else { panic!("items") };
        assert!(matches!(&v[..], [RemoteItem::ColumnEnd { level: 1, rows, .. }] if rows == &vec![0, 1]));
        assert_eq!(s.in_flight(), 0);
    }

    #[test]
    fn a_big_section_arrives_whole_after_its_last_fragment() {
        let mut s = Session::new(0);
        let bytes: Vec<u8> = (0..65_000u32).map(|i| i as u8).collect();
        let parts = lc::section_payloads(77, &bytes).unwrap();
        assert!(parts.len() > 1);
        let mut got = Vec::new();
        for p in &parts {
            if let Inbound::Items(v) = s.message(p) {
                got.extend(v);
            }
        }
        assert_eq!(got.len(), 1);
        assert!(matches!(&got[0], RemoteItem::Section { key, bytes: b } if key.raw() == 77 && *b == bytes));
        assert_eq!(s.stats.sections, 1);
    }

    #[test]
    fn dirty_nodes_are_asked_again_and_a_timeout_forgets_an_ask() {
        let mut s = Session::new(0);
        let now = t0();
        s.wants(vec![((2, 3, 3), 5)], now);
        assert_eq!(s.message(&lc::ToClient::Dirty { dim: 0, nodes: vec![(2, 3, 3)] }.encode()), Inbound::Dirty(vec![(2, 3, 3)]));
        assert_eq!(s.in_flight(), 0);
        s.wants(vec![((0, 0, 0), 0)], now);
        s.purge(now + Duration::from_secs(5));
        assert_eq!(s.in_flight(), 1);
        s.purge(now + ASK_TIMEOUT + Duration::from_secs(1));
        assert_eq!(s.in_flight(), 0);
        assert_eq!(s.stats.timeouts, 1);
    }

    #[test]
    fn caps_and_garbage() {
        let mut s = Session::new(0);
        let c = lc::ToClient::Caps { world_uid: 5, max_distance_chunks: 80, top_level: 5 }.encode();
        assert_eq!(s.message(&c), Inbound::Caps(Caps { world_uid: 5, max_distance_chunks: 80, top_level: 5 }));
        assert_eq!(s.message(&[]), Inbound::Nothing);
        assert_eq!(s.message(&[9, 9, 9]), Inbound::Nothing);
        assert_eq!(lc::ToServer::decode(&Session::hello(80)), Some(lc::ToServer::Hello { distance_chunks: 80 }));
    }
}
