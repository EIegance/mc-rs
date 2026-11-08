//! JUKEBOX-MULTI (`bp_jukebox_multi`, a Backports > Gameplay switch, default on, live): the table of the jukeboxes whose record plays on this client.
//!
//! 1.6.4's client has one record stream (`SoundEngine.playRecord` stops the one that plays when another starts). With the switch on every jukebox has its own
//! positional stream, keyed by the jukebox's cell; this table is what the sound engine keeps beside them: which jukeboxes have a stream (so an eject, a break or
//! a chunk unload stops that one only), and which of them are audible. At most [`MAX_AUDIBLE`] streams sound at a time, the nearest to the listener; the others
//! go on silently (their place in the song moves on, so they are in step when the player comes near). The table holds no sound, only the bookkeeping.

use std::collections::BTreeMap;

/// A jukebox: the cell of its block.
pub type RecKey = (i32, i32, i32);

/// The streams that sound at once (the nearest ones).
pub const MAX_AUDIBLE: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecEntry {
    /// A Custom Disc (else one of the twelve records).
    #[allow(dead_code)] // (read by the tests: the bookkeeping keeps what kind it is)
    pub custom: bool,
    /// Silent now: beyond the nearest [`MAX_AUDIBLE`].
    pub muted: bool,
    /// Its jukebox's chunk was seen loaded (a disc can start before the chunks of a joining player arrive; only a chunk that was there and went stops its record).
    pub seen: bool,
}

#[derive(Default, Debug)]
pub struct RecordTable {
    map: BTreeMap<RecKey, RecEntry>,
}

impl RecordTable {
    /// A record starts at `key` (one that played there is replaced). It starts audible: the next [`RecordTable::plan`] mutes it if it is far.
    pub fn insert(&mut self, key: RecKey, custom: bool) {
        self.map.insert(key, RecEntry { custom, muted: false, seen: false });
    }

    /// The jukebox's stream is gone; whether there was one.
    pub fn remove(&mut self, key: RecKey) -> bool {
        self.map.remove(&key).is_some()
    }

    pub fn clear(&mut self) {
        self.map.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    #[cfg(test)]
    pub fn get(&self, key: RecKey) -> Option<RecEntry> {
        self.map.get(&key).copied()
    }

    pub fn keys(&self) -> Vec<RecKey> {
        self.map.keys().copied().collect()
    }

    /// A frame's look at the chunks: a jukebox whose chunk `loaded` is seen loaded now; one that was seen loaded and is not any more leaves the table (its record
    /// stops with its chunk). Returns the ones that left.
    pub fn chunk_check(&mut self, loaded: impl Fn(RecKey) -> bool) -> Vec<RecKey> {
        let mut gone = Vec::new();
        for (&k, e) in self.map.iter_mut() {
            if loaded(k) {
                e.seen = true;
            } else if e.seen {
                gone.push(k);
            }
        }
        for k in &gone {
            self.map.remove(k);
        }
        gone
    }

    /// Keeps the entries `keep` answers true for; the keys that went.
    pub fn retain(&mut self, mut keep: impl FnMut(RecKey) -> bool) -> Vec<RecKey> {
        let gone: Vec<RecKey> = self.map.keys().copied().filter(|&k| !keep(k)).collect();
        for k in &gone {
            self.map.remove(k);
        }
        gone
    }

    /// The jukeboxes nearest first (ties by cell), each with whether it is among the nearest `cap`.
    pub fn order(&self, listener: [f32; 3], cap: usize) -> Vec<(RecKey, bool)> {
        let d2 = |k: &RecKey| {
            let (dx, dy, dz) = (k.0 as f32 - listener[0], k.1 as f32 - listener[1], k.2 as f32 - listener[2]);
            dx * dx + dy * dy + dz * dz
        };
        let mut v: Vec<RecKey> = self.map.keys().copied().collect();
        v.sort_by(|a, b| d2(a).total_cmp(&d2(b)).then(a.cmp(b)));
        v.into_iter().enumerate().map(|(i, k)| (k, i < cap)).collect()
    }

    /// The streams whose muted state changes for a listener at `listener`: `(key, muted)`, nearest `cap` audible. The table remembers the new state, so the next
    /// call with the same listener returns nothing.
    pub fn plan(&mut self, listener: [f32; 3], cap: usize) -> Vec<(RecKey, bool)> {
        let mut out = Vec::new();
        for (k, audible) in self.order(listener, cap) {
            let e = self.map.get_mut(&k).expect("a key of the table");
            if e.muted == audible {
                e.muted = !audible;
                out.push((k, !audible));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(keys: &[RecKey]) -> RecordTable {
        let mut t = RecordTable::default();
        for &k in keys {
            t.insert(k, false);
        }
        t
    }

    #[test]
    fn every_jukebox_has_its_own_entry_and_a_stop_takes_that_one_only() {
        let mut t = table(&[(0, 64, 0), (1, 64, 0), (5, 70, -3)]);
        assert_eq!(t.len(), 3, "jukeboxes side by side play together");
        assert!(t.remove((1, 64, 0)));
        assert!(!t.remove((1, 64, 0)), "a second stop finds nothing");
        assert_eq!(t.keys(), vec![(0, 64, 0), (5, 70, -3)]);
        // a new disc in the same jukebox replaces its entry
        t.insert((0, 64, 0), true);
        assert_eq!(t.len(), 2);
        assert_eq!(t.get((0, 64, 0)), Some(RecEntry { custom: true, muted: false, seen: false }));
    }

    #[test]
    fn the_nearest_twelve_sound_and_the_rest_wait_silently() {
        // 15 jukeboxes in a row along x at 10 block steps; the listener at x = 0
        let keys: Vec<RecKey> = (0..15).map(|i| (i * 10, 64, 0)).collect();
        let mut t = table(&keys);
        let first = t.plan([0.0, 64.0, 0.0], 12);
        assert_eq!(first.len(), 3, "the three farthest are muted");
        assert!(first.iter().all(|(k, muted)| *muted && k.0 >= 120));
        assert!(t.plan([0.0, 64.0, 0.0], 12).is_empty(), "nothing changes while the listener stays");
        // the listener walks to the far end: the near ones are muted, the far ones sound
        let moved = t.plan([140.0, 64.0, 0.0], 12);
        let muted: Vec<i32> = moved.iter().filter(|m| m.1).map(|m| (m.0).0).collect();
        let unmuted: Vec<i32> = moved.iter().filter(|m| !m.1).map(|m| (m.0).0).collect();
        let mut muted = muted;
        muted.sort();
        assert_eq!(muted, vec![0, 10, 20], "the three that are now farthest");
        let mut unmuted = unmuted;
        unmuted.sort();
        assert_eq!(unmuted, vec![120, 130, 140], "the ones that came into the nearest twelve");
    }

    #[test]
    fn a_tie_goes_to_the_lower_cell_and_few_streams_are_all_audible() {
        let t = table(&[(2, 64, 0), (-2, 64, 0), (0, 64, 2)]);
        let order = t.order([0.0, 64.0, 0.0], 2);
        assert_eq!(order, vec![((-2, 64, 0), true), ((0, 64, 2), true), ((2, 64, 0), false)]);
        assert!(t.order([0.0; 3], 12).iter().all(|(_, a)| *a));
        assert!(RecordTable::default().order([0.0; 3], 12).is_empty());
    }

    #[test]
    fn only_a_chunk_that_was_there_and_went_stops_its_record() {
        let mut t = table(&[(0, 64, 0), (100, 64, 0)]);
        // the chunks of a joining player have not arrived yet: nothing stops
        assert!(t.chunk_check(|_| false).is_empty());
        // the first one's chunk arrives, the second's does not
        assert!(t.chunk_check(|k| k.0 == 0).is_empty());
        // the first one's chunk goes: its record leaves; the other never was loaded and stays
        assert_eq!(t.chunk_check(|_| false), vec![(0, 64, 0)]);
        assert_eq!(t.keys(), vec![(100, 64, 0)]);
    }

    #[test]
    fn retain_drops_the_ended_ones() {
        let mut t = table(&[(0, 64, 0), (1, 64, 0)]);
        let gone = t.retain(|k| k.0 != 0);
        assert_eq!(gone, vec![(0, 64, 0)]);
        assert_eq!(t.keys(), vec![(1, 64, 0)]);
    }
}
