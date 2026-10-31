//! `bp_fishing` and `bp_fishing_enchants` (BP-6): modern fishing and the enchantments Luck of the Sea (61) and Lure (62).
//!
//! **The hook** (modern 1.21.7 `FishingHook`, from the plan's reading of it; the numbers are copied into [`ModernHook`] and the formulas below):
//! a bobber is *flying* until it touches water (then it *bobbing*) or an entity (*hooked*). Bobbing, it floats at the surface of the water and
//! wobbles; the server then runs the wait: `timeUntilLured` 100 to 600 ticks (minus 100 per level of Lure) counts down (twice as fast in rain,
//! half as likely to tick when under a roof) while splashes appear around it; when it reaches 0 a fish picks a direction and `timeUntilHooked`
//! 20 to 80 ticks counts down while the fish swims to the bobber leaving a trail of water drops; when it reaches 0 the fish bites: a splash, a sound,
//! the bobber dips for `nibble` 20 to 40 ticks, and reeling in during that window lands a catch.
//!
//! **The catch** rolls the fishing loot table with the luck of the rod (Luck of the Sea) and whether the hook floats in *open water* (a 5 x 4 x 5 box:
//! two layers of water source cells under the hook's cell and one above, then two of air or lily pads, as in modern). The default table is
//! `minecraft:gameplay/fishing_modern`: fish 85 (quality -1), junk 10 (quality -2), treasure 5 (quality +2, open water only), each a table of its own
//! (`minecraft:gameplay/fishing/fish`, `/junk`, `/treasure`) that a content pack can replace. Fish is the raw fish of 1.6.4 and nothing else.

use crate::item_table::EnchantmentProps;
use mc_jvm::JavaRandom;
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

pub const LUCK_OF_THE_SEA: i32 = 61;
pub const LURE: i32 = 62;
pub const FISHING_ROD: i32 = 346;
/// The enchantability of a fishing rod (modern: 1).
pub const ROD_ENCHANTABILITY: i32 = 1;

// -------------------------------------------------------------------------------------------------------------------------- the enchantments

static ENCHANTS: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// A test's own value for its thread (the tests of one process run in parallel and must not see each other's).
    static SCOPED: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Sets the process-wide switch: the server sets it when it starts with `bp_fishing_enchants` on, a client from the server's announcement.
pub fn set_enchants_active(on: bool) {
    ENCHANTS.store(on, Ordering::Relaxed);
}

/// Whether Luck of the Sea and Lure can be had (the enchanting table, books in loot, the creative inventory).
pub fn enchants_active() -> bool {
    SCOPED.with(Cell::get).unwrap_or_else(|| ENCHANTS.load(Ordering::Relaxed))
}

/// Runs `f` with the switch at `on` for this thread only (tests).
pub fn scoped_enchants<R>(on: bool, f: impl FnOnce() -> R) -> R {
    let old = SCOPED.with(|s| s.replace(Some(on)));
    let r = f();
    SCOPED.with(|s| s.set(old));
    r
}

/// Luck of the Sea and Lure as `Enchantment.ALL` rows: levels 1 to 3, weight 2 (rare).
pub static EXTRA_ENCHANTMENTS: [EnchantmentProps; 2] =
    [EnchantmentProps { id: LUCK_OF_THE_SEA, min_level: 1, max_level: 3, weight: 2 }, EnchantmentProps { id: LURE, min_level: 1, max_level: 3, weight: 2 }];

/// `Enchantment.ALL`: 1.6.4's 22, and with the switch on Luck of the Sea and Lure after them.
pub fn enchantments_all() -> &'static [EnchantmentProps] {
    static WITH: OnceLock<Vec<EnchantmentProps>> = OnceLock::new();
    if enchants_active() {
        WITH.get_or_init(|| crate::item_table::ENCHANTMENTS_ALL.iter().chain(EXTRA_ENCHANTMENTS.iter()).map(|e| EnchantmentProps { id: e.id, min_level: e.min_level, max_level: e.max_level, weight: e.weight }).collect())
    } else {
        &crate::item_table::ENCHANTMENTS_ALL
    }
}

/// The row of an enchantment id, whether the switch is on or not (an item that carries one keeps working with the switch off).
pub fn props_of(id: i32) -> Option<&'static EnchantmentProps> {
    crate::item_table::ENCHANTMENTS_ALL.iter().chain(EXTRA_ENCHANTMENTS.iter()).find(|e| e.id == id)
}

/// `getMinXpRequirement(level)` of Luck of the Sea and Lure: `15 + (level - 1) * 9`.
pub fn min_xp(level: i32) -> i32 {
    15 + (level - 1) * 9
}

/// `getMaxXpRequirement(level)`: `1 + level * 10 + 50`.
pub fn max_xp(level: i32) -> i32 {
    1 + level * 10 + 50
}

/// The level of enchantment `id` on a stack (0: none).
pub fn level_on(stack: &crate::item::ItemStack, id: i32) -> i32 {
    crate::anvil::get_enchantments(stack).iter().find(|e| e.0 == id).map_or(0, |e| e.1)
}

/// The name an enchantment has in a loot table or a config: `luck_of_the_sea`, `lure`.
pub fn id_by_name(name: &str) -> Option<i32> {
    match name {
        "luck_of_the_sea" => Some(LUCK_OF_THE_SEA),
        "lure" => Some(LURE),
        _ => None,
    }
}

// -------------------------------------------------------------------------------------------------------------------------- the hook

/// `FishingHook.FishHookState`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HookState {
    #[default]
    Flying,
    HookedInEntity,
    Bobbing,
}

/// What a modern hook adds to a bobber (`FishingHook`'s fields). A bobber without it (`None`) is 1.6.4's.
#[derive(Clone, Debug, PartialEq)]
pub struct ModernHook {
    pub state: HookState,
    /// `nibble`: ticks the fish still bites (the window to reel in).
    pub nibble: i32,
    pub time_until_lured: i32,
    pub time_until_hooked: i32,
    /// `fishAngle`: the direction (degrees) the fish swims in from.
    pub fish_angle: f32,
    /// `openWater`: the hook floats in open water, as of the last check.
    pub open_water: bool,
    pub out_of_water_time: i32,
    /// `DATA_BITING`: the fish bites now (the bobber is pulled down; a client learns it from `MCRS|Bite`).
    pub biting: bool,
    /// The Luck of the Sea level of the rod it was cast with.
    pub luck: i32,
    /// The Lure level of the rod it was cast with.
    pub lure: i32,
    /// `life`: ticks spent on the ground (it goes away at 1200).
    pub life: i32,
    /// Ticks the bobber has been pulled down by a bite (0 while it is not): the drawing dips it with this (see [`render_lift`]).
    pub bite_age: i32,
}

impl Default for ModernHook {
    fn default() -> Self {
        ModernHook::new(0, 0)
    }
}

impl ModernHook {
    pub fn new(luck: i32, lure: i32) -> ModernHook {
        ModernHook {
            state: HookState::Flying,
            nibble: 0,
            time_until_lured: 0,
            time_until_hooked: 0,
            fish_angle: 0.0,
            open_water: true,
            out_of_water_time: 0,
            biting: false,
            luck: luck.max(0),
            lure: lure.max(0),
            life: 0,
            bite_age: 0,
        }
    }
}

/// How far above the hook's place the bobber's sprite is drawn while it floats: the sprite (half a block) is centred on the hook's place, which
/// is the water's surface, so half of it would sit in the water and its lower half under the translucent water; lifted by this the bobber
/// floats on the surface with a little of it under (play-test 2026-10-31: it did not look as if it floated).
pub const FLOAT_LIFT: f64 = 0.15;
/// How far a bite pulls the sprite down from its floating place (it is then a full half block under the surface).
pub const DIP_DEPTH: f64 = 0.5;
/// Ticks the dip takes to reach its depth.
pub const DIP_TICKS: f32 = 2.0;

/// The height the bobber's sprite is drawn above (or, negative, under) the hook's place: nothing in flight or when hooked to an entity,
/// [`FLOAT_LIFT`] while it floats, and with a bite a quick dip ([`DIP_DEPTH`] in [`DIP_TICKS`]) that shivers while the fish tugs.
/// `partial` is the frame's share of the tick.
pub fn render_lift(m: &ModernHook, partial: f32) -> f64 {
    if m.state != HookState::Bobbing {
        return 0.0;
    }
    if !m.biting {
        return FLOAT_LIFT;
    }
    let age = (m.bite_age as f32 + partial).max(0.0);
    let ramp = (age / DIP_TICKS).min(1.0) as f64;
    let shiver = if age > DIP_TICKS { 0.06 * ((age * 1.7).sin() as f64) } else { 0.0 };
    FLOAT_LIFT - DIP_DEPTH * ramp + shiver
}

/// How many blocks the fish is from the hook for `time_until_hooked` ticks to go: it swims in at this many blocks a tick (modern: 0.1, so at most
/// 8 blocks; the trail was too short to see, play-test 2026-10-31).
pub const FISH_BLOCKS_PER_TICK: f32 = 0.15;
/// A trail particle every this many blocks between the fish and the hook (besides the pair at the fish itself).
pub const TRAIL_SPACING: f32 = 0.4;
/// At most this many trail particles in one tick.
pub const TRAIL_MAX: usize = 24;

/// The places of the wake's trail: `distance` blocks of the line from the fish at `(fx, fz)` to the hook at `(hx, hz)`, one every [`TRAIL_SPACING`]
/// (not at the fish, where the pair already is, nor on the hook), at most [`TRAIL_MAX`].
pub fn trail_points(hx: f64, hz: f64, fx: f64, fz: f64) -> Vec<(f64, f64)> {
    let dist = ((fx - hx).powi(2) + (fz - hz).powi(2)).sqrt();
    let n = ((dist / TRAIL_SPACING as f64) as usize).min(TRAIL_MAX);
    (1..n).map(|i| {
        let t = i as f64 / n as f64;
        (fx + (hx - fx) * t, fz + (hz - fz) * t)
    }).collect()
}

/// `RandomSource.triangle(center, maxDeviation)`: `center + maxDeviation * (nextDouble() - nextDouble())`.
pub fn triangle(r: &JavaRandom, center: f64, deviation: f64) -> f64 {
    center + deviation * (r.next_double() - r.next_double())
}

/// `Mth.nextFloat(random, min, max)`.
pub fn next_float_between(r: &JavaRandom, min: f32, max: f32) -> f32 {
    if min >= max {
        min
    } else {
        r.next_float() * (max - min) + min
    }
}

/// The wait before a fish takes an interest: `Mth.nextInt(random, 100, 600) - lure * 20 * 5` (the result can be 0 or below, and is then drawn again at
/// the next tick, as in modern).
pub fn initial_wait(r: &JavaRandom, lure: i32) -> i32 {
    crate::math_helper::next_int(r, 100, 600) - lure * 20 * 5
}

/// The chance per tick that a splash shows while the fish is being lured: 0.15, more in the last 60 ticks.
pub fn lure_splash_chance(time_until_lured: i32) -> f32 {
    let t = time_until_lured;
    let mut f = 0.15f32;
    if t < 20 {
        f += (20 - t) as f32 * 0.05f32;
    } else if t < 40 {
        f += (40 - t) as f32 * 0.02f32;
    } else if t < 60 {
        f += (60 - t) as f32 * 0.01f32;
    }
    f
}

/// How many ticks of waiting one tick counts: 1, plus 1 in rain (a quarter of the ticks), minus 1 under a roof (half of the ticks). Both floats are
/// always drawn; `ask(true)` (is it raining there) and `ask(false)` (can the sky be seen from there) are asked only when the float passed.
pub fn wait_speed(r: &JavaRandom, mut ask: impl FnMut(bool) -> bool) -> i32 {
    let mut i = 1;
    if r.next_float() < 0.25f32 && ask(true) {
        i += 1;
    }
    if r.next_float() < 0.5f32 && !ask(false) {
        i -= 1;
    }
    i
}

/// What a cell is to the open water check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaterCell {
    /// Air or a lily pad.
    Above,
    /// A water source with nothing solid in it.
    Inside,
    Invalid,
}

/// `FishingHook.calculateOpenWater(pos)`: the four layers from one below the hook's cell to two above must each be one kind over their 5 x 5 cells,
/// water sources first and then air, with at least the first layer water.
pub fn open_water(pos: (i32, i32, i32), mut cell: impl FnMut(i32, i32, i32) -> WaterCell) -> bool {
    let mut previous = WaterCell::Invalid;
    for dy in -1..=2 {
        let mut layer: Option<WaterCell> = None;
        'area: for dx in -2..=2 {
            for dz in -2..=2 {
                let c = cell(pos.0 + dx, pos.1 + dy, pos.2 + dz);
                match layer {
                    None => layer = Some(c),
                    Some(l) if l != c => {
                        layer = Some(WaterCell::Invalid);
                        break 'area;
                    }
                    _ => {}
                }
            }
        }
        let kind = layer.unwrap_or(WaterCell::Invalid);
        match kind {
            WaterCell::Invalid => return false,
            WaterCell::Above if previous == WaterCell::Invalid => return false,
            WaterCell::Inside if previous == WaterCell::Above => return false,
            _ => {}
        }
        previous = kind;
    }
    true
}

/// The speed a cast bobber leaves with (modern `FishingHook(Player, ..)`): the look direction as `(-f3, clamp(-f5/f4, -5, 5), -f2)`, each component
/// times `0.6 / length + triangle(0.5, 0.0103365)` (a draw each). `yaw` and `pitch` are the player's, in degrees.
pub fn cast_velocity(r: &JavaRandom, yaw: f32, pitch: f32) -> (f64, f64, f64) {
    let pi = std::f32::consts::PI;
    let k = 0.017453292f32;
    let f2 = crate::math_helper::cos(-yaw * k - pi);
    let f3 = crate::math_helper::sin(-yaw * k - pi);
    let f4 = -crate::math_helper::cos(-pitch * k);
    let f5 = crate::math_helper::sin(-pitch * k);
    let v = (-f3 as f64, f64::from((-(f5 / f4)).clamp(-5.0, 5.0)), -f2 as f64);
    let d3 = (v.0 * v.0 + v.1 * v.1 + v.2 * v.2).sqrt();
    let mx = 0.6 / d3 + triangle(r, 0.5, 0.0103365);
    let my = 0.6 / d3 + triangle(r, 0.5, 0.0103365);
    let mz = 0.6 / d3 + triangle(r, 0.5, 0.0103365);
    (v.0 * mx, v.1 * my, v.2 * mz)
}

/// The height of the water in a cell, `1 - LiquidBlock.getHeightLoss`: a source is 8/9 high, flowing water less, water with water above 1.
pub fn water_height(meta: i32, water_above: bool) -> f64 {
    if water_above {
        return 1.0;
    }
    let state = if meta >= 8 { 0 } else { meta };
    1.0 - f64::from((state + 1) as f32 / 9.0f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bobber_is_drawn_on_the_surface_and_a_bite_dips_it_under() {
        let mut m = ModernHook::new(0, 0);
        assert_eq!(render_lift(&m, 0.5), 0.0, "in flight it is drawn at its place");
        m.state = HookState::Bobbing;
        assert_eq!(render_lift(&m, 0.5), FLOAT_LIFT, "floating: lifted so most of the sprite is above the water");
        // the sprite is half a block: its bottom stays under the surface by a little and its top is well above it
        const { assert!(FLOAT_LIFT > 0.0 && FLOAT_LIFT < 0.25 && FLOAT_LIFT + 0.25 > 0.3) };
        m.biting = true;
        let mut last = render_lift(&m, 0.0);
        assert!(last <= FLOAT_LIFT);
        for age in 1..=4 {
            m.bite_age = age;
            let l = render_lift(&m, 0.0);
            if age <= 2 {
                assert!(l < last, "the dip is quick: age {age}: {l} against {last}");
            }
            // the sprite's top (lift + 0.25) is under the surface once it is down
            if age >= 2 {
                assert!(l + 0.25 < 0.0, "age {age}: the bobber has gone under: {l}");
            }
            last = l;
        }
        m.state = HookState::HookedInEntity;
        assert_eq!(render_lift(&m, 0.5), 0.0);
    }

    #[test]
    fn the_wake_trail_runs_from_the_fish_to_the_hook() {
        // a fish 8 blocks out: a trail of many drops between it and the hook, none at either end
        let t = trail_points(0.0, 0.0, 8.0, 0.0);
        assert!(t.len() >= 18, "{t:?}");
        assert!(t.iter().all(|p| p.0 > 0.0 && p.0 < 8.0 && p.1.abs() < 1e-9));
        assert!(t.windows(2).all(|w| w[1].0 < w[0].0), "from the fish towards the hook");
        // a short way: fewer; at the hook: none
        assert_eq!(trail_points(0.0, 0.0, 3.0, 0.0).len(), 6);
        assert!(trail_points(0.0, 0.0, 0.3, 0.0).is_empty());
        assert!(trail_points(2.0, 2.0, 2.0, 2.0).is_empty());
        // the fish starts further out than modern's 8 blocks at most (80 ticks)
        const { assert!(80.0 * FISH_BLOCKS_PER_TICK > 8.0 && 20.0 * FISH_BLOCKS_PER_TICK >= 3.0) };
    }

    #[test]
    fn the_enchantment_rows_and_costs_are_those_of_a_rare_level_3_enchantment() {
        assert_eq!(EXTRA_ENCHANTMENTS.iter().map(|e| (e.id, e.min_level, e.max_level, e.weight)).collect::<Vec<_>>(), [(61, 1, 3, 2), (62, 1, 3, 2)]);
        assert_eq!([1, 2, 3].map(min_xp), [15, 24, 33]);
        assert_eq!([1, 2, 3].map(max_xp), [61, 71, 81]);
        scoped_enchants(false, || assert_eq!(enchantments_all().len(), 22));
        scoped_enchants(true, || {
            let all = enchantments_all();
            assert_eq!(all.len(), 24);
            assert_eq!((all[22].id, all[23].id), (61, 62));
            assert_eq!(&all[..22], &crate::item_table::ENCHANTMENTS_ALL[..]);
        });
        assert!(props_of(61).is_some() && props_of(62).is_some() && props_of(63).is_none(), "an item that carries one keeps a row with the switch off");
        assert_eq!((id_by_name("lure"), id_by_name("luck_of_the_sea"), id_by_name("sharpness")), (Some(62), Some(61), None));
    }

    #[test]
    fn the_wait_starts_at_100_to_600_minus_a_hundred_a_lure_level() {
        let r = JavaRandom::new(7);
        let (mut lo, mut hi) = (i32::MAX, i32::MIN);
        for _ in 0..2000 {
            let w = initial_wait(&r, 0);
            lo = lo.min(w);
            hi = hi.max(w);
        }
        assert!((100..110).contains(&lo) && (590..=600).contains(&hi), "{lo}..{hi}");
        let r = JavaRandom::new(7);
        let r2 = JavaRandom::new(7);
        for lure in 0..=3 {
            for _ in 0..50 {
                assert_eq!(initial_wait(&r, lure), initial_wait(&r2, 0) - lure * 100);
                // (the draws of the two are the same: each call took one)
            }
        }
    }

    #[test]
    fn lure_shortens_the_mean_wait_by_a_hundred_ticks_a_level() {
        let mean = |lure: i32| {
            let r = JavaRandom::new(99);
            (0..20_000).map(|_| initial_wait(&r, lure) as f64).sum::<f64>() / 20_000.0
        };
        let (m0, m1, m3) = (mean(0), mean(1), mean(3));
        assert!((m0 - 350.0).abs() < 6.0, "{m0}");
        assert!((m0 - m1 - 100.0).abs() < 1e-9 && (m0 - m3 - 300.0).abs() < 1e-9);
    }

    #[test]
    fn the_splash_chance_grows_in_the_last_60_ticks() {
        let c = lure_splash_chance;
        assert_eq!(c(100), 0.15);
        assert_eq!(c(60), 0.15);
        for (t, want) in [(59, 0.16), (40, 0.35), (39, 0.17), (20, 0.55), (19, 0.20), (0, 1.15)] {
            assert!((c(t) - want).abs() < 1e-5, "{t}: {}", c(t));
        }
    }

    #[test]
    fn rain_speeds_the_wait_up_and_a_roof_slows_it() {
        // the two floats are always drawn, whatever is asked
        let r = JavaRandom::new(3);
        let mut seen = [0usize; 4];
        for _ in 0..4000 {
            seen[(wait_speed(&r, |rain| rain) + 1) as usize] += 1;
        }
        // speed 0: a roof and no rain bonus; 1: neither or both; 2: rain only (the index is speed + 1)
        assert!(seen[0] == 0 && seen[1] > 0 && seen[2] > 0 && seen[3] > 0, "{seen:?}");
        let r = JavaRandom::new(3);
        for _ in 0..200 {
            assert_eq!(wait_speed(&r, |rain| !rain), 1, "dry and open: 1");
        }
        let r = JavaRandom::new(3);
        for _ in 0..200 {
            let s = wait_speed(&r, |_| true);
            assert!((1..=2).contains(&s), "rain under the sky: 1 or 2");
        }
    }

    #[test]
    fn open_water_needs_water_sources_under_and_air_over_a_5_by_5_area() {
        let hook = (10, 63, 10);
        // water for y <= 63 (the layers -1 and 0 below the hook's cell 63 are 62 and 63), air above
        let pool = |_: i32, y: i32, _: i32| if y <= 63 { WaterCell::Inside } else { WaterCell::Above };
        assert!(open_water(hook, pool));
        // a lily pad counts as air; a solid cell in the top layer breaks it
        assert!(!open_water(hook, |x, y, z| if (x, y, z) == (11, 65, 9) { WaterCell::Invalid } else { pool(x, y, z) }));
        // a corner of the area that is land under the hook
        assert!(!open_water(hook, |x, y, z| if (x, y, z) == (12, 62, 12) { WaterCell::Invalid } else { pool(x, y, z) }));
        // a corner of the area that is air where the others are water
        assert!(!open_water(hook, |x, y, z| if (x, y, z) == (8, 63, 8) { WaterCell::Above } else { pool(x, y, z) }));
        // all air: the first layer must be water
        assert!(!open_water(hook, |_, _, _| WaterCell::Above));
        // water in all four layers (a hook deep under the surface) passes the check, as it does in modern
        assert!(open_water(hook, |_, _, _| WaterCell::Inside));
        // water, then air, then water again above it
        assert!(!open_water(hook, |_, y, _| if y == 62 || y == 65 { WaterCell::Inside } else { WaterCell::Above }));
    }

    #[test]
    fn a_cast_leaves_at_modern_speed_in_the_look_direction() {
        let r = JavaRandom::new(1);
        for (yaw, pitch) in [(0.0f32, 0.0f32), (90.0, 0.0), (180.0, -30.0), (-45.0, 45.0), (0.0, -89.0)] {
            let (vx, vy, vz) = cast_velocity(&r, yaw, pitch);
            let speed = (vx * vx + vy * vy + vz * vz).sqrt();
            assert!((0.9..=3.5).contains(&speed), "{yaw} {pitch}: {speed}");
            // it points where the player looks: south (+z) at yaw 0, west (-x) at 90, up with a negative pitch
            let h = (vx * vx + vz * vz).sqrt();
            assert!(h > 0.0);
            let look_x = -(yaw.to_radians().sin()) as f64;
            let look_z = (yaw.to_radians().cos()) as f64;
            assert!((vx / h - look_x).abs() < 0.03 && (vz / h - look_z).abs() < 0.03, "{yaw} {pitch}: {vx} {vz}");
            assert!(pitch == 0.0 || vy.signum() == -pitch.signum() as f64, "{yaw} {pitch}: up with a negative pitch, down with a positive one");
        }
        let (_, vy, _) = cast_velocity(&r, 0.0, 0.0);
        assert!(vy.abs() < 0.05, "level look: no vertical speed, {vy}");
    }

    #[test]
    fn a_water_cell_is_8_9_high_unless_water_is_above_it() {
        assert!((water_height(0, false) - 8.0 / 9.0).abs() < 1e-6);
        assert!((water_height(3, false) - 5.0 / 9.0).abs() < 1e-6);
        assert_eq!(water_height(8, false), water_height(0, false), "falling water is as high as a source");
        assert_eq!(water_height(0, true), 1.0);
    }
}
