//! VOX WP-C2, guards (plan 1.8 with the user's rounds 10, 14, 17): a guard is a villager of profession 15 that claims a guard post, stands there by day, patrols
//! beyond the light at night, hunts monsters (not creepers), has a morale that is a need (kills up, each dawn down), and wears the gear its village's smiths
//! can forge, unlocked by a barracks (no ingots from players). Ranks and patrol groups are alpha 2.

use super::DawnV;
use super::*;
use crate::entity::{Goal, GoalSelector, TargetGoal, TargetSelector};
use crate::vox_ext::types::{flag, VoxGuardState};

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

    /// A guard or a bandit loaded from a save has no ATTACK_DAMAGE attribute (the villager NBT keeps one only when it already exists): sets it once.
    pub(in crate::world) fn vox_ensure_damage(&self, l: &mut LivingBase, ax: &AnimalCtx) {
        if l.attack_damage.is_some() {
            return;
        }
        let (Some(v), Some(vox)) = (ax.vil.vox.as_deref(), self.vox.as_ref()) else { return };
        let cfg = &vox.cfg;
        if v.bandit {
            let (level, tier) = if v.guard.is_some() { (v.level, 2) } else { (1, 1) };
            l.attack_damage = Some(damage_of(cfg, level, tier, cfg.morale_start));
        } else if v.prof == Prof::Guard {
            super::patrols::apply_rank_stats(cfg, v, l);
        }
    }

    /// The guard's dawn slot (alpha 1: the morale; E1: the merit of a night patrolled, the Peaceful freeze): a guard that was not allowed out last night (no way
    /// out of the village) loses no morale (review 12). The form rolls over and the ranks overtake in the village's dawn slot (`patrols.rs`), after this.
    pub(in crate::world) fn vox_guard_dawn(&mut self, d: &DawnV, v: &mut VoxVillager) {
        let allowed = v.report.is_empty() || v.report.iter().any(|r| r.need == Need::GuardOutside && r.state == NeedState::Met);
        let mut g = v.guard.take().unwrap_or_else(|| new_guard(d.cfg, d.day));
        let patrols = d.cfg.parts.patrols_on();
        let patrolled = patrols && g.patrol != 0 && !g.garrison && allowed && g.morale >= d.cfg.patrol_morale_min;
        if patrolled {
            // a night patrolled and returned alive
            g.merit = g.merit.saturating_add(d.cfg.merit_night.max(0) as u16);
        }
        // A3-2b, the audit's recommendation for Q1 (pending the user; `morale.dawn-rule` 1 brings back -15 at every dawn): a night patrolled to dawn or slept costs no morale
        let rested = d.cfg.morale_dawn_rule == 0 && (patrolled || v.flags & flag::SLEPT != 0);
        if patrols && (self.difficulty == 0 || !self.game_rules.get_bool("doMobSpawning")) {
            // nothing spawns: the morale is frozen at 50
            g.morale = 50;
        } else {
            g.morale = dawn_morale(d.cfg, g.morale, d.free_night || !allowed || rested);
        }
        v.guard = Some(g);
    }

    /// What a guard does now (alpha 1: by day at the post; at night a guard with morale and a way out patrols the ring, plan 1.8). With `vox_patrols` (E1): the
    /// guards sleep from `patrol.sleep-start` to `patrol.sleep-end` (in the billet or their bed; it counts as slept), and a member of a patrol musters at the
    /// bell from `patrol.muster-start`. The hook of `vox_pick` for `Prof::Guard`: `(phase, block)`.
    pub(in crate::world) fn vox_guard_pick(&mut self, cfg: &VoxConfig, v: &VoxVillager, ax: &AnimalCtx, tod: i32) -> (u8, (i32, i32, i32)) {
        if cfg.parts.village_life {
            if let Some(r) = self.vox_events_guard_pick(cfg, v, ax, tod) {
                return r;
            }
        }
        let none = (super::schedule::PHASE_NONE, (0, 0, 0));
        let pos = |p: [i32; 3]| (p[0], p[1], p[2]);
        let g = v.guard.as_ref();
        let morale = g.map_or(cfg.morale_start, |g| g.morale);
        let out = v.report.is_empty() || v.report.iter().any(|r| r.need == Need::GuardOutside && r.state == NeedState::Met);
        let centre = if ax.vil.home_radius >= 0.0 { Some(ax.vil.home) } else { v.bell.map(pos) };
        let patrols = cfg.parts.patrols_on();
        if patrols {
            if tod >= cfg.patrol_sleep_start || tod < cfg.patrol_sleep_end {
                if let Some(b) = g.and_then(|g| g.billet).or(v.bed) {
                    return (super::schedule::PHASE_SLEEP, pos(b));
                }
            }
            let member = g.is_some_and(|g| g.patrol != 0 && super::patrols::eligible(cfg, g));
            if let (true, true, Some(c)) = (member && out, tod >= cfg.patrol_muster_start && tod < cfg.guard_patrol_start, v.bell.map(pos).or(centre)) {
                return (super::schedule::PHASE_MUSTER, c);
            }
        }
        let garrison = patrols && g.is_some_and(|g| g.garrison);
        if let (true, Some(c)) = (!garrison && tod >= cfg.guard_patrol_start && tod < cfg.guard_patrol_end && morale >= cfg.morale_low && out, centre) {
            return (super::schedule::PHASE_PATROL, c);
        }
        v.job.map_or(none, |j| (super::schedule::PHASE_WORK, pos(j)))
    }

    /// The kill of a monster by a mob: if the killer is a guard its morale goes up at its next tick.
    #[allow(dead_code)] // (the alpha-1 entry; the tests count kills through it)
    pub(in crate::world) fn vox_guard_kill(&mut self, killer: u64) {
        self.vox_guard_kill_by(killer, false);
    }

    /// The same, told whether the victim was a witch (E1: a witch kill earns 2 merit; counted as 1000 extra in the entry, which only `vox_patrols` reads back).
    pub(in crate::world) fn vox_guard_kill_by(&mut self, killer: u64, witch: bool) {
        let Some(vox) = self.vox.as_mut() else { return };
        let extra = if witch && vox.cfg.parts.patrols_on() { 1000 } else { 0 };
        *vox.kills.entry(killer).or_insert(0) += 1 + extra;
    }
}

/// A new guard's record.
pub fn new_guard(cfg: &VoxConfig, day: i64) -> VoxGuardState {
    VoxGuardState { morale: cfg.morale_start, hired: day, ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn dawn_of(cfg: &std::sync::Arc<VoxConfig>, w: &mut World, v: &mut VoxVillager) {
        let d = DawnV { cfg, id: 1, at: (0, 61, 0), village: None, day: 1, report: &[], role: None, free_night: false };
        w.vox_guard_dawn(&d, v);
    }

    fn guard(cfg: &VoxConfig, patrol: u8, slept: bool) -> VoxVillager {
        let mut v = VoxVillager::fresh(-1);
        v.prof = Prof::Guard;
        let mut g = new_guard(cfg, 0);
        g.patrol = patrol;
        v.guard = Some(g);
        if slept {
            v.flags |= flag::SLEPT;
        }
        v
    }

    #[test]
    fn the_morale_rule_of_the_dawn_follows_the_recommendation_and_the_old_plan_on_request() {
        let mut w = World::new(true);
        w.difficulty = 2;
        let cfg = std::sync::Arc::new(VoxConfig::default());
        // a night patrolled costs nothing: 5 kill-less nights keep the guard on the patrol (at 50, with the old rule it fell below 30 in two)
        let mut v = guard(&cfg, 1, false);
        for _ in 0..5 {
            dawn_of(&cfg, &mut w, &mut v);
            v.flags &= !flag::SLEPT;
        }
        let g = v.guard.as_ref().unwrap();
        assert_eq!(g.morale, cfg.morale_start);
        assert!(super::super::patrols::eligible(&cfg, g));
        // slept in bed: nothing; neither patrolled nor slept: -15; at least 0
        let mut v = guard(&cfg, 0, true);
        dawn_of(&cfg, &mut w, &mut v);
        assert_eq!(v.guard.as_ref().unwrap().morale, 50);
        let mut v = guard(&cfg, 0, false);
        dawn_of(&cfg, &mut w, &mut v);
        assert_eq!(v.guard.as_ref().unwrap().morale, 50 - cfg.morale_dawn_loss);
        // kills still add (the credit is not the dawn's)
        // `morale.dawn-rule` 1: the plan's -15 at every dawn, patrolled or not
        let mut old = VoxConfig::default();
        old.morale_dawn_rule = 1;
        let old = std::sync::Arc::new(old);
        let mut v = guard(&old, 1, true);
        for _ in 0..2 {
            dawn_of(&old, &mut w, &mut v);
            v.flags |= flag::SLEPT;
        }
        let g = v.guard.as_ref().unwrap();
        assert_eq!(g.morale, 50 - 2 * old.morale_dawn_loss);
        assert!(!super::super::patrols::eligible(&old, g), "the patrol dissolves");
    }
}
