//! RD80-MOVE-2 (`MC_CP3_OFF=regsettle` puts it back): the loaded columns grouped by region of 8 x 8 columns, and a region that the last cull found
//! "settled" is not looked at again while nothing it depends on has changed.
//!
//! The cull of CLIENT-PERF-6 A plans every loaded column each frame (26k at RD 80) although nearly all of them are left alone: a column is left alone
//! when its region is wholly in or out of the frustum and its mirrored flags already say so (`CullView::plan`'s first test). Whether it is left alone is a
//! function of three things only: the class of the region's box (a column of a region that is not cut by a plane has the region's class), the mirrored
//! entries of the region's columns (the region's stamp, `MeshQueue::region_stamp`), and which columns are loaded (`sig`). A region whose columns were all
//! left alone by that first test, with a class that is not `Straddle`, is settled at (class, stamp, window rows); the same three again leave all of its
//! columns alone, so the region is skipped without a look at its columns. Anything else is planned as before, so the flags are the same as the full cull's
//! (the test below runs both side by side; `MC_REGSETTLE_CHECK=1` plans the skipped regions too, in the game, and asserts they have nothing to do).

use crate::frustum::Class;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq)]
struct Settled {
    class: Class,
    stamp: u64,
    span: (i32, i32),
}

struct Reg {
    rx: i32,
    rz: i32,
    start: usize,
    end: usize,
    /// Which columns are in it (a sum of a mix of their coordinates): a settled region is kept only for the same columns.
    sig: u64,
    settled: Option<Settled>,
}

/// The loaded columns by region, and which regions are settled.
#[derive(Default)]
pub struct RegionSet {
    gen: u64,
    total: usize,
    built: bool,
    /// False: the columns lie too far apart to group (the caller plans them the old way).
    usable: bool,
    keys: Vec<(i32, i32)>,
    cols: Vec<(i32, i32)>,
    regs: Vec<Reg>,
}

/// A region to plan this frame.
pub struct Item {
    reg: usize,
    class: Class,
    stamp: u64,
    /// Check mode: the region was skipped; planning it must find nothing to do.
    idle: bool,
}

fn mix(x: i32, z: i32) -> u64 {
    let h = (x as u32 as u64) << 32 | z as u32 as u64;
    (h ^ (h >> 29)).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (h >> 31)
}

pub fn check_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("MC_REGSETTLE_CHECK").is_ok_and(|v| v != "0" && !v.is_empty()))
}

impl RegionSet {
    /// Whether the grouping is that of the column set `gen` with `total` columns.
    pub fn current(&self, gen: u64, total: usize) -> bool {
        self.built && self.gen == gen && self.total == total
    }

    pub fn usable(&self) -> bool {
        self.usable
    }

    /// Groups `keys` (the loaded columns) by region; a region with the same columns as before keeps its settled state.
    pub fn rebuild(&mut self, keys: impl Iterator<Item = (i32, i32)>, gen: u64) {
        self.keys.clear();
        self.keys.extend(keys);
        self.gen = gen;
        self.built = true;
        self.total = self.keys.len();
        let old: HashMap<(i32, i32), (u64, Option<Settled>)> = self.regs.drain(..).map(|r| ((r.rx, r.rz), (r.sig, r.settled))).collect();
        self.cols.clear();
        self.usable = false;
        if self.keys.is_empty() {
            self.usable = true;
            return;
        }
        let (mut x0, mut x1, mut z0, mut z1) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
        for &(x, z) in &self.keys {
            let (rx, rz) = (x >> 3, z >> 3);
            (x0, x1, z0, z1) = (x0.min(rx), x1.max(rx), z0.min(rz), z1.max(rz));
        }
        let (w, h) = ((x1 as i64 - x0 as i64 + 1), (z1 as i64 - z0 as i64 + 1));
        if w * h > 16384 {
            return;
        }
        let (w, h) = (w as usize, h as usize);
        let cell = |x: i32, z: i32| ((x >> 3) - x0) as usize * h + ((z >> 3) - z0) as usize;
        let mut start = vec![0usize; w * h + 1];
        let mut sig = vec![0u64; w * h];
        for &(x, z) in &self.keys {
            let c = cell(x, z);
            start[c + 1] += 1;
            sig[c] = sig[c].wrapping_add(mix(x, z));
        }
        for c in 0..w * h {
            start[c + 1] += start[c];
        }
        let mut next = start.clone();
        self.cols.resize(self.keys.len(), (0, 0));
        for &(x, z) in &self.keys {
            let c = cell(x, z);
            self.cols[next[c]] = (x, z);
            next[c] += 1;
        }
        for c in 0..w * h {
            if start[c] == start[c + 1] {
                continue;
            }
            let (rx, rz) = (x0 + (c / h) as i32, z0 + (c % h) as i32);
            let settled = old.get(&(rx, rz)).filter(|o| o.0 == sig[c]).and_then(|o| o.1);
            self.regs.push(Reg { rx, rz, start: start[c], end: start[c + 1], sig: sig[c], settled });
        }
        self.usable = true;
    }

    /// The regions to plan this frame: every region that is not settled at the class and stamp it has now (and, in check mode, the settled ones too, flagged).
    pub fn select(&self, class_of: impl Fn(i32, i32) -> Class, stamp_of: impl Fn(i32, i32) -> u64, span: (i32, i32), check: bool) -> Vec<Item> {
        let mut out = Vec::with_capacity(self.regs.len() / 4 + 8);
        for (i, r) in self.regs.iter().enumerate() {
            let (class, stamp) = (class_of(r.rx, r.rz), stamp_of(r.rx, r.rz));
            let idle = class != Class::Straddle && r.settled == Some(Settled { class, stamp, span });
            if !idle || check {
                out.push(Item { reg: i, class, stamp, idle });
            }
        }
        out
    }

    /// The index in `items` that splits their columns into two halves of about the same size.
    pub fn split(&self, items: &[Item]) -> usize {
        let total: usize = items.iter().map(|it| self.columns(it).len()).sum();
        let mut sum = 0;
        for (k, it) in items.iter().enumerate() {
            if sum * 2 >= total {
                return k;
            }
            sum += self.columns(it).len();
        }
        items.len()
    }

    /// The columns of a region to plan.
    pub fn columns(&self, it: &Item) -> &[(i32, i32)] {
        let r = &self.regs[it.reg];
        &self.cols[r.start..r.end]
    }

    /// `worked` (what `CullView::plan` returned for the item's columns, with `planned` plans made) is known: the region is settled when it did nothing.
    pub fn finish(&mut self, it: &Item, worked: usize, planned: usize, span: (i32, i32)) {
        if it.idle {
            assert!(worked == 0 && planned == 0, "RD80-MOVE-2: the settled region {:?} has work ({worked} columns, {planned} plans)", (self.regs[it.reg].rx, self.regs[it.reg].rz));
            return;
        }
        self.regs[it.reg].settled = (worked == 0 && planned == 0 && it.class != Class::Straddle).then_some(Settled { class: it.class, stamp: it.stamp, span });
    }

    /// How many regions are settled (the counters).
    pub fn settled_count(&self) -> usize {
        self.regs.iter().filter(|r| r.settled.is_some()).count()
    }

    pub fn region_count(&self) -> usize {
        self.regs.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_every_column_once_and_keeps_settled_for_the_same_columns() {
        let keys: Vec<(i32, i32)> = (-20..20).flat_map(|x| (-20..20).map(move |z| (x, z))).collect();
        let mut s = RegionSet::default();
        s.rebuild(keys.iter().copied(), 1);
        assert!(s.usable());
        let mut got: Vec<(i32, i32)> = s.cols.clone();
        got.sort_unstable();
        let mut want = keys.clone();
        want.sort_unstable();
        assert_eq!(got, want);
        for r in &s.regs {
            assert!(s.cols[r.start..r.end].iter().all(|&(x, z)| (x >> 3, z >> 3) == (r.rx, r.rz)));
        }
        // settle every region, then drop one column: only its region loses the state
        let items = s.select(|_, _| Class::Inside, |_, _| 5, (0, 16), false);
        assert_eq!(items.len(), s.region_count());
        for it in &items {
            s.finish(it, 0, 0, (0, 16));
        }
        assert_eq!(s.settled_count(), s.region_count());
        assert!(s.select(|_, _| Class::Inside, |_, _| 5, (0, 16), false).is_empty());
        assert_eq!(s.select(|_, _| Class::Inside, |_, _| 6, (0, 16), false).len(), s.region_count(), "another stamp plans it again");
        assert_eq!(s.select(|_, _| Class::Inside, |_, _| 5, (-4, 24), false).len(), s.region_count(), "another window rows plans it again");
        assert_eq!(s.select(|_, _| Class::Straddle, |_, _| 5, (0, 16), false).len(), s.region_count(), "a cut region is always planned");
        let mut fewer = keys.clone();
        fewer.retain(|&k| k != (3, 3));
        s.rebuild(fewer.iter().copied(), 2);
        let left = s.select(|_, _| Class::Inside, |_, _| 5, (0, 16), false);
        assert_eq!(left.len(), 1);
        assert_eq!((s.regs[left[0].reg].rx, s.regs[left[0].reg].rz), (0, 0));
        // columns spread too far apart are not grouped
        s.rebuild([(0, 0), (1_000_000, 0)].into_iter().chain((0..1_000).map(|i| (i * 100, 1_000_000))), 3);
        assert!(!s.usable());
    }

    #[test]
    fn splits_into_halves() {
        let keys: Vec<(i32, i32)> = (0..64).flat_map(|x| (0..64).map(move |z| (x, z))).collect();
        let mut s = RegionSet::default();
        s.rebuild(keys.iter().copied(), 1);
        let items = s.select(|_, _| Class::Straddle, |_, _| 0, (0, 16), false);
        let k = s.split(&items);
        let a: usize = items[..k].iter().map(|i| s.columns(i).len()).sum();
        assert_eq!(a, 64 * 64 / 2);
        assert_eq!(s.split(&[]), 0);
    }

    /// The regions' skipping leaves the flags of the cull of every column: two queues, one culled whole, one by the regions (settled ones skipped), through
    /// camera moves, compiles, recycles and columns that come and go.
    #[test]
    fn skipping_settled_regions_leaves_the_flags_of_the_whole_cull() {
        use crate::mesh_queue::MeshQueue;
        struct Lcg(u64);
        impl Lcg {
            fn next(&mut self, n: u64) -> u64 {
                self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (self.0 >> 33) % n
            }
        }
        fn sees(c: (i32, i32), r: i32, x: i32, z: i32) -> bool {
            (x - c.0).abs() <= r && (z - c.1).abs() <= r
        }
        let col_class = |c: (i32, i32), r: i32, x: i32, z: i32| {
            if (x - c.0).abs().max((z - c.1).abs()) == r {
                Class::Straddle
            } else if sees(c, r, x, z) {
                Class::Inside
            } else {
                Class::Outside
            }
        };
        let reg_class = |c: (i32, i32), r: i32, rx: i32, rz: i32| {
            let all: Vec<Class> = (0..8).flat_map(|dx| (0..8).map(move |dz| (rx * 8 + dx, rz * 8 + dz))).map(|(x, z)| col_class(c, r, x, z)).collect();
            if all.iter().all(|&k| k == Class::Inside) {
                Class::Inside
            } else if all.iter().all(|&k| k == Class::Outside) {
                Class::Outside
            } else {
                Class::Straddle
            }
        };
        let flags = |m: &MeshQueue, cols: &[(i32, i32)]| -> Vec<bool> { cols.iter().flat_map(|&(x, z)| (0..16).map(move |sy| (x, sy, z))).map(|k| m.is_visible(k)).collect() };
        let mut cols: Vec<(i32, i32)> = (0..40).flat_map(|x| (0..40).map(move |z| (x, z))).collect();
        let mut full = MeshQueue::new(48);
        let mut part = MeshQueue::new(48);
        let mut set = RegionSet::default();
        let mut rng = Lcg(5);
        let (mut c, mut r) = ((20, 20), 9);
        let (mut skipped, mut planned_regions) = (0usize, 0usize);
        for frame in 0..600u64 {
            match rng.next(10) {
                0 => c = (c.0 + rng.next(3) as i32 - 1, c.1 + rng.next(3) as i32 - 1),
                1 => r = 3 + rng.next(14) as i32,
                2..=5 => {
                    let k = (rng.next(40) as i32, rng.next(16) as i32, rng.next(40) as i32);
                    let empty = rng.next(3) == 0;
                    full.compiled(k, empty);
                    part.compiled(k, empty);
                }
                6 => {
                    let k = (rng.next(40) as i32, rng.next(16) as i32, rng.next(40) as i32);
                    full.recycle_section(k, true);
                    part.recycle_section(k, true);
                }
                7 if frame % 20 == 0 => {
                    // a column goes (its flags with it, as the queue drops the columns that are gone) or comes back
                    let k = (rng.next(40) as i32, rng.next(40) as i32);
                    if let Some(i) = cols.iter().position(|&q| q == k) {
                        cols.swap_remove(i);
                    } else {
                        cols.push(k);
                    }
                }
                _ => {}
            }
            full.cull_classified(cols.iter().copied(), |x, z, _, _| col_class(c, r, x, z), |k| sees(c, r, k.0, k.2));
            let gen = (cols.len() as u64) * 1_000_003 + cols.iter().map(|&(x, z)| mix(x, z)).fold(0u64, u64::wrapping_add) % 1_000_003;
            if !set.current(gen, cols.len()) {
                set.rebuild(cols.iter().copied(), gen);
            }
            assert!(set.usable());
            let span = part.span();
            let items = set.select(|rx, rz| reg_class(c, r, rx, rz), |rx, rz| part.region_stamp(rx, rz), span, false);
            skipped += set.region_count() - items.len();
            planned_regions += items.len();
            let view = part.cull_view();
            let vis_in = |k: (i32, i32, i32)| sees(c, r, k.0, k.2);
            let mut out = Vec::new();
            let mut results = Vec::new();
            for it in &items {
                let before = out.len();
                let worked = view.plan(set.columns(it), |x, z, _, _| col_class(c, r, x, z), &vis_in, &mut out);
                results.push((worked, out.len() - before));
            }
            part.apply_cull_plans(out.into_iter());
            part.end_cull();
            for (it, (worked, planned)) in items.iter().zip(results) {
                set.finish(it, worked, planned, span);
            }
            // (the flags of the columns that are not loaded are left alone by both: compare the loaded ones)
            assert_eq!(flags(&full, &cols), flags(&part, &cols), "frame {frame}: camera {c:?}, reach {r}");
        }
        assert!(skipped > 2000, "regions are settled and skipped often enough to test it ({skipped} skipped, {planned_regions} planned)");
    }

    /// The flags' column generation moves when a column gets flags or the flags are dropped, not when flags change.
    #[test]
    fn the_flag_columns_generation_notes_new_columns_only() {
        use crate::mesh_queue::MeshQueue;
        let mut m = MeshQueue::new(8);
        let g0 = m.state_keys_generation();
        m.compiled((1, 2, 3), false);
        let g1 = m.state_keys_generation();
        assert_ne!(g0, g1);
        m.compiled((1, 5, 3), true);
        m.recycle_section((1, 2, 3), true);
        assert_eq!(m.state_keys_generation(), g1, "the same column again");
        m.compiled((2, 2, 3), true);
        assert_ne!(m.state_keys_generation(), g1);
        let g2 = m.state_keys_generation();
        m.reload(8);
        assert_ne!(m.state_keys_generation(), g2);
    }
}
