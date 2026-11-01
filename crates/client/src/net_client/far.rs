//! The client's half of `MCRS|Far` (the far ring, SRV-RD, `mc_net::far_ring`): which of the loaded chunks are far (drawn-only), when to
//! tell the server our render distance, and dropping far chunks that fell outside it.
//!
//! A far chunk is an ordinary loaded chunk of the client's world: it is meshed, drawn and culled like any other, and nothing simulates it
//! (the client never ticks chunks; the server sends no entities and no block updates for it). What marks it is this set. A real chunk packet
//! for the same position replaces it (the bulk packet rebuilds a loaded chunk) and takes it out of the set; the server unloads far chunks
//! that leave its ring, and this side drops one that is beyond our render distance as well (a render distance lowered, a missed unload).

use mc_net::far_ring as fr;
use std::collections::HashSet;

/// The far chunks and the state of the channel on one connection.
#[derive(Default)]
pub struct FarSet {
    /// Announced as far: their chunk packets are still to come.
    expect: HashSet<(i32, i32)>,
    /// Loaded and far.
    far: HashSet<(i32, i32)>,
    /// A marker was seen: the server runs a far ring for us.
    active: bool,
    /// The render distance last told to the server (0: none).
    pub sent_rd: i32,
    /// Calls of [`FarSet::due`] since the last look at the render distance.
    age: u32,
}

impl FarSet {
    pub fn clear(&mut self) {
        self.expect.clear();
        self.far.clear();
        self.active = false;
        self.sent_rd = 0;
        self.age = 0;
    }

    /// The server runs a far ring for this client.
    pub fn active(&self) -> bool {
        self.active
    }

    pub fn is_far(&self, key: (i32, i32)) -> bool {
        self.far.contains(&key)
    }

    pub fn len(&self) -> usize {
        self.far.len()
    }

    pub fn is_empty(&self) -> bool {
        self.far.is_empty()
    }

    /// A `MCRS|Far` payload from the server.
    pub fn message(&mut self, data: &[u8]) {
        let Some((kind, keys)) = fr::decode(data) else { return };
        self.active = true;
        match kind {
            fr::Mark::Expect => self.expect.extend(keys),
            fr::Mark::Demote => self.far.extend(keys),
        }
    }

    /// Chunk `key` was loaded from a chunk packet: far when it was announced, else a real chunk.
    pub fn loaded(&mut self, key: (i32, i32)) {
        if self.expect.remove(&key) {
            self.far.insert(key);
        } else {
            self.far.remove(&key);
        }
    }

    /// Chunk `key` was unloaded.
    pub fn unloaded(&mut self, key: (i32, i32)) {
        self.far.remove(&key);
        self.expect.remove(&key);
    }

    /// The far chunks more than `render_distance + 1` chunks (square) from `center`: they are no longer drawn, so they are dropped.
    pub fn beyond(&self, center: (i32, i32), render_distance: i32) -> Vec<(i32, i32)> {
        let limit = render_distance.max(0) + 1;
        let mut v: Vec<(i32, i32)> = self.far.iter().copied().filter(|&(x, z)| fr::distance(center, x, z) > limit).collect();
        v.sort_unstable();
        v
    }

    /// Whether this tick looks at the render distance and the far chunks (every 20th call).
    pub fn due(&mut self) -> bool {
        self.age += 1;
        self.age.is_multiple_of(20)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_announced_chunk_becomes_far_and_a_real_packet_for_it_makes_it_real() {
        let mut s = FarSet::default();
        assert!(!s.active());
        s.message(&fr::encode(fr::Mark::Expect, &[(5, 6), (7, 8)]));
        assert!(s.active());
        assert!(!s.is_far((5, 6)), "not loaded yet");
        s.loaded((5, 6));
        assert!(s.is_far((5, 6)));
        s.loaded((9, 9));
        assert!(!s.is_far((9, 9)), "never announced: a real chunk");
        // the same position again without a marker: the real chunk replaced it
        s.loaded((5, 6));
        assert!(!s.is_far((5, 6)));
        // the second announced one is still waiting
        s.loaded((7, 8));
        assert!(s.is_far((7, 8)));
    }

    #[test]
    fn a_demoted_chunk_is_far_and_an_unload_forgets_it() {
        let mut s = FarSet::default();
        s.message(&fr::encode(fr::Mark::Demote, &[(1, 1)]));
        assert!(s.is_far((1, 1)));
        s.unloaded((1, 1));
        assert!(!s.is_far((1, 1)));
        // an announced chunk that is unloaded before it arrives is forgotten too
        s.message(&fr::encode(fr::Mark::Expect, &[(2, 2)]));
        s.unloaded((2, 2));
        s.loaded((2, 2));
        assert!(!s.is_far((2, 2)));
    }

    #[test]
    fn far_chunks_beyond_the_render_distance_are_dropped_and_near_ones_kept() {
        let mut s = FarSet::default();
        s.message(&fr::encode(fr::Mark::Demote, &[(0, 0), (12, 0), (13, 0), (14, 0), (-14, 3), (0, 20)]));
        // render distance 12: chunks up to 13 away stay (one chunk of slack)
        assert_eq!(s.beyond((0, 0), 12), vec![(-14, 3), (0, 20), (14, 0)]);
        assert!(s.beyond((0, 0), 32).is_empty());
        // the player moved
        assert_eq!(s.beyond((10, 0), 12), vec![(-14, 3), (0, 20)]);
    }

    #[test]
    fn garbage_and_clear_do_nothing_bad() {
        let mut s = FarSet::default();
        s.message(&[]);
        s.message(&[1, 2, 255, 255]);
        s.message(&fr::encode_distance(10));
        assert!(!s.active() && s.is_empty());
        s.message(&fr::encode(fr::Mark::Demote, &[(1, 2)]));
        s.sent_rd = 20;
        s.clear();
        assert!(s.is_empty() && !s.active() && s.sent_rd == 0);
        let mut n = 0;
        for _ in 0..40 {
            if s.due() {
                n += 1;
            }
        }
        assert_eq!(n, 2);
    }
}
