//! VOX guard shifts (user 2026-11-19: "it is fine if they do not really sleep, but they still need beds; an easy, intuitive shift-like solution"; branch vox-guard-shifts).
//! The village's guards alternate by their place in `VoxVillage::guard_watch` (the guards counted at the last dawn, sorted by uuid hash): the even places are the NIGHT watch,
//! the odd ones the DAY watch; a guard not on the list (hired since the dawn) and a village's only guard are the night watch. A full-moon night has no shifts (every guard is
//! out, as before; the morning after they all sleep in, `moon.full-sleep-until`).
//! * the night watch gears up at the muster (12000), patrols to `guard.patrol-end` (23000), ungears at the post, walks home and rests in its bed until [`NIGHT_REST_END`]
//!   (about midday; the plain villager day, unarmed, after that);
//! * the day watch holds the day duty (the rota of `duty.day-watch-share` among its own guards), ungears at the muster, goes to bed and rests until the patrol ends;
//! * a resting guard without a bed naps at its post (the seated pose), ungeared; an alert or the alarm wakes both watches (`guards.rs`).
//!
//! Consts in code, no setting; only with `vox-patrols` (the old sleep window was its part too). Nothing here is saved.

use super::*;
use crate::vox_ext::work::{self, DayKind};
use crate::vox_ext::{beats, frame};

/// The night watch sleeps in until this time of day (about midday); the guards' own window (`patrol.sleep-end`) ended at 5000.
pub const NIGHT_REST_END: i32 = 6000;

/// Whether the guard with uuid hash `mine` is on the night watch: an even place of the village's guard list, any guard not in it, every guard on a full-moon night.
pub fn is_night_watch(cfg: &VoxConfig, day: i64, tod: i32, list: &[u64], mine: u64) -> bool {
    if tod >= cfg.patrol_muster_start && work::day_kind(cfg, day) == DayKind::FullMoon {
        return true;
    }
    list.iter().position(|h| *h == mine).is_none_or(|i| i % 2 == 0)
}

/// The hashes of the day watch (the odd places of the list, in order).
pub fn day_watch(list: &[u64]) -> Vec<u64> {
    list.iter().enumerate().filter(|(i, _)| i % 2 == 1).map(|(_, h)| *h).collect()
}

/// Whether a guard of the given watch rests at `tod`: the night watch from the end of its patrol to [`NIGHT_REST_END`], the day watch from the muster to the end of the
/// patrol; every guard in the morning after a full moon (`sleep_in`).
pub fn resting(cfg: &VoxConfig, night_watch: bool, tod: i32, sleep_in: bool) -> bool {
    if sleep_in {
        return true;
    }
    if night_watch {
        tod >= cfg.guard_patrol_end || tod < NIGHT_REST_END
    } else {
        tod >= cfg.patrol_muster_start && tod < cfg.guard_patrol_end
    }
}

impl World {
    /// The guards of the villager's village (sorted uuid hashes, counted at the last dawn); empty when it has no village record.
    fn vox_shift_list(&self, ax: &AnimalCtx) -> &[u64] {
        // (VOX-COMBAT item 17: the guard's own village even where the vanilla lookup lost it, at the edge or out on its rounds)
        let ri = self.vox_guard_rec(ax);
        match (ri, self.vox.as_ref()) {
            (Some(ri), Some(w)) => &w.villages[ri].guard_watch,
            _ => &[],
        }
    }

    /// Whether the guard `uuid` of `ax`'s village is on the night watch now.
    pub(in crate::world) fn vox_guard_night_watch(&self, cfg: &VoxConfig, uuid: (i64, i64), ax: &AnimalCtx, tod: i32) -> bool {
        is_night_watch(cfg, self.day_time / 24000, tod, self.vox_shift_list(ax), beats::uuid_hash(uuid))
    }

    /// Whether the guard `uuid` rests now (in its bed, else napping at its post): its watch's rest window. `false` without `vox-patrols`.
    pub(in crate::world) fn vox_guard_resting(&self, cfg: &VoxConfig, uuid: (i64, i64), ax: &AnimalCtx, tod: i32) -> bool {
        if !cfg.parts.patrols_on() {
            return false;
        }
        let sleep_in = cfg.parts.work && frame::guards_sleep_in(cfg, self.day_time / 24000, tod);
        resting(cfg, self.vox_guard_night_watch(cfg, uuid, ax, tod), tod, sleep_in)
    }

    /// Whether the guard is on the day's rota now (outside the night, awake): only the day watch holds the day duty, `duty.day-watch-share` of the village's guards (at
    /// least one while the share is above 0, at most the day watch), a different part each day. The night watch is off duty by day; a guard not on the dawn list is on duty (by day).
    pub(in crate::world) fn vox_day_watch_duty(&self, cfg: &VoxConfig, uuid: (i64, i64), ax: &AnimalCtx, tod: i32) -> bool {
        let list = self.vox_shift_list(ax);
        let mine = beats::uuid_hash(uuid);
        let day = self.day_time / 24000;
        if !list.contains(&mine) {
            // (a guard hired since the dawn count, or a village not counted yet: on duty until the next dawn, as before)
            return true;
        }
        if is_night_watch(cfg, day, tod, list, mine) {
            return false;
        }
        let ours = day_watch(list);
        let Some(idx) = ours.iter().position(|h| *h == mine) else { return false };
        let n = work::watch_count(cfg, list.len(), false, work::day_kind(cfg, day)).min(ours.len());
        work::on_watch_n(&ours, idx, day, n)
    }
}
