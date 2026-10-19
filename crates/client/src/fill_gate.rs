//! The fill gate: lets the performance layer fill in new chunks in vanilla's order (PERF.md section 15, slice C2).
//!
//! Vanilla meshes at most a few sections a frame, so while chunks arrive (the server sends five a tick, in a square spiral)
//! a backlog of dirty sections builds up, and `compileChunks` takes from it by `DirtyChunkSorter`: visible before invisible,
//! then the nearest. The picture that grows is a disc round the camera, looking-direction first. The layer meshes faster
//! than the chunks arrive, so there is no backlog: each section is picked as it comes, and the picture follows the
//! spiral, one strip of the ring at a time.
//!
//! The gate restores the choice the backlog gave: a section that has never been compiled is *held* until every chunk
//! column that would sort before it has arrived, or the arrivals have stopped, or it has been held for [`MAX_HOLD`].
//! Which section is picked among the released ones stays `DirtyChunkSorter`'s. The gate delays sections, never reorders
//! them, never drops one: every section is compiled in the end from the world as it is then, so the picture once filled
//! is the one without the gate.
//!
//! Which columns will still arrive is a guess: the window round the camera's chunk with the radius the server has been
//! seen to send (`confirmed`), or one more than the farthest loaded column while that grows.

// (only the performance layer uses the gate)
#![cfg_attr(not(feature = "perf-layer"), allow(dead_code))]

use std::time::Duration;

/// A held section is released after this long whatever the gate says (a column that never comes, a slow server). The window of a
/// fill takes seconds (a 12-chunk one 3-4 s at five chunks a tick) and a section waits for the columns nearer than it, so this
/// is not short: a corner of the window waits for the rest of the window.
pub const MAX_HOLD: Duration = Duration::from_millis(3000);
/// A section may be this much farther (a factor on the distance) than the nearest column still to come. Exactly 1 makes the fill a
/// perfect disc but holds the corners of the window back for the whole fill and releases them in one burst (a simulated 21 x 21
/// window: 1684 sections in a frame); 1.15 keeps the rank correlation with the distance at 0.985 and cuts the burst to 1067.
pub const SLACK: f64 = 1.15;
/// No new section was marked for this long: the arrivals have stopped, everything held is released.
pub const FLOW_GAP: Duration = Duration::from_millis(250);

/// What the unloaded part of the window allows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// Arrivals are going on; without them nothing is held.
    pub flow: bool,
    /// The horizontal distance (blocks, centre to centre) of the nearest missing column the frustum sees.
    pub g_vis: f64,
    /// The same for every missing column.
    pub g_all: f64,
    /// How much farther than the nearest missing column a section may be and still go (1 = no farther).
    pub slack: f64,
}

impl Limits {
    /// Whether a section at `dist` blocks (3D, centre to centre) from the camera, `visible` or not, may be compiled now: no
    /// column still to come has a section that `DirtyChunkSorter` would put before it. A missing column's nearest section is
    /// at least its horizontal distance away.
    pub fn releases(&self, dist: f64, visible: bool) -> bool {
        if !self.flow {
            return true;
        }
        if visible {
            dist <= self.g_vis * self.slack
        } else {
            self.g_vis.is_infinite() && dist <= self.g_all * self.slack
        }
    }
}

/// What a scan of the window found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scan {
    pub limits: Limits,
    /// The largest Chebyshev distance (chunks) of a loaded column from the camera's chunk, within the window.
    pub extent: i32,
}

type Missing = Vec<(i32, f64, i32, i32)>;
type Candidates = Vec<(f64, i32, i32)>;

thread_local! {
    /// The lists `scan` fills, kept between calls.
    static SCRATCH: std::cell::RefCell<(Missing, Candidates)> = const { std::cell::RefCell::new((Vec::new(), Vec::new())) };
}

/// Scans the square of `radius` chunks round the camera's chunk. `confirmed`: the radius the server was last seen to send
/// (0 = never). `loaded(x, z)`: the column has arrived. `visible(x, z)`: the frustum sees the column's box.
pub fn scan(cam: (f64, f64, f64), radius: i32, confirmed: i32, flow: bool, loaded: impl Fn(i32, i32) -> bool, visible: impl Fn(i32, i32) -> bool) -> Scan {
    let (cx, cz) = ((cam.0 / 16.0).floor() as i32, (cam.2 / 16.0).floor() as i32);
    let mut extent = 0;
    // (Chebyshev distance, squared horizontal distance in blocks, x, z) of the columns that are not there (the two lists are kept from
    // frame to frame: slice VK-A)
    let (mut missing, mut cand) = SCRATCH.with(|c| std::mem::take(&mut *c.borrow_mut()));
    missing.clear();
    for z in cz - radius..=cz + radius {
        for x in cx - radius..=cx + radius {
            let cheb = (x - cx).abs().max((z - cz).abs());
            if loaded(x, z) {
                extent = extent.max(cheb);
            } else {
                let (dx, dz) = (x as f64 * 16.0 + 8.0 - cam.0, z as f64 * 16.0 + 8.0 - cam.2);
                missing.push((cheb, dx * dx + dz * dz, x, z));
            }
        }
    }
    // the window to come: what the server sends, or one ring more than has come while that is still growing
    let expect = if extent > confirmed { extent + 1 } else { confirmed }.min(radius);
    cand.clear();
    cand.extend(missing.iter().filter(|m| m.0 <= expect).map(|m| (m.1, m.2, m.3)));
    cand.sort_by(|a, b| a.0.total_cmp(&b.0));
    let g_all = cand.first().map_or(f64::INFINITY, |c| c.0.sqrt());
    let g_vis = cand.iter().find(|c| visible(c.1, c.2)).map_or(f64::INFINITY, |c| c.0.sqrt());
    SCRATCH.with(|c| *c.borrow_mut() = (missing, cand));
    Scan { limits: Limits { flow, g_vis, g_all, slack: 1.0 }, extent }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn everywhere(_: i32, _: i32) -> bool {
        true
    }

    #[test]
    fn without_flow_everything_goes() {
        let cam = (8.0, 80.0, 8.0);
        let s = scan(cam, 5, 5, false, |x, z| x == 0 && z == 0, everywhere);
        assert!(s.limits.releases(1e9, false));
        assert!(Limits { flow: false, g_vis: 0.0, g_all: 0.0, slack: 1.0 }.releases(1e9, true));
    }

    #[test]
    fn a_section_waits_for_the_nearer_columns_still_to_come() {
        let cam = (8.0, 80.0, 8.0); // the middle of chunk (0, 0)
        // the ring of radius 1 has come except (1, 0); the window is known to have radius 3
        let have: HashSet<(i32, i32)> = (-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z))).filter(|&c| c != (1, 0)).collect();
        let s = scan(cam, 3, 3, true, |x, z| have.contains(&(x, z)), everywhere);
        assert_eq!(s.extent, 1);
        assert_eq!(s.limits.g_all, 16.0, "(1, 0) is one column away");
        assert!(s.limits.releases(16.0, true), "a tie goes");
        assert!(!s.limits.releases(16.5, true));
        // now (1, 0) is there: the nearest missing ones are the ring of radius 2 (32 blocks along an axis)
        let have: HashSet<(i32, i32)> = (-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z))).collect();
        let s = scan(cam, 3, 3, true, |x, z| have.contains(&(x, z)), everywhere);
        assert_eq!(s.limits.g_all, 32.0);
        assert!(s.limits.releases(31.0, true) && !s.limits.releases(33.0, true));
    }

    #[test]
    fn what_the_camera_does_not_see_does_not_hold_what_it_sees() {
        let cam = (8.0, 80.0, 8.0);
        let have: HashSet<(i32, i32)> = [(0, 0)].into_iter().collect();
        // the camera looks to +z: only columns with z > 0 are seen
        let s = scan(cam, 3, 3, true, |x, z| have.contains(&(x, z)), |_, z| z > 0);
        assert_eq!(s.limits.g_all, 16.0, "(1, 0) and the others of the ring are missing");
        assert_eq!(s.limits.g_vis, 16.0, "(0, 1) is seen");
        // (0, 1) arrived: the nearest seen one is now (-1, 1) or (1, 1): sqrt(2) columns away
        let have: HashSet<(i32, i32)> = [(0, 0), (0, 1)].into_iter().collect();
        let s = scan(cam, 3, 3, true, |x, z| have.contains(&(x, z)), |_, z| z > 0);
        assert!((s.limits.g_vis - 16.0 * 2f64.sqrt()).abs() < 1e-9);
        // an invisible section waits for every visible column still to come
        assert!(!s.limits.releases(10.0, false));
        // when nothing visible is missing it goes by the distance of the invisible ones
        let all_seen_there: HashSet<(i32, i32)> = (-3..=3).flat_map(|x| (-3..=3).filter(move |&z| z > 0 || (x, z) == (0, 0)).map(move |z| (x, z))).collect();
        let s = scan(cam, 3, 3, true, |x, z| all_seen_there.contains(&(x, z)), |_, z| z > 0);
        assert!(s.limits.g_vis.is_infinite());
        assert!(s.limits.releases(10.0, false) && !s.limits.releases(20.0, false));
        assert!(s.limits.releases(1e6, true));
    }

    #[test]
    fn the_window_grows_with_what_has_come_until_it_is_confirmed() {
        let cam = (8.0, 80.0, 8.0);
        // nothing confirmed yet, columns up to radius 2 are there: radius 3 is expected (the server may send more)
        let have: HashSet<(i32, i32)> = (-2..=2).flat_map(|x| (-2..=2).map(move |z| (x, z))).collect();
        let s = scan(cam, 8, 0, true, |x, z| have.contains(&(x, z)), everywhere);
        assert_eq!(s.extent, 2);
        assert_eq!(s.limits.g_all, 48.0);
        // confirmed 2: the window is full, nothing is to come
        let s = scan(cam, 8, 2, true, |x, z| have.contains(&(x, z)), everywhere);
        assert!(s.limits.g_all.is_infinite());
        assert!(s.limits.releases(1e6, true));
        // a confirmed radius larger than anything loaded (a fresh teleport): all of it is to come
        let one: HashSet<(i32, i32)> = [(0, 0)].into_iter().collect();
        let s = scan(cam, 8, 5, true, |x, z| one.contains(&(x, z)), everywhere);
        assert_eq!(s.limits.g_all, 16.0);
        // the render window caps the guess
        let s = scan(cam, 2, 5, true, |x, z| one.contains(&(x, z)), everywhere);
        assert_eq!(s.limits.g_all, 16.0);
        let full: HashSet<(i32, i32)> = (-2..=2).flat_map(|x| (-2..=2).map(move |z| (x, z))).collect();
        let s = scan(cam, 2, 5, true, |x, z| full.contains(&(x, z)), everywhere);
        assert!(s.limits.g_all.is_infinite());
    }
}
