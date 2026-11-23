//! VOX WP-C2, guards (plan 1.8 with the user's rounds 10, 14, 17): a guard is a villager of profession 15 that claims a guard post, stands there by day, patrols
//! beyond the light at night, hunts monsters (not creepers), has a morale that is a need (kills up, each dawn down), and wears the gear its village's smiths
//! can forge, unlocked by a barracks (no ingots from players). Ranks and patrol groups are alpha 2.

use super::DawnV;
use super::*;
use crate::entity::{Goal, GoalSelector, TargetGoal, TargetSelector};
use crate::vox_ext::types::VoxGuardState;

/// The speed factor of a guard that walks at a monster (the attack goals', the tactics' runs; user playtest 0.7.16 item 8). A walker's pace is about
/// `44 * (factor * 0.5)^2` blocks per second (the move control squares it, the villager's base speed is 0.5): 0.68 gives about 5.0 blocks/s, quicker than a zombie
/// (0.23 * 1.0: about 2.3) and a walking villager (0.6: 4.0), at or below a player's sprint (5.6). It was 1.0 (11 blocks/s) and 1.2 (16 blocks/s).
pub const COMBAT_SPEED: f64 = 0.68;
/// A guard's target range (the follow range) on duty / off duty: the playtest of 0.7.16 asked for a slight increase over the 16 and the 8 (item 7).
pub const ON_DUTY_RANGE: f64 = 20.0;
pub const OFF_DUTY_RANGE: f64 = 10.0;
/// A guard that wakes to an attack on its village puts the gear on in this many ticks (a gear visit is `duty.gear-ticks`, 20): a quick one (item 6).
pub const ALERT_GEAR_TICKS: i32 = 6;

/// How long an attack on the village keeps its guards alert (the alert is renewed by each new attack).
pub const ALERT_TICKS: i64 = 600;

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
        // A5-1: a guard hit by a monster fights back (the revenge goal, priority 1; a guard never retaliates against a player through it, `vox_bandit_may_target`).
        // One scan of the (3) target goals per tick.
        if !ts.goals.iter().any(|(_, x)| matches!(x, TargetGoal::Revenge { .. })) {
            ts.goals.push((1, TargetGoal::Revenge { call_others: false, last_attacked_time: 0, time_without_visibility: 0 }));
        }
        // (A5-9: an archer has the ranged goal in its place, fletcher.rs)
        if !g.goals.iter().any(|(_, x)| matches!(x, Goal::MeleeAttack { .. } | Goal::ProjectileAttack { .. })) {
            g.goals.push((1, Goal::MeleeAttack { target_type: None, speed: COMBAT_SPEED, pause_when_idle: true, attack_cooldown: 0, update_countdown: 0, path: None }));
        }
        // H3: a player that hit a villager and is no Ledger member is a target until it dies (the village aggressor list; `TrackIronGolem` reads it for a villager)
        if !ts.goals.iter().any(|(_, x)| matches!(x, TargetGoal::TrackIronGolem { .. })) {
            ts.goals.push((2, TargetGoal::TrackIronGolem { target: None, time_without_visibility: 0, nav_flag: 0, nav_cooldown: 0 }));
        }
        if !ts.goals.iter().any(|(_, x)| matches!(x, TargetGoal::ActiveMonster { .. })) {
            ts.goals.push((3, TargetGoal::ActiveMonster { check_visibility: false, check_can_navigate: true, target: None, time_without_visibility: 0, nav_flag: 0, nav_cooldown: 0 }));
        }
    }

    /// The guard's target range (item 7: every tick, so a guard loaded from an older save is brought to the new ranges too) and whether it fights now (item 9: the
    /// runtime bit the clients draw the attacking arms from). Nothing for anyone else.
    pub(in crate::world) fn vox_guard_range(&self, e: &EntityBase, l: &mut LivingBase, ax: &mut AnimalCtx) {
        let (Some(v), Some(vox)) = (ax.vil.vox.as_deref(), self.vox.as_ref()) else { return };
        if v.prof != Prof::Guard || v.bandit {
            return;
        }
        // (VOX-COMBAT item 20: on duty the detection range grows with the level, 24 to 64 blocks)
        let want = if super::duty::duty_applies(&vox.cfg, v) && v.duty != crate::vox_ext::types::duty::ON { OFF_DUTY_RANGE } else { super::combat::detect_range(v.level) };
        if (l.follow_base - want).abs() > f64::EPSILON {
            l.follow_base = want;
        }
        // (VOX-RALLY hook: the victory pose of a guard with no fight is the same arms)
        let fighting = ax.attack_target.is_some() || self.vox_rally_posing(e.id);
        if (v.flags & crate::vox_ext::types::flag::FIGHTING_NOW != 0) != fighting {
            super::schedule::vox_mut(ax).flags ^= crate::vox_ext::types::flag::FIGHTING_NOW;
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
        let killed = std::mem::take(&mut g.killed);
        if patrols && (self.difficulty == 0 || !self.game_rules.get_bool("doMobSpawning")) {
            // nothing spawns: the morale is frozen at 50
            g.morale = 50;
        } else if d.free_night || !allowed {
            // (a skipped night or one kept inside counts as no night: the count stands)
        } else if killed {
            g.dry = 0;
        } else {
            // the user's Q1 decision: -`morale.dawn-loss` after `morale.dry-nights` consecutive dawns without a kill (then the count starts again)
            g.dry = g.dry.saturating_add(1);
            if i32::from(g.dry) >= d.cfg.morale_dry_nights {
                g.morale = dawn_morale(d.cfg, g.morale, false);
                g.dry = 0;
            }
        }
        v.guard = Some(g);
    }

    /// Playtest 0.7.16 item 6: an attack on village `arena` (a monster hit one of its villagers, a siege began, a monster is inside): its guards are alert for
    /// [`ALERT_TICKS`], `cell` the place. Nothing with the guards off.
    pub(in crate::world) fn vox_guard_alert(&mut self, arena: usize, cell: (i32, i32, i32)) {
        if !self.vox.as_ref().is_some_and(|v| v.cfg.parts.guards) {
            return;
        }
        let Some(ri) = self.vox_rec_of_arena(arena) else { return };
        let now = self.time;
        let Some(vox) = self.vox.as_mut() else { return };
        let vid = vox.villages[ri].id;
        vox.rt.guard_alert.insert(vid, (now + ALERT_TICKS, cell));
        // VOX-COMBAT: the alert keeps each side it was attacked from
        self.vox_alert_cell_add(vid, now + ALERT_TICKS, cell);
    }

    /// The cell of the attack the guards of `ax`'s village answer now: the alert's, or (a ringing alarm) the village's heart. `None`: all quiet.
    pub(in crate::world) fn vox_guard_alerted(&self, ax: &AnimalCtx) -> Option<(i32, i32, i32)> {
        let vox = self.vox.as_ref().filter(|v| v.cfg.parts.guards && (!v.rt.guard_alert.is_empty() || !v.rt.alarm.is_empty()))?;
        let ri = self.vox_guard_rec(ax)?;
        let rec = &vox.villages[ri];
        if let Some(&(until, cell)) = vox.rt.guard_alert.get(&rec.id) {
            if self.time < until {
                return Some(cell);
            }
        }
        crate::vox_ext::events::alarm_active(vox.rt.alarm.get(&rec.id).copied(), self.time).then_some(rec.center)
    }

    /// The pick of a guard while its village is alert (item 6; the hook of `vox_guard_pick`): a guard that is not geared puts its gear on at once (a quick visit, where
    /// it stands: `PHASE_GEAR` under an alert), asleep or not; every geared one answers the alert at the
    /// cell of the attack (`PHASE_ALERT`), its target goals then do the fighting (VOX-COMBAT: a patrol out comes back too; it went on with its round before). `None`: the guard has no post or no duty system and nothing to change.
    fn vox_alert_pick(&mut self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager, ax: &AnimalCtx, _tod: i32, cell: (i32, i32, i32)) -> Option<(u8, (i32, i32, i32))> {
        let duty = super::duty::duty_applies(cfg, v);
        if duty && v.duty != crate::vox_ext::types::duty::ON {
            let p = v.job?;
            return Some((super::schedule::PHASE_GEAR, (p[0], p[1], p[2])));
        }
        // VOX-COMBAT (playtest 0.7.17): a patrol out beyond the light comes back to defend (it went on with its round before, and the village fell behind it)
        // VOX-COMBAT: attacked from several sides, the guards split over them (each keeps the side it chose)
        let vid = self.vox_guard_rec(ax).and_then(|ri| self.vox.as_ref().map(|w| w.villages[ri].id));
        let cell = match vid {
            Some(vid) => self.vox_alert_cell_for(e, vid, cell),
            None => cell,
        };
        Some((super::schedule::PHASE_ALERT, cell))
    }

    /// What a guard does now (alpha 1: by day at the post; at night a guard with morale and a way out patrols the ring, plan 1.8). With `vox_patrols` (E1): the
    /// guards sleep from `patrol.sleep-start` to `patrol.sleep-end` (in the billet or their bed; it counts as slept), and a member of a patrol musters at the
    /// bell from `patrol.muster-start`. The hook of `vox_pick` for `Prof::Guard`: `(phase, block)`.
    /// `None`: the guard is off duty (alpha 5) and lives the plain villager day.
    pub(in crate::world) fn vox_guard_pick(&mut self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager, ax: &AnimalCtx, tod: i32) -> Option<(u8, (i32, i32, i32))> {
        // VOX-THREATS hook 7c: the watch's look for a threat, and the one guard that runs to fetch the Consul
        if cfg.parts.village_life {
            if let Some(r) = self.vox_threat_guard_pick(e, v, ax, tod) {
                return Some(r);
            }
        }
        // VOX-GUARD-DEFEND-2: a guard within blast range of a creeper steps out of it, before anything else
        if let Some(c) = self.vox_menace_guard_cell(e) {
            return Some((super::schedule::PHASE_POST, c));
        }
        // VOX-HOUSE-SAFETY: one of the two nearest free guards answers a house with a monster in it (or at a door being broken) first, at combat speed
        if !v.bandit {
            if let Some(c) = self.vox_menace_answer_cell(e) {
                return Some((super::schedule::PHASE_ALERT, c));
            }
        }
        // VOX-DOOR-WARDEN hook: during an alarm a warden holds the doorway of a house with children; VOX-RALLY hook: a guard that joined a standing guard stands at its side
        if let Some(c) = self.vox_warden_cell(e.id).or_else(|| self.vox_rally_cell(e.id)) {
            return Some((super::schedule::PHASE_POST, c));
        }
        // VOX-GUARD-TACTICS: a swordsman with a skeleton it cannot walk to stands where the skeleton cannot see it
        if let Some(c) = self.vox_cover_cell(e, ax) {
            return Some((super::schedule::PHASE_POST, c));
        }
        // VOX-TACTICS hook: a guard that just held its wall or its ground watches from there a few seconds
        // (D2: a guard standing its watch answers an alert at once: the watch is for a quiet village)
        if let Some(c) = self.vox_tactics_watch_cell(e.id).filter(|_| self.vox_guard_alerted(ax).is_none()) {
            // (G3, audit 2026-11-18: the watch stands at the cell, it is not work strokes)
            return Some((super::schedule::PHASE_POST, c));
        }
        // playtest 0.7.16 item 6: an attack on the village wakes the guards, who arm quickly and defend (a guard with a post needs the duty system for the gear)
        if !v.bandit {
            if let Some(cell) = self.vox_guard_alerted(ax) {
                if let Some(r) = self.vox_alert_pick(cfg, e, v, ax, tod, cell) {
                    return Some(r);
                }
            }
        }
        let duty = super::duty::duty_applies(cfg, v);
        if duty {
            if let Some(r) = self.vox_duty_pick(cfg, e, v, ax, tod) {
                return Some(r);
            }
        }
        let off = duty && v.duty != crate::vox_ext::types::duty::ON;
        if cfg.parts.village_life {
            if let Some(r) = self.vox_events_guard_pick(cfg, v, ax, tod) {
                return Some(r);
            }
        }
        if off {
            // off duty: in its watch's rest window (`shifts.rs`) a guard sleeps in its billet or its own bed, without one it naps at its post (seated); otherwise the plain day
            if self.vox_guard_resting(cfg, e.uuid, ax, tod) {
                if let Some(r) = Self::vox_rest_pick(v, self.vox_unreach_mask(e.id)) {
                    return Some(r);
                }
            }
            return None;
        }
        Some(self.vox_guard_pick_on(cfg, e, v, ax, tod, duty, false))
    }

    /// The rest of a guard in its watch's rest window: asleep in its billet or its own bed, else napping at its post (the seated pose); none of the two: `None`.
    fn vox_rest_pick(v: &VoxVillager, blocked: u8) -> Option<(u8, (i32, i32, i32))> {
        if let Some(b) = guard_bed(v.guard.as_ref().and_then(|g| g.billet), v.bed, blocked) {
            return Some((super::schedule::PHASE_SLEEP, (b[0], b[1], b[2])));
        }
        v.job.map(|p| (super::schedule::PHASE_POST, (p[0], p[1], p[2])))
    }

    /// The pick of a guard that is on duty (or not under the duty system): the alpha-1/2 day.
    #[allow(clippy::too_many_arguments)]
    fn vox_guard_pick_on(&mut self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager, ax: &AnimalCtx, tod: i32, duty: bool, alert: bool) -> (u8, (i32, i32, i32)) {
        let none = (super::schedule::PHASE_NONE, (0, 0, 0));
        let pos = |p: [i32; 3]| (p[0], p[1], p[2]);
        let g = v.guard.as_ref();
        let morale = g.map_or(cfg.morale_start, |g| g.morale);
        let out = v.report.is_empty() || v.report.iter().any(|r| r.need == Need::GuardOutside && r.state == NeedState::Met);
        let centre = if ax.vil.home_radius >= 0.0 { Some(ax.vil.home) } else { v.bell.map(pos) };
        let patrols = cfg.parts.patrols_on();
        if patrols {
            // (an alert: the guard is up, it does not go back to bed; it answers the alert, not its watch: the caller sends it to the cell)
            if self.vox_guard_resting(cfg, e.uuid, ax, tod) {
                if alert {
                    return none;
                }
                if let Some(r) = Self::vox_rest_pick(v, self.vox_unreach_mask(e.id)) {
                    return r;
                }
                // (no bed and no post, a watch that rests: it neither patrols nor musters now)
                if !self.vox_guard_night_watch(cfg, e.uuid, ax, tod) {
                    return none;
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
        if duty {
            // the watch walks its rounds (playtest 0.7.16 item 5: also at night when the guard does not go out: the post is a brief visit, a guard never stands there)
            return self.vox_day_rounds(cfg, e, v, ax);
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
        // VOX-RALLY hook: the victory pose of the guards, looked at a second later
        self.vox_rally_kill(killer);
        let Some(vox) = self.vox.as_mut() else { return };
        let extra = if witch && vox.cfg.parts.patrols_on() { 1000 } else { 0 };
        *vox.kills.entry(killer).or_insert(0) += 1 + extra;
    }
}

/// The melee damage a guard deals now: the alpha-1/2 damage, or, with the duty system and no weapon in the hand (off duty, or a set without one), the unarmed damage
/// `guard.unarmed-damage` + (level - 1) with the rank's bonus.
pub fn guard_damage(cfg: &VoxConfig, v: &VoxVillager, l: &LivingBase) -> f64 {
    let Some(g) = v.guard.as_ref() else { return damage_of(cfg, v.level, 0, cfg.morale_start) };
    let armed = super::patrols::rank_damage(cfg, v.level, g);
    if l.equipment[0].is_some() || !super::duty::duty_applies(cfg, v) {
        return armed;
    }
    f64::from(cfg.guard_unarmed_damage + (v.level - 1).max(0)) + (armed - damage_of(cfg, v.level, g.weapon_tier, g.morale))
}

/// A new guard's record.
pub fn new_guard(cfg: &VoxConfig, day: i64) -> VoxGuardState {
    VoxGuardState { morale: cfg.morale_start, hired: day, ..Default::default() }
}

/// P2-8: the bed a guard sleeps in: its billet, else its own bed; once the walk to it was given up (`unreach::BED`) the other of the two, else none (the guard goes on
/// with the rest of its day, it does not stand where it gave up).
pub fn guard_bed(billet: Option<[i32; 3]>, bed: Option<[i32; 3]>, blocked: u8) -> Option<[i32; 3]> {
    if blocked & super::walk::unreach::bit(super::walk::unreach::BED) == 0 {
        return billet.or(bed);
    }
    let first = billet.or(bed)?;
    // (the billet was the first choice; the own bed is the way out, and the other way round)
    [billet, bed].into_iter().flatten().find(|b| *b != first)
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

    fn guard(cfg: &VoxConfig, patrol: u8) -> VoxVillager {
        let mut v = VoxVillager::fresh(-1);
        v.prof = Prof::Guard;
        let mut g = new_guard(cfg, 0);
        g.patrol = patrol;
        v.guard = Some(g);
        v
    }

    #[test]
    fn a_guard_loses_morale_after_two_dawns_without_a_kill_and_a_kill_resets_the_count() {
        let mut w = World::new(true);
        w.difficulty = 2;
        let cfg = std::sync::Arc::new(VoxConfig::default());
        let mut v = guard(&cfg, 1);
        let morale = |v: &VoxVillager| v.guard.as_ref().unwrap().morale;
        dawn_of(&cfg, &mut w, &mut v);
        assert_eq!((morale(&v), v.guard.as_ref().unwrap().dry), (50, 1), "one dry dawn costs nothing");
        // a kill resets the count
        v.guard.as_mut().unwrap().killed = true;
        dawn_of(&cfg, &mut w, &mut v);
        assert_eq!((morale(&v), v.guard.as_ref().unwrap().dry, v.guard.as_ref().unwrap().killed), (50, 0, false));
        dawn_of(&cfg, &mut w, &mut v);
        dawn_of(&cfg, &mut w, &mut v);
        assert_eq!(morale(&v), 50 - cfg.morale_dawn_loss, "the second dry dawn in a row");
        // the patrol survives 2 kill-less nights from the start (50 -> 35 at the second dawn, still >= 30), and the next two take it below
        let mut v = guard(&cfg, 1);
        for _ in 0..2 {
            dawn_of(&cfg, &mut w, &mut v);
        }
        assert!(super::super::patrols::eligible(&cfg, v.guard.as_ref().unwrap()));
        for _ in 0..2 {
            dawn_of(&cfg, &mut w, &mut v);
        }
        assert_eq!(morale(&v), 50 - 2 * cfg.morale_dawn_loss);
        assert!(!super::super::patrols::eligible(&cfg, v.guard.as_ref().unwrap()));
        // a night that does not count (Peaceful freezes at 50; a night kept inside leaves the count)
        w.difficulty = 0;
        dawn_of(&cfg, &mut w, &mut v);
        assert_eq!(morale(&v), 50);
        // `morale.dry-nights` 1: every dawn
        w.difficulty = 2;
        let one = std::sync::Arc::new(VoxConfig { morale_dry_nights: 1, ..Default::default() });
        let mut v = guard(&one, 1);
        dawn_of(&one, &mut w, &mut v);
        assert_eq!(morale(&v), 50 - one.morale_dawn_loss);
    }
}
