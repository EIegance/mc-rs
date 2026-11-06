//! SRV-FARM: a path search whose inputs did not change is not run again.
//!
//! `PathFinder.findPath` is a function of (a) the start cell, the target cell, the entity's search box (`bounds`), the three
//! navigation flags, the range and the fall limit, and (b) the blocks and metadata it reads. It draws no `Random`, makes no
//! `Vec3dPool` vector and changes nothing in the world; its one side effect is the load of the chunks of its window, which
//! `find_path` still makes before it asks this memo. So a result can be reused as long as the inputs are equal and every
//! 16-block section the search read still has the content stamp it had (`Section::content_stamp`: unique per section object,
//! counts every block id / metadata write). A block placed or broken, a door toggled, a chunk unloaded and reloaded: the stamp
//! changes, the entry is stale, and the next search runs for real (seamless release of mobs sealed in).
//!
//! A search that read the entity's own cell (rails) or asked `is_in_lava(entity)`, or went outside 0..256 or loaded a chunk, is
//! never stored. A key is stored the second time it is searched ("seen" first), so mobs that chase a moving target do not fill the
//! table. Returned paths are fresh copies.
use super::*;
use crate::pos_hash::PosMap;

/// Everything besides the blocks a search result depends on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct MemoKey {
    pub start: (i32, i32, i32),
    pub target: (i32, i32, i32),
    pub bounds: (i32, i32, i32),
    /// can_float (as the search ran: false for a swimmer in water) | can_open_doors << 1 | can_walk_through_doors << 2
    pub flags: u8,
    pub range: u32,
    pub safe_fall: i32,
}

impl MemoKey {
    fn hash(&self) -> u64 {
        let mut h = 0x9E37_79B9_7F4A_7C15u64;
        let mut mix = |v: u64| {
            h = (h ^ v).wrapping_mul(0xFF51_AFD7_ED55_8CCD);
            h ^= h >> 32;
        };
        for v in [self.start.0, self.start.1, self.start.2, self.target.0, self.target.1, self.target.2, self.bounds.0, self.bounds.1, self.bounds.2, self.safe_fall] {
            mix(v as u32 as u64);
        }
        mix(self.flags as u64 | (self.range as u64) << 8);
        h
    }
}

/// A section the search read, with the stamp it had.
#[derive(Clone, Copy, Debug)]
struct Dep {
    cx: i32,
    cz: i32,
    sy: u8,
    stamp: (u64, u64),
}

#[derive(Debug)]
struct Entry {
    key: MemoKey,
    deps: Vec<Dep>,
    path: Option<Path>,
}

#[derive(Debug)]
enum Slot {
    /// searched once with this key
    Seen(MemoKey),
    /// searched, but the result depended on the entity's own cell or lava state: never stored
    Never(MemoKey),
    Stored(Box<Entry>),
}

/// What [`World::path_memo_probe`] found.
pub(super) enum Probe {
    Hit(Option<Path>),
    /// run the search and record what it reads, then [`World::path_memo_store`]
    Record(u64),
    /// run the search, store nothing
    Skip,
}

/// The memo, one per world.
#[derive(Debug)]
pub struct PathMemo {
    map: PosMap<u64, Slot>,
    /// off: every search runs (tests, A/B)
    pub enabled: bool,
    /// tests: a hit runs the search too and asserts that it gives the same path
    pub verify: bool,
    pub hits: u64,
    pub stores: u64,
    pub searches: u64,
}

const CAP: usize = 2048;
/// An entry that read more sections than this is not kept (a flood over an open field: it rarely repeats, and costs the most to hold).
const MAX_DEPS: usize = 192;

impl Default for PathMemo {
    fn default() -> Self {
        Self { map: PosMap::default(), enabled: true, verify: false, hits: 0, stores: 0, searches: 0 }
    }
}

impl PathMemo {
    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

impl World {
    /// Look the key up: a valid stored result, or what to do with the search.
    pub(super) fn path_memo_probe(&mut self, key: &MemoKey) -> Probe {
        let h = key.hash();
        self.path_memo.searches += 1;
        let found = match self.path_memo.map.get(&h) {
            Some(Slot::Stored(en)) if en.key == *key => Some(if deps_valid(&self.chunks, &en.deps) { Probe::Hit(en.path.clone()) } else { Probe::Record(h) }),
            Some(Slot::Seen(k)) if k == key => Some(Probe::Record(h)),
            Some(Slot::Never(k)) if k == key => Some(Probe::Skip),
            _ => None,
        };
        match found {
            Some(p) => {
                if matches!(p, Probe::Hit(_)) {
                    self.path_memo.hits += 1;
                }
                p
            }
            None => {
                if self.path_memo.map.len() >= CAP {
                    self.path_memo.map.clear();
                }
                self.path_memo.map.insert(h, Slot::Seen(*key));
                Probe::Skip
            }
        }
    }

    /// Keep the result of the search that just ran with `s.rec` on, if nothing made it unfit.
    pub(super) fn path_memo_store(&mut self, h: u64, key: &MemoKey, s: &mut Search, chunks_before: usize, path: &Option<Path>) {
        if s.impure {
            self.path_memo.map.insert(h, Slot::Never(*key));
            return;
        }
        if self.chunks.map().len() != chunks_before {
            return;
        }
        s.deps.sort_unstable();
        s.deps.dedup();
        if s.deps.len() > MAX_DEPS {
            return;
        }
        let mut deps = Vec::with_capacity(s.deps.len());
        for &(cx, cz, sy) in &s.deps {
            let Some(c) = self.chunks.get(&(cx, cz)) else { return };
            let stamp = c.sections[sy as usize].as_ref().map_or((0, 0), |sec| sec.content_stamp());
            deps.push(Dep { cx, cz, sy, stamp });
        }
        self.path_memo.stores += 1;
        self.path_memo.map.insert(h, Slot::Stored(Box::new(Entry { key: *key, deps, path: path.clone() })));
    }
}

fn deps_valid(chunks: &crate::world::chunk_lookup::ChunkLookup, deps: &[Dep]) -> bool {
    deps.iter().all(|d| match chunks.get(&(d.cx, d.cz)) {
        Some(c) => c.sections[d.sy as usize].as_ref().map_or((0, 0), |sec| sec.content_stamp()) == d.stamp,
        None => false,
    })
}

impl Search {
    /// The sections the evaluation of `getBlockingType` at (x, y, z) with `bounds` reads: its box, one block more below and above
    /// (`DoorBlock.canWalkThrough` reads the other half of a door). Outside the rows 0..256 the search is not stored.
    #[inline]
    pub(super) fn note_reads(&mut self, x: i32, y: i32, z: i32, bounds: (i32, i32, i32)) {
        let (y0, y1) = (y - 1, y + bounds.1);
        if y0 < 0 || y1 >= 256 {
            self.impure = true;
            return;
        }
        let (x0, x1) = (x >> 4, (x + bounds.0 - 1) >> 4);
        let (z0, z1) = (z >> 4, (z + bounds.2 - 1) >> 4);
        for cx in x0..=x1 {
            for cz in z0..=z1 {
                for sy in (y0 >> 4)..=(y1 >> 4) {
                    let d = (cx, cz, sy as u8);
                    if self.last_dep != d {
                        self.last_dep = d;
                        self.deps.push(d);
                    }
                }
            }
        }
    }
}
