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
//! Every choice is a hash (`vox_ext::beats`): no `Random` draw. The beat of a villager is cached (`rt.beats.cur`) so its target stays the same through the
//! slot and the schedule goal does not restart; the workstations around an anchor, a child's home and a friend's spot are looked up once a day (the POI index,
//! one entity query), never per tick. Walks go through `vox_walk_to`.

use super::schedule::{dist2, vox_mut, PHASE_BEAT, PHASE_NONE, PHASE_WORK};
use super::*;
use crate::vox_ext::beats::{self as b, Cur, Home, DEAD, K_BED, K_PLAY, K_SIT, K_WATCH, K_WORK};
use crate::vox_ext::types::{act, flag};
use super::super::ai::{LookControl, Navigation};
use super::super::beds::BED_OFFSETS;

type Pick = (u8, (i32, i32, i32));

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
    fn vox_beat_player(&self, e: &EntityBase, range: i32) -> bool {
        self.nearest_player(e.x, e.y, e.z, range as f64).is_some()
    }

    /// The cached beat of a villager when it was made for `key`.
    fn beat_cur(&self, id: u64, key: u64) -> Option<Cur> {
        self.vox.as_ref()?.rt.beats.cur.get(&id).copied().filter(|c| c.key == key)
    }

    fn beat_set(&mut self, id: u64, c: Cur) {
        if let Some(v) = self.vox.as_mut() {
            v.rt.beats.prune();
            v.rt.beats.cur.insert(id, c);
        }
    }

    /// The beat is over for this key (unreachable, woken): the villager's own schedule runs till the key changes.
    fn beat_kill(&mut self, id: u64) {
        if let Some(c) = self.vox.as_mut().and_then(|v| v.rt.beats.cur.get_mut(&id)) {
            c.pt = DEAD;
        }
    }

    /// A cached beat as a pick, or `fallback` when it was given up.
    fn beat_pick(c: Cur, fallback: Pick) -> Pick {
        if c.pt == DEAD {
            fallback
        } else {
            (PHASE_BEAT, tup(c.pt))
        }
    }

    /// A standable cell in the ring `rmin..=rmax` (Chebyshev) around `c`, from the hash `h`: the first of 6 candidates that fits.
    fn beat_ring_spot(&mut self, c: [i32; 3], h: u64, rmin: i32, rmax: i32) -> Option<[i32; 3]> {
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
    fn beat_home(&mut self, cfg: &VoxConfig, e: &EntityBase, day: i64) -> Home {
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
        let uh = b::uuid_hash(e.uuid);
        if v.prof == Prof::Nitwit {
            if base.0 != PHASE_NONE || st < cfg.schedule_work_start || st >= cfg.schedule_gather_start {
                return base;
            }
            return self.beat_nitwit(cfg, e, v, st, day, uh, base);
        }
        if base.0 == PHASE_WORK && v.flags & flag::WORKED != 0 && !b::partners(v.prof).is_empty() {
            return self.beat_work(cfg, e, v, st, day, uh, base);
        }
        base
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
        let c = Cur { key: h, pt, kind: K_WORK };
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
            (self.beat_ring_spot(bell, h, 2, 4).unwrap_or(DEAD), K_SIT)
        } else {
            self.beat_points(bell, day, cfg.beats_points_radius);
            let pt = match self.vox.as_ref().and_then(|w| w.rt.beats.points.get(&bell)) {
                Some((_, pts)) if !pts.is_empty() => pts[((h >> 40) % pts.len() as u64) as usize].1,
                _ => DEAD,
            };
            (pt, K_WATCH)
        };
        let c = Cur { key: h, pt, kind };
        self.beat_set(e.id, c);
        Self::beat_pick(c, base)
    }

    /// The pick of a child (`vox_pick`, under `vox_village_life`; `st` is the shifted time of day, `tod` the plain one): in bed from the sleep start, at play in the
    /// play windows, else `none` (the vanilla goals).
    pub(in crate::world) fn vox_beat_child(&mut self, cfg: &VoxConfig, e: &EntityBase, st: i32, tod: i32) -> Pick {
        let none = (PHASE_NONE, (0, 0, 0));
        if cfg.beats_player_range <= 0 {
            return none;
        }
        let sleeping = st >= cfg.schedule_sleep_start;
        if !sleeping && !b::in_play(cfg, st) {
            return none;
        }
        let day = self.day_time / 24000;
        let uh = b::uuid_hash(e.uuid);
        // the bed is the night's target; a play spot lasts one hop (a pack's hop is the plain clock's, so the children of a pack change spot together)
        let hop = (tod / cfg.beats_child_hop_ticks.max(1)) as u64;
        let key = if sleeping { b::mix(uh, day as u64 ^ 0x5EED_BED0) } else { b::mix(b::mix(uh, day as u64), hop + 1) };
        if !self.vox_beat_player(e, cfg.beats_player_range) {
            return none;
        }
        if let Some(c) = self.beat_cur(e.id, key) {
            return Self::beat_pick(c, none);
        }
        let home = self.beat_home(cfg, e, day);
        let (pt, kind) = if sleeping {
            (home.bed.unwrap_or(DEAD), K_BED)
        } else {
            (self.beat_play_spot(&home, day, hop, key), K_PLAY)
        };
        let c = Cur { key, pt, kind };
        self.beat_set(e.id, c);
        Self::beat_pick(c, none)
    }

    /// The play spot of a child for one hop: the pack's spot (the bell's ring or the family's bed, by the pack hash), then the child's own cell near it.
    fn beat_play_spot(&mut self, home: &Home, day: i64, hop: u64, key: u64) -> [i32; 3] {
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
        let Some(spot) = self.beat_ring_spot(c, pack, 2, r) else { return DEAD };
        self.beat_ring_spot(spot, key, 0, 2).unwrap_or(spot)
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
        let kind = self.vox.as_ref().and_then(|v| v.rt.beats.cur.get(&e.id)).map_or(K_WORK, |c| c.kind);
        let (tx, ty, tz) = target;
        let near = match kind {
            K_BED => self.vox_bed_near(e, target, nav.is_done() && task > 20),
            K_PLAY | K_SIT => dist2(e, tx as f64 + 0.5, ty as f64, tz as f64 + 0.5) <= 4.0,
            _ => dist2(e, tx as f64 + 0.5, ty as f64, tz as f64 + 0.5) <= 9.0,
        };
        if !near {
            super::show::set_activity(ax, act::IDLE);
            *repath -= 1;
            if *repath <= 0 || nav.is_done() {
                *repath = 40;
                let speed = if kind == K_PLAY { 0.7 } else { 0.55 };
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
            K_PLAY => super::show::set_activity(ax, act::IDLE),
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
        if matches!(v.prof, Prof::Nitwit | Prof::Guard | Prof::Bandit) || !self.vox_beat_player(e, cfg.beats_player_range) {
            return false;
        }
        let day = self.day_time / 24000;
        let cached = self.vox.as_ref().and_then(|w| w.rt.beats.friends.get(&e.id)).copied().filter(|(d, _)| *d == day);
        let spot = match cached {
            Some((_, s)) => s,
            None => self.beat_find_friend(cfg, e, bell, day),
        };
        let Some(s) = spot else { return false };
        let (dx, dz) = (e.x - (s[0] as f64 + 0.5), e.z - (s[2] as f64 + 0.5));
        if dx * dx + dz * dz <= 2.25 {
            nav.path = None;
            return true;
        }
        if nav.is_done() && !self.vox_walk_to(e, l, nav, (s[0] as f64 + 0.5, s[1] as f64, s[2] as f64 + 0.5), 0.5, ax.safe_fall) && self.vox_walk_gave_up(e.id) {
            return false;
        }
        true
    }

    fn beat_find_friend(&mut self, cfg: &VoxConfig, e: &EntityBase, bell: [i32; 3], day: i64) -> Option<[i32; 3]> {
        built();
        let uh = b::uuid_hash(e.uuid);
        let mut best: Option<u64> = None;
        for id in self.vox_villagers_near(bell[0] as f64, bell[1] as f64, bell[2] as f64, cfg.beats_points_radius as f64, 12.0) {
            if id == e.id {
                continue;
            }
            let Some(Entity::PathMob(m)) = self.entity_map.get(&id) else { continue };
            let Some(o) = m.vil.vox.as_deref() else { continue };
            if m.age < 0 || o.bell != Some(bell) || matches!(o.prof, Prof::Nitwit | Prof::Guard | Prof::Bandit) {
                continue;
            }
            let ph = b::pair_hash(uh, b::uuid_hash(m.base.uuid));
            best = Some(best.map_or(ph, |x| x.min(ph)));
        }
        let spot = match best {
            Some(ph) => {
                let ph = b::mix(ph, day as u64);
                if (ph >> 7) % 100 < cfg.beats_friend_chance as u64 {
                    self.beat_ring_spot(bell, ph, 2, 3)
                } else {
                    None
                }
            }
            None => None,
        };
        if let Some(v) = self.vox.as_mut() {
            v.rt.beats.prune();
            v.rt.beats.friends.insert(e.id, (day, spot));
        }
        spot
    }
}
