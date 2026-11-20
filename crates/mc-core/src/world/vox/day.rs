//! VOX alpha 5 (A5-6): the village's day beyond the five phases (`docs/extensions/villagers/ALPHA5.md` user answers, `docs/decisions/pending/village-life-review.md`). The pure
//! rules are `vox_ext/frame.rs` (profession hours, the elder's short day, the moon week's rest day and early full-moon night) and `vox_ext/work.rs` (`duty_of_day`); this file
//! applies them to the schedule pick. Everything is behind `vox-village-work` (and the beats part for the shows); off, the alpha-4 day runs byte for byte.
//!
//! * `vox_frame_st`: the villager's clock in the village's frame (the schedule pick reads it, so the beats follow).
//! * `vox_child_shadow`: on about every second day a child follows a worker through the work window (it stands at the worker's station and watches, as the nitwit does).
//! * `vox_duty_visit`: the duty of the day of a shepherd / leatherworker (fitting), toolsmith (tool round), mason (wall walk) and the Consul (rounds): in the last slot of
//!   the work window, once worked, a walk to another worker's station.
//! * `vox_baby_age` / `vox_guard_asleep`: babies take `growth.baby-ticks` to grow up; the guards sleep in after a full-moon night.
//!
//! The shows follow the beats' rules: a player within `beats.player-range` (no audience, no show), one cached target per slot (`rt.beats.cur`), no per-tick scan, no `Random`.

use super::schedule::PHASE_BEAT;
use super::*;
use crate::vox_ext::beats::{self as b, Cur, DEAD, K_WATCH};
use crate::vox_ext::types::flag;
use crate::vox_ext::work::DayDuty;
use crate::vox_ext::{frame, work};

type Pick = (u8, (i32, i32, i32));

impl World {
    /// The village's frame clock for a villager whose own clock reads `st` (see `frame::frame_time`); `st` itself with `vox-village-work` off.
    pub(in crate::world) fn vox_frame_st(&self, cfg: &VoxConfig, v: &VoxVillager, st: i32) -> i32 {
        if !cfg.parts.work {
            return st;
        }
        frame::frame_time(cfg, v.prof, v.level, work::day_kind(cfg, self.day_time / 24000), st)
    }

    /// A child's frame clock (play all day on a rest day, bed early on a full-moon night).
    pub(in crate::world) fn vox_child_st(&self, cfg: &VoxConfig, st: i32) -> i32 {
        if !cfg.parts.work {
            return st;
        }
        frame::child_frame_time(cfg, work::day_kind(cfg, self.day_time / 24000), st)
    }

    /// Whether a guard's sleep window runs at `tod`: the plain window (`patrol.sleep-start` to `patrol.sleep-end`) and, the morning after a full moon, until
    /// `moon.full-sleep-until`.
    #[cfg(test)]
    pub(in crate::world) fn vox_guard_asleep(&self, cfg: &VoxConfig, tod: i32) -> bool {
        tod >= cfg.patrol_sleep_start || tod < cfg.patrol_sleep_end || (cfg.parts.work && frame::guards_sleep_in(cfg, self.day_time / 24000, tod))
    }

    /// The age a newborn villager starts at: `-24000` as in 1.6.4, `-growth.baby-ticks` (babies grow up slower than most mobs) under `vox-village-work`.
    pub(in crate::world) fn vox_baby_age(&self) -> i32 {
        match self.vox.as_ref() {
            Some(w) if w.cfg.parts.work => work::baby_growth_age(&w.cfg),
            _ => -24000,
        }
    }

    fn day_cur(&self, id: u64, key: u64) -> Option<Cur> {
        self.vox.as_ref()?.rt.beats.cur.get(&id).copied().filter(|c| c.key == key)
    }

    fn day_set(&mut self, id: u64, c: Cur) {
        if let Some(v) = self.vox.as_mut() {
            v.rt.beats.prune();
            v.rt.beats.cur.insert(id, c);
        }
    }

    fn day_pick(c: Cur) -> Option<Pick> {
        (c.pt != DEAD).then_some((PHASE_BEAT, (c.pt[0], c.pt[1], c.pt[2])))
    }

    /// A child on a shadow day (`work::duty_of_day`) follows a worker: in the work window outside its play windows it stands at the station of a worker near it, picked
    /// by a hash once per slot, and watches. `None` when it is not a shadow day, nobody is looking, it rains, or no worker has a station near (the plain child day runs).
    pub(in crate::world) fn vox_child_shadow(&mut self, cfg: &VoxConfig, e: &EntityBase, st: i32) -> Option<Pick> {
        if cfg.beats_player_range <= 0 || st < cfg.schedule_work_start || st >= cfg.schedule_gather_start || b::in_play(cfg, st) {
            return None;
        }
        let day = self.day_time / 24000;
        let uh = b::uuid_hash(super::rules::vox_key(e));
        if work::duty_of_day(Prof::Unemployed, true, uh, day) != DayDuty::Shadow || (cfg.life_rain && self.is_raining()) {
            return None;
        }
        self.nearest_audience(e.x, e.y, e.z, cfg.beats_player_range as f64)?;
        let slot = (st / cfg.beats_slot_ticks.max(1)) as u64;
        let key = b::mix(b::mix(uh, day as u64 ^ 0x5AD0_C417), slot + 1);
        if let Some(c) = self.day_cur(e.id, key) {
            return Self::day_pick(c);
        }
        // the workers near it with a station (a hired guard is on its own rounds, a bandit is no teacher): one entity query a slot, only with an audience
        let mut posts: Vec<[i32; 3]> = Vec::new();
        for id in self.vox_villagers_near(e.x, e.y, e.z, 24.0, 12.0) {
            let Some(Entity::PathMob(m)) = self.entity_map.get(&id) else { continue };
            if m.age < 0 {
                continue;
            }
            if let Some(v) = m.vil.vox.as_deref() {
                if let (Some(job), true) = (v.job, crate::vox_ext::prof::trades(v.prof) && !matches!(v.prof, Prof::Guard)) {
                    posts.push(job);
                }
            }
        }
        posts.sort_unstable();
        posts.dedup();
        let pt = if posts.is_empty() { DEAD } else { posts[(b::mix(key, 7) % posts.len() as u64) as usize] };
        let c = Cur { key, pt, kind: K_WATCH, aim: DEAD };
        self.day_set(e.id, c);
        Self::day_pick(c)
    }

    /// The duty of the day of a villager that has worked today (`WORKED`): in the last slot of its work window a fitting, tool round, wall walk or round is a visit to the
    /// station of another worker near its own. `picked` is the schedule's pick; a beat already under way, no audience or any other duty leave it as it is.
    pub(in crate::world) fn vox_duty_visit(&mut self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager, st: i32, picked: Pick) -> Pick {
        if !cfg.parts.work || cfg.beats_player_range <= 0 || picked.0 == PHASE_BEAT || v.flags & flag::WORKED == 0 || (cfg.life_rain && self.is_raining()) {
            return picked;
        }
        let day = self.day_time / 24000;
        let slot = cfg.beats_slot_ticks.max(1);
        let end = frame::work_end(cfg, v.prof, v.level, work::day_kind(cfg, day));
        if st < cfg.schedule_work_start || st >= end || st < end - slot {
            return picked;
        }
        let uh = b::uuid_hash(super::rules::vox_key(e));
        if !matches!(work::duty_of_day(v.prof, false, uh, day), DayDuty::Fitting | DayDuty::ToolRound | DayDuty::WallWalk | DayDuty::Rounds) {
            return picked;
        }
        let key = b::mix(b::mix(uh, day as u64 ^ 0xD017_1517), 0xFEED);
        if let Some(c) = self.day_cur(e.id, key) {
            return Self::day_pick(c).unwrap_or(picked);
        }
        if self.nearest_audience(e.x, e.y, e.z, cfg.beats_player_range as f64).is_none() {
            return picked;
        }
        let (ax, ay, az) = v.job.map_or_else(|| Self::vox_cell_of(e), |j| (j[0], j[1], j[2]));
        let mut posts: Vec<[i32; 3]> = self.vox_poi_near(ax, ay, az, 24, 12, |id| Prof::for_workstation(id).is_some()).iter().map(|p| [p.x, p.y, p.z]).filter(|p| Some(*p) != v.job).collect();
        posts.sort_unstable();
        posts.dedup();
        let pt = if posts.is_empty() { DEAD } else { posts[(b::mix(key, 11) % posts.len() as u64) as usize] };
        let c = Cur { key, pt, kind: K_WATCH, aim: DEAD };
        self.day_set(e.id, c);
        Self::day_pick(c).unwrap_or(picked)
    }

    /// Whether the villager sits at the gathering instead of loitering: an elder (a Master) has its seat there, and the librarian on its reading day reads to whoever
    /// comes by.
    pub(in crate::world) fn vox_gather_seat(&self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager) -> bool {
        if !cfg.parts.work {
            return false;
        }
        work::is_elder(v) || (v.prof == Prof::Librarian && work::duty_of_day(v.prof, false, b::uuid_hash(super::rules::vox_key(e)), self.day_time / 24000) == DayDuty::Reading)
    }
}

#[cfg(test)]
#[path = "day_tests.rs"]
mod day_tests;
