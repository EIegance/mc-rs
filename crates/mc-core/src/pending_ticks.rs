//! The server's pending block ticks: `ServerWorld.scheduledTicksInOrder` (a `TreeSet<ScheduledTick>`) and
//! `scheduledTicks` (the `HashSet` that `scheduleTick` asks before it adds), as one structure that is cheap to add
//! to, to take the first tick from and to ask for the ticks of a chunk (PERF.md, round 7).
//!
//! The observable behaviour is the originals': the ticks leave in the order of `ScheduledTick.compareTo` (time, then
//! `priority - other.priority`, then the creation id); a tick is refused when the hash set already holds an equal one
//! (same position, `Block.areEqual` blocks); the hash set loses *one* equal block entry when a tick leaves the ordered
//! set, whichever tick it was (the two collections are separate in the original and the restore path puts a tick in
//! the ordered set without asking the hash set). A world that has run a while holds a million pending ticks (the
//! unload leak, PERF.md section 2), so the layout matters:
//!
//! - the order is a [`BTreeMap`] from the tick's time to a small list of priority groups, each a queue of tick
//!   handles in creation order: new ticks (the latest time, the same priority, the highest id so far) are appended in
//!   O(1) and the first tick is the front of the first queue;
//! - the ticks live in one slab; each chunk has a doubly linked list of its ticks in creation order (what a chunk
//!   save needs; [`PendingTicks::chunk_list`]) and the hash set of that chunk's positions (one small table per chunk
//!   next to the one being populated instead of one table of a million positions).
//!
//! The comparator wraps (`priority - other.priority` in `int`), so it is not a total order when two priorities are
//! more than 2^31 apart; only crafted saves get there ([`PendingTicks::wild_priority`]). Then the order of the ticks
//! of different priorities is not defined by `compareTo` (the original's depends on its red-black tree's shape) and
//! this structure orders them by the same comparator without promising more.

use crate::chunk::TickEntry;
use crate::pos_hash::{ChunkMap, PosMap};
use crate::world::blocks_equal;
use std::cmp::Ordering;
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, VecDeque};

/// A `ScheduledTick` in the server's ordered set: `compareTo` = time, then `priority - other.priority` (int
/// subtraction), then the global creation id.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OrderedTick(pub TickEntry, pub u64);

impl PartialEq for OrderedTick {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for OrderedTick {}
impl PartialOrd for OrderedTick {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for OrderedTick {
    fn cmp(&self, o: &Self) -> Ordering {
        let (a, b) = (&self.0, &o.0);
        if a.time < b.time {
            Ordering::Less
        } else if a.time > b.time {
            Ordering::Greater
        } else if a.priority != b.priority {
            cmp_priority(a.priority, b.priority)
        } else {
            self.1.cmp(&o.1)
        }
    }
}

/// `a.priority - b.priority` as an `int`, compared with 0.
#[inline]
fn cmp_priority(a: i32, b: i32) -> Ordering {
    a.wrapping_sub(b).cmp(&0)
}

const NONE: u32 = u32::MAX;

/// A pending tick in the slab: its data, its creation id and its neighbours in its chunk's list.
#[derive(Clone, Copy)]
struct Node {
    e: TickEntry,
    id: u64,
    prev: u32,
    next: u32,
}

/// The blocks the hash set holds for one position (almost always one).
enum Blocks {
    One(i32),
    Many(Vec<i32>),
}

impl Blocks {
    /// `any(|&b| blocks_equal(block, b))`.
    fn any_equal(&self, block: i32) -> bool {
        match self {
            Blocks::One(b) => blocks_equal(block, *b),
            Blocks::Many(v) => v.iter().any(|&b| blocks_equal(block, b)),
        }
    }

    fn push(&mut self, block: i32) {
        match self {
            Blocks::One(b) => *self = Blocks::Many(vec![*b, block]),
            Blocks::Many(v) => v.push(block),
        }
    }

    /// Removes the first entry `b` with `blocks_equal(b, block)`; true when the position holds no block any more.
    fn remove_first_equal(&mut self, block: i32) -> bool {
        match self {
            Blocks::One(b) => blocks_equal(*b, block),
            Blocks::Many(v) => {
                if let Some(i) = v.iter().position(|&b| blocks_equal(b, block)) {
                    v.remove(i);
                    if v.len() == 1 {
                        *self = Blocks::One(v[0]);
                    }
                }
                false
            }
        }
    }
}

/// One chunk (x >> 4, z >> 4): its ticks' list and its hash-set positions.
struct ChunkTicks {
    head: u32,
    tail: u32,
    n: u32,
    /// `(y, z & 15, x & 15)` packed -> the blocks with a pending tick there.
    at: PosMap<u64, Blocks>,
}

/// The ticks of one time, by priority.
#[derive(Default)]
struct TimeBucket {
    /// Ascending by [`cmp_priority`], one group per distinct priority.
    groups: Vec<Group>,
}

struct Group {
    priority: i32,
    /// Slab handles in creation-id order.
    q: VecDeque<u32>,
}

#[inline]
fn local_key(e: &TickEntry) -> u64 {
    ((e.y as u32 as u64) << 8) | (((e.z & 15) as u64) << 4) | (e.x & 15) as u64
}

#[inline]
fn chunk_key(e: &TickEntry) -> (i32, i32) {
    (e.x >> 4, e.z >> 4)
}

#[derive(Default)]
pub(crate) struct PendingTicks {
    nodes: Vec<Node>,
    free: Vec<u32>,
    by_time: BTreeMap<i64, TimeBucket>,
    chunks: ChunkMap<ChunkTicks>,
    len: usize,
    /// A tick with |priority| >= 2^30 was added: `priority - other.priority` may wrap and the order is then not a
    /// total order (see the module docs).
    wild: bool,
}

impl PendingTicks {
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// `MC_MEMSTAT`: the node slots the arena holds (its high-water mark: freed slots are reused, never given back).
    pub(crate) fn slots(&self) -> usize {
        self.nodes.capacity()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Whether a priority far from 0 was ever added (the chunk lists then are not a safe shortcut for a chunk save).
    pub(crate) fn wild_priority(&self) -> bool {
        self.wild
    }

    /// The first tick in the order of the ordered set.
    pub(crate) fn first(&self) -> Option<&TickEntry> {
        let (_, b) = self.by_time.first_key_value()?;
        let h = *b.groups.first()?.q.front()?;
        Some(&self.nodes[h as usize].e)
    }

    /// The ticks in the order of the ordered set.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &TickEntry> {
        self.by_time.values().flat_map(|b| b.groups.iter()).flat_map(|g| g.q.iter()).map(move |&h| &self.nodes[h as usize].e)
    }

    /// The ticks of chunk `key` (by the chunk of the tick's position) in creation order, with their ids.
    pub(crate) fn chunk_list(&self, key: (i32, i32)) -> impl Iterator<Item = OrderedTick> + '_ {
        let mut h = self.chunks.get(&key).map_or(NONE, |c| c.head);
        std::iter::from_fn(move || {
            if h == NONE {
                return None;
            }
            let n = &self.nodes[h as usize];
            h = n.next;
            Some(OrderedTick(n.e, n.id))
        })
    }

    /// `if (!scheduledTicks.contains(t)) { scheduledTicks.add(t); scheduledTicksInOrder.add(t); }` with `dedupe`; without
    /// it (`restore`: a fresh `add` to both collections) the ordered set takes the tick whatever the hash set says
    /// and the hash set takes the block only when it holds no equal one. `id` must be new; ids grow with the calls
    /// (any order is still correct, only slower).
    pub(crate) fn insert(&mut self, e: TickEntry, id: u64, dedupe: bool) {
        let ck = chunk_key(&e);
        let Self { nodes, free, by_time, chunks, len, wild } = self;
        let c = chunks.entry(ck).or_insert_with(|| ChunkTicks { head: NONE, tail: NONE, n: 0, at: PosMap::default() });
        let added = match c.at.entry(local_key(&e)) {
            Entry::Occupied(mut o) => {
                if o.get().any_equal(e.block) {
                    false
                } else {
                    o.get_mut().push(e.block);
                    true
                }
            }
            Entry::Vacant(v) => {
                v.insert(Blocks::One(e.block));
                true
            }
        };
        if dedupe && !added {
            return;
        }
        // the slab and the chunk's list
        let node = Node { e, id, prev: c.tail, next: NONE };
        let h = match free.pop() {
            Some(h) => {
                nodes[h as usize] = node;
                h
            }
            None => {
                assert!(nodes.len() < NONE as usize, "more than 4 billion pending ticks");
                nodes.push(node);
                (nodes.len() - 1) as u32
            }
        };
        if c.tail == NONE {
            c.head = h;
        } else {
            nodes[c.tail as usize].next = h;
        }
        c.tail = h;
        c.n += 1;
        // the order
        let b = by_time.entry(e.time).or_default();
        let gi = match b.groups.last() {
            Some(g) if g.priority == e.priority => b.groups.len() - 1,
            _ => match b.groups.iter().position(|g| g.priority == e.priority) {
                Some(i) => i,
                None => {
                    let at = b.groups.partition_point(|g| cmp_priority(g.priority, e.priority) == Ordering::Less);
                    b.groups.insert(at, Group { priority: e.priority, q: VecDeque::new() });
                    at
                }
            },
        };
        let q = &mut b.groups[gi].q;
        match q.back() {
            Some(&last) if nodes[last as usize].id > id => {
                let at = q.partition_point(|&x| nodes[x as usize].id < id);
                q.insert(at, h);
            }
            _ => q.push_back(h),
        }
        *len += 1;
        if e.priority.unsigned_abs() >= 1 << 30 {
            *wild = true;
        }
    }

    /// Every tick of chunk `key` (by its position) that `pred` accepts leaves both collections, as `pop_first` takes one (WG-D4: the ticks of
    /// a band that goes to sleep). They come back in the chunk's creation order.
    pub(crate) fn extract_in_chunk(&mut self, key: (i32, i32), mut pred: impl FnMut(&TickEntry) -> bool) -> Vec<TickEntry> {
        let handles: Vec<u32> = {
            let mut v = Vec::new();
            let mut h = self.chunks.get(&key).map_or(NONE, |c| c.head);
            while h != NONE {
                let n = &self.nodes[h as usize];
                if pred(&n.e) {
                    v.push(h);
                }
                h = n.next;
            }
            v
        };
        let mut out = Vec::with_capacity(handles.len());
        for h in handles {
            let Node { e, prev, next, .. } = self.nodes[h as usize];
            // the order
            let mut ent = match self.by_time.entry(e.time) {
                std::collections::btree_map::Entry::Occupied(o) => o,
                std::collections::btree_map::Entry::Vacant(_) => unreachable!("a pending tick's time bucket"),
            };
            let b = ent.get_mut();
            let gi = b.groups.iter().position(|g| g.priority == e.priority).expect("a pending tick's priority group");
            let q = &mut b.groups[gi].q;
            let at = q.iter().position(|&x| x == h).expect("a pending tick in its queue");
            q.remove(at);
            if q.is_empty() {
                b.groups.remove(gi);
                if b.groups.is_empty() {
                    ent.remove();
                }
            }
            // the chunk's list and hash set
            let c = self.chunks.get_mut(&key).expect("a pending tick's chunk");
            if prev == NONE {
                c.head = next;
            } else {
                self.nodes[prev as usize].next = next;
            }
            if next == NONE {
                c.tail = prev;
            } else {
                self.nodes[next as usize].prev = prev;
            }
            c.n -= 1;
            let lk = local_key(&e);
            if let Some(bl) = c.at.get_mut(&lk) {
                if bl.remove_first_equal(e.block) {
                    c.at.remove(&lk);
                }
            }
            if c.n == 0 {
                debug_assert!(c.at.is_empty());
                self.chunks.remove(&key);
            }
            self.free.push(h);
            self.len -= 1;
            out.push(e);
        }
        out
    }

    /// LOD-FLY-LEAK (`drop-unloaded-ticks`, not vanilla): every tick of the chunks `keys` (by the tick's position) leaves both collections at once;
    /// returns how many. One pass over the time buckets those ticks are in (a tick at a time would search its bucket's queue: the buckets of a
    /// fast flight hold thousands). The order of the other ticks does not change.
    pub(crate) fn remove_chunks(&mut self, keys: &[(i32, i32)]) -> usize {
        let mut gone: std::collections::HashSet<u32> = std::collections::HashSet::new();
        let mut times: Vec<i64> = Vec::new();
        for key in keys {
            let Some(c) = self.chunks.remove(key) else { continue };
            let mut h = c.head;
            while h != NONE {
                let n = &self.nodes[h as usize];
                gone.insert(h);
                times.push(n.e.time);
                h = n.next;
            }
        }
        if gone.is_empty() {
            return 0;
        }
        times.sort_unstable();
        times.dedup();
        for t in times {
            let std::collections::btree_map::Entry::Occupied(mut ent) = self.by_time.entry(t) else { continue };
            let b = ent.get_mut();
            for g in b.groups.iter_mut() {
                g.q.retain(|h| !gone.contains(h));
            }
            b.groups.retain(|g| !g.q.is_empty());
            if b.groups.is_empty() {
                ent.remove();
            }
        }
        let n = gone.len();
        self.free.extend(gone);
        self.len -= n;
        n
    }

    /// The first tick leaves the ordered set (and its chunk's list); the hash set loses one equal block entry at its
    /// position (`scheduledTicks.remove(t)`).
    pub(crate) fn pop_first(&mut self) -> Option<TickEntry> {
        let mut ent = self.by_time.first_entry()?;
        let b = ent.get_mut();
        let g = &mut b.groups[0];
        let h = g.q.pop_front().expect("a group holds a tick");
        if g.q.is_empty() {
            b.groups.remove(0);
            if b.groups.is_empty() {
                ent.remove();
            }
        }
        let Node { e, prev, next, .. } = self.nodes[h as usize];
        let ck = chunk_key(&e);
        let c = self.chunks.get_mut(&ck).expect("a pending tick's chunk");
        if prev == NONE {
            c.head = next;
        } else {
            self.nodes[prev as usize].next = next;
        }
        if next == NONE {
            c.tail = prev;
        } else {
            self.nodes[next as usize].prev = prev;
        }
        c.n -= 1;
        let lk = local_key(&e);
        if let Some(bl) = c.at.get_mut(&lk) {
            if bl.remove_first_equal(e.block) {
                c.at.remove(&lk);
            }
        }
        if c.n == 0 {
            // (the hash set holds at most one entry per tick: nothing is left)
            debug_assert!(c.at.is_empty());
            self.chunks.remove(&ck);
        }
        self.free.push(h);
        self.len -= 1;
        Some(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// The structure this one replaced, verbatim in behaviour: a `BTreeSet` of ordered ticks, the position map of
    /// the hash set, and the per-chunk ordered sets.
    #[derive(Default)]
    struct Reference {
        ticks: BTreeSet<OrderedTick>,
        at: PosMap<(i32, i32, i32), Vec<i32>>,
        by_chunk: ChunkMap<BTreeSet<OrderedTick>>,
    }

    impl Reference {
        fn insert(&mut self, t: TickEntry, id: u64, dedupe: bool) {
            let at = self.at.entry((t.x, t.y, t.z)).or_default();
            if at.iter().any(|&b| blocks_equal(t.block, b)) {
                if dedupe {
                    return;
                }
            } else {
                at.push(t.block);
            }
            let o = OrderedTick(t, id);
            if self.ticks.insert(o) {
                self.by_chunk.entry((t.x >> 4, t.z >> 4)).or_default().insert(o);
            }
        }

        fn pop_first(&mut self) -> Option<TickEntry> {
            let o = self.ticks.pop_first()?;
            let k = (o.0.x >> 4, o.0.z >> 4);
            if let Some(b) = self.by_chunk.get_mut(&k) {
                b.remove(&o);
                if b.is_empty() {
                    self.by_chunk.remove(&k);
                }
            }
            let t = o.0;
            if let Some(at) = self.at.get_mut(&(t.x, t.y, t.z)) {
                if let Some(i) = at.iter().position(|&b| blocks_equal(b, t.block)) {
                    at.remove(i);
                }
                if at.is_empty() {
                    self.at.remove(&(t.x, t.y, t.z));
                }
            }
            Some(t)
        }
    }

    /// A small xorshift: the tests need no more.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    const BLOCKS: [i32; 14] = [0, 1, 8, 9, 10, 11, 75, 76, 93, 94, 149, 150, 55, 4000];

    fn compare(new: &PendingTicks, old: &Reference, rng: &mut Rng, what: &str) {
        assert_eq!(new.len(), old.ticks.len(), "{what}: length");
        assert_eq!(new.first(), old.ticks.first().map(|o| &o.0), "{what}: first");
        // the chunk lists of a few chunks, merged back into the order, as `World::chunk_ticks` does
        for _ in 0..3 {
            let k = ((rng.below(7) as i32) - 3, (rng.below(7) as i32) - 3);
            let mut v: Vec<OrderedTick> = new.chunk_list(k).collect();
            v.sort();
            let want: Vec<OrderedTick> = old.by_chunk.get(&k).map(|b| b.iter().copied().collect()).unwrap_or_default();
            assert_eq!(v.iter().map(|o| (o.0, o.1)).collect::<Vec<_>>(), want.iter().map(|o| (o.0, o.1)).collect::<Vec<_>>(), "{what}: chunk {k:?}");
        }
    }

    fn run(seed: u64, steps: usize, prio_range: i32, shuffled_ids: bool) {
        let mut rng = Rng(seed | 1);
        let (mut new, mut old) = (PendingTicks::default(), Reference::default());
        let mut next_id = 0u64;
        let mut ids: Vec<u64> = Vec::new();
        let mut time = 0i64;
        for step in 0..steps {
            match rng.below(10) {
                0..=5 => {
                    // schedule: positions in a few chunks around the origin, a handful of blocks, times near now
                    let t = TickEntry {
                        block: BLOCKS[rng.below(BLOCKS.len() as u64) as usize],
                        x: rng.below(112) as i32 - 56,
                        y: rng.below(4) as i32 * 31 - 1,
                        z: rng.below(112) as i32 - 56,
                        time: time + rng.below(9) as i64 - if rng.below(5) == 0 { 4 } else { 0 },
                        priority: if rng.below(3) == 0 { 0 } else { rng.below(prio_range as u64 * 2 + 1) as i32 - prio_range },
                    };
                    let id = if shuffled_ids {
                        if ids.is_empty() {
                            ids = (0..4096).collect();
                            for i in (1..ids.len()).rev() {
                                ids.swap(i, rng.below(i as u64 + 1) as usize);
                            }
                            ids.iter_mut().for_each(|i| *i += next_id);
                            next_id += 4096;
                        }
                        ids.pop().unwrap()
                    } else {
                        next_id += 1;
                        next_id
                    };
                    let dedupe = rng.below(6) != 0;
                    new.insert(t, id, dedupe);
                    old.insert(t, id, dedupe);
                }
                6..=8 => {
                    // doScheduledTicks: up to 1000 ticks no later than now
                    let n = if rng.below(4) == 0 { 1000 } else { rng.below(40) as usize };
                    for _ in 0..n.min(old.ticks.len()) {
                        let f = old.ticks.first().unwrap().0;
                        if f.time > time && rng.below(8) != 0 {
                            break;
                        }
                        assert_eq!(new.pop_first(), old.pop_first(), "pop at step {step}");
                    }
                }
                _ => time += 1 + rng.below(3) as i64,
            }
            if step % 7 == 0 {
                compare(&new, &old, &mut rng, &format!("step {step}"));
            }
        }
        assert!(new.iter().eq(old.ticks.iter().map(|o| &o.0)), "full order");
        while let Some(t) = old.pop_first() {
            assert_eq!(new.pop_first(), Some(t));
        }
        assert!(new.is_empty() && new.pop_first().is_none() && new.chunks.is_empty() && new.by_time.is_empty());
    }

    #[test]
    fn behaves_as_the_ordered_set_and_the_hash_set_it_replaced() {
        for seed in 1..=24u64 {
            run(seed * 0x9E37_79B9, 6000, 3, false);
        }
    }

    #[test]
    fn priorities_far_from_zero_but_not_wild_keep_the_order() {
        for seed in 1..=8u64 {
            run(seed * 7919, 5000, (1 << 30) - 2, false);
        }
    }

    #[test]
    fn ids_out_of_order_are_placed_by_id() {
        for seed in 1..=8u64 {
            run(seed * 104729, 5000, 2, true);
        }
    }

    /// LOD-FLY-LEAK: `remove_chunks` takes exactly the ticks positioned in those chunks out of both collections; the others keep their order, the freed
    /// slots are used again, and the set goes on agreeing with the ordered set it replaced.
    #[test]
    fn removing_chunks_leaves_the_others_in_order_and_reuses_the_slots() {
        for seed in 1..=8u64 {
            let mut rng = Rng(seed.wrapping_mul(31337) | 1);
            let (mut new, mut old) = (PendingTicks::default(), Reference::default());
            let mut tick = |rng: &mut Rng, id: u64| TickEntry {
                block: BLOCKS[rng.below(BLOCKS.len() as u64) as usize],
                x: rng.below(112) as i32 - 56,
                y: 60 + rng.below(4) as i32,
                z: rng.below(112) as i32 - 56,
                time: (id / 300) as i64 + rng.below(3) as i64,
                priority: rng.below(3) as i32 - 1,
            };
            for id in 1..=20_000u64 {
                let (t, dedupe) = (tick(&mut rng, id), rng.below(6) != 0);
                new.insert(t, id, dedupe);
                old.insert(t, id, dedupe);
            }
            let keys = [(0, 0), (-1, 2), (3, -4), (9, 9)];
            let slots = new.nodes.len();
            let n = new.remove_chunks(&keys);
            let before = old.ticks.len();
            old.ticks.retain(|o| !keys.contains(&(o.0.x >> 4, o.0.z >> 4)));
            for k in keys {
                old.by_chunk.remove(&k);
            }
            old.at.retain(|&(x, _, z), _| !keys.contains(&(x >> 4, z >> 4)));
            assert!(n > 0 && n == before - old.ticks.len(), "seed {seed}: {n} removed");
            assert!(new.iter().eq(old.ticks.iter().map(|o| &o.0)), "seed {seed}: the order of the rest");
            assert!(keys.iter().all(|k| new.chunk_list(*k).next().is_none()));
            compare(&new, &old, &mut rng, "after the removal");
            for id in 20_001..=20_000 + n as u64 {
                let (t, dedupe) = (tick(&mut rng, id), rng.below(6) != 0);
                new.insert(t, id, dedupe);
                old.insert(t, id, dedupe);
            }
            assert_eq!(new.nodes.len(), slots, "seed {seed}: the freed slots took the new ticks");
            while let Some(t) = old.pop_first() {
                assert_eq!(new.pop_first(), Some(t));
            }
            assert!(new.is_empty() && new.chunks.is_empty() && new.by_time.is_empty());
        }
    }

    #[test]
    fn a_dense_backlog_leaves_in_order() {
        // a million-tick style backlog in miniature: many ticks per time, drained 1000 at a time
        let (mut new, mut old) = (PendingTicks::default(), Reference::default());
        let mut rng = Rng(12345);
        for id in 1..=60_000u64 {
            let t = TickEntry {
                block: 8 + (rng.below(4) as i32),
                x: rng.below(2048) as i32,
                y: 60 + rng.below(8) as i32,
                z: rng.below(2048) as i32,
                time: (id / 700) as i64,
                priority: -(rng.below(4) as i32),
            };
            new.insert(t, id, true);
            old.insert(t, id, true);
        }
        assert_eq!(new.len(), old.ticks.len());
        while !old.ticks.is_empty() {
            for _ in 0..1000.min(old.ticks.len()) {
                assert_eq!(new.pop_first(), old.pop_first());
            }
        }
        assert!(new.is_empty());
    }

    #[test]
    fn wild_priority_is_noticed() {
        let mut p = PendingTicks::default();
        let t = TickEntry { block: 1, x: 0, y: 0, z: 0, time: 0, priority: 0 };
        p.insert(t, 1, true);
        assert!(!p.wild_priority());
        p.insert(TickEntry { y: 1, priority: 1 << 30, ..t }, 2, true);
        assert!(p.wild_priority());
        assert_eq!(p.len(), 2);
    }
}
