//! VOX alpha 2, package E2: pure rules (no world access), forge quality from block counts, the gear cap table (`docs/extensions/villagers/ALPHA2.md` E2).
//! Quality is a smith's: Q1 anvil + a furnace or kiln, Q2 anvil + 3 furnaces/kilns + a water source, Q3 Q2 + 6 furnaces/kilns of which 2 kilns.
//! A guard's gear tier is `min(level tier, quality)` of the best smith; the barracks unlocks it (no ingots from players, user round 17).

use super::VoxConfig;

/// What the S box of a smith's workstation holds (`furnaces` counts furnaces and kilns together, `kilns` the kilns alone).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ForgeCounts {
    pub anvils: i32,
    pub furnaces: i32,
    pub kilns: i32,
    pub water: i32,
}

/// The forge quality 0..=3.
pub fn quality(c: &ForgeCounts, cfg: &VoxConfig) -> u8 {
    if c.anvils < 1 || c.furnaces < 1 {
        return 0;
    }
    if c.water >= 1 && c.furnaces >= cfg.forge_q3_furnaces.max(cfg.forge_q2_furnaces) && c.kilns >= cfg.forge_q3_kilns {
        return 3;
    }
    if c.water >= 1 && c.furnaces >= cfg.forge_q2_furnaces {
        return 2;
    }
    1
}

/// The armour tier (0 leather, 1 chain, 2 iron, 3 diamond) an armorer level may forge: L1 leather, L2-3 chain, L4 iron, L5 diamond (no armorer: leather).
pub fn armour_tier(smith_level: i32) -> i32 {
    match smith_level {
        ..=1 => 0,
        2 | 3 => 1,
        4 => 2,
        _ => 3,
    }
}

/// The weapon tier (0 wood, 1 stone, 2 iron, 3 diamond) of a weaponsmith level: none wood, L1-2 stone, L3-4 iron, L5 diamond.
pub fn weapon_tier(smith_level: i32) -> i32 {
    match smith_level {
        ..=0 => 0,
        1 | 2 => 1,
        3 | 4 => 2,
        _ => 3,
    }
}

/// The gear cap one smith gives: the lower of its level's tier and its forge's quality.
pub fn cap(level_tier: i32, quality: u8) -> i32 {
    level_tier.min(quality as i32)
}

/// A guard's gear tiers `(armour, weapon)` given the village's caps: a billeted guard wears the cap, any other at most leather and a stone sword.
pub fn guard_gear(billeted: bool, armour_cap: i32, weapon_cap: i32) -> (i32, i32) {
    if billeted {
        (armour_cap.clamp(0, 3), weapon_cap.clamp(0, 3))
    } else {
        (0, weapon_cap.clamp(0, 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(anvils: i32, furnaces: i32, kilns: i32, water: i32) -> ForgeCounts {
        ForgeCounts { anvils, furnaces, kilns, water }
    }

    #[test]
    fn forge_quality_comes_from_block_counts() {
        let cfg = VoxConfig::default();
        assert_eq!(quality(&c(0, 5, 0, 1), &cfg), 0, "no anvil");
        assert_eq!(quality(&c(1, 0, 0, 1), &cfg), 0, "no furnace");
        assert_eq!(quality(&c(1, 1, 0, 0), &cfg), 1);
        assert_eq!(quality(&c(1, 3, 0, 0), &cfg), 1, "no water");
        assert_eq!(quality(&c(1, 3, 1, 1), &cfg), 2, "kilns count as furnaces");
        assert_eq!(quality(&c(1, 6, 1, 1), &cfg), 2, "one kiln is not enough for Q3");
        assert_eq!(quality(&c(1, 6, 2, 1), &cfg), 3);
        assert_eq!(quality(&c(1, 6, 2, 0), &cfg), 1, "Q3 also needs the water");
    }

    #[test]
    fn the_cap_is_the_lower_of_level_and_quality() {
        assert_eq!([0, 1, 2, 3, 4, 5].map(armour_tier), [0, 0, 1, 1, 2, 3]);
        assert_eq!([0, 1, 2, 3, 4, 5].map(weapon_tier), [0, 1, 1, 2, 2, 3]);
        assert_eq!(cap(armour_tier(5), 1), 1, "an L5 armorer at a Q1 forge makes chain");
        assert_eq!(cap(armour_tier(2), 3), 1, "an L2 armorer at a Q3 forge makes chain");
        assert_eq!(cap(weapon_tier(0), 2), 0);
        assert_eq!(cap(weapon_tier(5), 3), 3);
    }

    #[test]
    fn only_billeted_guards_get_the_cap() {
        assert_eq!(guard_gear(true, 3, 3), (3, 3));
        assert_eq!(guard_gear(true, 1, 0), (1, 0));
        assert_eq!(guard_gear(false, 3, 3), (0, 1));
        assert_eq!(guard_gear(false, 0, 0), (0, 0), "a wooden-sword village stays wood");
    }
}
