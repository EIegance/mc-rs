//! CLIENT-PERF-6 A: `WorldRenderer.cullChunks` is skipped for a frame when it cannot change a flag (`docs/decisions/pending/cull-memo.md`).
//!
//! The cull is a function of the frustum, the camera, the columns, the section states (`MeshQueue::state_rev`) and `cullStep`: it tests only the sections
//! that are not visible (or never compiled, `pending_cull`) and, of the visible ones, the 1/16 whose `(slot index + cullStep) & 15 == 0`. Under inputs
//! that stay the same, 16 culls in a row have tested every section once, so each flag is the verdict of the current frustum (the verdict is the same
//! pure function whichever way it is made: the region classes decide only what the per-section test would). From then on a cull writes what is there
//! already, and not running it leaves the flags (and the queue's visible epoch / change log, which a store of equal flags leaves alone) as they are;
//! only `cullStep` still advances, as a cull advances it. Any change of an input (a section compiled, recycled or emptied, a column in or out, the window,
//! the camera moving by a bit, a frustum bit) starts the count again, so the sections whose flags are stale (a compiled-empty section is never tested)
//! get their old 16-frame refresh. Nothing here depends on a measurement: a standing, building or AFK player pays no cull.
//!
//! `MC_CP3_OFF=cullmemo` runs every cull (the switch of the A/B rig).

use crate::frustum::Frustum;

/// The culls in a row under the same inputs after which the flags are the verdicts of those inputs (`cullStep` has made the 1/16 round once).
pub const CONVERGED_AFTER: u32 = 16;

/// Everything a cull reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    matrices: [u32; 32],
    cam: [u64; 3],
    span: (i32, i32),
    state_rev: u64,
    flags: u8,
}

impl Key {
    pub fn new(frustum: &Frustum, cam: (f64, f64, f64), span: (i32, i32), state_rev: u64, flags: u8) -> Self {
        let mut matrices = [0u32; 32];
        for (d, s) in matrices.iter_mut().zip(frustum.model().iter().chain(frustum.projection())) {
            *d = s.to_bits();
        }
        Self { matrices, cam: [cam.0.to_bits(), cam.1.to_bits(), cam.2.to_bits()], span, state_rev, flags }
    }
}

/// The signature of a set of columns: `(count, sum of a mix of each coordinate pair)`. (RD80-1: the game uses the world's chunk-set generation, which is O(1); this walk stays
/// the tests' definition of "the same columns".)
#[cfg(test)]
pub fn column_signature(keys: impl Iterator<Item = (i32, i32)>) -> (usize, u64) {
    let (mut n, mut sum) = (0usize, 0u64);
    for (x, z) in keys {
        let mut h = (x as u32 as u64) << 32 | z as u32 as u64;
        h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        h ^= h >> 31;
        sum = sum.wrapping_add(h);
        n += 1;
    }
    (n, sum)
}

/// The last cull's inputs and how many culls in a row have run under them.
#[derive(Default)]
pub struct CullMemo {
    last: Option<Key>,
    /// The loaded columns' number and a sum of a hash of each one's coordinates (the set, not its order) at the last cull, once a second cull had the same
    /// key (a moving camera never pays for it).
    columns: Option<(usize, u64)>,
    runs: u32,
}

impl CullMemo {
    /// Whether the cull of these inputs can be skipped; when not, it counts as run (the caller runs it). `columns` is the signature of the loaded columns
    /// ([`column_signature`]), asked only when everything else is as it was.
    pub fn skip(&mut self, key: Key, columns: impl FnOnce() -> (usize, u64)) -> bool {
        if self.last.as_ref() == Some(&key) {
            let now = columns();
            if self.columns == Some(now) {
                if self.runs >= CONVERGED_AFTER {
                    return true;
                }
                self.runs += 1;
            } else {
                self.columns = Some(now);
                self.runs = 1;
            }
        } else {
            self.last = Some(key);
            self.columns = None;
            self.runs = 1;
        }
        false
    }

    /// Forgets everything (a cull made by other means).
    #[cfg(test)]
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_queue::MeshQueue;

    /// A matrix the planes can be made of.
    fn mat(v: f32) -> [f32; 16] {
        let mut m = [0f32; 16];
        for i in 0..4 {
            m[i * 5] = 1.0;
        }
        m[12] = v;
        m
    }

    fn key(cam: f64, rev: u64) -> Key {
        let f = Frustum::from_matrices(&mat(1.0), &mat(2.0));
        Key::new(&f, (cam, 0.0, 0.0), (0, 16), rev, 0)
    }

    #[test]
    fn skips_after_sixteen_runs_under_the_same_key_and_starts_over_on_a_change() {
        let mut m = CullMemo::default();
        for i in 0..=CONVERGED_AFTER {
            assert!(!m.skip(key(1.0, 0), || (1, 2)), "run {i} is made");
        }
        assert!(m.skip(key(1.0, 0), || (1, 2)) && m.skip(key(1.0, 0), || (1, 2)));
        assert!(!m.skip(key(1.0, 1), || (1, 2)), "a state change runs again");
        for _ in 0..CONVERGED_AFTER {
            assert!(!m.skip(key(1.0, 1), || (1, 2)));
        }
        assert!(m.skip(key(1.0, 1), || (1, 2)));
        assert!(!m.skip(key(1.5, 1), || (1, 2)), "a camera change runs again");
        m.reset();
        assert!(!m.skip(key(1.5, 1), || (1, 2)));
    }

    #[test]
    fn the_column_signature_is_a_set() {
        let a = column_signature([(1, 2), (3, 4), (-5, 6)].into_iter());
        let b = column_signature([(-5, 6), (1, 2), (3, 4)].into_iter());
        assert_eq!(a, b);
        assert_ne!(a, column_signature([(1, 2), (3, 4), (-5, 7)].into_iter()));
        assert_ne!(a, column_signature([(1, 2), (3, 4)].into_iter()));
        assert_eq!(column_signature(std::iter::empty()), (0, 0));
    }

    /// A tiny deterministic generator for the walk below.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self, n: u64) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) % n
        }
    }

    /// The frustum of the walk: a camera column `c` sees the columns within `r` of it (a pure function of `(c, r)`, like the real one of the planes).
    fn sees(c: i32, r: i32, key: (i32, i32, i32)) -> bool {
        (key.0 - c).abs() <= r && (key.2 - c).abs() <= r
    }

    fn cull(m: &mut MeshQueue, cols: &[(i32, i32)], c: i32, r: i32) {
        m.cull(cols.iter().flat_map(|&(x, z)| (0..16).map(move |sy| (x, sy, z))), |k| sees(c, r, k));
    }

    fn flags(m: &MeshQueue, cols: &[(i32, i32)]) -> Vec<bool> {
        cols.iter().flat_map(|&(x, z)| (0..16).map(move |sy| (x, sy, z))).map(|k| m.is_visible(k)).collect()
    }

    /// A queue that skips the culls the memo allows, beside one that makes every cull: the same flags after every frame, through compiles, recycles
    /// and camera moves, and the same `cullStep` (the 1/16 round follows the same frames).
    #[test]
    fn skipping_leaves_the_flags_of_running_every_cull() {
        let cols: Vec<(i32, i32)> = (0..6).flat_map(|x| (0..6).map(move |z| (x, z))).collect();
        let mut full = MeshQueue::new(8);
        let mut skip = MeshQueue::new(8);
        let mut memo = CullMemo::default();
        let mut rng = Lcg(7);
        let (mut c, mut r) = (2, 2);
        let mut skipped = 0;
        for frame in 0..1500 {
            // what changes between frames: mostly nothing (a standing player), sometimes the camera, a compile, a recycle
            match rng.next(150) {
                0 => c = rng.next(6) as i32,
                1 => r = 1 + rng.next(4) as i32,
                2 | 3 => {
                    let k = (rng.next(6) as i32, rng.next(16) as i32, rng.next(6) as i32);
                    let empty = rng.next(2) == 0;
                    full.compiled(k, empty);
                    skip.compiled(k, empty);
                }
                4 => {
                    let k = (rng.next(6) as i32, rng.next(16) as i32, rng.next(6) as i32);
                    full.recycle_section(k, true);
                    skip.recycle_section(k, true);
                }
                _ => {}
            }
            cull(&mut full, &cols, c, r);
            let key = Key::new(&Frustum::from_matrices(&mat(c as f32), &mat(r as f32)), (0.0, 0.0, 0.0), skip.span(), skip.state_rev(), 0);
            if memo.skip(key, || column_signature(cols.iter().copied())) {
                skip.end_cull();
                skipped += 1;
            } else {
                cull(&mut skip, &cols, c, r);
            }
            assert_eq!(flags(&full, &cols), flags(&skip, &cols), "frame {frame}: camera {c}, reach {r}");
            assert_eq!(full.cull_step_for_test(), skip.cull_step_for_test());
        }
        assert!(skipped > 100, "the walk stands still long enough to skip ({skipped})");
    }

    /// The class of a column's sections for `sees`: whole columns are in or out (the walk's frustum does not look at y).
    fn class(c: i32, r: i32, x: i32, z: i32) -> crate::frustum::Class {
        if (x - c).abs().max((z - c).abs()) == r {
            // (the rim is left to the per-section test, which says inside)
            crate::frustum::Class::Straddle
        } else if (x - c).abs() <= r && (z - c).abs() <= r {
            crate::frustum::Class::Inside
        } else {
            crate::frustum::Class::Outside
        }
    }

    /// The two-thread cull's plans (CLIENT-PERF-6 A: read-only plans of two halves, then the writes) give the flags of the cull of every column.
    #[test]
    fn planned_halves_leave_the_flags_of_the_whole_cull() {
        let cols: Vec<(i32, i32)> = (0..7).flat_map(|x| (0..7).map(move |z| (x, z))).collect();
        let mut full = MeshQueue::new(8);
        let mut part = MeshQueue::new(8);
        let mut rng = Lcg(11);
        let (mut c, mut r) = (3, 2);
        for frame in 0..400 {
            match rng.next(8) {
                0 => c = rng.next(7) as i32,
                1 => r = 1 + rng.next(5) as i32,
                2..=4 => {
                    let k = (rng.next(7) as i32, rng.next(16) as i32, rng.next(7) as i32);
                    let empty = rng.next(3) == 0;
                    full.compiled(k, empty);
                    part.compiled(k, empty);
                }
                5 => {
                    let k = (rng.next(7) as i32, rng.next(16) as i32, rng.next(7) as i32);
                    full.recycle_section(k, true);
                    part.recycle_section(k, true);
                }
                _ => {}
            }
            full.cull_classified(cols.iter().copied(), |x, z, _, _| class(c, r, x, z), |k| sees(c, r, k));
            // (two halves, as the frame's two threads plan them, then the writes)
            let view = part.cull_view();
            let (a, b) = cols.split_at(cols.len() / 2);
            let (mut pa, mut pb) = (Vec::new(), Vec::new());
            let vis_in = |k| sees(c, r, k);
            view.plan(a, |x, z, _, _| class(c, r, x, z), &vis_in, &mut pa);
            view.plan(b, |x, z, _, _| class(c, r, x, z), &vis_in, &mut pb);
            part.apply_cull_plans(pa.into_iter().chain(pb));
            part.end_cull();
            assert_eq!(flags(&full, &cols), flags(&part, &cols), "frame {frame}: camera {c}, reach {r}");
            assert_eq!(full.visible_epoch(), part.visible_epoch());
        }
    }
}
