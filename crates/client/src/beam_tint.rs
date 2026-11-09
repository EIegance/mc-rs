//! BEACON-LOOK: the colour of a beacon's beam (`bp_beacon_tint`, Backports > New Blocks, live; the stained glass family) and the beam's
//! animation phase.
//!
//! **Tint.** As in modern Minecraft (`BeaconBlockEntity.tick` / `BeaconRenderer.renderBeam`): walking up from the beacon, each stained glass
//! block or pane starts a new beam segment of its colour; the first glass gives its own colour, each further one the average of its colour and
//! the colour of the segment below. A glass of the colour the beam already has only lengthens that segment. Everything else (air, opaque
//! blocks too) leaves the beam as it is: the beam's length is vanilla's, a tint never cuts it. The beam is white (1.6.4's) without glass.
//!
//! **Phase.** `BeaconRenderer.render` turns and scrolls the beam with `world.getTime() + tickDelta` held in an `f32`, which has no room for
//! the partial tick once the world is old (at 33 million ticks, 19 days of world time, an `f32` steps by 4 ticks, so the beam moves five
//! times a second). [`phase`] is the vanilla arithmetic below [`F32_LIMIT`] ticks and the same formulas in `f64` above it.

/// The colour of a dye in beams, bodies and all (`DyeColor.getTextureDiffuseColor`), in the order of the wool metadata (0 white .. 15 black).
const DYE_RGB: [[u8; 3]; 16] = [
    [249, 255, 254], // white
    [249, 128, 29],  // orange
    [199, 78, 189],  // magenta
    [58, 179, 218],  // light blue
    [254, 216, 61],  // yellow
    [128, 199, 31],  // lime
    [243, 139, 170], // pink
    [71, 79, 82],    // gray
    [157, 157, 151], // light gray
    [22, 156, 156],  // cyan
    [137, 50, 184],  // purple
    [60, 68, 170],   // blue
    [131, 84, 50],   // brown
    [94, 124, 22],   // green
    [176, 46, 38],   // red
    [29, 29, 33],    // black
];

/// A beam colour as bytes (what `Color4ub` takes). The beacon's own white is `[255, 255, 255]`, so a beam without glass is vanilla's.
pub type Rgb = [u8; 3];

/// The beam's colour with no glass in the way.
pub const WHITE: Rgb = [255, 255, 255];

/// One stretch of beam: it starts `from` blocks above the beacon block's base and runs up to the next segment's start (the last one to the
/// beam's end).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub from: i32,
    pub rgb: Rgb,
}

/// The colour of a stained glass block or pane of metadata `meta`, None for any other block.
pub fn glass_colour(id: i32, meta: i32) -> Option<Rgb> {
    let glass = mc_backports::ids::STAINED_GLASS as i32;
    let pane = mc_backports::ids::STAINED_GLASS_PANE as i32;
    (id == glass || id == pane).then(|| DYE_RGB[(meta & 15) as usize])
}

/// The segments of the beam of a beacon whose block is at `beacon_y`, reading the blocks above it `(id, metadata)` at `at(y)` up to
/// `top_y` (exclusive). The first segment always starts at 0. `tint` off gives the one white segment of vanilla.
pub fn segments(beacon_y: i32, top_y: i32, tint: bool, at: &dyn Fn(i32) -> (i32, i32)) -> Vec<Segment> {
    let mut out = vec![Segment { from: 0, rgb: WHITE }];
    if !tint {
        return out;
    }
    let mut first = true;
    for y in beacon_y + 1..top_y {
        let (id, meta) = at(y);
        let Some(c) = glass_colour(id, meta) else { continue };
        let cur = out[out.len() - 1].rgb;
        // (modern averages the ARGB ints channel by channel, rounding down)
        let rgb = if first { c } else { [((cur[0] as u16 + c[0] as u16) / 2) as u8, ((cur[1] as u16 + c[1] as u16) / 2) as u8, ((cur[2] as u16 + c[2] as u16) / 2) as u8] };
        first = false;
        if rgb != cur {
            out.push(Segment { from: y - beacon_y, rgb });
        }
    }
    out
}

/// Up to this world time (ticks, 14 minutes) the beam's phase is vanilla's `f32` arithmetic bit for bit (the scroll's `f32` step there is
/// 0.0002 of a repeat, a tenth of a frame's 0.02); above it the `f64` one, which keeps the partial tick (the `f32` scroll moves in
/// coarser and coarser jumps: 0.0156 at 1 million ticks).
pub const F32_LIMIT: i64 = 1 << 14;

/// What the beam's drawing needs of the time: the angle `var14` of its corners (radians) and `var40`, the V of its bottom edge
/// (`-1 + scroll`), each from `time + partial`.
pub fn phase(time: i64, partial: f32) -> (f64, f64) {
    if time.abs() < F32_LIMIT {
        let var11 = time as f32 + partial;
        let var12 = -var11 * 0.2 - mc_core::math_helper::floor_f(-var11 * 0.1) as f32;
        (var11 as f64 * 0.025 * (1.0 - 2.5), (-1.0f32 + var12) as f64)
    } else {
        let t = time as f64 + partial as f64;
        // (vanilla's `-t * 0.2 - floor(-t * 0.1)` is no fraction: it falls by 0.1 a tick, to -5e7 at 5e8 ticks, and an `f32` texture coordinate
        // there has a step of 4 repeats - the beam's stripes were a few lines on a server with an old world. The texture repeats, so the
        // fraction of it is the same picture; the angle too is cut to one turn for the same reason)
        let scroll = (-t * 0.2 - (-t * 0.1).floor()).rem_euclid(1.0);
        let turn = (t * 0.025 * (1.0 - 2.5)).rem_euclid(std::f64::consts::TAU);
        (turn, -1.0 + scroll)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GLASS: i32 = mc_backports::ids::STAINED_GLASS as i32;
    const PANE: i32 = mc_backports::ids::STAINED_GLASS_PANE as i32;
    const RED: i32 = 14;
    const BLUE: i32 = 11;

    /// A column from the blocks `(y, id, meta)` it holds, air elsewhere.
    fn column(blocks: &[(i32, i32, i32)]) -> impl Fn(i32) -> (i32, i32) + '_ {
        move |y| blocks.iter().find(|b| b.0 == y).map_or((0, 0), |b| (b.1, b.2))
    }

    #[test]
    fn a_beam_without_glass_is_one_white_segment_whatever_the_setting() {
        let air = column(&[]);
        for tint in [false, true] {
            assert_eq!(segments(64, 256, tint, &air), [Segment { from: 0, rgb: WHITE }]);
        }
        // opaque blocks and glass of vanilla (id 20) do not tint
        let stone = column(&[(70, 1, 0), (80, 20, 0)]);
        assert_eq!(segments(64, 256, true, &stone).len(), 1);
    }

    #[test]
    fn the_setting_off_ignores_the_glass() {
        let blocks = [(70, GLASS, RED)];
        assert_eq!(segments(64, 256, false, &column(&blocks)).len(), 1);
    }

    #[test]
    fn the_first_glass_gives_its_colour_from_the_glass_block_up() {
        let blocks = [(70, GLASS, RED)];
        let s = segments(64, 256, true, &column(&blocks));
        assert_eq!(s, [Segment { from: 0, rgb: WHITE }, Segment { from: 6, rgb: DYE_RGB[RED as usize] }]);
    }

    #[test]
    fn each_further_glass_averages_with_the_beam_below_it_and_a_pane_counts() {
        let blocks = [(70, GLASS, RED), (75, PANE, BLUE)];
        let s = segments(64, 256, true, &column(&blocks));
        let (r, b) = (DYE_RGB[RED as usize], DYE_RGB[BLUE as usize]);
        let mix = [((r[0] as u16 + b[0] as u16) / 2) as u8, ((r[1] as u16 + b[1] as u16) / 2) as u8, ((r[2] as u16 + b[2] as u16) / 2) as u8];
        assert_eq!(s.len(), 3);
        assert_eq!((s[1].from, s[1].rgb), (6, r));
        assert_eq!((s[2].from, s[2].rgb), (11, mix));
        // red first and blue second is not the colour of blue first and red second only by the order: the average is of the beam below
        let blocks = [(70, GLASS, BLUE), (75, GLASS, RED)];
        assert_eq!(segments(64, 256, true, &column(&blocks))[2].rgb, mix);
    }

    #[test]
    fn glass_of_the_beams_own_colour_only_lengthens_its_segment() {
        let blocks = [(70, GLASS, RED), (71, GLASS, RED), (90, PANE, RED)];
        let s = segments(64, 256, true, &column(&blocks));
        // the second red averages with red: the same colour, no new segment (the 1.8 `Arrays.equals` check)
        assert_eq!(s.iter().map(|s| s.from).collect::<Vec<_>>(), [0, 6]);
    }

    #[test]
    fn the_scan_stops_at_the_top_and_reads_nothing_below_the_beacon() {
        let blocks = [(64, GLASS, RED), (300, GLASS, RED), (63, GLASS, RED)];
        assert_eq!(segments(64, 256, true, &column(&blocks)).len(), 1);
        // an empty range (a beacon at the top of the world) is the white segment
        assert_eq!(segments(255, 256, true, &|_| (GLASS, RED)).len(), 1);
    }

    #[test]
    fn glass_colour_knows_the_16_colours_by_metadata_and_nothing_else() {
        assert_eq!(glass_colour(GLASS, 0), Some([249, 255, 254]));
        assert_eq!(glass_colour(PANE, 15), Some([29, 29, 33]));
        assert_eq!(glass_colour(GLASS, 16 + 14), Some(DYE_RGB[14]));
        assert_eq!(glass_colour(20, 0), None);
        assert_eq!(glass_colour(95, 0), None);
    }

    /// The phase is vanilla's below the limit: the same `f32` arithmetic as `BeaconRenderer.render`.
    #[test]
    fn the_phase_is_vanillas_f32_one_for_a_young_world() {
        let (time, partial) = (1234i64, 0.25f32);
        let var11 = 1234.0f32 + 0.25;
        let var12 = -var11 * 0.2 - (-var11 * 0.1).floor();
        let (angle, v) = phase(time, partial);
        assert_eq!(angle, var11 as f64 * 0.025 * (1.0 - 2.5));
        assert_eq!(v, (-1.0f32 + var12) as f64);
    }

    /// The beam moves with the partial tick within one tick: both the angle and the scroll differ between frames of one tick, at a young
    /// world's time and at an old one's (where an `f32` time has no room for the partial tick).
    #[test]
    fn the_phase_advances_within_a_tick_at_any_world_age() {
        for time in [0i64, 1000, F32_LIMIT - 1, F32_LIMIT, 52_000_000, 5_000_000_000] {
            let frames: Vec<(f64, f64)> = (0..10).map(|i| phase(time, i as f32 / 10.0)).collect();
            for w in frames.windows(2) {
                assert_ne!(w[0].0, w[1].0, "the angle stands still within tick {time}");
                // (the scroll wraps by whole texture repeats: compare it modulo 1)
                assert_ne!(w[0].1.rem_euclid(1.0), w[1].1.rem_euclid(1.0), "the scroll stands still within tick {time}");
            }
        }
    }

    /// 0.2 of a repeat per tick, evenly: the steps of the scroll over the 10 frames of a tick are equal, at an old world's time too.
    #[test]
    fn the_scroll_is_even_across_frames_in_an_old_world() {
        let step = |t: i64, i: i32| phase(t, (i + 1) as f32 / 10.0).1 - phase(t, i as f32 / 10.0).1;
        for t in [100i64, 52_000_000] {
            for i in 0..9 {
                // (the scroll falls: -0.2 per tick; a step across the wrap is a whole number off)
                let d = step(t, i).rem_euclid(1.0);
                assert!((d - 0.98).abs() < 1e-3, "tick {t} frame {i}: {d}");
            }
        }
    }

    /// The V of the beam's bottom edge stays in [-1, 0) at any world age (an `f32` texture coordinate of 5e7 has a step of 4 repeats: the
    /// beam's stripes were a few lines on a dedicated server with an old world), and its fraction and the angle's are the exact formulas'.
    #[test]
    fn the_phase_of_an_old_world_is_a_small_number_with_the_same_picture() {
        for time in [F32_LIMIT, 1_000_000, 50_000_000, 500_000_000, 5_000_000_000] {
            for i in 0..10 {
                let partial = i as f32 / 10.0;
                let (angle, v) = phase(time, partial);
                assert!((-1.0..0.0).contains(&v), "time {time}: V {v}");
                assert!((0.0..std::f64::consts::TAU).contains(&angle), "time {time}: angle {angle}");
                let t = time as f64 + partial as f64;
                let exact = -1.0 + (-t * 0.2 - (-t * 0.1).floor());
                assert!((v - exact).rem_euclid(1.0).min(1.0 - (v - exact).rem_euclid(1.0)) < 1e-6, "time {time}: {v} vs {exact}");
                let a = t * 0.025 * -1.5;
                assert!((angle - a).sin().abs() < 1e-6 && (angle - a).cos() > 0.0, "time {time}: the angle is a whole number of turns off");
                // the V of a stretch 256 blocks up is exact in f32 (a step of 3e-5 at most)
                assert!(((v + 256.0) as f32 as f64 - (v + 256.0)).abs() < 1e-4);
            }
        }
    }

    /// The close-up beam of a young world and of an old one is the same picture: at the same fraction of the cycle the V (modulo the texture's
    /// repeat) and the angle (modulo a turn) agree.
    #[test]
    fn the_beam_at_time_1000_and_at_5e8_ticks_has_the_same_phase_when_the_cycle_agrees() {
        // the scroll's cycle is 5 ticks, the angle's 1 / (0.0375 / 2pi) = 167.55 ticks: ticks 5 * 100_000_000 - 1000 apart share the scroll's phase
        let (_, v1) = phase(1000, 0.3);
        let (_, v2) = phase(500_000_000 + 1000, 0.3);
        // (the young world's V is vanilla's unwrapped f32 one, -100.06: its fraction is exact to about 1e-5)
        assert!((v1.rem_euclid(1.0) - v2.rem_euclid(1.0)).abs() < 1e-4, "{v1} {v2}");
        // (and vanilla's unwrapped V is what a young world keeps: it is -1637 just under the limit, where an f32 still has 1e-4)
        let (_, w) = phase(F32_LIMIT - 1, 0.5);
        assert!(w.abs() < 2000.0);
    }

    #[test]
    fn the_phase_is_continuous_across_the_limit() {
        let (a, va) = phase(F32_LIMIT - 1, 0.5);
        let (b, vb) = phase(F32_LIMIT, 0.5);
        // one tick later: the angle turns by -0.0375 rad and the scroll by -0.2 of a repeat
        let turn = (b - a + 0.0375).rem_euclid(std::f64::consts::TAU);
        assert!(turn.min(std::f64::consts::TAU - turn) < 1e-3, "{}", b - a);
        assert!((vb - va + 0.2).rem_euclid(1.0).min(1.0 - (vb - va + 0.2).rem_euclid(1.0)) < 1e-3);
    }
}
