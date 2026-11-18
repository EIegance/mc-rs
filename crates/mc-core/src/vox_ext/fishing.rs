//! VOX fisher (user idea 2026-11-17: "a fisherman that actually fishes"): the bobber a fishing villager shows and the pure rules of its fishing. The world side
//! (the spot, the walk, the cast, the wait, the catch) is `world/vox/fisher.rs`; the client draws the bobber and the line in `entity_render.rs`.
//!
//! The bobber is no entity: it is one synced int of the villager (metadata index 21, [`super::view::META_HOOK`]): the stage of the throw and where the hook is,
//! relative to the villager's feet, in eighths of a block. The client draws the bobber sprite and the line of 1.6.4's `FishingBobberRenderer` from it, timing the
//! cast's and the reel's flight by its own clock since the value changed. An older client stores the unknown index and draws nothing (no kick, no crash); the
//! fisherman still holds the rod, works and catches.

use crate::bp_ext::fishing::{DIP_DEPTH, DIP_TICKS, FLOAT_LIFT};

/// The stage of a throw (bits 0..=2 of the hook int).
pub mod state {
    /// No bobber out.
    pub const NONE: u8 = 0;
    /// The bobber flies from the rod's tip to the water ([`super::CAST_TICKS`]).
    pub const CAST: u8 = 1;
    /// It floats and waits for a fish.
    pub const FLOAT: u8 = 2;
    /// A fish bites (or a big one fights): the bobber is pulled under and shivers.
    pub const BITE: u8 = 3;
    /// The line comes in: the bobber flies back to the tip ([`super::REEL_TICKS`]).
    pub const REEL: u8 = 4;
    /// The catch is in the hand (no bobber out): the fisherman holds it up.
    pub const LANDED: u8 = 5;
    pub const MAX: u8 = 5;
}

/// Bit 3: the villager stands at its fishing spot (the client draws the fishing stance, not the work strokes).
const FISHING_BIT: i32 = 1 << 3;
const DX_SHIFT: i32 = 4;
const DZ_SHIFT: i32 = 12;
const DY_SHIFT: i32 = 20;

/// Ticks the cast's flight takes.
pub const CAST_TICKS: i32 = 10;
/// Ticks the reel's flight takes.
pub const REEL_TICKS: i32 = 6;
/// Ticks the catch is held up before it goes into the pocket's sight (the rod comes back with the next held-item check).
pub const LANDED_TICKS: i32 = 30;
/// The pause before a cast (the fisherman settles, looks at the water): `SETTLE_MIN + nextInt(SETTLE_SPREAD)`.
pub const SETTLE_MIN: i32 = 20;
pub const SETTLE_SPREAD: i32 = 40;
/// How long a fish bites (1.6.4 `ticksCatchable = nextInt(30) + 10`).
pub const BITE_MIN: i32 = 10;
pub const BITE_SPREAD: i32 = 30;
/// How long the fisherman takes to strike: `REACT_MIN + nextInt(REACT_SPREAD)`; a fish that let go first is missed (about one bite in five).
pub const REACT_MIN: i32 = 3;
pub const REACT_SPREAD: i32 = 24;
/// One bite in this many is a big one: it fights `FIGHT_MIN + nextInt(FIGHT_SPREAD)` ticks (a tug every [`TUG_EVERY`]) and is never missed; it lands two fish.
pub const BIG_ONE_IN: i32 = 12;
pub const FIGHT_MIN: i32 = 40;
pub const FIGHT_SPREAD: i32 = 40;
pub const TUG_EVERY: i64 = 8;
/// Ticks a missed fish leaves the bobber floating before the empty line comes in.
pub const MISS_TICKS: i32 = 10;
/// Empty casts in a row after which the fisherman tries another spot, and the chance (one in) it moves on after a catch.
pub const MISSES_TO_MOVE: u8 = 3;
pub const MOVE_ONE_IN: i32 = 6;
/// The water's surface above its cell's floor (a source is 8/9 high, `fishing::water_height`).
pub const SURFACE: f64 = 8.0 / 9.0;

/// What the hook int says.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hook {
    pub state: u8,
    /// At the fishing spot (the stance), with or without a bobber out.
    pub fishing: bool,
    /// The hook's place on the water relative to the villager's feet (blocks; eighths on the wire).
    pub off: (f64, f64, f64),
}

impl Hook {
    /// A bobber is out (drawn with its line).
    pub fn bobber_out(&self) -> bool {
        matches!(self.state, state::CAST | state::FLOAT | state::BITE | state::REEL)
    }
}

fn quant(x: f64) -> i32 {
    ((x * 8.0).round() as i32).clamp(-128, 127) & 0xFF
}

fn dequant(b: i32) -> f64 {
    f64::from((b & 0xFF) as u8 as i8) / 8.0
}

/// The hook int: the stage (bits 0..=2), the stance (bit 3), and the offset x, z, y as signed bytes of eighths (bits 4, 12, 20). 0 is "not fishing".
pub fn pack(st: u8, fishing: bool, off: (f64, f64, f64)) -> i32 {
    let st = i32::from(st.min(state::MAX));
    let out = matches!(st as u8, state::CAST | state::FLOAT | state::BITE | state::REEL);
    let (dx, dz, dy) = if out { (quant(off.0), quant(off.2), quant(off.1)) } else { (0, 0, 0) };
    st | if fishing { FISHING_BIT } else { 0 } | dx << DX_SHIFT | dz << DZ_SHIFT | dy << DY_SHIFT
}

pub fn unpack(v: i32) -> Hook {
    let st = (v & 7) as u8;
    Hook {
        state: if st > state::MAX { state::NONE } else { st },
        fishing: v & FISHING_BIT != 0,
        off: (dequant(v >> DX_SHIFT), dequant(v >> DY_SHIFT), dequant(v >> DZ_SHIFT)),
    }
}

/// The fish a fisherman brings in a day before the village's missing links thin it: `1 + level` with `vox-village-life` (alpha 2), else 3 (as the station's
/// production before the fisher: `stores.rs` `vox_food_work`).
pub fn base_quota(level: i32, village_life: bool) -> i32 {
    if village_life {
        1 + level.max(1)
    } else {
        3
    }
}

/// The wait for a bite in rain: 3/5 of it (1.6.4's bite chance is 1/300 a tick under rain instead of 1/500).
pub fn rain_wait(wait: i32) -> i32 {
    wait * 3 / 5
}

/// Whether a strike after `react` ticks catches a fish that bites for `window` ticks.
pub fn struck(react: i32, window: i32) -> bool {
    react < window
}

/// The yaw (degrees, Minecraft's: 0 south, -90 east) of a villager that faces the cardinal direction `(dx, dz)`.
pub fn yaw_facing(dx: i32, dz: i32) -> f32 {
    ((dz as f64).atan2(dx as f64).to_degrees() - 90.0) as f32
}

/// Where the rod's tip is, relative to the villager's feet, for its body yaw (degrees): a little ahead of the folded arms and above the head.
pub fn rod_tip(body_yaw: f32) -> (f64, f64, f64) {
    let r = f64::from(body_yaw).to_radians();
    let (fx, fz) = (-r.sin(), r.cos());
    (fx * 0.9, 1.75, fz * 0.9)
}

/// Where the bobber's sprite is drawn, relative to the villager's feet: `age` is the ticks (with the partial tick) since the hook int last changed, `tip` the rod's
/// tip ([`rod_tip`]), `time` the villager's ticks (the float's gentle bob). `None` when no bobber is out.
pub fn bobber_at(h: &Hook, age: f32, tip: (f64, f64, f64), time: f32) -> Option<(f64, f64, f64)> {
    let water = (h.off.0, h.off.1 + FLOAT_LIFT, h.off.2);
    let arc = |from: (f64, f64, f64), to: (f64, f64, f64), t: f64, height: f64| {
        let t = t.clamp(0.0, 1.0);
        (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t + height * 4.0 * t * (1.0 - t), from.2 + (to.2 - from.2) * t)
    };
    match h.state {
        state::CAST => Some(arc(tip, water, f64::from(age / CAST_TICKS as f32), 1.2)),
        state::FLOAT => Some((water.0, water.1 + 0.03 * f64::from((time * 0.15).sin()), water.2)),
        state::BITE => {
            let age = age.max(0.0);
            let ramp = f64::from((age / DIP_TICKS).min(1.0));
            let shiver = if age > DIP_TICKS { 0.06 * f64::from((age * 1.7).sin()) } else { 0.0 };
            Some((water.0, water.1 - DIP_DEPTH * ramp + shiver, water.2))
        }
        state::REEL => Some(arc(water, tip, f64::from(age / REEL_TICKS as f32), 0.6)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hook_int_round_trips_in_eighths() {
        for st in [state::CAST, state::FLOAT, state::BITE, state::REEL] {
            let v = pack(st, true, (3.5, -0.875, -2.25));
            let h = unpack(v);
            assert_eq!((h.state, h.fishing), (st, true));
            assert_eq!(h.off, (3.5, -0.875, -2.25));
        }
        // (no bobber out: the offset is not sent, the value stays the same however the villager stands)
        assert_eq!(pack(state::LANDED, true, (1.0, 2.0, 3.0)), pack(state::LANDED, true, (0.0, 0.0, 0.0)));
        assert_eq!(pack(state::NONE, false, (0.0, 0.0, 0.0)), 0, "0 is not fishing");
        let h = unpack(pack(state::NONE, true, (0.0, 0.0, 0.0)));
        assert!(h.fishing && !h.bobber_out());
        // far offsets are clamped to the byte (16 blocks), never wrapped round
        assert_eq!(unpack(pack(state::FLOAT, false, (40.0, 0.0, -40.0))).off, (127.0 / 8.0, 0.0, -16.0));
        // an unknown stage (a newer server) is no bobber
        assert_eq!(unpack(7).state, state::NONE);
    }

    #[test]
    fn the_bobber_flies_out_floats_dips_and_flies_back() {
        let h = |st| Hook { state: st, fishing: true, off: (4.0, -0.5, 0.0) };
        let tip = rod_tip(-90.0);
        assert!((tip.0 - 0.9).abs() < 1e-9 && tip.2.abs() < 1e-9, "facing east the tip is ahead in +x: {tip:?}");
        let start = bobber_at(&h(state::CAST), 0.0, tip, 0.0).unwrap();
        assert!((start.0 - tip.0).abs() < 1e-9 && (start.1 - tip.1).abs() < 1e-9, "the cast leaves the tip");
        let mid = bobber_at(&h(state::CAST), CAST_TICKS as f32 / 2.0, tip, 0.0).unwrap();
        assert!(mid.1 > tip.1, "an arc over the water");
        let end = bobber_at(&h(state::CAST), CAST_TICKS as f32 * 3.0, tip, 0.0).unwrap();
        assert!((end.0 - 4.0).abs() < 1e-9 && (end.1 - (-0.5 + FLOAT_LIFT)).abs() < 1e-9 && end.2.abs() < 1e-9, "and lands on the hook's place: {end:?}");
        let float = bobber_at(&h(state::FLOAT), 5.0, tip, 0.0).unwrap();
        let bite = bobber_at(&h(state::BITE), 1.0, tip, 0.0).unwrap();
        let deep = bobber_at(&h(state::BITE), DIP_TICKS, tip, 0.0).unwrap();
        assert!(bite.1 < float.1 && deep.1 < bite.1, "a bite pulls it under");
        let back = bobber_at(&h(state::REEL), REEL_TICKS as f32, tip, 0.0).unwrap();
        assert!((back.0 - tip.0).abs() < 1e-9 && (back.1 - tip.1).abs() < 1e-9, "the reel ends at the tip");
        assert_eq!(bobber_at(&h(state::LANDED), 0.0, tip, 0.0), None);
        assert_eq!(bobber_at(&h(state::NONE), 0.0, tip, 0.0), None);
    }

    #[test]
    fn quota_rain_and_the_strike() {
        assert_eq!((base_quota(1, true), base_quota(5, true), base_quota(0, true), base_quota(4, false)), (2, 6, 2, 3));
        assert_eq!(rain_wait(500), 300);
        assert!(struck(5, 10) && !struck(10, 10));
        // facing: east -90, south 0, west 90, north 180 (or -180)
        assert_eq!(yaw_facing(1, 0), -90.0);
        assert_eq!(yaw_facing(0, 1), 0.0);
        assert_eq!(yaw_facing(-1, 0), 90.0);
        assert!((yaw_facing(0, -1).abs() - 180.0).abs() < 1e-3);
    }

    #[test]
    fn about_one_bite_in_five_is_missed() {
        // every pair of the uniform draws: react 3..=26 against a window 10..=39
        let mut missed = 0;
        for r in 0..REACT_SPREAD {
            for w in 0..BITE_SPREAD {
                if !struck(REACT_MIN + r, BITE_MIN + w) {
                    missed += 1;
                }
            }
        }
        let share = missed as f64 / (REACT_SPREAD * BITE_SPREAD) as f64;
        assert!((0.15..0.3).contains(&share), "{share}");
    }
}
