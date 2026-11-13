//! VOX WP-C2, guards (plan 1.8 with the user's rounds 10, 14, 17): a guard is a villager of profession 15 that claims a guard post, stands there by day, patrols
//! beyond the light at night, hunts monsters (not creepers), has a morale that is a need (kills up, each dawn down), and wears the gear its village's smiths
//! can forge, unlocked by a barracks (no ingots from players). Ranks and patrol groups are alpha 2.

use super::schedule::vox_mut;
use super::*;
use crate::entity::{Goal, GoalSelector, TargetGoal, TargetSelector};
use crate::vox_ext::types::{flag, VoxGuardState};
use super::super::ai::Navigation;

/// Armour item ids by tier (leather, chain, iron, diamond), helmet first.
const ARMOUR: [i32; 4] = [298, 302, 306, 310];
/// Sword ids by tier (wood, stone, iron, diamond).
const SWORDS: [i32; 4] = [268, 272, 267, 276];

/// The armour tier the best armorer level forges (plan 1.8): none or L1 leather, L2-3 chain, L4 iron, L5 diamond.
pub fn armour_tier(smith_level: i32) -> i32 {
    match smith_level {
        ..=1 => 0,
        2 | 3 => 1,
        4 => 2,
        _ => 3,
    }
}

/// The weapon tier of the best weaponsmith level: none wood, L1-2 stone, L3-4 iron, L5 diamond.
pub fn weapon_tier(smith_level: i32) -> i32 {
    match smith_level {
        ..=0 => 0,
        1 | 2 => 1,
        3 | 4 => 2,
        _ => 3,
    }
}

/// Maximum health by level (plan 1.8: 20 / 24 / 28 / 32 / 40).
pub fn health_of(cfg: &VoxConfig, level: i32) -> f32 {
    (match level {
        ..=1 => cfg.guard_health_1,
        2 => cfg.guard_health_2,
        3 => cfg.guard_health_3,
        4 => cfg.guard_health_4,
        _ => cfg.guard_health_5,
    }) as f32
}

/// Melee damage: base + weapon tier + (level - 1), then the morale factor (below 30 x0.8, from 70 x1.15).
pub fn damage_of(cfg: &VoxConfig, level: i32, weapon: i32, morale: i32) -> f64 {
    let base = (cfg.guard_damage + weapon + (level - 1).max(0)) as f64;
    if morale < cfg.morale_low {
        base * cfg.guard_damage_low
    } else if morale >= cfg.morale_high {
        base * cfg.guard_damage_high
    } else {
        base
    }
}

/// A new morale after a dawn: -`morale_dawn_loss` unless the night was slept through, or nothing can spawn (Peaceful); at least 0, at most 100.
pub fn dawn_morale(cfg: &VoxConfig, morale: i32, free_night: bool) -> i32 {
    if free_night {
        morale
    } else {
        (morale - cfg.morale_dawn_loss).clamp(0, 100)
    }
}

impl World {
    /// Gives a guard its melee attack and its monster target goal (a guard is a villager: the vanilla list has neither).
    pub(in crate::world) fn vox_ensure_guard(&self, g: &mut GoalSelector, ts: &mut TargetSelector, ax: &AnimalCtx) {
        if !ax.vil.vox.as_ref().is_some_and(|v| v.prof == Prof::Guard) {
            return;
        }
        if !g.goals.iter().any(|(_, x)| matches!(x, Goal::MeleeAttack { .. })) {
            g.goals.push((1, Goal::MeleeAttack { target_type: None, speed: 1.0, pause_when_idle: true, attack_cooldown: 0, update_countdown: 0, path: None }));
        }
        if !ts.goals.iter().any(|(_, x)| matches!(x, TargetGoal::ActiveMonster { .. })) {
            ts.goals.push((3, TargetGoal::ActiveMonster { check_visibility: false, check_can_navigate: true, target: None, time_without_visibility: 0, nav_flag: 0, nav_cooldown: 0 }));
        }
    }

    /// The kill of a monster by a mob: if the killer is a guard its morale goes up at its next tick.
    pub(in crate::world) fn vox_guard_kill(&mut self, killer: u64) {
        let Some(vox) = self.vox.as_mut() else { return };
        *vox.kills.entry(killer).or_insert(0) += 1;
    }

    /// The patrol (plan 1.8): every `guard-patrol-interval` ticks a spot in the ring around the village where the block light is low, then the walk there;
    /// back to the centre beyond `go-home-distance`.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_patrol_tick(&mut self, cfg: &VoxConfig, e: &EntityBase, l: &mut LivingBase, nav: &mut Navigation, ax: &mut AnimalCtx, center: (i32, i32, i32), spot: &mut Option<(i32, i32, i32)>, timer: &mut i32) {
        if ax.vil.vox.as_ref().is_some_and(|v| v.flags & flag::SLEPT == 0) {
            // a guard that patrols the night has not slept: the night counts as its rest
            vox_mut(ax).flags |= flag::SLEPT;
        }
        *timer -= 1;
        let radius = self.vox_village_at(center.0, center.1, center.2).and_then(|i| self.vox.as_ref().map(|v| v.villages[i].radius)).unwrap_or(32).max(16);
        let far = {
            let (dx, dz) = (e.x - center.0 as f64, e.z - center.2 as f64);
            (dx * dx + dz * dz).sqrt()
        };
        if far > (radius + cfg.guard_go_home_distance) as f64 {
            *spot = None;
            if nav.is_done() {
                self.nav_move_to(e, l, nav, center.0 as f64 + 0.5, center.1 as f64, center.2 as f64 + 0.5, 0.6, ax.safe_fall);
            }
            return;
        }
        if spot.is_some() && *timer > 0 {
            return;
        }
        *timer = cfg.guard_patrol_interval;
        for _ in 0..8 {
            let ang = l.random.next_float() as f64 * std::f64::consts::TAU;
            let d = radius as f64 + l.random.next_float() as f64 * cfg.guard_ring_margin as f64;
            let (x, z) = (center.0 + (ang.cos() * d) as i32, center.2 + (ang.sin() * d) as i32);
            let mut found = None;
            for dy in (-8..=8).rev() {
                let y = center.1 + dy;
                let (below, feet, head) = (self.vox_block(x, y - 1, z), self.vox_block(x, y, z), self.vox_block(x, y + 1, z));
                if below > 0 && crate::block::by_id(below).is_some_and(|b| b.is_solid) && feet == 0 && head == 0 {
                    found = Some(y);
                    break;
                }
            }
            let Some(y) = found else { continue };
            if self.block_light_at(x, y, z) >= cfg.guard_light_max {
                continue;
            }
            if self.nav_move_to(e, l, nav, x as f64 + 0.5, y as f64, z as f64 + 0.5, 0.6, ax.safe_fall) {
                *spot = Some((x, y, z));
                return;
            }
        }
    }

    /// The guard's morale, health, damage and gear at dawn (plan 1.8, round 17): the gear tier is the village smiths' forge tier, capped to leather and wood
    /// until a barracks (4 or more beds within 10 blocks of the post) stands.
    pub(in crate::world) fn vox_guard_stats(&mut self, cfg: &VoxConfig, l: &mut LivingBase, v: &VoxVillager, village: Option<usize>, barracks: bool) -> (i32, i32) {
        let (smith_a, smith_w) = village.and_then(|i| self.vox.as_ref().map(|w| (w.villages[i].smith_armour, w.villages[i].smith_weapon))).unwrap_or((0, 0));
        let cap = if barracks { 3 } else { 0 };
        let (at, wt) = (armour_tier(smith_a).min(cap), weapon_tier(smith_w).min(cap));
        let morale = v.guard.as_ref().map_or(cfg.morale_start, |g| g.morale);
        let max = health_of(cfg, v.level);
        if (l.max_health - max).abs() > f32::EPSILON {
            l.max_health = max;
            l.max_health_dirty = true;
        }
        l.health = l.health.min(max);
        l.attack_damage = Some(damage_of(cfg, v.level, wt, morale));
        l.equipment[0] = Some(ItemStack::new(SWORDS[wt as usize], 1, 0));
        for slot in 1..=4usize {
            l.equipment[slot] = Some(ItemStack::new(ARMOUR[at as usize] + (4 - slot as i32), 1, 0));
        }
        l.drop_chances = [0.0; 5];
        (at, wt)
    }

    /// Whether 4 or more beds stand within 10 blocks of the post (a barracks).
    pub(in crate::world) fn vox_barracks(&mut self, post: [i32; 3]) -> bool {
        self.vox_poi_near(post[0], post[1], post[2], 10, 6, |id| id == 26).len() >= 4
    }
}

/// A new guard's record.
pub fn new_guard(cfg: &VoxConfig) -> VoxGuardState {
    VoxGuardState { morale: cfg.morale_start, armour_tier: 0, weapon_tier: 0, loot: Vec::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers_follow_the_smiths_levels() {
        assert_eq!([0, 1, 2, 3, 4, 5].map(armour_tier), [0, 0, 1, 1, 2, 3]);
        assert_eq!([0, 1, 2, 3, 4, 5].map(weapon_tier), [0, 1, 1, 2, 2, 3]);
    }

    #[test]
    fn health_damage_and_morale_follow_the_plan() {
        let c = VoxConfig::default();
        assert_eq!([1, 2, 3, 4, 5].map(|l| health_of(&c, l) as i32), [20, 24, 28, 32, 40]);
        assert!((damage_of(&c, 1, 0, 50) - 3.0).abs() < 1e-9);
        assert!((damage_of(&c, 3, 2, 50) - 7.0).abs() < 1e-9);
        assert!(damage_of(&c, 1, 0, 10) < 3.0 && damage_of(&c, 1, 0, 80) > 3.0);
        assert_eq!(dawn_morale(&c, 50, false), 50 - c.morale_dawn_loss);
        assert_eq!(dawn_morale(&c, 50, true), 50);
        assert_eq!(dawn_morale(&c, 5, false), 0);
    }
}
