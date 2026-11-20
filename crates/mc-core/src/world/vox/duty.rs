//! VOX guard duty (alpha 5, A5-1; ALPHA5 1.2): `off -> gearing (at the post) -> on -> ungearing (at the post) -> off`. The post is a brief visit, not a place to stand. A guard is
//! on duty through the night watch, the day watch (a rota: `duty.day-watch-share` of the village's guards, a different third each day), the muster of the full moon and any
//! alarm its post is near enough for; off duty it lives the plain villager day with its arms folded and no armour. The watch rota is `vox_ext::work::on_watch`
//! over the guards the village counted at its last dawn (`VoxVillage::guard_watch`); the gear moves between the guard's body and its post's store (`gear.rs`).
//! Everything is gated by `vox-village-work` and `vox-guards`, and a guard without a post has no duty (it keeps today's always-geared way).

use super::schedule::{vox_mut, PHASE_GEAR, PHASE_WORK};
use super::*;
use crate::entity::{EntityBase, LivingBase};
use crate::vox_ext::types::duty;
use crate::vox_ext::{beats, work};
use crate::world::ai::Navigation;

/// The duty state a guard has with no rota or no `vox-guards`: what every save starts with.
pub const DEFAULT_DUTY: u8 = duty::OFF;

/// The target range (the follow range) of a guard off duty / on duty (`guards.rs`: 10 / 20, the playtest of 0.7.16 asked for a slight increase over 8 / 16).
pub use super::guards::{OFF_DUTY_RANGE, ON_DUTY_RANGE};

/// Whether the guard `v` is under the duty system: the work switch, the guards, and a post to gear up at.
pub fn duty_applies(cfg: &VoxConfig, v: &VoxVillager) -> bool {
    cfg.parts.work && cfg.parts.guards && v.prof == Prof::Guard && !v.bandit && v.job.is_some()
}

impl World {
    /// Whether the alarm of the guard's village rings now.
    pub(in crate::world) fn vox_alarm_here(&self, ax: &AnimalCtx) -> bool {
        let Some(vox) = self.vox.as_ref().filter(|v| !v.rt.alarm.is_empty()) else { return false };
        let Some(ri) = self.vox_guard_rec(ax) else { return false };
        crate::vox_ext::events::alarm_active(vox.rt.alarm.get(&vox.villages[ri].id).copied(), self.time)
    }

    /// Whether the guard should be on duty now (the day's rota, the night watch, the full moon, an alarm). Cheap: a few comparisons and one rank over the village's guards
    /// (a handful), run by the schedule pick every 10 ticks.
    pub(in crate::world) fn vox_duty_wanted(&self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager, ax: &AnimalCtx, tod: i32) -> bool {
        let Some(post) = v.job else { return true };
        // item 6: an attack on the village wants every guard armed, wherever its post is
        if self.vox_guard_alerted(ax).is_some() {
            return true;
        }
        if self.vox_alarm_here(ax) {
            if v.duty == duty::ON {
                return true;
            }
            let (dx, dz) = (e.x - f64::from(post[0]) - 0.5, e.z - f64::from(post[2]) - 0.5);
            let r = f64::from(cfg.duty_gear_range);
            return dx * dx + dz * dz <= r * r;
        }
        let day = self.day_time / 24000;
        let night = tod >= cfg.patrol_muster_start && tod < cfg.guard_patrol_end;
        if cfg.parts.patrols_on() {
            // the guard shifts (`shifts.rs`): a resting guard is ungeared (in its bed, or napping at its post); the night watch is on duty through the night, the day watch
            // holds the day (its rota); the night watch is off duty by day
            if self.vox_guard_resting(cfg, e.uuid, ax, tod) {
                return false;
            }
            return if night { self.vox_guard_night_watch(cfg, e.uuid, ax, tod) } else { self.vox_day_watch_duty(cfg, e.uuid, ax, tod) };
        }
        let list = self.vox_guard_rec(ax).and_then(|ri| self.vox.as_ref().map(|w| &w.villages[ri].guard_watch));
        let mine = beats::uuid_hash(e.uuid);
        match list.and_then(|l| l.iter().position(|h| *h == mine).map(|i| (l, i))) {
            Some((l, i)) => work::on_watch(cfg, l, i, day, night, work::day_kind(cfg, day)),
            // (a guard hired since the dawn count: on duty until the next one)
            None => true,
        }
    }

    /// The duty part of a guard's pick (`vox_guard_pick`): `Some((PHASE_GEAR, post))` while a gear visit is due or under way, else `None` (the caller goes on with the guard's
    /// day: on duty its watch, off duty the plain villager day).
    pub(in crate::world) fn vox_duty_pick(&self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager, ax: &AnimalCtx, tod: i32) -> Option<(u8, (i32, i32, i32))> {
        let post = v.job?;
        let want = self.vox_duty_wanted(cfg, e, v, ax, tod);
        // VOX-COMBAT (item 17): a change of the gear is committed for a while (an alert arms at once; no gear comes off in a fight)
        let change = (v.duty == duty::ON) != want && self.vox_gear_change_allowed(e, ax, v.duty == duty::ON, want, self.vox_guard_alerted(ax).is_some());
        if matches!(v.duty, duty::GEARING | duty::UNGEARING) || change {
            // (a post that cannot be reached: the visit is done where the guard stands, `vox_duty_gave_up`)
            let spot = self.vox_gear_spot(v, ax).unwrap_or(post);
            return Some((PHASE_GEAR, (spot[0], spot[1], spot[2])));
        }
        None
    }

    /// Playtest 0.7.16 item 5: where the gear visit is made: the one post of the guard's patrol (picked at the muster, `rt.patrol_post`), so the patrol gears up together;
    /// `None` for a guard in no patrol or after a reload (its own post). The gear itself stays in the guard's own post's store.
    pub(in crate::world) fn vox_gear_spot(&self, v: &VoxVillager, ax: &AnimalCtx) -> Option<[i32; 3]> {
        let g = v.guard.as_ref().filter(|g| g.patrol != 0)?;
        let vox = self.vox.as_ref().filter(|x| !x.rt.patrol_post.is_empty())?;
        let ri = ax.vil.village.and_then(|a| self.vox_rec_of_arena(a))?;
        vox.rt.patrol_post.get(&(vox.villages[ri].id, g.patrol)).copied()
    }

    /// The day watch's round: every `duty.round-ticks` ticks a new waypoint among the heart (the bell, else the village centre) and the village doors, chosen by a hash of the
    /// guard, the slot and the day. One cheap pick; the walk goes through the A4-5 path budget like any other.
    pub(in crate::world) fn vox_round_waypoint(&self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager, ax: &AnimalCtx, shift: u64) -> Option<(i32, i32, i32)> {
        let a = ax.vil.village?;
        let village = self.villages.arena.get(a)?;
        let heart = v.bell.map_or(village.center, |b| (b[0], b[1], b[2]));
        let n = village.doors.len() + 1;
        let slot = (self.day_time / i64::from(cfg.duty_round_ticks.max(1))) as u64 + shift;
        let h = beats::mix(beats::uuid_hash(e.uuid), slot.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let k = (h % n as u64) as usize;
        if k == 0 {
            return Some(heart);
        }
        let d = self.villages.doors.get(village.doors[k - 1])?;
        Some((d.x - d.indoors_offset_x, d.y, d.z - d.indoors_offset_z))
    }

    /// The goal tick of `PHASE_GEAR`, the guard standing at its post: it starts the visit (`gearing` / `ungearing`), counts `duty.gear-ticks` ticks (the goal's `repath` is the
    /// timer) and then moves the gear and takes the new state. Returns whether the visit just ended (the goal then asks the pick at once what is next: an ended visit must not
    /// start the opposite one by itself).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_gear_visit_tick(&mut self, cfg: &VoxConfig, e: &EntityBase, l: &mut LivingBase, nav: &mut Navigation, ax: &mut AnimalCtx, post: (i32, i32, i32), timer: &mut i32) -> bool {
        nav.path = None;
        let Some(d) = ax.vil.vox.as_deref().map(|v| v.duty) else { return false };
        match d {
            duty::OFF | duty::ON => {
                vox_mut(ax).duty = if d == duty::ON { duty::UNGEARING } else { duty::GEARING };
                // (item 6: a guard woken by an attack puts its gear on quickly)
                *timer = if d == duty::OFF && self.vox_guard_alerted(ax).is_some() { super::guards::ALERT_GEAR_TICKS.min(cfg.duty_gear_ticks) } else { cfg.duty_gear_ticks };
            }
            _ => {
                *timer -= 1;
                if *timer <= 0 {
                    // (the gear is kept in the guard's own post's store; the visit may have been made at the patrol's post)
                    let own = ax.vil.vox.as_deref().and_then(|v| v.job).unwrap_or([post.0, post.1, post.2]);
                    self.vox_gear_finish(cfg, e, l, ax, own);
                    return true;
                }
            }
        }
        false
    }

    /// The visit ends (or, with the post out of reach, never starts): the gear goes on from the post's store or back into it, the sound plays, the state is taken.
    pub(in crate::world) fn vox_gear_finish(&mut self, cfg: &VoxConfig, e: &EntityBase, l: &mut LivingBase, ax: &mut AnimalCtx, post: [i32; 3]) {
        let up = ax.vil.vox.as_deref().is_some_and(|v| v.duty != duty::UNGEARING && v.duty != duty::ON);
        let night = {
            let tod = (self.day_time % 24000) as i32;
            tod >= cfg.patrol_muster_start && tod < cfg.guard_patrol_end
        };
        let village = ax.vil.village.and_then(|a| self.vox_rec_of_arena(a));
        let v = vox_mut(ax);
        // H2 (F7): a guard that gears up in the night, or takes its gear off after the muster began, was on duty this night (the dawn takes the wear)
        // (the day watch ungears when the muster begins, before any patrol: no night's wear for it)
        if (up && night) || (!up && (self.day_time % 24000) as i32 >= cfg.guard_patrol_start) {
            v.flags |= crate::vox_ext::types::flag::NIGHT_DUTY;
        }
        if up {
            self.vox_gear_up(cfg, l, v, post, village, night);
            v.duty = duty::ON;
            // (VOX-COMBAT item 20: the detection range by level)
            l.follow_base = super::combat::detect_range(v.level);
        } else {
            self.vox_gear_down(cfg, l, v, post);
            v.duty = duty::OFF;
            l.follow_base = OFF_DUTY_RANGE;
        }
        self.vox_gear_changed(e.id);
        self.living_sound(e, crate::villager_sound::tagged(crate::villager_sound::Kind::Guards, "mob.horse.armor"), 0.5, 1.0);
    }

    /// The post cannot be reached (`walk.giveup`): the guard takes or leaves its gear where it stands (the store is a record, not a place).
    pub(in crate::world) fn vox_duty_gave_up(&mut self, cfg: &VoxConfig, e: &EntityBase, l: &mut LivingBase, ax: &mut AnimalCtx) {
        let Some(post) = ax.vil.vox.as_deref().and_then(|v| v.job) else { return };
        if ax.vil.vox.as_deref().is_some_and(|v| v.duty == duty::OFF || v.duty == duty::ON) {
            let d = ax.vil.vox.as_deref().map_or(duty::OFF, |v| v.duty);
            vox_mut(ax).duty = if d == duty::ON { duty::UNGEARING } else { duty::GEARING };
        }
        self.vox_gear_finish(cfg, e, l, ax, post);
    }

    /// The guard's phase for a watch on duty by day: round to the waypoint of this slot, else stand at the post.
    pub(in crate::world) fn vox_day_rounds(&self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager, ax: &AnimalCtx) -> (u8, (i32, i32, i32)) {
        // (P2-8: a waypoint that was given up (the walk of a round counts as `JOB`, or `OTHER`) hands over to the next slot's one)
        let blocked = self.vox_unreach_mask(e.id);
        let shift = u64::from(blocked & (super::walk::unreach::bit(super::walk::unreach::JOB) | super::walk::unreach::bit(super::walk::unreach::OTHER)) != 0);
        match self.vox_round_waypoint(cfg, e, v, ax, shift) {
            Some(w) => (PHASE_WORK, w),
            None => v.job.map_or((super::schedule::PHASE_NONE, (0, 0, 0)), |j| (PHASE_WORK, (j[0], j[1], j[2]))),
        }
    }
}
