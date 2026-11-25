//! VOX places P4 (`docs/extensions/villagers/PLACES.md` section 6, audit F8): who comes to a gathering. The user's rule: gatherings are attended "most, by need". Everyone
//! comes unless busy with urgent work; the seats of the area do the rest (past them a villager gets `Full` and keeps its day). No random thinning, no text: who is away shows
//! only by where the villager stands and walks.
//!
//! A villager is away from a gathering (the gather, the meal, a show) when
//! - it is hurt (below half its health, `flag::HURT_NOW`): it goes home, to its bed (the meal it eats there, `schedule.rs` `PHASE_MEAL` at the bed, review R1);
//! - (the guard-on-duty check below comes before the funeral and meal exemptions: a guard on duty misses those too; its own pick, `vox_guard_pick`, runs first anyway)
//! - it is a guard on duty (the garrison at an alarm is its own pick, `events.rs`);
//! - the gathering is a gather or a show other than a funeral and it has goods in hand (a delivery walk), a farmer's fields are ripe or dry, or a fisherman is landing
//!   its catch: it stays at its work. (The meal is eaten at the plaza from the pocket or the station's store, `vox_meal`, so work keeps nobody from it: a villager that
//!   never reached the meal would never get its `ATE` flag.)
//!
//! VOX places P6: outside the gatherings a hurt villager rests at its bed through the work hours too (`vox_sick_pick`).
//!
//! (A mason on its scaffold and a carrier are picked before any gathering by their own overrides, `schedule.rs` `vox_override_pick`; the CARRY rule of the gather stays in
//! `vox_meet_pick`.)

use super::*;
use crate::vox_ext::events::show_kind;
use crate::vox_ext::types::{duty, flag};

/// Ticks of rest at the bed for one health (audit M1): 20 health in 12000 ticks, a night's sleep from near death.
pub const REST_HEAL_TICKS: i64 = 600;

/// Which gathering a villager is asked to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gathering {
    Gather,
    Meal,
    /// A show of this kind (`show_kind`).
    Show(u8),
}

/// Why a villager is away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Away {
    /// Urgent work: it keeps its own day (the work pick).
    Busy,
    /// Hurt: it goes home.
    Home,
}

impl World {
    /// Whether the villager stays away from the gathering, and why (`None`: it comes). Reads only its own record and two lookups of its own tables.
    pub(in crate::world) fn vox_attend(&self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager, g: Gathering) -> Option<Away> {
        if !cfg.parts.village_life || v.bandit {
            return None;
        }
        if v.flags & flag::HURT_NOW != 0 {
            return Some(Away::Home);
        }
        if v.prof == Prof::Guard && v.duty != duty::OFF {
            return Some(Away::Busy);
        }
        // a funeral is for everyone (guards on duty and the hurt apart); the meal is eaten at the plaza (`vox_meal`), so work keeps nobody from it
        if g == Gathering::Show(show_kind::FUNERAL) || g == Gathering::Meal {
            return None;
        }
        if v.to.is_some() {
            return Some(Away::Busy);
        }
        match v.prof {
            Prof::Farmer if cfg.parts.work && v.job.is_some() && self.vox_farm_busy(e.id) => Some(Away::Busy),
            Prof::Fisherman if cfg.parts.work && self.vox_fish_landing(e.id) => Some(Away::Busy),
            _ => None,
        }
    }

    /// VOX places P6, the "sick" need (PLACES.md section 6 rule 4: "hurt or sick: it goes home (bed)"): a hurt villager (`HURT_NOW`, below half its health) does not work through its work
    /// hours: it rests at its bed (`PHASE_EVENT` to the bed, the walk-and-stand the gathering's `Away::Home` uses). It heals there (`vox_rest_heal`, audit M1, user 2026-11-24)
    /// and goes back to work once above half its health. A guard on duty and a villager with no bed or whose walk home was given up keep their day.
    pub(in crate::world) fn vox_sick_pick(&self, cfg: &VoxConfig, v: &VoxVillager, act: super::rules::Activity, blocked: u8) -> Option<(u8, (i32, i32, i32))> {
        if !cfg.parts.village_life || v.bandit || v.flags & flag::HURT_NOW == 0 || act != super::rules::Activity::Work {
            return None;
        }
        if v.prof == Prof::Guard && v.duty != duty::OFF {
            return None;
        }
        let b = v.bed?;
        (blocked & super::walk::unreach::bit(super::walk::unreach::EVENT) == 0).then_some((super::schedule::PHASE_EVENT, (b[0], b[1], b[2])))
    }

    /// Audit M1 (user 2026-11-24: "Heal while resting, and it can be pretty quick to basically by the next day they are full hp"): a villager at rest at its bed regains
    /// 1 health every `REST_HEAL_TICKS` (the sick rest of the work hours, a bed walk of a gathering, the night's sleep). Called every tick by the goal ticks at the bed (`events.rs`
    /// `vox_event_tick`, `sleep.rs` `vox_sleep_tick`): the beat is the villager's own phase of the clock, so a village does not heal in one tick. No healing while an alarm
    /// rings (the walk to the bed of a raid is a flight, not a rest) or off the bed (the callers check the place).
    pub(in crate::world) fn vox_rest_heal(&self, e: &EntityBase, l: &mut LivingBase, ax: &AnimalCtx) {
        let Some(vox) = self.vox.as_ref() else { return };
        if !vox.cfg.parts.village_life || l.health <= 0.0 || l.health >= l.max_health || (self.time + e.id as i64) % REST_HEAL_TICKS != 0 {
            return;
        }
        if !ax.vil.vox.as_deref().is_some_and(|v| !v.bandit) || self.vox_alarm_of(ax) {
            return;
        }
        l.health = (l.health + 1.0).min(l.max_health);
    }

    /// The `HURT_NOW` bit of the villager (every 20 ticks, `eval.rs`): below half its health.
    pub(in crate::world) fn vox_hurt_tick(l: &LivingBase, ax: &mut AnimalCtx) {
        let hurt = l.health > 0.0 && l.health < l.max_health * 0.5;
        if ax.vil.vox.as_deref().is_some_and(|v| (v.flags & flag::HURT_NOW != 0) != hurt) {
            super::schedule::vox_mut(ax).flags ^= flag::HURT_NOW;
        }
    }
}
