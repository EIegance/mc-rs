//! The curves of Dynamic Mob Difficulty (design section 3) and the unlock levels of the abilities.
//!
//! One shape for every scaled number, diminishing returns with a soft cap and no cut-off:
//! `bonus(L) = max * x / (x + half)` with `x = max(0, L - start)`. Rational, so IEEE `+ - * /` only: bit-identical on every
//! platform, no libm (same rule as `ench_ext`).

use super::config::DmdConfig;

/// One curve: the level it starts at, the levels above the start at which half of `max` is reached, and the asymptote.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    pub start: i32,
    pub half: i32,
    pub max: f64,
}

/// `max * x / (x + half)`: 0 at `level <= start`, `max / 2` at `start + half`, approaching `max` (never reaching it) as the level grows.
/// `level` is the level already capped by `level.cap` ([`DmdConfig::effective_level`]); a `half` below 1 counts as 1 so the quotient is
/// always defined.
pub fn bonus(curve: &Curve, level: i32) -> f64 {
    let x = (i64::from(level) - i64::from(curve.start)).max(0) as f64;
    if x == 0.0 {
        return 0.0;
    }
    let half = f64::from(curve.half.max(1));
    curve.max * x / (x + half)
}

/// What a player level unlocks (the level is capped by `level.cap` first). A disabled ability is never unlocked and its numbers are 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unlocks {
    /// The level the numbers are for (after `level.cap`).
    pub level: i32,
    /// The movement-speed bonus, as a fraction of the base.
    pub speed: f64,
    /// The melee (and arrow) damage bonus, as a fraction.
    pub damage: f64,
    /// Detection is unlocked: the level is at the unlock level (the blocks may still be 0 right at it).
    pub detection: bool,
    /// The extra detection range in blocks (0 below the unlock level).
    pub detection_blocks: f64,
    pub tracking: bool,
    pub parkour: bool,
    pub lunge: bool,
    pub burst: bool,
    /// The improved skeleton aim (lead and a smaller spread) is unlocked.
    pub aim: bool,
    /// The factor the arrow spread is multiplied by (1.0 = vanilla; below 1.0 once the level is past the unlock level).
    pub aim_inaccuracy_scale: f64,
    /// The factor a skeleton's arrow launch speed is multiplied by (1.0 = vanilla's 1.6, also below `arrow-speed.start-level`).
    pub arrow_speed: f64,
    /// The explosion power a creeper adds at this level (0 at and below the unlock level, capped by `blast.max-bonus`).
    pub blast_bonus: f64,
    /// The smarter pursuit (approach point, hold, cadence, memory) applies.
    pub ai: bool,
}

impl Unlocks {
    /// The unlocks of a player at `level` under `cfg`.
    pub fn for_level(cfg: &DmdConfig, level: i32) -> Unlocks {
        let l = cfg.effective_level(level);
        let unlocked = |enabled: bool, unlock: i32| enabled && l >= unlock;
        let detection = unlocked(cfg.detection_enabled, cfg.detection_unlock_level);
        Unlocks {
            level: l,
            speed: if cfg.speed_enabled { bonus(&cfg.speed_curve(), l) } else { 0.0 },
            damage: if cfg.damage_enabled { bonus(&cfg.damage_curve(), l) } else { 0.0 },
            detection,
            detection_blocks: if detection { bonus(&cfg.detection_curve(), l) } else { 0.0 },
            tracking: unlocked(cfg.tracking_enabled, cfg.tracking_unlock_level),
            parkour: unlocked(cfg.parkour_enabled, cfg.parkour_unlock_level),
            lunge: unlocked(cfg.lunge_enabled, cfg.lunge_unlock_level),
            burst: unlocked(cfg.burst_enabled, cfg.burst_unlock_level),
            aim: unlocked(cfg.aim_enabled, cfg.aim_unlock_level),
            aim_inaccuracy_scale: if unlocked(cfg.aim_enabled, cfg.aim_unlock_level) { 1.0 - bonus(&cfg.aim_inaccuracy_curve(), l) } else { 1.0 },
            arrow_speed: if cfg.arrow_speed_enabled { 1.0 + bonus(&cfg.arrow_speed_curve(), l) } else { 1.0 },
            ai: unlocked(cfg.ai_enabled, cfg.ai_unlock_level),
            blast_bonus: if cfg.blast_enabled && l > cfg.blast_unlock_level {
                (cfg.blast_power_per_level * (l - cfg.blast_unlock_level) as f64).min(cfg.blast_max_bonus)
            } else {
                0.0
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEED: Curve = Curve { start: 0, half: 30, max: 0.25 };
    const DAMAGE: Curve = Curve { start: 0, half: 30, max: 0.50 };
    const DETECTION: Curve = Curve { start: 20, half: 20, max: 16.0 };
    const LEVELS: [i32; 9] = [0, 10, 20, 25, 30, 45, 60, 100, 200];

    /// The formula spelled out with literals: exact f64 bits.
    fn expect(max: f64, start: i32, half: i32, level: i32) -> f64 {
        let x = f64::from((level - start).max(0));
        if x == 0.0 {
            0.0
        } else {
            max * x / (x + f64::from(half))
        }
    }

    #[test]
    fn the_default_curves_match_the_design_table_exactly() {
        for l in LEVELS {
            assert_eq!(bonus(&SPEED, l).to_bits(), expect(0.25, 0, 30, l).to_bits(), "speed {l}");
            assert_eq!(bonus(&DAMAGE, l).to_bits(), expect(0.50, 0, 30, l).to_bits(), "damage {l}");
            assert_eq!(bonus(&DETECTION, l).to_bits(), expect(16.0, 20, 20, l).to_bits(), "detection {l}");
        }
        // values that are exact in binary
        assert_eq!(bonus(&SPEED, 30), 0.125);
        assert_eq!(bonus(&DAMAGE, 30), 0.25);
        assert_eq!(bonus(&DETECTION, 40), 8.0);
        assert_eq!(bonus(&SPEED, 0), 0.0);
        assert_eq!(bonus(&DETECTION, 20), 0.0);
        assert_eq!(bonus(&DETECTION, 19), 0.0);
    }

    #[test]
    fn the_default_curves_round_to_the_percentages_of_the_design_table() {
        let pct = |c: &Curve, l: i32| (bonus(c, l) * 1000.0).round() / 10.0;
        // (level, speed %, damage %)
        for (l, s, d) in [(0, 0.0, 0.0), (10, 6.3, 12.5), (20, 10.0, 20.0), (25, 11.4, 22.7), (30, 12.5, 25.0), (45, 15.0, 30.0), (60, 16.7, 33.3), (100, 19.2, 38.5), (200, 21.7, 43.5)] {
            assert_eq!(pct(&SPEED, l), s, "speed at {l}");
            assert_eq!(pct(&DAMAGE, l), d, "damage at {l}");
        }
        // (the design table's 7.9 at level 45 and 14.5 at level 200 are typos: the formula gives 16 * 25 / 45 and 16 * 180 / 200)
        let blocks = |l: i32| (bonus(&DETECTION, l) * 10.0).round() / 10.0;
        for (l, b) in [(0, 0.0), (10, 0.0), (20, 0.0), (25, 3.2), (30, 5.3), (45, 8.9), (60, 10.7), (100, 12.8), (200, 14.4)] {
            assert_eq!(blocks(l), b, "detection at {l}");
        }
    }

    #[test]
    fn half_of_the_maximum_is_reached_half_a_curve_above_the_start() {
        for (start, half, max) in [(0, 30, 0.25), (20, 20, 16.0), (5, 7, 1.0), (100, 1, 4.0)] {
            let c = Curve { start, half, max };
            assert_eq!(bonus(&c, start), 0.0);
            assert_eq!(bonus(&c, start + half), max / 2.0, "{c:?}");
        }
    }

    #[test]
    fn the_curve_grows_strictly_with_diminishing_returns_and_stays_below_the_cap() {
        for c in [SPEED, DAMAGE, DETECTION, Curve { start: 7, half: 3, max: 4.0 }] {
            let mut prev = bonus(&c, 0);
            let mut prev_gain = f64::INFINITY;
            for l in 1..=2000 {
                let b = bonus(&c, l);
                assert!(b >= prev, "{c:?} falls at {l}");
                if l > c.start {
                    assert!(b > prev, "{c:?} is flat at {l}");
                    let gain = b - prev;
                    // diminishing returns (a hair of float noise allowed far out)
                    assert!(gain <= prev_gain + 1e-12, "{c:?}: the gain grows at {l}");
                    prev_gain = gain;
                }
                assert!(b < c.max, "{c:?} reaches its cap at {l}");
                prev = b;
            }
            // the soft cap: still below the maximum a million levels out, and close to it
            let far = bonus(&c, 1_000_000);
            assert!(far < c.max && far > c.max * 0.999, "{c:?}: {far}");
        }
    }

    #[test]
    fn the_marginal_gain_at_level_60_is_the_designed_subtle_one() {
        let g = |c: &Curve| bonus(c, 61) - bonus(c, 60);
        assert!((g(&SPEED) * 100.0 - 0.09).abs() < 0.005);
        // (the design says 0.19 %; the formula gives 0.183 %, twice the speed's 0.092 %)
        assert!((g(&DAMAGE) * 100.0 - 0.183).abs() < 0.001);
    }

    #[test]
    fn extreme_levels_do_not_overflow_and_a_zero_max_is_flat() {
        assert!(bonus(&SPEED, i32::MAX) < 0.25);
        assert_eq!(bonus(&SPEED, i32::MIN), 0.0);
        assert!(bonus(&Curve { start: i32::MIN, half: 30, max: 0.25 }, i32::MAX) < 0.25);
        assert_eq!(bonus(&Curve { start: 0, half: 30, max: 0.0 }, 500), 0.0);
        // a half of 0 (only a hand-built struct) counts as 1
        assert_eq!(bonus(&Curve { start: 0, half: 0, max: 1.0 }, 1), 0.5);
    }

    #[test]
    fn unlocks_switch_on_at_the_designed_levels() {
        let cfg = DmdConfig::default();
        let u = |l| Unlocks::for_level(&cfg, l);
        assert!(!u(19).detection && u(20).detection);
        assert!(!u(24).tracking && u(25).tracking);
        assert!(!u(29).parkour && u(30).parkour);
        assert!(!u(34).lunge && u(35).lunge);
        assert!(!u(44).burst && u(45).burst);
        assert!(!u(29).aim && u(30).aim);
        // nothing at level 0, everything far above
        let z = u(0);
        assert_eq!((z.speed, z.damage, z.detection_blocks), (0.0, 0.0, 0.0));
        assert!(!z.detection && !z.tracking && !z.parkour && !z.lunge && !z.burst && !z.aim);
        let top = u(1000);
        assert!(top.detection && top.tracking && top.parkour && top.lunge && top.burst && top.aim);
        // the numbers are the curves'
        assert_eq!(u(30).speed, 0.125);
        assert_eq!(u(30).damage, 0.25);
        assert_eq!(u(40).detection_blocks, 8.0);
        assert_eq!(u(20).detection_blocks, 0.0);
        assert_eq!(u(19).detection_blocks, 0.0);
    }

    #[test]
    fn the_aim_spread_is_already_smaller_at_the_unlock_level_and_shrinks_with_the_level() {
        let cfg = DmdConfig::default();
        let s = |l| Unlocks::for_level(&cfg, l).aim_inaccuracy_scale;
        // vanilla spread below the unlock level; 0.8 * 30 / 60 = 0.4 removed at level 30; the curve approaches 1 - 0.8
        assert_eq!((s(0), s(29)), (1.0, 1.0));
        assert!((s(30) - 0.6).abs() < 1.0e-12, "{}", s(30));
        assert!((s(60) - (1.0 - 0.8 * 60.0 / 90.0)).abs() < 1.0e-12);
        assert!(s(30) > s(45) && s(45) > s(60) && s(1000) > 0.2 && s(1000) < 0.23);
        let off = DmdConfig { aim_inaccuracy_reduction: 0.0, ..DmdConfig::default() };
        assert_eq!(Unlocks::for_level(&off, 500).aim_inaccuracy_scale, 1.0);
    }

    #[test]
    fn disabled_abilities_are_never_unlocked_and_their_numbers_are_zero() {
        let cfg = DmdConfig {
            speed_enabled: false,
            damage_enabled: false,
            detection_enabled: false,
            tracking_enabled: false,
            parkour_enabled: false,
            lunge_enabled: false,
            burst_enabled: false,
            aim_enabled: false,
            ..DmdConfig::default()
        };
        let u = Unlocks::for_level(&cfg, 1000);
        assert_eq!((u.speed, u.damage, u.detection_blocks), (0.0, 0.0, 0.0));
        assert!(!u.detection && !u.tracking && !u.parkour && !u.lunge && !u.burst && !u.aim);
        assert_eq!(u.aim_inaccuracy_scale, 1.0);
        assert_eq!(u.level, 1000);
    }

    #[test]
    fn the_level_cap_is_a_soft_ceiling_on_the_level() {
        let cfg = DmdConfig { level_cap: 30, ..DmdConfig::default() };
        let a = Unlocks::for_level(&cfg, 30);
        assert_eq!(Unlocks::for_level(&cfg, 500), a);
        assert_eq!(a.level, 30);
        assert!(!a.lunge && a.parkour);
        // no cap: higher is more
        assert!(Unlocks::for_level(&DmdConfig::default(), 500).speed > Unlocks::for_level(&DmdConfig::default(), 30).speed);
        // negative levels count as 0
        assert_eq!(Unlocks::for_level(&cfg, -4).level, 0);
    }

    #[test]
    fn changed_curve_keys_move_the_numbers() {
        let cfg = DmdConfig { speed_max: 1.0, speed_half_level: 10, speed_start_level: 10, ..DmdConfig::default() };
        assert_eq!(Unlocks::for_level(&cfg, 10).speed, 0.0);
        assert_eq!(Unlocks::for_level(&cfg, 20).speed, 0.5);
        let cfg = DmdConfig { detection_unlock_level: 50, ..DmdConfig::default() };
        assert!(!Unlocks::for_level(&cfg, 49).detection);
        assert_eq!(Unlocks::for_level(&cfg, 70).detection_blocks, 8.0);
    }
}
