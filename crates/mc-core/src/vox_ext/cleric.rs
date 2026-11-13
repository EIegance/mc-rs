//! VOX alpha 2, package E2: pure rules (no world access), cleric splash choice by priority and cooldown (`docs/extensions/villagers/ALPHA2.md` E2).
//! Potions are vanilla splash potions (1.6.4 damage values); no ingredients (user round 17).

use super::VoxConfig;

/// The splash a cleric throws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Splash {
    Slowness,
    Weakness,
    /// Regeneration of the given level (I = 1, II = 2).
    Regen(u8),
    /// Instant health of the given level.
    Heal(u8),
    Strength,
    Speed,
}

impl Splash {
    /// The damage value of the splash potion item (bit 14 splash, bit 5 the second level).
    pub fn meta(self) -> i32 {
        let (low, lvl2) = match self {
            Splash::Speed => (2, false),
            Splash::Regen(l) => (1, l >= 2),
            Splash::Heal(l) => (5, l >= 2),
            Splash::Strength => (9, false),
            Splash::Weakness => (8, false),
            Splash::Slowness => (10, false),
        };
        16384 + low + if lvl2 { 32 } else { 0 }
    }
}

/// The cooldown kinds (a key slot of `VoxRuntime::cleric_cd`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Any night splash (the global 40 ticks).
    Global = 0,
    DayDefence = 1,
    DayRegen = 2,
    NightHeal = 3,
    NightRegen = 4,
    NightStrength = 5,
    NightSpeed = 6,
}

/// The `cleric_cd` key of a cleric's cooldown kind.
pub fn cd_key(id: u64, k: Kind) -> u64 {
    ((k as u64) << 56) | (id & 0x00ff_ffff_ffff_ffff)
}

/// A day cooldown scaled by level: `base x (1 - 0.1 x (L - 1))`, at least 1 tick.
pub fn scaled_cooldown(base: i32, level: i32, per_level: f64) -> i64 {
    ((base as f64 * (1.0 - per_level * (level - 1).max(0) as f64)).round() as i64).max(1)
}

/// The day splash against a hostile in the village: slowness for L2-3, weakness from L4. `None` below the minimum level.
pub fn day_defence(level: i32, cfg: &VoxConfig) -> Option<Splash> {
    if level < cfg.cleric_day_min_level {
        None
    } else if level >= 4 {
        Some(Splash::Weakness)
    } else {
        Some(Splash::Slowness)
    }
}

/// The day heal: regeneration I, II at L5.
pub fn day_heal(level: i32, cfg: &VoxConfig) -> Option<Splash> {
    (level >= cfg.cleric_day_min_level).then_some(Splash::Regen(if level >= 5 { 2 } else { 1 }))
}

/// Whether a cleric of this level may take a patrol place at night (L4+; L3 never).
pub fn night_eligible(level: i32, cfg: &VoxConfig) -> bool {
    level >= cfg.cleric_night_min_level
}

/// A cleric that could walk with a patrol: its id, level and distance to the bell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    pub id: u64,
    pub level: i32,
    pub bell_dist: f64,
}

/// At most one eligible cleric per patrol, the highest level first, then the nearest the bell (then the lowest id); returns the ids in patrol order.
pub fn pick_clerics(cands: &[Candidate], patrols: usize, cfg: &VoxConfig) -> Vec<u64> {
    let mut v: Vec<Candidate> = cands.iter().copied().filter(|c| night_eligible(c.level, cfg)).collect();
    v.sort_by(|a, b| b.level.cmp(&a.level).then(a.bell_dist.total_cmp(&b.bell_dist)).then(a.id.cmp(&b.id)));
    v.into_iter().take(patrols).map(|c| c.id).collect()
}

/// The times (world ticks) each night splash may be thrown again; read from `cleric_cd`.
#[derive(Clone, Copy, Debug, Default)]
pub struct NightCds {
    pub global: i64,
    pub heal: i64,
    pub regen: i64,
    pub strength: i64,
    pub speed: i64,
}

/// What the night cleric sees.
#[derive(Clone, Copy, Debug, Default)]
pub struct NightFacts {
    pub level: i32,
    pub now: i64,
    /// A member below 50 % health; a member below 80 % without regeneration.
    pub low_member: bool,
    pub hurt_member: bool,
    /// The leader has a target (it engages).
    pub engaged: bool,
    /// The patrol moves a long way (the cleric is more than `cleric_night_speed_distance` behind) or retreats.
    pub far: bool,
    pub cds: NightCds,
}

/// The night splash by priority: heal, regeneration, strength, speed; each only when its own and the global cooldown are over. Returns the splash, its
/// kind (for the cooldown) and the level-dependent cooldown in ticks.
pub fn night_pick(f: &NightFacts, cfg: &VoxConfig) -> Option<(Splash, Kind, i64)> {
    if !night_eligible(f.level, cfg) || f.now < f.cds.global {
        return None;
    }
    let l5 = f.level >= 5;
    let amp = if l5 { 2 } else { 1 };
    let pick = |l4: i32, l5v: i32| (if l5 { l5v } else { l4 }) as i64;
    if f.low_member && f.now >= f.cds.heal {
        return Some((Splash::Heal(amp), Kind::NightHeal, pick(cfg.cleric_night_heal_cooldown_4, cfg.cleric_night_heal_cooldown_5)));
    }
    if f.hurt_member && f.now >= f.cds.regen {
        return Some((Splash::Regen(amp), Kind::NightRegen, pick(cfg.cleric_night_regen_cooldown_4, cfg.cleric_night_regen_cooldown_5)));
    }
    if f.engaged && f.now >= f.cds.strength {
        return Some((Splash::Strength, Kind::NightStrength, pick(cfg.cleric_night_strength_cooldown_4, cfg.cleric_night_strength_cooldown_5)));
    }
    if f.far && f.now >= f.cds.speed {
        return Some((Splash::Speed, Kind::NightSpeed, pick(cfg.cleric_night_speed_cooldown_4, cfg.cleric_night_speed_cooldown_5)));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> NightFacts {
        NightFacts { level: 4, now: 1000, ..Default::default() }
    }

    #[test]
    fn splash_values_are_the_vanilla_damage_values() {
        assert_eq!(Splash::Regen(1).meta(), 16385);
        assert_eq!(Splash::Heal(1).meta(), 16389);
        assert_eq!(Splash::Heal(2).meta(), 16421);
        assert_eq!(Splash::Slowness.meta(), 16394);
        assert_eq!(Splash::Weakness.meta(), 16392);
        assert_eq!(Splash::Strength.meta(), 16393);
        assert_eq!(Splash::Speed.meta(), 16386);
    }

    #[test]
    fn the_day_splash_follows_the_level() {
        let c = VoxConfig::default();
        assert_eq!(day_defence(1, &c), None);
        assert_eq!(day_defence(3, &c), Some(Splash::Slowness));
        assert_eq!(day_defence(4, &c), Some(Splash::Weakness));
        assert_eq!(day_heal(4, &c), Some(Splash::Regen(1)));
        assert_eq!(day_heal(5, &c), Some(Splash::Regen(2)));
        assert_eq!(scaled_cooldown(200, 1, 0.1), 200);
        assert_eq!(scaled_cooldown(200, 5, 0.1), 120);
    }

    #[test]
    fn the_night_picks_by_priority_and_cooldown() {
        let c = VoxConfig::default();
        let mut f = NightFacts { low_member: true, hurt_member: true, engaged: true, far: true, ..facts() };
        assert_eq!(night_pick(&f, &c), Some((Splash::Heal(1), Kind::NightHeal, 300)));
        f.cds.heal = 2000;
        assert_eq!(night_pick(&f, &c).map(|p| p.0), Some(Splash::Regen(1)));
        f.cds.regen = 2000;
        assert_eq!(night_pick(&f, &c).map(|p| p.0), Some(Splash::Strength));
        f.cds.strength = 2000;
        assert_eq!(night_pick(&f, &c).map(|p| p.0), Some(Splash::Speed));
        f.cds.speed = 2000;
        assert_eq!(night_pick(&f, &c), None);
        f.cds = NightCds { global: 1040, ..Default::default() };
        assert_eq!(night_pick(&f, &c), None, "the global cooldown holds every splash");
        let l5 = NightFacts { level: 5, low_member: true, ..facts() };
        assert_eq!(night_pick(&l5, &c), Some((Splash::Heal(2), Kind::NightHeal, 200)));
        assert_eq!(night_pick(&NightFacts { level: 3, low_member: true, ..facts() }, &c), None, "an L3 cleric never supports a patrol");
        assert_eq!(night_pick(&facts(), &c), None, "nothing to do");
    }

    #[test]
    fn one_cleric_per_patrol_the_best_first() {
        let c = VoxConfig::default();
        let cands = [
            Candidate { id: 1, level: 4, bell_dist: 30.0 },
            Candidate { id: 2, level: 5, bell_dist: 50.0 },
            Candidate { id: 3, level: 4, bell_dist: 10.0 },
            Candidate { id: 4, level: 3, bell_dist: 1.0 },
        ];
        assert_eq!(pick_clerics(&cands, 2, &c), vec![2, 3]);
        assert_eq!(pick_clerics(&cands, 5, &c), vec![2, 3, 1], "L3 is never taken");
        assert!(pick_clerics(&cands, 0, &c).is_empty());
        assert!(pick_clerics(&[], 3, &c).is_empty());
    }

    #[test]
    fn cooldown_keys_are_per_kind() {
        assert_ne!(cd_key(7, Kind::NightHeal), cd_key(7, Kind::NightRegen));
        assert_ne!(cd_key(7, Kind::Global), cd_key(8, Kind::Global));
    }
}
