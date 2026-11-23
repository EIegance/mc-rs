//! LOD-SERVER-CACHE, the client's side of `MCRS|Lod` (`mc_net::lod_channel`; **not vanilla**, an extension; needs `lod` and the Vulkan renderer): the protocol
//! state of one connection and dimension, without any I/O. [`Session`] turns the server's messages into what the cache must do ([`Inbound`]) and the nodes the
//! view needs into `Want` messages, at most [`IN_FLIGHT`] nodes outstanding (the client paces itself, as the chunk pacer does). LOD-MEM-E: an ask for a node
//! the view no longer needs (it flew past) is cancelled with an `Unwant` ([`Session::round`]), so the nodes in front of the player take its place at once. Sections are put in the cache on the
//! ingest's worker (`LodIngest::submit_remote`), never on the frame thread.

use mc_core::lod_ingest::RemoteItem;
use mc_net::lod_channel as lc;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// Nodes asked for and not answered yet, at most.
pub const IN_FLIGHT: usize = 96;
/// Asks beyond the first [`IN_FLIGHT`] of the view's priority order that are still kept (so that a small change of the order does not cancel and ask
/// again); an ask past this rank is cancelled.
pub const KEEP: usize = IN_FLIGHT * 2;
/// A node not answered after this long is asked for again.
pub const ASK_TIMEOUT: Duration = Duration::from_secs(20);
/// A node answered is not asked again for this long (the cache takes the answer in on a worker; the view lists the node until then).
pub const ANSWERED_GRACE: Duration = Duration::from_secs(3);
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
    /// Asks cancelled with an `Unwant` because the view no longer needed them.
    pub cancelled: u64,
}

pub struct Session {
    dim: i8,
    asked: HashMap<Node, Instant>,
    /// Nodes answered a moment ago: the view lists them until the cache has taken the answer in, and they are not asked again meanwhile.
    recent: HashMap<Node, Instant>,
    frags: lc::Fragments,
    pub stats: Stats,
}

impl Session {
    pub fn new(dim: i8) -> Session {
        Session { dim, asked: HashMap::new(), recent: HashMap::new(), frags: lc::Fragments::default(), stats: Stats::default() }
    }

    pub fn dim(&self) -> i8 {
        self.dim
    }

    pub fn in_flight(&self) -> usize {
        self.asked.len()
    }

    #[cfg(test)]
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
                self.recent.insert(node, Instant::now());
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
                            self.recent.insert(n, Instant::now());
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
                    self.recent.remove(n);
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
        self.recent.retain(|_, at| now.saturating_duration_since(*at) < ANSWERED_GRACE);
    }

    /// One round of asking (every few ticks): `plan` is what the view still needs from the server (nodes it has no answer for, each with the version the cache
    /// holds), **in the view's priority order** (seen and near first). An ask for a node that is not among the first [`KEEP`] is cancelled (it left the plan,
    /// or the player moved so that it is far down the order) and sent as an `Unwant`; the room that frees up and the room that was there go to the first nodes
    /// of the plan that are not asked yet, so after a fast move the nodes in front of the player do not wait for the answers to nodes behind it.
    /// Returns the messages to send (`Unwant`s first).
    pub fn round(&mut self, plan: &[(Node, u32)], now: Instant) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        let keep: HashSet<Node> = plan.iter().take(KEEP).map(|(n, _)| *n).collect();
        let mut stale: Vec<Node> = self.asked.keys().filter(|n| !keep.contains(*n)).copied().collect();
        if !stale.is_empty() {
            stale.sort_unstable();
            for n in &stale {
                self.asked.remove(n);
            }
            self.stats.cancelled += stale.len() as u64;
            for part in stale.chunks(lc::MAX_NODES) {
                out.push(lc::ToServer::Unwant { dim: self.dim, nodes: part.to_vec() }.encode());
            }
        }
        let room = IN_FLIGHT.saturating_sub(self.asked.len());
        if room > 0 {
            let asks: Vec<(Node, u32)> = plan.iter().filter(|(n, _)| !self.asked.contains_key(n) && !self.recently_answered(n, now)).take(room).copied().collect();
            if !asks.is_empty() {
                out.extend(self.wants(asks, now));
            }
        }
        out
    }

    fn recently_answered(&self, n: &Node, now: Instant) -> bool {
        self.recent.get(n).is_some_and(|at| now.saturating_duration_since(*at) < ANSWERED_GRACE)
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

    fn node(i: i32) -> (Node, u32) {
        ((0, i, 0), 0)
    }

    fn sent(msgs: &[Vec<u8>]) -> (Vec<Node>, Vec<Node>) {
        let (mut want, mut unwant) = (Vec::new(), Vec::new());
        for m in msgs {
            match lc::ToServer::decode(m) {
                Some(lc::ToServer::Want { nodes, .. }) => want.extend(nodes.into_iter().map(|p| p.0)),
                Some(lc::ToServer::Unwant { nodes, .. }) => unwant.extend(nodes),
                other => panic!("{other:?}"),
            }
        }
        (want, unwant)
    }

    #[test]
    fn stale_asks_are_cancelled_after_a_move_and_the_nodes_ahead_are_asked_in_their_place() {
        let mut s = Session::new(0);
        let now = t0();
        // the first view: nodes 0..300 in priority order; the first IN_FLIGHT are asked, in that order
        let plan: Vec<(Node, u32)> = (0..300).map(node).collect();
        let (want, unwant) = sent(&s.round(&plan, now));
        assert!(unwant.is_empty());
        assert_eq!(want, (0..IN_FLIGHT as i32).map(|i| (0, i, 0)).collect::<Vec<_>>(), "priority order, up to the limit");
        assert_eq!(s.in_flight(), IN_FLIGHT);
        // nothing changed: nothing is sent
        assert!(s.round(&plan, now).is_empty());
        // the player flew: the view needs 1000..1300 now, none of the old asks
        let plan: Vec<(Node, u32)> = (1000..1300).map(node).collect();
        let (want, unwant) = sent(&s.round(&plan, now));
        assert_eq!(unwant.len(), IN_FLIGHT, "every ask for ground that was passed is cancelled");
        assert!(unwant.iter().all(|n| n.1 < IN_FLIGHT as i32));
        assert_eq!(want, (1000..1000 + IN_FLIGHT as i32).map(|i| (0, i, 0)).collect::<Vec<_>>(), "and the front edge takes the room at once");
        assert_eq!(s.in_flight(), IN_FLIGHT);
        assert_eq!(s.stats.cancelled, IN_FLIGHT as u64);
    }

    #[test]
    fn an_ask_that_is_only_a_little_down_the_order_is_kept() {
        let mut s = Session::new(0);
        let now = t0();
        let plan: Vec<(Node, u32)> = (0..300).map(node).collect();
        s.round(&plan, now);
        // the order changed a bit: the first ten asked nodes are now at the end of the list, but still among the first KEEP
        let mut moved: Vec<(Node, u32)> = (10..300).map(node).collect();
        moved.splice(KEEP - 10..KEEP - 10, (0..10).map(node));
        assert!(s.round(&moved, now).is_empty(), "no churn for a small reorder");
        // a node answered is not asked again while the cache takes it in (the view still lists it), and its slot goes to the next node
        let end = lc::ToClient::ColumnEnd { dim: 0, node: (0, 50, 0), version: 1, rows: vec![] }.encode();
        s.message(&end);
        let (want, unwant) = sent(&s.round(&moved, now));
        assert!(unwant.is_empty());
        assert_eq!(want, vec![(0, IN_FLIGHT as i32, 0)], "the freed slot is filled by the next node, not by the answered one");
        // (a Dirty node may be asked again at once: another answer makes room, and the node is first in the order)
        s.message(&lc::ToClient::ColumnEnd { dim: 0, node: (0, 51, 0), version: 1, rows: vec![] }.encode());
        s.message(&lc::ToClient::Dirty { dim: 0, nodes: vec![(0, 50, 0)] }.encode());
        let (want, _) = sent(&s.round(&moved, now));
        assert_eq!(want, vec![(0, 50, 0)]);
    }

    #[test]
    fn an_empty_plan_cancels_every_ask_and_unwant_carries_the_sessions_dimension() {
        let mut s = Session::new(-1);
        let now = t0();
        s.round(&[node(1), node(2)], now);
        let msgs = s.round(&[], now);
        assert_eq!(lc::ToServer::decode(&msgs[0]), Some(lc::ToServer::Unwant { dim: -1, nodes: vec![(0, 1, 0), (0, 2, 0)] }));
        assert_eq!(s.in_flight(), 0);
        assert!(s.round(&[], now).is_empty());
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
