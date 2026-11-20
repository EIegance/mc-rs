//! GPU-TWIN-SKIP (not vanilla, lossless; `MC_CP3_OFF=twinskip` draws the whole twin as before): how much of the translucent sort's depth-only twin a
//! frame needs.
//!
//! With `translucent_sort` on, the water layer is drawn twice (`Game::render_world`): the colour pass far to near without depth writes, then the same
//! sections again with the colour mask off, only to put the water's depth into the buffer. Nothing in the frame reads that depth except the draws that
//! come after it and test depth (`docs/decisions/pending/gpu-twin-skip.md`):
//!
//! - the block outline when the camera is not under water (`draw_outline`, depth test on, no depth writes),
//! - the mining cracks (`render_mining_progress`),
//! - the rain and snow streaks (`weather::render_snow_and_rain`, a box round the player),
//! - the clouds when the camera is at y 128 or above (drawn after the weather),
//! - the light level overlay and the F3 + G chunk borders (opt-in, unbounded here: the whole twin),
//! - TAAU, whose motion vectors read the depth of every pixel (the whole twin).
//!
//! The hand clears the depth first; the GUI clears it; the opaque pass' occlusion culling reads its own pass' depth; the next frame starts cleared.
//!
//! A later draw's fragment can only be hidden by water *nearer* than it: water on the segment from the eye to that fragment. So the twin needs only the
//! sections that meet the box round the eye and that draw's geometry; every other section's depth is never compared with anything. Each consumer gives
//! such a box ([`plan`]); the twin draws the sections that touch one ([`section_needed`]), in the colour pass' order, or nothing at all.

/// Frames with a sorted water layer drawn, of them those whose twin was cut down to boxes, and those whose twin was left out (`MC_GFX_DIFF=twinskip`'s
/// counts).
pub static ASKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static CUT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static SKIPPED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A box in world coordinates: `[x0, y0, z0, x1, y1, z1]`, the low corner then the high one.
pub type Aabb = [f64; 6];

/// Blocks every consumer's box is grown by: geometry that sticks out of its block (a crack's model, a wide line of the outline a pixel off its edge,
/// a translucent quad past its section's bounds) stays inside.
pub const MARGIN: f64 = 1.0;

/// Blocks the eye's box is grown by round the camera (and its third person offset): the near plane's 0.1 in front of the eye, the view bobbing, the
/// nausea wobble, the bed's lift.
pub const EYE_SLACK: f64 = 1.0;

/// How much of the depth-only twin a frame draws.
#[derive(Clone, Debug, PartialEq)]
pub enum TwinNeed {
    /// Nothing after the water tests depth: no twin.
    Skip,
    /// Only the sections that touch one of these boxes.
    Boxes(Vec<Aabb>),
    /// The whole twin (the old pass).
    Full,
}

/// What the frame draws after the translucent layer that tests depth.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Consumers {
    /// A consumer that reads every pixel's depth or is not bounded here (TAAU, the light overlay, the chunk borders), or the A/B switch: the whole twin.
    pub everywhere: bool,
    /// The outline's box (`selection_box_at`, world coordinates) when it is drawn after the water (camera not under water).
    pub outline: Option<Aabb>,
    /// The blocks whose crack is drawn.
    pub cracks: Vec<(i32, i32, i32)>,
    /// The rain and snow: the weather's `pos` (the player's, not interpolated) and the column radius, when the streaks' alpha is above 0.
    pub rain: Option<((f64, f64, f64), i32)>,
    /// The clouds drawn after the water (camera at y 128 or above): their height (`gfx_options::cloud_height`).
    pub clouds: Option<f64>,
}

fn grow(b: Aabb, by: f64) -> Aabb {
    [b[0] - by, b[1] - by, b[2] - by, b[3] + by, b[4] + by, b[5] + by]
}

fn union(a: Aabb, b: Aabb) -> Aabb {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2]), a[3].max(b[3]), a[4].max(b[4]), a[5].max(b[5])]
}

/// The box of the rain and snow streaks of `weather::render_snow_and_rain`: columns `floor(pos) +- radius` (a quad spans its column, turned about
/// its middle), from `floor(pos.y) - radius` to `floor(pos.y) + radius` (a column whose precipitation height is above that draws nothing).
pub fn rain_box(pos: (f64, f64, f64), radius: i32) -> Aabb {
    let (x, y, z) = (pos.0.floor(), pos.1.floor(), pos.2.floor());
    let r = f64::from(radius);
    [x - r - 1.0, y - r - 1.0, z - r - 1.0, x + r + 2.0, y + r + 1.0, z + r + 2.0]
}

/// The twin a frame needs: `cam` is the camera the terrain is drawn at, `eye_offset` where the eye is from it (`Game::camera_offset`: the third
/// person or orbit view; zero in first person).
pub fn plan(cam: (f64, f64, f64), eye_offset: (f64, f64, f64), c: &Consumers) -> TwinNeed {
    if c.everywhere {
        return TwinNeed::Full;
    }
    let at = [cam.0, cam.1, cam.2, cam.0, cam.1, cam.2];
    let off = (cam.0 + eye_offset.0, cam.1 + eye_offset.1, cam.2 + eye_offset.2);
    let eye = grow(union(at, [off.0, off.1, off.2, off.0, off.1, off.2]), EYE_SLACK);
    if eye.iter().any(|v| !v.is_finite()) {
        return TwinNeed::Full;
    }
    let mut boxes = Vec::new();
    let mut add = |b: Aabb| boxes.push(grow(union(eye, b), MARGIN));
    if let Some(b) = c.outline {
        add(b);
    }
    for &(x, y, z) in &c.cracks {
        let (x, y, z) = (f64::from(x), f64::from(y), f64::from(z));
        add([x, y, z, x + 1.0, y + 1.0, z + 1.0]);
    }
    if let Some((pos, radius)) = c.rain {
        add(rain_box(pos, radius));
    }
    if let Some(h) = c.clouds {
        // (the clouds lie at `h + 0.33` and above, fancy ones 4 blocks thick, over the whole world: from the eye or the clouds' bottom, upward)
        add([f64::NEG_INFINITY, h, f64::NEG_INFINITY, f64::INFINITY, f64::INFINITY, f64::INFINITY]);
    }
    if boxes.is_empty() {
        TwinNeed::Skip
    } else {
        TwinNeed::Boxes(boxes)
    }
}

/// Whether the section at `origin` (its low corner, 16 blocks a side) touches one of `boxes`.
pub fn section_needed(boxes: &[Aabb], origin: (i32, i32, i32)) -> bool {
    let (x, y, z) = (f64::from(origin.0), f64::from(origin.1), f64::from(origin.2));
    boxes.iter().any(|b| x <= b[3] && x + 16.0 >= b[0] && y <= b[4] && y + 16.0 >= b[1] && z <= b[5] && z + 16.0 >= b[2])
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAM: (f64, f64, f64) = (8.5, 70.0, 8.5);

    #[test]
    fn nothing_after_the_water_skips_the_twin() {
        assert_eq!(plan(CAM, (0.0, 0.0, 0.0), &Consumers::default()), TwinNeed::Skip);
    }

    #[test]
    fn an_unbounded_consumer_wants_the_whole_twin() {
        let c = Consumers { everywhere: true, outline: Some([9.0, 69.0, 9.0, 10.0, 70.0, 10.0]), ..Default::default() };
        assert_eq!(plan(CAM, (0.0, 0.0, 0.0), &c), TwinNeed::Full);
    }

    #[test]
    fn a_camera_that_is_not_a_number_wants_the_whole_twin() {
        let c = Consumers { outline: Some([9.0, 69.0, 9.0, 10.0, 70.0, 10.0]), ..Default::default() };
        assert_eq!(plan((f64::NAN, 70.0, 8.5), (0.0, 0.0, 0.0), &c), TwinNeed::Full);
    }

    #[test]
    fn the_outline_box_spans_the_eye_and_the_block_grown_by_the_margins() {
        let c = Consumers { outline: Some([10.0, 64.0, 12.0, 11.0, 65.0, 13.0]), ..Default::default() };
        let TwinNeed::Boxes(b) = plan(CAM, (0.0, 0.0, 0.0), &c) else { panic!("boxes") };
        // (the eye's box 7.5..9.5 / 69..71 / 7.5..9.5 joined with the block's, then grown)
        let g = EYE_SLACK + MARGIN;
        assert_eq!(b, vec![[8.5 - g, 64.0 - MARGIN, 8.5 - g, 11.0 + MARGIN, 70.0 + g, 13.0 + MARGIN]]);
    }

    #[test]
    fn a_third_person_eye_widens_the_box_to_where_the_eye_is() {
        let c = Consumers { outline: Some([10.0, 64.0, 12.0, 11.0, 65.0, 13.0]), ..Default::default() };
        let TwinNeed::Boxes(b) = plan(CAM, (0.0, 2.0, -4.0), &c) else { panic!("boxes") };
        let g = EYE_SLACK + MARGIN;
        assert_eq!(b, vec![[8.5 - g, 64.0 - MARGIN, 4.5 - g, 11.0 + MARGIN, 72.0 + g, 13.0 + MARGIN]]);
    }

    #[test]
    fn each_crack_and_the_rain_add_a_box() {
        let c = Consumers { cracks: vec![(20, 60, 20), (-3, 70, 5)], rain: Some(((8.7, 70.2, 8.1), 10)), ..Default::default() };
        let TwinNeed::Boxes(b) = plan(CAM, (0.0, 0.0, 0.0), &c) else { panic!("boxes") };
        assert_eq!(b.len(), 3);
        let g = EYE_SLACK + MARGIN;
        assert_eq!(b[0], [8.5 - g, 60.0 - MARGIN, 8.5 - g, 21.0 + MARGIN, 70.0 + g, 21.0 + MARGIN]);
        assert_eq!(b[1], [-3.0 - MARGIN, 70.0 - g, 5.0 - MARGIN, 8.5 + g, 71.0 + MARGIN, 8.5 + g]);
        assert_eq!(b[2], grow(rain_box((8.7, 70.2, 8.1), 10), MARGIN));
    }

    #[test]
    fn the_rain_box_holds_every_streak_vertex() {
        // `render_snow_and_rain`: x in `xf +- var23 + 0.5` with |var23| <= 0.5, xf in floor(pos.x) +- r; y from max(floor(y) - r, precip) to floor(y) + r
        let (pos, r) = ((-12.3, 80.9, 33.6), 10);
        let b = rain_box(pos, r);
        let (bx, by, bz) = (pos.0.floor() as i32, pos.1.floor() as i32, pos.2.floor() as i32);
        for xf in bx - r..=bx + r {
            for half in [-0.5, 0.5] {
                let x = f64::from(xf) + half + 0.5;
                assert!(x >= b[0] && x <= b[3], "x {x}");
            }
        }
        for zf in bz - r..=bz + r {
            for half in [-0.5, 0.5] {
                let z = f64::from(zf) + half + 0.5;
                assert!(z >= b[2] && z <= b[5], "z {z}");
            }
        }
        for y in [by - r, by + r] {
            assert!(f64::from(y) >= b[1] && f64::from(y) <= b[4], "y {y}");
        }
    }

    #[test]
    fn clouds_take_everything_from_the_lower_of_eye_and_clouds_upward() {
        let cam = (0.5, 140.0, 0.5);
        let c = Consumers { clouds: Some(128.0), ..Default::default() };
        let TwinNeed::Boxes(b) = plan(cam, (0.0, 0.0, 0.0), &c) else { panic!("boxes") };
        assert_eq!(b[0][1], 128.0 - MARGIN);
        assert!(b[0][0].is_infinite() && b[0][3].is_infinite() && b[0][4].is_infinite());
        // the sections of y 112 (top at 128) and up; a lake at y 64 is behind the clouds from above
        assert!(section_needed(&b, (5000, 112, -9000)));
        assert!(section_needed(&b, (0, 128, 0)));
        assert!(!section_needed(&b, (0, 96, 0)));
        assert!(!section_needed(&b, (0, 48, 0)));
        // clouds set higher than the camera: from the eye up
        let c = Consumers { clouds: Some(192.0), ..Default::default() };
        let TwinNeed::Boxes(b) = plan(cam, (0.0, 0.0, 0.0), &c) else { panic!("boxes") };
        assert_eq!(b[0][1], 140.0 - EYE_SLACK - MARGIN);
    }

    #[test]
    fn a_section_touches_a_box_on_its_faces_and_not_past_them() {
        let b = [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
        assert!(section_needed(&b, (0, 0, 0)));
        assert!(section_needed(&b, (-16, -16, -16)), "the far corner of the section at -16 is 0");
        assert!(section_needed(&b, (-16, 0, 0)));
        assert!(!section_needed(&b, (16, 0, 0)), "16 is past 1");
        assert!(!section_needed(&b, (-32, 0, 0)));
        assert!(!section_needed(&b, (0, 16, 0)));
        assert!(!section_needed(&b, (0, 0, -32)));
        assert!(!section_needed(&[], (0, 0, 0)));
    }

    /// The claim the skip rests on: water that hides a later fragment lies on the segment from the eye to it, inside the box of eye and consumer.
    #[test]
    fn every_point_between_the_eye_and_the_consumer_is_in_a_needed_section() {
        let cam = (3.2, 66.6, -7.9);
        let outline = [5.0, 62.0, -12.0, 6.0, 63.5, -11.0];
        let c = Consumers { outline: Some(outline), ..Default::default() };
        let TwinNeed::Boxes(b) = plan(cam, (0.0, 0.0, 0.0), &c) else { panic!("boxes") };
        let mut seed = 7u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        for _ in 0..2000 {
            let p = (outline[0] + next() * (outline[3] - outline[0]), outline[1] + next() * (outline[4] - outline[1]), outline[2] + next() * (outline[5] - outline[2]));
            let t = next();
            let q = (cam.0 + (p.0 - cam.0) * t, cam.1 + (p.1 - cam.1) * t, cam.2 + (p.2 - cam.2) * t);
            let s = ((q.0.floor() as i32) & !15, (q.1.floor() as i32) & !15, (q.2.floor() as i32) & !15);
            assert!(section_needed(&b, s), "{q:?} in section {s:?}");
        }
    }
}
