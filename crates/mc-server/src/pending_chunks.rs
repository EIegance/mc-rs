//! A player's `pendingChunks` (vanilla: a `LinkedList<ChunkPos>`): the chunks in sending order, plus a count map beside the list so the membership tests that
//! every block-change packet and tracker add makes (`contains`) cost one lookup instead of a walk over up to ~1 000 unsent chunks after a join or a teleport
//! (SRV-TICK-PKG3 finding 7). It is a `Vec` to every caller (it derefs to the slice for reads); only `push`, `remove` and `clear` change it, and they keep
//! the counts in step, so `contains` answers exactly as the slice scan did (a chunk listed twice stays present until both are gone).

use mc_core::pos_hash::PosMap;

#[derive(Clone, Debug, Default)]
pub struct PendingChunks {
    list: Vec<(i32, i32)>,
    counts: PosMap<(i32, i32), u32>,
}

impl PendingChunks {
    pub fn new() -> Self {
        Self::default()
    }

    /// `list.contains(key)`, by lookup.
    #[inline]
    pub fn contains(&self, key: &(i32, i32)) -> bool {
        // (an empty list, the usual case while walking: no hash at all)
        !self.list.is_empty() && self.counts.contains_key(key)
    }

    pub fn push(&mut self, key: (i32, i32)) {
        self.list.push(key);
        *self.counts.entry(key).or_insert(0) += 1;
    }

    /// `Vec::remove`: the entry at `i` goes, the rest keep their order.
    pub fn remove(&mut self, i: usize) -> (i32, i32) {
        let key = self.list.remove(i);
        self.forget(key);
        key
    }

    pub fn clear(&mut self) {
        self.list.clear();
        self.counts.clear();
    }

    fn forget(&mut self, key: (i32, i32)) {
        if let Some(n) = self.counts.get_mut(&key) {
            *n -= 1;
            if *n == 0 {
                self.counts.remove(&key);
            }
        }
    }
}

impl std::ops::Deref for PendingChunks {
    type Target = [(i32, i32)];
    fn deref(&self) -> &[(i32, i32)] {
        &self.list
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SRV-TICK-PKG3 finding 7: after any mix of push / remove / clear (duplicates included) the list is what a `Vec` would hold and `contains` agrees with the
    /// slice scan for every probe.
    #[test]
    fn it_answers_as_the_vec_does() {
        let mut s = 0x1234_5678_9abc_def0u64;
        let mut rnd = move |n: u64| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s % n
        };
        let mut p = PendingChunks::new();
        let mut v: Vec<(i32, i32)> = Vec::new();
        for step in 0..20_000 {
            match rnd(10) {
                0..=4 => {
                    let k = (rnd(7) as i32 - 3, rnd(7) as i32 - 3);
                    p.push(k);
                    v.push(k);
                }
                5..=8 if !v.is_empty() => {
                    let i = rnd(v.len() as u64) as usize;
                    assert_eq!(p.remove(i), v.remove(i));
                }
                9 if rnd(40) == 0 => {
                    p.clear();
                    v.clear();
                }
                _ => {}
            }
            assert_eq!(&p[..], &v[..], "step {step}");
            assert_eq!(p.len(), v.len());
            assert_eq!(p.is_empty(), v.is_empty());
            for x in -4..=4 {
                for z in -4..=4 {
                    assert_eq!(p.contains(&(x, z)), v.contains(&(x, z)), "step {step} probe {x},{z}");
                }
            }
        }
    }
}
