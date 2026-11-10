//! Blending the profiles at biome borders (section 2 of the plan): a profile's weight is its share of a 5 x 5 grid of 4-block cells around the camera,
//! at most [`MAX_PROFILES`] profiles count (the rest fold into "none"), and the weight that is in use moves towards that target by at most a
//! twentieth per tick, so a border takes a second to cross (the `depth_fog::ease_step` idea).

use super::sim::AtmosWorld;
use super::AtmosSet;

/// The grid is `GRID` x `GRID` cells.
pub const GRID: i32 = 5;
/// A cell is `CELL` blocks wide.
pub const CELL: i32 = 4;
/// Ticks a weight takes to go from 0 to 1.
pub const EASE_TICKS: f32 = 20.0;
/// The most profiles in a target.
pub const MAX_PROFILES: usize = 2;

/// (profile index, weight 0..1), sorted by profile index.
pub type Weights = Vec<(usize, f32)>;

/// Where the weights are heading: the shares of the profiles (at most two) and of "no profile"; they sum to 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Targets {
    pub profiles: Weights,
    pub none: f32,
}

impl Targets {
    pub fn total(&self) -> f32 {
        self.profiles.iter().map(|p| p.1).sum::<f32>() + self.none
    }
}

/// The target weights at the camera: sample the grid of cells (centred on the camera's block, at the camera's y), count the profile of each cell's
/// biome, keep the two biggest (ties: the lower profile index) and fold the others into `none`. A cell whose chunk is not loaded counts as `none`.
pub fn target_weights(set: &AtmosSet, world: &dyn AtmosWorld, cam: [f64; 3]) -> Targets {
    let total = (GRID * GRID) as f32;
    if set.is_empty() {
        return Targets { profiles: Vec::new(), none: 1.0 };
    }
    let (cx, cy, cz) = (cam[0].floor() as i32, cam[1].floor() as i32, cam[2].floor() as i32);
    let mut counts: Vec<(usize, u32)> = Vec::new();
    for gx in 0..GRID {
        for gz in 0..GRID {
            let (x, z) = (cx + (gx - GRID / 2) * CELL, cz + (gz - GRID / 2) * CELL);
            if world.cell(x, cy, z).is_none() {
                continue;
            }
            if let Some(p) = set.profile_for_biome(world.biome(x, cy, z)) {
                match counts.iter_mut().find(|c| c.0 == p) {
                    Some(c) => c.1 += 1,
                    None => counts.push((p, 1)),
                }
            }
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    counts.truncate(MAX_PROFILES);
    counts.sort_by_key(|c| c.0);
    let profiles: Weights = counts.iter().map(|&(p, n)| (p, n as f32 / total)).collect();
    let used: u32 = counts.iter().map(|c| c.1).sum();
    Targets { profiles, none: (GRID * GRID) as f32 / total - used as f32 / total }
}

/// The weights in use: they follow the targets over a second. A transition can hold a third profile for that second (the one that is leaving).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlendState {
    weights: Weights,
}

impl BlendState {
    pub fn weights(&self) -> &[(usize, f32)] {
        &self.weights
    }

    /// Jump to the targets (the first tick, a dimension change, a teleport).
    pub fn snap(&mut self, t: &Targets) {
        self.weights = t.profiles.clone();
    }

    /// One 20 Hz step towards the targets.
    pub fn step(&mut self, t: &Targets) {
        let delta = 1.0 / EASE_TICKS;
        let want = |p: usize| t.profiles.iter().find(|x| x.0 == p).map_or(0.0, |x| x.1);
        for w in &mut self.weights {
            let target = want(w.0);
            w.1 = if (target - w.1).abs() <= delta { target } else { w.1 + delta.copysign(target - w.1) };
        }
        for &(p, target) in &t.profiles {
            if !self.weights.iter().any(|w| w.0 == p) {
                self.weights.push((p, target.min(delta)));
            }
        }
        self.weights.retain(|w| w.1 > 1e-6);
        self.weights.sort_by_key(|w| w.0);
    }
}

#[cfg(test)]
mod tests {
    use super::super::def::{EmitterDef, ProfileDef};
    use super::super::sim::Cell;
    use super::super::test_set;
    use super::*;

    /// Biome id by x: `edges` are (first x, biome id) in order.
    struct Strip {
        edges: Vec<(i32, u32)>,
        loaded_from: i32,
    }

    impl AtmosWorld for Strip {
        fn cell(&self, x: i32, _y: i32, _z: i32) -> Option<Cell> {
            (x >= self.loaded_from).then_some(Cell::Air)
        }
        fn biome(&self, x: i32, _y: i32, _z: i32) -> u32 {
            self.edges.iter().rev().find(|e| x >= e.0).map_or(0, |e| e.1)
        }
        fn light(&self, _x: i32, _y: i32, _z: i32) -> (u8, u8) {
            (15, 0)
        }
        fn height(&self, _x: i32, _z: i32) -> Option<i32> {
            Some(64)
        }
        fn cold(&self, _x: i32, _y: i32, _z: i32) -> bool {
            false
        }
    }

    /// Two profiles: biome 1 -> profile 0, biome 2 -> profile 1 (and biome 3 -> profile 2 where wanted).
    fn two() -> AtmosSet {
        let mut set = test_set(ProfileDef { biomes: vec!["a".into()], emitters: vec!["e".into()], ..ProfileDef::default() }, vec![("e", EmitterDef::default())], &[1]);
        let mut b = set.profiles[0].clone();
        b.biome_ids = vec![2];
        let mut c = set.profiles[0].clone();
        c.biome_ids = vec![3];
        set.profiles.push(b);
        set.profiles.push(c);
        set.resolve_ids_for_test();
        set
    }

    #[test]
    fn weights_sum_to_one_everywhere() {
        let set = two();
        for edge in -40..40 {
            let w = Strip { edges: vec![(-1000, 1), (edge, 2), (edge + 7, 3)], loaded_from: -1000 };
            for cam_x in [-20.0, -5.5, 0.0, 3.0, 9.9, 31.0] {
                let t = target_weights(&set, &w, [cam_x, 70.0, 0.0]);
                assert!((t.total() - 1.0).abs() < 1e-6, "{t:?}");
                assert!(t.profiles.len() <= MAX_PROFILES);
                assert!(t.profiles.iter().all(|p| p.1 > 0.0 && p.1 <= 1.0) && t.none >= 0.0);
            }
        }
    }

    #[test]
    fn border_shares() {
        let set = two();
        // inside biome 1: everything is profile 0
        let w = Strip { edges: vec![(-1000, 1), (500, 2)], loaded_from: -1000 };
        assert_eq!(target_weights(&set, &w, [0.0, 70.0, 0.0]), Targets { profiles: vec![(0, 1.0)], none: 0.0 });
        // the border at x 2 (cells at -8,-4,0,4,8): x < 2 are biome 1 (three columns), the rest biome 2 (two): 15 / 10 of 25 cells
        let w = Strip { edges: vec![(-1000, 1), (2, 2)], loaded_from: -1000 };
        let t = target_weights(&set, &w, [0.0, 70.0, 0.0]);
        assert_eq!(t.profiles, vec![(0, 0.6), (1, 0.4)]);
        assert_eq!(t.none, 0.0);
        // a biome with no profile counts as none
        let w = Strip { edges: vec![(-1000, 1), (2, 9)], loaded_from: -1000 };
        let t = target_weights(&set, &w, [0.0, 70.0, 0.0]);
        assert_eq!(t.profiles, vec![(0, 0.6)]);
        assert!((t.none - 0.4).abs() < 1e-6);
        // unloaded columns count as none too
        let w = Strip { edges: vec![(-1000, 1)], loaded_from: 0 };
        let t = target_weights(&set, &w, [0.0, 70.0, 0.0]);
        assert!((t.profiles[0].1 - 0.6).abs() < 1e-6 && (t.none - 0.4).abs() < 1e-6);
    }

    #[test]
    fn at_most_two_profiles_the_biggest_win() {
        let set = two();
        // columns of cells at -8,-4,0,4,8 with biomes 1,2,2,3,3 would be 1 / 2 / 2; the camera sits so that profile 1 has 2 columns, 2 has 2, 0 has 1
        let w = Strip { edges: vec![(-1000, 1), (-6, 2), (2, 3)], loaded_from: -1000 };
        let t = target_weights(&set, &w, [0.0, 70.0, 0.0]);
        assert_eq!(t.profiles.len(), 2);
        // profile 0 (one column, 5 cells) is the smallest and is folded into none; the tie of profile 1 and 2 keeps both
        assert_eq!(t.profiles, vec![(1, 0.4), (2, 0.4)]);
        assert!((t.none - 0.2).abs() < 1e-6);
        assert!((t.total() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn empty_set_has_no_weights() {
        let w = Strip { edges: vec![(-1000, 1)], loaded_from: -1000 };
        let t = target_weights(&AtmosSet::default(), &w, [0.0, 70.0, 0.0]);
        assert_eq!(t, Targets { profiles: vec![], none: 1.0 });
    }

    #[test]
    fn ease_takes_a_second_and_never_jumps() {
        let set = two();
        let in_a = Strip { edges: vec![(-1000, 1)], loaded_from: -1000 };
        let in_b = Strip { edges: vec![(-1000, 2)], loaded_from: -1000 };
        let ta = target_weights(&set, &in_a, [0.0, 70.0, 0.0]);
        let tb = target_weights(&set, &in_b, [0.0, 70.0, 0.0]);
        let mut s = BlendState::default();
        s.snap(&ta);
        assert_eq!(s.weights(), &[(0, 1.0)]);
        let mut last = s.clone();
        for tick in 1..=20 {
            s.step(&tb);
            for w in s.weights() {
                let before = last.weights().iter().find(|x| x.0 == w.0).map_or(0.0, |x| x.1);
                assert!((w.1 - before).abs() <= 0.05 + 1e-6, "tick {tick}: {w:?} jumped from {before}");
            }
            let sum: f32 = s.weights().iter().map(|w| w.1).sum();
            assert!((sum - 1.0).abs() < 1e-4, "crossfade keeps the total at 1: {sum}");
            last = s.clone();
        }
        assert_eq!(s.weights().len(), 1);
        assert_eq!(s.weights()[0].0, 1);
        assert!((s.weights()[0].1 - 1.0).abs() < 1e-5);
        // to no profile at all: fades out and is dropped
        let none = Targets { profiles: vec![], none: 1.0 };
        for _ in 0..21 {
            s.step(&none);
        }
        assert!(s.weights().is_empty());
    }
}
