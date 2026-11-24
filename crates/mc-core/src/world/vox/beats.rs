//! VOX beats (alpha 3, A3-6; `docs/extensions/villagers/LIVING-VILLAGE.md` section 1, `docs/decisions/pending/vox-a3-6-beats.md`): the small scenes of a village
//! day that make the village look lived in. Under `vox_village_life`, and only while a player is within `beats.player-range` blocks of the villager (no audience,
//! no show: with nobody near the plain schedule runs and nothing here is computed):
//!
//! * **Children** sleep in a bed with the family (the nearest adult's bed) from `schedule.sleep-start` and play in the two play windows of the schedule: every
//!   `beats.child-hop-ticks` the pack runs to a new spot near the bell or the family's bed (tag).
//! * **The nitwit** (it never takes a job) spends its work slots sitting at the bell, watching the workers, or wandering as vanilla does.
//! * **Work beats** (fisherman, shepherd, librarian, cartographer, mason, toolsmith): in a slot of the work window, after the villager worked today, it walks
//!   to the workstation of a partner profession and back.
//! * **Friends** (`vox_beat_friend`, called by the gather goal's loiter step): two villagers whose pair hash is the lowest for both stand together at one spot
//!   by the bell.
//!
//! Alpha 4 (A4-4, `docs/decisions/pending/vox-a4-4-daily-life.md`): the villagers carry the goods of their trade on a work visit (`life.carry`), shelter at home in the rain and
//! skip the gather in thunder (`life.rain`), chatter now and then where two friends stand (`life.chatter`), walk home together after the evening meal
//! (`life.friends-home`) and the children see the dusk patrol off at the bell (`life.dusk-watch`). All of it under the same audience rule and the same caches.
//!
//! Every choice is a hash (`vox_ext::beats`): no `Random` draw. The beat of a villager is cached (`rt.beats.cur`) so its target stays the same through the
//! slot and the schedule goal does not restart; the workstations around an anchor, a child's home and a friend's spot are looked up once a day (the POI index,
//! one entity query), never per tick. Walks go through `vox_walk_to`.

use super::places::{AnchorKey, Ask, Claim, Kind, Prio};
use super::plaza::plaza_key;
use super::schedule::{dist2, vox_mut, PHASE_BEAT, PHASE_GATHER, PHASE_MEAL, PHASE_NONE, PHASE_PLAZA, PHASE_SLEEP, PHASE_WORK};
use super::*;
use crate::vox_ext::beats::{self as b, Cur, Home, Pair, DEAD, K_BED, K_DOOR, K_GATE, K_HOME, K_PLAY, K_SHELTER, K_SIT, K_VISIT, K_WATCH, K_WORK};
use crate::vox_ext::types::{act, flag};
use super::super::ai::{LookControl, Navigation};
use std::collections::HashMap;
use super::super::beds::BED_OFFSETS;

type Pick = (u8, (i32, i32, i32));

/// A villager a free-time slot may pick as the friend to watch or visit.
#[derive(Clone, Copy)]
struct Friend {
    id: u64,
    pos: [i32; 3],
    job: Option<[i32; 3]>,
    bed: Option<[i32; 3]>,
}

// Test counter: how often a beat cache was (re)built (the allocating part: the POI list, the entity query).
#[cfg(test)]
thread_local! {
    pub static BUILDS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

fn built() {
    #[cfg(test)]
    BUILDS.with(|c| c.set(c.get() + 1));
}

fn tup(p: [i32; 3]) -> (i32, i32, i32) {
    (p[0], p[1], p[2])
}

fn pos_hash(p: [i32; 3]) -> u64 {
    b::mix(b::mix(p[0] as u64, p[1] as u64), p[2] as u64)
}

impl World {
    /// A player within `range` blocks of the villager.
    pub(in crate::world) fn vox_beat_player(&self, e: &EntityBase, range: i32) -> bool {
        self.nearest_audience(e.x, e.y, e.z, range as f64).is_some()
    }

    /// The cached beat of a villager when it was made for `key`.
    pub(super) fn beat_cur(&self, id: u64, key: u64) -> Option<Cur> {
        self.vox.as_ref()?.rt.beats.cur.get(&id).copied().filter(|c| c.key == key)
    }

    pub(super) fn beat_set(&mut self, id: u64, c: Cur) {
        if let Some(v) = self.vox.as_mut() {
            v.rt.beats.prune();
            v.rt.beats.cur.insert(id, c);
        }
    }

    /// The beat is over for this key (unreachable, woken): the villager's own schedule runs till the key changes.
    pub(super) fn beat_kill(&mut self, id: u64) {
        if let Some(c) = self.vox.as_mut().and_then(|v| v.rt.beats.cur.get_mut(&id)) {
            c.pt = DEAD;
        }
    }

    /// A cached beat as a pick, or `fallback` when it was given up.
    pub(super) fn beat_pick(c: Cur, fallback: Pick) -> Pick {
        if c.pt == DEAD {
            fallback
        } else {
            (PHASE_BEAT, tup(c.pt))
        }
    }

    /// A standable cell in the ring `rmin..=rmax` (Chebyshev) around `c`, from the hash `h`: the first of 6 candidates that fits.
    pub(super) fn beat_ring_spot(&mut self, c: [i32; 3], h: u64, rmin: i32, rmax: i32) -> Option<[i32; 3]> {
        let span = (2 * rmax + 1) as u64;
        for k in 0..6u64 {
            let hh = b::mix(h, k + 1);
            let dx = (hh % span) as i32 - rmax;
            let dz = ((hh >> 20) % span) as i32 - rmax;
            if dx.abs() < rmin && dz.abs() < rmin {
                continue;
            }
            let (x, z) = (c[0] + dx, c[2] + dz);
            for dy in [0, -1, 1, -2] {
                if self.vox_step_cell_ok(x, c[1] + dy, z) {
                    return Some([x, c[1] + dy, z]);
                }
            }
        }
        None
    }

    /// The first standable cell within `r` blocks (Chebyshev) of `c`, from a start the hash `h` picks (every cell is tried, so `None` means there is none).
    fn beat_ring_scan(&mut self, c: [i32; 3], h: u64, r: i32) -> Option<[i32; 3]> {
        let span = (2 * r + 1) as u64;
        let n = span * span;
        let start = b::mix(h, 0x5CA2_7B11) % n;
        for k in 0..n {
            let i = (start + k) % n;
            let (dx, dz) = ((i % span) as i32 - r, (i / span) as i32 - r);
            for dy in [0, -1, 1, -2] {
                if self.vox_step_cell_ok(c[0] + dx, c[1] + dy, c[2] + dz) {
                    return Some([c[0] + dx, c[1] + dy, c[2] + dz]);
                }
            }
        }
        None
    }

    /// A standable cell of the meeting area of `bell` from the hash `h` (VOX-LIFE, playtest 0716 item 15: the bell is the area's centre, not a place to stand at): the
    /// ring of 1 block round one of today's spots (`plaza.rs`); without an area the ring cell `rmin..=rmax` beside the bell (the alpha-3 beats).
    pub(super) fn beat_area_spot(&mut self, bell: [i32; 3], h: u64, rmin: i32, rmax: i32) -> Option<[i32; 3]> {
        // (the area is built on the ask when the village-work switch is on: once a day, the dawn slot's flood)
        let cfg = self.vox.as_ref().map(|v| v.cfg.clone())?;
        if cfg.parts.work {
            self.plaza_ensure(&cfg, bell, self.day_time / 24000);
        }
        let spot = self
            .vox
            .as_ref()
            .and_then(|v| v.rt.plazas.get(&super::plaza::plaza_key(bell)))
            .filter(|p| p.heart == bell && !p.spots.is_empty())
            .map(|p| p.spots[(b::mix(h, 0xA2EA_5B07) % p.spots.len() as u64) as usize]);
        match spot {
            // (VOX places P2, audit F2: the cells round the spot; none standable is no spot, never the spot's own cell for everybody)
            Some(s) => self.beat_ring_spot(s, h, 0, 1).or_else(|| self.beat_ring_scan(s, h, 1)),
            // (no area: no open ground round the bell, or no village-work switch: the alpha-3 ring `rmin..=rmax` beside it)
            None => self.beat_ring_spot(bell, h, rmin, rmax),
        }
    }

    /// The workstations around an anchor (a job site or a bell), looked up once a day from the POI index (no block scan).
    fn beat_points(&mut self, anchor: [i32; 3], day: i64, radius: i32) {
        if self.vox.as_ref().and_then(|v| v.rt.beats.points.get(&anchor)).is_some_and(|(d, _)| *d == day) {
            return;
        }
        built();
        let found = self.vox_poi_near(anchor[0], anchor[1], anchor[2], radius, 24, |id| Prof::for_workstation(id).is_some());
        let mut list: Vec<(u16, [i32; 3])> = found.iter().take(48).map(|p| (p.id, [p.x, p.y, p.z])).collect();
        list.sort_unstable_by_key(|(_, p)| *p);
        if let Some(v) = self.vox.as_mut() {
            v.rt.beats.prune();
            v.rt.beats.points.insert(anchor, (day, list));
        }
    }

    /// A child's home of the day: the nearest bell and the bed of the nearest adult (the family), looked up once a day.
    pub(super) fn beat_home(&mut self, cfg: &VoxConfig, e: &EntityBase, day: i64) -> Home {
        if let Some(h) = self.vox.as_ref().and_then(|v| v.rt.beats.homes.get(&e.id)).filter(|h| h.day == day) {
            return *h;
        }
        built();
        let (ex, ey, ez) = Self::vox_cell_of(e);
        let bell = self.vox_nearest_bell(ex, ey, ez, 48);
        let mut bed: Option<(f64, [i32; 3])> = None;
        for id in self.vox_villagers_near(e.x, e.y, e.z, cfg.beats_family_bed_radius as f64, 12.0) {
            let Some(Entity::PathMob(m)) = self.entity_map.get(&id) else { continue };
            if m.age < 0 {
                continue;
            }
            let Some(p) = m.vil.vox.as_deref().and_then(|v| v.bed) else { continue };
            let d = (m.base.x - e.x).powi(2) + (m.base.z - e.z).powi(2);
            match bed {
                Some((best, _)) if best <= d => {}
                _ => bed = Some((d, p)),
            }
        }
        let home = Home { day, bell, bed: bed.map(|(_, p)| p) };
        if let Some(v) = self.vox.as_mut() {
            v.rt.beats.prune();
            v.rt.beats.homes.insert(e.id, home);
        }
        home
    }

    /// The beats of an adult (`vox_pick`'s last step, under `vox_village_life`): the nitwit's loafing and the work visits replace the schedule's pick `base`
    /// while their slot is on; anything else is `base`.
    pub(in crate::world) fn vox_beat_adult(&mut self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager, st: i32, base: Pick) -> Pick {
        if cfg.beats_player_range <= 0 {
            return base;
        }
        let day = self.day_time / 24000;
        let uh = b::uuid_hash(super::rules::vox_key(e));
        // (A4-4) friends walk home together; the rain sends the outdoor beats and the wanderers home
        if let Some(p) = self.beat_home_together(cfg, e, v, day, uh, base) {
            return p;
        }
        if let Some(p) = self.beat_rain(cfg, e, v, st, day, uh, base) {
            return p;
        }
        if v.prof == Prof::Nitwit {
            if base.0 != PHASE_NONE || st < cfg.schedule_work_start || st >= cfg.schedule_gather_start {
                return base;
            }
            return self.beat_nitwit(cfg, e, v, st, day, uh, base);
        }
        if base.0 == PHASE_WORK && v.flags & flag::WORKED != 0 && !b::partners(v.prof).is_empty() {
            return self.beat_work(cfg, e, v, st, day, uh, base);
        }
        // (AI-6) free time: an adult with nothing to do (the morning, a job-less villager's work hours) has a place to be
        self.beat_free(cfg, e, v, st, day, uh, base)
    }

    /// Free time (AI-6, `beats.free-chance`): in a wander window (the schedule has no pick: `Activity::Wander`, or the work hours of a villager without a job) a slot that the
    /// hash gives a beat sends the adult to one of four places, the nitwit's beat kinds for everyone: the own door (it stands inside looking out), the bell (it sits down near
    /// it), a friend at work (it stands at the friend's station and watches) or a friend's door (it stands before it). The scene is the slot hash's; one that has no place (no
    /// door, no bell, nobody at work) hands over to the next, and when none has one the vanilla wander runs. Only with an audience; nothing is saved; one entity query when
    /// the slot starts (children follow workers instead, `vox_child_shadow`).
    #[allow(clippy::too_many_arguments)]
    fn beat_free(&mut self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager, st: i32, day: i64, uh: u64, base: Pick) -> Pick {
        if base.0 != PHASE_NONE || st >= cfg.schedule_gather_start || cfg.beats_free_chance <= 0 {
            return base;
        }
        let Some(h) = b::slot_beat(cfg, uh, day ^ 0x0F4E_E71E, st, 0, cfg.beats_free_chance) else { return base };
        if !self.vox_beat_player(e, cfg.beats_player_range) {
            return base;
        }
        if let Some(c) = self.beat_cur(e.id, h) {
            return Self::beat_pick(c, base);
        }
        // (not counted by `built()`: a free-time slot decides once when it starts, and a slot is never decided twice in play)
        let mut friends: Option<Vec<Friend>> = None;
        let mut c = Cur { key: h, pt: DEAD, kind: K_SIT, aim: DEAD };
        for rot in 0..4 {
            let kind = b::free_kind(h, rot);
            if let Some((pt, aim)) = self.beat_free_scene(cfg, e, v, st, h, kind, &mut friends) {
                c = Cur { key: h, pt, kind, aim };
                break;
            }
        }
        self.beat_set(e.id, c);
        Self::beat_pick(c, base)
    }

    /// The place of one free-time scene: the cell to stand on and the block to look at (`DEAD`: the target itself), or `None` when the village has none.
    #[allow(clippy::too_many_arguments)]
    fn beat_free_scene(&mut self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager, st: i32, h: u64, kind: u8, friends: &mut Option<Vec<Friend>>) -> Option<([i32; 3], [i32; 3])> {
        let (ex, ey, ez) = Self::vox_cell_of(e);
        match kind {
            K_SIT => v.bell.and_then(|bell| self.beat_area_spot(bell, h, 2, 4)).map(|p| (p, DEAD)),
            K_DOOR => {
                let from = v.bed.map_or((ex, ey, ez), |p| (p[0], p[1], p[2]));
                let (inside, outside) = self.beat_door_cells(from, (ex, ey, ez))?;
                // (AI-6 / M10: one cell further in than the cell behind the door, so the doorway stays free for housemates leaving for work)
                let deeper = [inside[0] + (inside[0] - outside[0]) / 2, inside[1], inside[2] + (inside[2] - outside[2]) / 2];
                Some((self.beat_cell(deeper)?, outside))
            }
            _ => {
                if friends.is_none() {
                    *friends = Some(self.beat_free_friends(e));
                }
                let list = friends.as_deref().unwrap_or(&[]);
                if kind == K_WATCH {
                    // (a friend at work: before the work window nobody is)
                    if st < cfg.schedule_work_start {
                        return None;
                    }
                    let n = list.iter().filter(|f| f.job.is_some()).count();
                    if n == 0 {
                        return None;
                    }
                    let job = list.iter().filter_map(|f| f.job).nth(((h >> 40) % n as u64) as usize)?;
                    return Some((job, DEAD));
                }
                if list.is_empty() {
                    return None;
                }
                let f = list[((h >> 40) % list.len() as u64) as usize];
                let from = f.bed.map_or((f.pos[0], f.pos[1], f.pos[2]), |p| (p[0], p[1], p[2]));
                let (inside, outside) = self.beat_door_cells(from, (f.pos[0], f.pos[1], f.pos[2]))?;
                Some((self.beat_cell(outside)?, [inside[0], inside[1], inside[2]]))
            }
        }
    }

    /// The village door nearest to `from` (a bed, else where the villager is): the cell inside and the cell outside it (the village's own door list, no block scan).
    fn beat_door_cells(&self, from: (i32, i32, i32), at: (i32, i32, i32)) -> Option<([i32; 3], [i32; 3])> {
        let vs = &self.villages;
        let a = vs.nearest_village(at.0, at.1, at.2, 32)?;
        let d = vs.doors.get(vs.nearest_door(a, from.0, from.1, from.2)?)?;
        Some(([d.x + d.indoors_offset_x, d.y, d.z + d.indoors_offset_z], [d.x - d.indoors_offset_x, d.y, d.z - d.indoors_offset_z]))
    }

    /// The standable cell at the column of `c` (the feet level, a step down or a step up).
    fn beat_cell(&mut self, c: [i32; 3]) -> Option<[i32; 3]> {
        [0, -1, 1].into_iter().map(|dy| [c[0], c[1] + dy, c[2]]).find(|p| self.vox_step_cell_ok(p[0], p[1], p[2]))
    }

    /// The adults near a villager that a free-time slot may pick a friend from (not bandits; ordered by id): where each stands and its station and bed.
    fn beat_free_friends(&self, e: &EntityBase) -> Vec<Friend> {
        let mut out = Vec::new();
        for id in self.vox_villagers_near(e.x, e.y, e.z, 24.0, 12.0) {
            if id == e.id {
                continue;
            }
            let Some(Entity::PathMob(m)) = self.entity_map.get(&id) else { continue };
            let Some(o) = m.vil.vox.as_deref() else { continue };
            if m.age < 0 || o.prof == Prof::Bandit {
                continue;
            }
            let (x, y, z) = Self::vox_cell_of(&m.base);
            let job = o.job.filter(|_| crate::vox_ext::prof::trades(o.prof) && o.prof != Prof::Guard);
            out.push(Friend { id, pos: [x, y, z], job, bed: o.bed });
        }
        out.sort_unstable_by_key(|f| f.id);
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn beat_work(&mut self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager, st: i32, day: i64, uh: u64, base: Pick) -> Pick {
        let Some(job) = v.job else { return base };
        let Some(h) = b::slot_beat(cfg, uh, day, st, cfg.schedule_work_start, cfg.beats_work_chance) else { return base };
        if !self.vox_beat_player(e, cfg.beats_player_range) {
            return base;
        }
        if let Some(c) = self.beat_cur(e.id, h) {
            return Self::beat_pick(c, base);
        }
        self.beat_points(job, day, cfg.beats_points_radius);
        let of = b::partners(v.prof);
        let ok = |p: &&(u16, [i32; 3])| p.1 != job && b::is_partner_station(p.0, of);
        let pt = match self.vox.as_ref().and_then(|w| w.rt.beats.points.get(&job)) {
            Some((_, pts)) => {
                let n = pts.iter().filter(ok).count();
                if n == 0 {
                    DEAD
                } else {
                    pts.iter().filter(ok).nth(((h >> 40) % n as u64) as usize).map_or(DEAD, |p| p.1)
                }
            }
            None => DEAD,
        };
        let c = Cur { key: h, pt, kind: K_WORK, aim: DEAD };
        self.beat_set(e.id, c);
        Self::beat_pick(c, base)
    }

    #[allow(clippy::too_many_arguments)]
    fn beat_nitwit(&mut self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager, st: i32, day: i64, uh: u64, base: Pick) -> Pick {
        let Some(bell) = v.bell else { return base };
        let Some(h) = b::slot_beat(cfg, uh, day, st, cfg.schedule_work_start, cfg.beats_nitwit_chance) else { return base };
        // a third of the slots it wanders (the vanilla goals)
        let sub = (h >> 48) % 3;
        if sub == 2 || !self.vox_beat_player(e, cfg.beats_player_range) {
            return base;
        }
        if let Some(c) = self.beat_cur(e.id, h) {
            return Self::beat_pick(c, base);
        }
        let (pt, kind) = if sub == 0 {
            (self.beat_area_spot(bell, h, 2, 4).unwrap_or(DEAD), K_SIT)
        } else {
            self.beat_points(bell, day, cfg.beats_points_radius);
            let pt = match self.vox.as_ref().and_then(|w| w.rt.beats.points.get(&bell)) {
                Some((_, pts)) if !pts.is_empty() => pts[((h >> 40) % pts.len() as u64) as usize].1,
                _ => DEAD,
            };
            (pt, K_WATCH)
        };
        let c = Cur { key: h, pt, kind, aim: DEAD };
        self.beat_set(e.id, c);
        Self::beat_pick(c, base)
    }

    /// Rain and thunder (A4-4, `life.rain`; `Some` replaces the pick): in rain no work visit starts (the work itself goes on at its station), and whoever would
    /// wander (a villager without a job, a nitwit, the morning) walks home to its bed and waits there; in thunder the gather at the bell is cancelled the same way
    /// (a villager without a bed does the vanilla goals then). The social need's flag rule of 1 day in 2 covers a cancelled gather. A bell call is not touched.
    #[allow(clippy::too_many_arguments)]
    fn beat_rain(&mut self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager, st: i32, day: i64, uh: u64, base: Pick) -> Option<Pick> {
        if !cfg.life_rain || !self.is_raining() {
            return None;
        }
        if base.0 == PHASE_WORK {
            return Some(base);
        }
        let wander = base.0 == PHASE_NONE && st < cfg.schedule_gather_start;
        let cancelled = matches!(base.0, PHASE_GATHER | PHASE_PLAZA) && self.is_thundering();
        if !(wander || cancelled) || !self.vox_beat_player(e, cfg.beats_player_range) {
            return None;
        }
        let fallback = if cancelled { (PHASE_NONE, (0, 0, 0)) } else { base };
        let Some(bed) = v.bed.filter(|_| self.vox_unreach_mask(e.id) & super::walk::unreach::bit(super::walk::unreach::BED) == 0) else { return Some(fallback) };
        let key = b::mix(uh, b::mix(day as u64, 0x5A17_E5C1));
        if let Some(c) = self.beat_cur(e.id, key) {
            return Some(Self::beat_pick(c, fallback));
        }
        let c = Cur { key, pt: bed, kind: K_SHELTER, aim: DEAD };
        self.beat_set(e.id, c);
        Some(Self::beat_pick(c, fallback))
    }

    /// Friends walk home together (A4-4, `life.friends-home`): from 300 ticks before the sleep start (plain clock, so both leave together whatever their own
    /// offsets) to 300 after it a villager that has eaten (or is not in bed yet) with a friend of today walks to the home of the pair, the bed of the one with the
    /// lower uuid hash; then each goes to its own bed. The pair is the one the gather found (`beat_find_friend`).
    fn beat_home_together(&mut self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager, day: i64, uh: u64, base: Pick) -> Option<Pick> {
        // (VOX-LIFE: the meal is held on the meeting area's spots now, `PHASE_PLAZA`; the home window decides when it counts as the meal)
        if !cfg.life_friends_home || !matches!(base.0, PHASE_MEAL | PHASE_PLAZA | PHASE_SLEEP) {
            return None;
        }
        let tod = (self.day_time % 24000) as i32;
        if !b::in_home_window(cfg, tod) || v.flags & (flag::SLEEPING_NOW | flag::WOKEN) != 0 || (base.0 != PHASE_SLEEP && v.flags & flag::ATE == 0) {
            return None;
        }
        let home = self.vox.as_ref().and_then(|w| w.rt.beats.pairs.get(&e.id)).filter(|p| p.day == day).and_then(|p| p.home)?;
        if !self.vox_beat_player(e, cfg.beats_player_range) {
            return None;
        }
        let key = b::mix(uh, b::mix(day as u64, 0xF0E5_0001));
        if let Some(c) = self.beat_cur(e.id, key) {
            return (c.pt != DEAD).then(|| Self::beat_pick(c, base));
        }
        let c = Cur { key, pt: home, kind: K_HOME, aim: DEAD };
        self.beat_set(e.id, c);
        Some(Self::beat_pick(c, base))
    }

    /// Whether the village of a bell sends a patrol out tonight (a guard of the village in a patrol that is eligible); one entity query a day per bell.
    fn beat_patrol_tonight(&mut self, cfg: &VoxConfig, bell: [i32; 3], day: i64) -> bool {
        if let Some((d, yes)) = self.vox.as_ref().and_then(|w| w.rt.beats.watch.get(&bell)) {
            if *d == day {
                return *yes;
            }
        }
        built();
        let near = self.vox_villagers_near(bell[0] as f64, bell[1] as f64, bell[2] as f64, cfg.beats_points_radius as f64, 12.0);
        let yes = near.into_iter().any(|id| {
            matches!(self.entity_map.get(&id), Some(Entity::PathMob(m)) if m.vil.vox.as_deref().and_then(|v| v.guard.as_ref()).is_some_and(|g| g.patrol != 0 && super::patrols::eligible(cfg, g)))
        });
        if let Some(w) = self.vox.as_mut() {
            w.rt.beats.prune();
            w.rt.beats.watch.insert(bell, (day, yes));
        }
        yes
    }

    /// The dusk watch of a child (A4-4, `life.dusk-watch`): in the last 500 ticks before the guards march out, a child of a village with a patrol tonight stands 3..5
    /// blocks from the bell, faces it and waves. `None`: the child's own rules (bed, play).
    fn beat_dusk_watch(&mut self, cfg: &VoxConfig, e: &EntityBase, none: Pick) -> Option<Pick> {
        if self.is_raining() || !self.vox_beat_player(e, cfg.beats_player_range) {
            return None;
        }
        let day = self.day_time / 24000;
        let uh = b::uuid_hash(super::rules::vox_key(e));
        let key = b::mix(uh, b::mix(day as u64, 0xD05C_0A7C));
        if let Some(c) = self.beat_cur(e.id, key) {
            return (c.pt != DEAD).then(|| Self::beat_pick(c, none));
        }
        let bell = self.beat_home(cfg, e, day).bell?;
        if !self.beat_patrol_tonight(cfg, bell, day) {
            return None;
        }
        let pt = self.beat_ring_spot(bell, b::mix(uh, day as u64), 3, 5).unwrap_or(DEAD);
        let c = Cur { key, pt, kind: K_GATE, aim: bell };
        self.beat_set(e.id, c);
        (pt != DEAD).then(|| Self::beat_pick(c, none))
    }

    /// The pick of a child (`vox_pick`, under `vox_village_life`; `st` is the shifted time of day, `tod` the plain one): in bed from the sleep start, at play in the
    /// play windows, else `none` (the vanilla goals).
    pub(in crate::world) fn vox_beat_child(&mut self, cfg: &VoxConfig, e: &EntityBase, st: i32, tod: i32) -> Pick {
        let none = (PHASE_NONE, (0, 0, 0));
        if cfg.beats_player_range <= 0 {
            return none;
        }
        if cfg.life_dusk_watch && cfg.parts.patrols_on() && b::in_watch_window(cfg, tod) {
            if let Some(p) = self.beat_dusk_watch(cfg, e, none) {
                return p;
            }
        }
        let sleeping = st >= cfg.schedule_sleep_start;
        if !sleeping && !b::in_play(cfg, st) {
            return none;
        }
        let day = self.day_time / 24000;
        let uh = b::uuid_hash(super::rules::vox_key(e));
        // (A4-4) in the rain the children play at home: they wait at the family's bed
        let rain = !sleeping && cfg.life_rain && self.is_raining();
        // the bed is the night's target; a play spot lasts one hop (a pack's hop is the plain clock's, so the children of a pack change spot together)
        let hop = (tod / cfg.beats_child_hop_ticks.max(1)) as u64;
        let key = if sleeping { b::mix(uh, day as u64 ^ 0x5EED_BED0) } else if rain { b::mix(uh, b::mix(day as u64, 0x5A17_E5C2)) } else { b::mix(b::mix(uh, day as u64), hop + 1) };
        if !self.vox_beat_player(e, cfg.beats_player_range) {
            return none;
        }
        if let Some(c) = self.beat_cur(e.id, key) {
            return Self::beat_pick(c, none);
        }
        let home = self.beat_home(cfg, e, day);
        let (pt, kind) = if sleeping {
            (home.bed.unwrap_or(DEAD), K_BED)
        } else if rain {
            (home.bed.unwrap_or(DEAD), K_SHELTER)
        } else {
            (self.beat_play_spot(&home, day, hop, key), K_PLAY)
        };
        let c = Cur { key, pt, kind, aim: DEAD };
        self.beat_set(e.id, c);
        Self::beat_pick(c, none)
    }

    /// The play spot of a child for one hop: the pack's spot (the bell's ring or the family's bed, by the pack hash), then the child's own cell near it.
    pub(super) fn beat_play_spot(&mut self, home: &Home, day: i64, hop: u64, key: u64) -> [i32; 3] {
        let centre = match (home.bell, home.bed) {
            (Some(bell), Some(bed)) => {
                let bell_pack = b::mix(b::mix(pos_hash(bell), day as u64), hop);
                if bell_pack & 1 == 0 {
                    Some((bell, bell_pack, 8))
                } else {
                    Some((bed, b::mix(b::mix(pos_hash(bed), day as u64), hop), 5))
                }
            }
            (Some(bell), None) => Some((bell, b::mix(b::mix(pos_hash(bell), day as u64), hop), 8)),
            (None, Some(bed)) => Some((bed, b::mix(b::mix(pos_hash(bed), day as u64), hop), 5)),
            (None, None) => None,
        };
        let Some((c, pack, r)) = centre else { return DEAD };
        // (VOX-LIFE: the pack that plays at the bell plays on the meeting area, not round the bell itself)
        let spot = if Some(c) == home.bell { self.beat_area_spot(c, pack, 2, r) } else { self.beat_ring_spot(c, pack, 2, r) };
        let Some(spot) = spot else { return DEAD };
        // (audit F2: the child's own cell near the pack's spot; none standable is no play spot, not the pack's cell for every child)
        self.beat_ring_spot(spot, key, 0, 2).or_else(|| self.beat_ring_scan(spot, key, 2)).unwrap_or(DEAD)
    }

    /// The cell a villager on a beat walks to (VOX places P2, `places.rs`): its claim at the place the beat is for, by the beat's kind: the cell inside the own door and
    /// a friend's doorstep (`Door`: one user, one waiting cell), the foot of the family bed for a child (two at most), the beat's own cell when it is one (a seat by the
    /// bell, a doorstep of the play), else a cell beside the block. `None`: the place is full or not built yet; a beat that found its place full is
    /// over (the villager's own schedule runs, nobody stands on the anchor).
    pub(in crate::world) fn vox_beat_goto(&mut self, e: &EntityBase, ax: &AnimalCtx, t: (i32, i32, i32)) -> Option<(i32, i32, i32)> {
        let cur = self.vox.as_ref().and_then(|v| v.rt.beats.cur.get(&e.id)).copied();
        let kind = cur.map_or(K_WORK, |c| c.kind);
        let aim = cur.map_or(DEAD, |c| c.aim);
        let bell = ax.vil.vox.as_deref().and_then(|v| v.bell);
        let vk = bell.map_or(i32::MIN, plaza_key);
        let at = [t.0, t.1, t.2];
        let near = Some((e.x, e.z));
        let ask = Ask { near, heart: bell, ..Ask::default() };
        let key = |kind: Kind, at: [i32; 3]| AnchorKey { kind, at };
        let claim = match kind {
            K_DOOR | K_VISIT => {
                let hint = (aim != DEAD).then_some(aim);
                self.place_ask(vk, e.id, key(Kind::Door, at), Prio::Social, 0, 0, Ask { hint, ..ask })
            }
            K_BED | K_SHELTER if ax.age < 0 => self.place_ask(vk, e.id, key(Kind::BedFoot, at), Prio::Social, 0, 0, ask),
            _ => {
                let exact = if self.vox_step_cell_ok(t.0, t.1, t.2) { Some(self.place_ask(vk, e.id, key(Kind::Spot, at), Prio::Social, 0, 0, ask)) } else { None };
                match exact {
                    Some(c @ Claim::Seat { .. }) => c,
                    _ => self.place_ask(vk, e.id, key(Kind::Station, at), Prio::Social, 0, 0, ask),
                }
            }
        };
        match claim {
            Claim::Seat { cell, .. } | Claim::Queue { cell, .. } => Some((cell[0], cell[1], cell[2])),
            Claim::Full => {
                self.beat_kill(e.id);
                None
            }
            Claim::Later => None,
        }
    }

    /// The goal tick of `PHASE_BEAT`: walk to the target (`goto` is the cell beside it), then do the beat's scene there.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_beat_tick(
        &mut self,
        e: &mut EntityBase,
        l: &mut LivingBase,
        nav: &mut Navigation,
        look: &mut LookControl,
        ax: &mut AnimalCtx,
        target: (i32, i32, i32),
        goto: (i32, i32, i32),
        repath: &mut i32,
        task: i32,
    ) {
        let cur = self.vox.as_ref().and_then(|v| v.rt.beats.cur.get(&e.id)).copied();
        let kind = cur.map_or(K_WORK, |c| c.kind);
        let aim = cur.map_or(DEAD, |c| c.aim);
        // K3 (children, `kids_play.rs`): the play kinds have their own tick
        if let Some(c) = cur.filter(|c| crate::vox_ext::kids::is_kid_kind(c.kind)) {
            self.vox_kid_beat_tick(e, l, nav, look, ax, target, goto, repath, task, c);
            return;
        }
        // K2 (children): a child that shadows a worker holds a token of the trade
        if kind == K_WATCH && ax.age < 0 && task % 10 == 0 && self.vox.as_ref().is_some_and(|w| w.cfg.parts.work) {
            self.vox_kid_token(e.id, target);
        }
        // (A4-4) the goods of the trade in the hands for the whole visit (`show::tick_held` draws them; the goal's stop puts them away)
        if kind == K_WORK && self.vox.as_ref().is_some_and(|w| w.cfg.life_carry) && ax.vil.vox.as_deref().is_some_and(|v| v.flags & flag::CARRY == 0) {
            vox_mut(ax).flags |= flag::CARRY;
        }
        let (tx, ty, tz) = target;
        let near = match kind {
            K_BED => self.vox_bed_near(e, target, nav.is_done() && task > 20),
            // (AI-5 / audit M10: at the own door the villager stands on its cell inside, not in the doorway 2 blocks short of it)
            K_DOOR => dist2(e, goto.0 as f64 + 0.5, goto.1 as f64, goto.2 as f64 + 0.5) <= 1.0,
            K_PLAY | K_SIT | K_GATE | K_VISIT => dist2(e, tx as f64 + 0.5, ty as f64, tz as f64 + 0.5) <= 4.0 || dist2(e, goto.0 as f64 + 0.5, goto.1 as f64, goto.2 as f64 + 0.5) <= 1.0,
            // (VOX places P2: at the own seat beside the block, not 3 blocks short of it; a walker stuck short of its seat within the old reach stands where it is after a while)
            _ => {
                dist2(e, goto.0 as f64 + 0.5, goto.1 as f64, goto.2 as f64 + 0.5) <= 2.25
                    || (dist2(e, tx as f64 + 0.5, ty as f64, tz as f64 + 0.5) <= 9.0 && (goto == target || (nav.is_done() && self.vox_walk_idle(e.id) >= 100)))
            }
        };
        if !near {
            super::show::set_activity(ax, act::IDLE);
            *repath -= 1;
            if *repath <= 0 || nav.is_done() {
                *repath = 40;
                let speed = if matches!(kind, K_PLAY | K_GATE | K_SHELTER) { 0.7 } else { 0.55 };
                let (gx, gy, gz) = goto;
                if !self.vox_walk_to(e, l, nav, (gx as f64 + 0.5, gy as f64, gz as f64 + 0.5), speed, ax.safe_fall) && self.vox_walk_gave_up(e.id) {
                    self.beat_kill(e.id);
                }
            }
            return;
        }
        nav.path = None;
        match kind {
            K_BED => {
                if !self.vox_child_sleep_tick(e, l, ax, target) {
                    self.beat_kill(e.id);
                }
            }
            K_SIT => super::show::set_activity(ax, act::SIT),
            K_DOOR | K_VISIT => {
                // standing at a door, the face to the block (the street from the own door, the friend's door)
                super::show::set_activity(ax, act::IDLE);
                if aim != DEAD {
                    look.look_at(aim[0] as f64 + 0.5, aim[1] as f64 + 1.0, aim[2] as f64 + 0.5, 10.0, 30.0);
                }
            }
            K_PLAY | K_SHELTER | K_HOME => super::show::set_activity(ax, act::IDLE),
            K_GATE => {
                // a wave at the bell
                super::show::set_activity(ax, act::CELEBRATE);
                if aim != DEAD {
                    look.look_at(aim[0] as f64 + 0.5, aim[1] as f64 + 1.0, aim[2] as f64 + 0.5, 10.0, 30.0);
                }
            }
            _ => {
                super::show::set_activity(ax, act::IDLE);
                look.look_at(tx as f64 + 0.5, ty as f64 + 0.5, tz as f64 + 0.5, 10.0, 30.0);
            }
        }
    }

    /// One tick of a child at the family's bed: it lies on the foot half of the bed (the adult lies in the middle of it) without taking the bed's occupied bit
    /// (the adult's wake clears that bit); a hit or a missing bed ends it (false).
    fn vox_child_sleep_tick(&mut self, e: &mut EntityBase, l: &mut LivingBase, ax: &mut AnimalCtx, bed: (i32, i32, i32)) -> bool {
        let Some(v) = ax.vil.vox.as_deref() else { return false };
        let sleeping = v.flags & flag::SLEEPING_NOW != 0;
        if sleeping && l.damaged_timer > 0 {
            self.vox_wake(ax);
            let c = self.vox_approach(bed);
            e.set_position(c.0 as f64 + 0.5, c.1 as f64, c.2 as f64 + 0.5);
            return false;
        }
        let meta = self.get_block_metadata(bed.0, bed.1, bed.2);
        if self.get_block(bed.0, bed.1, bed.2) != 26 || meta & 8 == 0 {
            self.vox_wake(ax);
            return false;
        }
        if !sleeping {
            vox_mut(ax).flags |= flag::SLEEPING_NOW;
        }
        let f = (meta & 3) as usize;
        let (ox, oz) = (BED_OFFSETS[f][0] as f64, BED_OFFSETS[f][1] as f64);
        e.set_position(bed.0 as f64 + 0.5 - ox * 0.9, bed.1 as f64 + 0.5625, bed.2 as f64 + 0.5 - oz * 0.9);
        e.velocity_x = 0.0;
        e.velocity_y = 0.0;
        e.velocity_z = 0.0;
        let yaw = super::sleep::BED_YAW[f];
        e.yaw = yaw;
        l.body_yaw = yaw;
        l.last_body_yaw = yaw;
        l.head_yaw = yaw;
        l.last_head_yaw = yaw;
        true
    }

    /// Friends at the bell (the gather goal's loiter step): true while the villager keeps a meeting spot with its friend and the gather goal must not loiter at
    /// random. The friend is the villager of the same bell with the lowest pair hash; the pair rolls `beats.friend-chance` together, and both of them stand at the
    /// spot the pair hash gives (a ring cell 2..3 blocks from the bell). Looked up once a day per villager.
    pub(in crate::world) fn vox_beat_friend(&mut self, cfg: &VoxConfig, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, ax: &AnimalCtx) -> bool {
        if !cfg.parts.village_life || cfg.beats_player_range <= 0 || cfg.beats_friend_chance <= 0 || ax.age < 0 {
            return false;
        }
        let Some(v) = ax.vil.vox.as_deref() else { return false };
        let Some(bell) = v.bell else { return false };
        if matches!(v.prof, Prof::Nitwit | Prof::Guard | Prof::Bandit) || (cfg.life_rain && self.is_raining()) || !self.vox_beat_player(e, cfg.beats_player_range) {
            return false;
        }
        let day = self.day_time / 24000;
        let cached = self.vox.as_ref().and_then(|w| w.rt.beats.friends.get(&e.id)).copied().filter(|(d, _)| *d == day);
        let spot = match cached {
            Some((_, s)) => s,
            None => self.beat_find_friend(cfg, e, bell, day, v.bed),
        };
        let Some(s) = spot else { return false };
        let (dx, dz) = (e.x - (s[0] as f64 + 0.5), e.z - (s[2] as f64 + 0.5));
        if dx * dx + dz * dz <= 2.25 {
            nav.path = None;
            // (A4-4) the pair's lead speaks, once in 200 ticks (a phase of its own, so the pairs of a crowd do not talk in step)
            if cfg.life_chatter && (self.time + e.id as i64) % 200 == 0 {
                self.beat_chatter(e, day);
            }
            return true;
        }
        if nav.is_done() && !self.vox_walk_to(e, l, nav, (s[0] as f64 + 0.5, s[1] as f64, s[2] as f64 + 0.5), 0.5, ax.safe_fall) && self.vox_walk_gave_up(e.id) {
            return false;
        }
        true
    }

    /// The pair hash of a friend pair of today (A5-4: friends share a group of the meeting area; the same for both partners), found like the alpha-3 gather finds it (one
    /// entity query a day, cached) while a player is near. `None`: no pair, no audience, or a role that does not pair (nitwit, guard, bandit).
    pub(in crate::world) fn vox_beat_pair_ph(&mut self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager, day: i64) -> Option<u64> {
        if !cfg.parts.village_life || cfg.beats_player_range <= 0 || cfg.beats_friend_chance <= 0 || matches!(v.prof, Prof::Nitwit | Prof::Guard | Prof::Bandit) {
            return None;
        }
        let bell = v.bell?;
        if !self.vox_beat_player(e, cfg.beats_player_range) {
            return None;
        }
        if !self.vox.as_ref().and_then(|w| w.rt.beats.friends.get(&e.id)).is_some_and(|(d, _)| *d == day) {
            let _ = self.beat_find_friend(cfg, e, bell, day, v.bed);
        }
        self.vox.as_ref().and_then(|w| w.rt.beats.pairs.get(&e.id)).filter(|p| p.day == day).map(|p| p.ph)
    }

    /// Two friends standing together talk (A4-4, `life.chatter`): the lead of the pair (the lower uuid hash, then id) makes the villager's haggle sound when its friend is
    /// within 3.5 blocks; no `Random` draw (the pitch is the pair hash's).
    fn beat_chatter(&mut self, e: &EntityBase, day: i64) {
        let Some(p) = self.vox.as_ref().and_then(|w| w.rt.beats.pairs.get(&e.id)).copied().filter(|p| p.day == day && p.lead) else { return };
        if self.vox_villagers_near(e.x, e.y, e.z, 3.5, 2.0).is_empty() {
            return;
        }
        let pitch = 0.9 + ((p.ph >> 9) % 21) as f32 * 0.01;
        self.living_sound(e, "mob.villager.haggle", 0.6, pitch);
    }

    /// VOX-LIFE F12 (audit): the friend of `e` today. The friendships of a bell are a matching (`b::match_friends`: mutual, one friend each, the lowest pair hashes first),
    /// built the first time a villager of the bell asks and extended among the newcomers when a later one was not there yet. A villager the matching leaves without a
    /// friend (an odd one out, a failed roll) has none today.
    fn beat_friend_of(&mut self, cfg: &VoxConfig, e: &EntityBase, bell: [i32; 3], day: i64, own_bed: Option<[i32; 3]>) -> Option<(u64, u64, u64, Option<[i32; 3]>)> {
        let uh = b::uuid_hash(super::rules::vox_key(e));
        let known = self.vox.as_ref().and_then(|w| w.rt.beats.matches.get(&bell)).is_some_and(|m| m.day == day && m.seen.contains(&e.id));
        if !known {
            let seen = self.vox.as_ref().and_then(|w| w.rt.beats.matches.get(&bell)).filter(|m| m.day == day).map(|m| m.seen.clone()).unwrap_or_default();
            let mut cands: Vec<(u64, u64)> = vec![(e.id, uh)];
            let mut beds: HashMap<u64, Option<[i32; 3]>> = HashMap::from([(e.id, own_bed)]);
            for id in self.vox_villagers_near(bell[0] as f64, bell[1] as f64, bell[2] as f64, cfg.beats_points_radius as f64, 12.0) {
                if id == e.id || seen.contains(&id) {
                    continue;
                }
                let Some(Entity::PathMob(m)) = self.entity_map.get(&id) else { continue };
                let Some(o) = m.vil.vox.as_deref() else { continue };
                if m.age < 0 || o.bell != Some(bell) || matches!(o.prof, Prof::Nitwit | Prof::Guard | Prof::Bandit) {
                    continue;
                }
                cands.push((id, b::uuid_hash(super::rules::vox_key(&m.base))));
                beds.insert(id, o.bed);
            }
            let pairs = b::match_friends(&cands, day, cfg.beats_friend_chance);
            let uhs: HashMap<u64, u64> = cands.iter().copied().collect();
            if let Some(v) = self.vox.as_mut() {
                v.rt.beats.prune();
                let m = v.rt.beats.matches.entry(bell).or_default();
                if m.day != day {
                    *m = Default::default();
                    m.day = day;
                }
                for &(id, _) in &cands {
                    m.seen.insert(id);
                }
                for (ph, x, y) in pairs {
                    m.friend.insert(x, (y, ph, uhs[&y], beds[&y]));
                    m.friend.insert(y, (x, ph, uhs[&x], beds[&x]));
                }
            }
        }
        self.vox.as_ref().and_then(|w| w.rt.beats.matches.get(&bell)).filter(|m| m.day == day).and_then(|m| m.friend.get(&e.id)).copied()
    }

    fn beat_find_friend(&mut self, cfg: &VoxConfig, e: &EntityBase, bell: [i32; 3], day: i64, own_bed: Option<[i32; 3]>) -> Option<[i32; 3]> {
        built();
        let uh = b::uuid_hash(super::rules::vox_key(e));
        let mut pair = None;
        let spot = match self.beat_friend_of(cfg, e, bell, day, own_bed) {
            Some((oid, ph, ouh, obed)) => {
                let lead = (uh, e.id) < (ouh, oid);
                pair = Some(Pair { day, ph, lead, home: if lead { own_bed } else { obed } });
                self.beat_area_spot(bell, ph, 2, 3)
            }
            None => None,
        };
        if let Some(v) = self.vox.as_mut() {
            v.rt.beats.prune();
            v.rt.beats.friends.insert(e.id, (day, spot));
            if let Some(p) = pair.filter(|_| spot.is_some()) {
                v.rt.beats.pairs.insert(e.id, p);
            }
        }
        spot
    }
}
