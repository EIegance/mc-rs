//! VOX village events (alpha 2, package E4, `vox_village_life`): the director (funeral, promotion, feast, festival), the alarm bell.
//! The rules are pure (`vox_ext/events.rs`). Effects (the food of a feast, the rare roll of a festival, the cleric's day) apply at the dawn, whether or not
//! a player is near; the show (the walk to the bell, the activities, the tolls and rockets) runs only with a player within `events.show-range` of the bell.
//!
//! Runtime state (`VoxWorld.rt`, per village id): `show` (kind, ends at), `alarm` (ends at, may ring from), `show_step` with private keys (`key`): the steps of
//! the show (tolls, rockets), the flag byte (bit 0: the cleric's day was given), the look stamp of the alarm, its rings and its ringer (the bed of the villager).

use super::super::ai::Navigation;
use super::*;
use crate::block_entity::BlockEntity;
use crate::vox_ext::chronicle;
use crate::vox_ext::events as ev;
use crate::vox_ext::events::show_kind;
use super::places::{Ask, AnchorKey, Claim, Kind, Prio};
use crate::vox_ext::types::{act, flag};

/// The bell's ring (A3-1 ships `sound/bp/bell/ring.ogg` with the bell block).
pub(in crate::world) const BELL_RING: &str = "bp.bell.ring";

/// The sound of the wedding's rings, and the one place to change it (the village heart has no settled look or name yet; the tolls and the alarm use `BELL_RING`).
const WEDDING_RING: &str = BELL_RING;

const K_STEPS: i32 = 0;
const K_SCAN: i32 = 1;
const K_RING: i32 = 2;
const K_RINGER: i32 = 3;
const K_FUNERAL: i32 = 4;

/// The key of a village's entry in `VoxRuntime::show_step`.
fn key(vid: i32, k: i32) -> i32 {
    vid.wrapping_mul(8).wrapping_add(k)
}

/// A villager's identity for the alarm's ringer: its bed (a villager without one never rings).
fn bed_key(b: [i32; 3]) -> i32 {
    b[0].wrapping_mul(73_856_093) ^ b[1].wrapping_mul(19_349_663) ^ b[2].wrapping_mul(83_492_791)
}

/// Whether it is night for the alarm's look (when hostiles walk).
fn night(tod: i32) -> bool {
    (13_000..23_500).contains(&tod)
}

impl World {
    /// The index of the VOX record of a vanilla village (no record is made).
    pub(in crate::world) fn vox_rec_of_arena(&self, a: usize) -> Option<usize> {
        let vox = self.vox.as_ref()?;
        let v = self.villages.arena.get(a)?;
        let (c, lim) = (v.center, (v.radius + 16) as i64 * (v.radius + 16) as i64);
        let d2 = |p: (i32, i32, i32)| -> i64 { (p.0 - c.0) as i64 * (p.0 - c.0) as i64 + (p.1 - c.1) as i64 * (p.1 - c.1) as i64 + (p.2 - c.2) as i64 * (p.2 - c.2) as i64 };
        vox.villages.iter().position(|r| d2(r.center) <= lim)
    }

    /// A player within `range` of a block.
    fn vox_player_near(&self, p: [i32; 3], range: i32) -> bool {
        self.nearest_audience(p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5, range as f64).is_some()
    }

    /// One step of a stepped show action of a village (see [`ev::step_due`]): true when it is due now (and counted).
    fn vox_step(&mut self, k: i32, now: i64, per: i64, max: i32) -> Option<i32> {
        let st = self.vox.as_ref()?.rt.show_step.get(&k).copied().unwrap_or(0);
        let n = ev::step_due(st, now, per, max)?;
        self.vox.as_mut()?.rt.show_step.insert(k, n);
        Some(ev::steps_done(n))
    }

    /// (A4-2) A row of the chronicle of village `vi` (record index); nothing with `events.chronicle` off. `make` gets today's day number.
    pub(in crate::world) fn vox_chron(&mut self, vi: Option<usize>, make: impl FnOnce(i64) -> Option<chronicle::Row>) {
        let day = self.day_time / 24_000;
        let Some(vox) = self.vox.as_mut() else { return };
        if !vox.cfg.events_chronicle {
            return;
        }
        if let Some(rec) = vi.and_then(|i| vox.villages.get_mut(i)) {
            if let Some(row) = make(day) {
                chronicle::push(&mut rec.chronicle, row);
            }
        }
    }

    /// (A4-2) A villager died (before `vox_villager_died` takes its snapshot): a row with its profession, level and what killed it. A bandit has none.
    pub(in crate::world) fn vox_chron_death(&mut self, e: &EntityBase, l: &LivingBase, attacker: Option<super::super::mobs::Attacker>) {
        let Some(vox) = self.vox.as_ref() else { return };
        if !vox.cfg.events_chronicle {
            return;
        }
        let snap = vox.snap.get(&e.network_id).cloned();
        if snap.as_ref().is_some_and(|s| s.bandit) {
            return;
        }
        let cause = match attacker {
            Some(a) if a.player => chronicle::cause::PLAYER,
            Some(a) if matches!(self.entity_or_ghost(a.id), Some(Entity::PathMob(o)) if o.kind == MobKind::Zombie) => chronicle::cause::ZOMBIE,
            Some(_) => chronicle::cause::OTHER,
            None if e.on_fire_timer > 0 => chronicle::cause::FIRE,
            None if e.air < -10 => chronicle::cause::DROWNING,
            None if e.fall_distance > 3.0 => chronicle::cause::FALL,
            None => chronicle::cause::OTHER,
        };
        let vi = l.village.and_then(|a| self.vox_rec_of_arena(a));
        let (prof, level) = snap.map_or((Prof::Unemployed.id(), 0), |s| (s.prof.id(), s.level));
        self.vox_chron(vi, |day| Some(chronicle::death_row(day, prof, level, cause)));
    }

    /// (A4-2) Two villagers bred (called by `vox_try_breed`): a birth row, and with `events.moments` a wedding for the next gather (the pair stands in front) and
    /// the neighbours' visit to the home of the parents (their bed, else where they stood).
    pub(in crate::world) fn vox_moment_birth(&mut self, e: &EntityBase, ax: &AnimalCtx, partner: u64) {
        let Some(ri) = ax.vil.village.and_then(|a| self.vox_rec_of_arena(a)) else { return };
        let home = ax.vil.vox.as_deref().and_then(|v| v.bed).unwrap_or([e.x.floor() as i32, e.y.floor() as i32, e.z.floor() as i32]);
        self.vox_birth_moment(ri, e.id, partner, home);
    }

    /// [`Self::vox_moment_birth`] for the village record `ri`, the pair (entity ids) and the parents' home.
    fn vox_birth_moment(&mut self, ri: usize, id: u64, partner: u64, home: [i32; 3]) {
        self.vox_chron(Some(ri), |day| Some(chronicle::plain_row(day, chronicle::kind::BIRTH)));
        let (now, tod) = (self.time, (self.day_time % 24_000) as i32);
        let Some(vox) = self.vox.as_mut() else { return };
        if !vox.cfg.events_moments {
            return;
        }
        let vid = vox.villages[ri].id;
        vox.villages[ri].wedding_due = true;
        vox.rt.moments.pairs.insert(vid, [id, partner]);
        let (from, until) = chronicle::visit_window(now, tod, &vox.cfg);
        vox.rt.moments.add_birth(chronicle::Birth { vid, home, from, until });
    }

    /// (A4-2) The neighbours of a newborn walk to the parents' home in the gather window, when a player is near it: a `PHASE_EVENT` pick to the home.
    fn vox_birth_pick(&self, cfg: &VoxConfig, v: &VoxVillager, ax: &AnimalCtx, vid: i32, tod: i32) -> Option<(u8, (i32, i32, i32))> {
        let home = self.vox_birth_home(cfg, v, ax.age, vid, tod)?;
        self.vox_player_near(home, cfg.events_show_range).then_some((super::schedule::PHASE_EVENT, (home[0], home[1], home[2])))
    }

    /// The home a villager of village `vid` visits now: a newborn's, in the gather window, for an adult non-guard whose bed is near it.
    fn vox_birth_home(&self, cfg: &VoxConfig, v: &VoxVillager, age: i32, vid: i32, tod: i32) -> Option<[i32; 3]> {
        if !cfg.events_moments || age < 0 || matches!(v.prof, Prof::Guard | Prof::Bandit) || tod < cfg.schedule_gather_start || tod >= cfg.schedule_meal_start {
            return None;
        }
        let home = self.vox.as_ref()?.rt.moments.visit_home(vid, self.time)?;
        v.bed.is_some_and(|b| chronicle::is_neighbour(b, home)).then_some(home)
    }

    /// (A4-2) A visitor that reached the home of a newborn: it celebrates and now and then a happy puff rises. True when `target` is a visit's home.
    fn vox_birth_stand(&mut self, cfg: &VoxConfig, e: &EntityBase, ax: &mut AnimalCtx, vid: i32, target: (i32, i32, i32)) -> bool {
        if !cfg.events_moments {
            return false;
        }
        let now = self.time;
        let Some(home) = self.vox.as_ref().and_then(|w| w.rt.moments.visit_home(vid, now)) else { return false };
        if home != [target.0, target.1, target.2] {
            return false;
        }
        super::show::set_event_activity(ax, act::CELEBRATE);
        if (now + e.id as i64) % 40 == 0 {
            self.entity_notify(EntityEvent::Status { entity: e.network_id, status: 14 });
        }
        true
    }

    /// (A4-2) The show of a level change, from the villager's tick: a villager that reached a level today gets a happy burst and a quiet chime, one that lost a level a
    /// frown and a "no", the first time a player is within 24 blocks that day (the flag is cleared at the next dawn evaluation).
    pub(in crate::world) fn vox_moment_tick(&mut self, cfg: &VoxConfig, e: &EntityBase, ax: &mut AnimalCtx) {
        let Some(v) = ax.vil.vox.as_deref() else { return };
        let up = v.flags & flag::LEVEL_UP_SHOW != 0;
        let down = v.flags & flag::LEVEL_DOWN_SHOW != 0;
        if !(up || down) || !cfg.events_moments || (self.time + e.id as i64) % 20 != 0 || self.nearest_audience(e.x, e.y, e.z, 24.0).is_none() {
            return;
        }
        super::schedule::vox_mut(ax).flags &= !(flag::LEVEL_UP_SHOW | flag::LEVEL_DOWN_SHOW);
        let (status, sound, volume) = if up { (14, crate::villager_sound::tagged(crate::villager_sound::Kind::Voices, "random.orb"), 0.5) } else { (13, "mob.villager.no", 1.0) };
        for _ in 0..3 {
            self.entity_notify(EntityEvent::Status { entity: e.network_id, status });
        }
        self.vox_sound_at((e.x.floor() as i32, e.y.floor() as i32, e.z.floor() as i32), sound, volume, 1.0);
    }

    /// The village dawn slot (E4; runs when `vox_village_life` is on): picks at most one major event per day (funeral > promotion > feast > festival), sets the
    /// effect flags (`feast_until`, `extra_rare`, `last_feast`, ...).
    pub(in crate::world) fn vox_events_dawn(&mut self, cfg: &std::sync::Arc<VoxConfig>, vi: usize, day: i64) {
        let now = self.time;
        let tod = (self.day_time % 24_000) as i32;
        let Some(vox) = self.vox.as_mut() else { return };
        let (rt, Some(rec)) = (&mut vox.rt, vox.villages.get_mut(vi)) else { return };
        let vid = rec.id;
        // the day's show state starts over
        rt.show.remove(&vid);
        rt.show_step.insert(key(vid, K_STEPS), 0);
        // the festival's extra rare roll lasts until the offers were re-rolled once
        if rec.extra_rare {
            let c = cfg.economy_cycle_days.max(1) as i64;
            if day > (rec.last_festival / c + 1) * c {
                rec.extra_rare = false;
            }
        }
        rec.h_streak = ev::next_streak(rec.happiness, rec.h_streak, cfg);
        // (A4-2) a wedding waits for the pair that bred; with both of them gone there is nothing to marry
        let wedding_due = rec.wedding_due && cfg.events_moments && rt.moments.pairs.get(&vid).is_none_or(|p| p.iter().any(|id| self.entity_map.contains_key(id)));
        if rec.wedding_due && !wedding_due {
            rec.wedding_due = false;
        }
        rt.moments.prune(now);
        // a funeral is due for a death of the last day (the half entry of a guard counts): once per death
        if let Some(start) = ev::funeral_start(&rec.mourning, now, cfg) {
            let stamp = (start / 20) as i32;
            let seen = rt.show_step.entry(key(vid, K_FUNERAL)).or_insert(0);
            if *seen < stamp {
                *seen = stamp;
                rec.funeral_due = true;
            }
        }
        let major = ev::pick_major(ev::DirectorInput {
            funeral_due: rec.funeral_due,
            rank_changed: rec.rank_changed,
            wedding_due,
            feast_ok: ev::feast_ok(rec.tier, rec.bell_food, rec.bell_food_kinds, day, rec.last_feast, cfg),
            festival_ok: ev::festival_ok(rec.tier, rec.h_streak, day, rec.last_festival, cfg),
        });
        let (center, radius) = (rec.center, rec.radius);
        let kind = major.show();
        if major != ev::Major::Wedding && !rec.wedding_due {
            rt.moments.pairs.remove(&vid);
        }
        if kind == 0 {
            return;
        }
        // (A4-2) the chronicle: a wedding, a feast and a festival are rows (a funeral is told by the death, a promotion is the guards' own)
        if cfg.events_chronicle {
            let row = match major {
                ev::Major::Wedding => Some(chronicle::kind::WEDDING),
                ev::Major::Feast => Some(chronicle::kind::FEAST),
                ev::Major::Festival => Some(chronicle::kind::FESTIVAL),
                _ => None,
            };
            if let Some(k) = row {
                chronicle::push(&mut rec.chronicle, chronicle::plain_row(day, k));
            }
        }
        let (_, to) = ev::window(kind, cfg);
        rt.show.insert(vid, (kind, now + (to - tod).max(0) as i64));
        match major {
            ev::Major::Funeral => rec.funeral_due = false,
            ev::Major::Promotion => rec.rank_changed = false,
            ev::Major::Wedding => rec.wedding_due = false,
            ev::Major::Feast => {
                rec.last_feast = day;
                rec.feast_until = now + (12_500 - tod).max(0) as i64 + cfg.events_feast_leisure_days as i64 * 24_000;
            }
            ev::Major::Festival => {
                rec.last_festival = day;
                rec.extra_rare = true;
                rec.h_streak = 0;
            }
            ev::Major::None => {}
        }
        match major {
            ev::Major::Feast => {
                self.vox_feast_take(cfg, vi);
                self.vox_villagers_in(center, radius, |m| {
                    if let Some(arc) = m.vil.vox.as_mut() {
                        std::sync::Arc::make_mut(arc).flags |= flag::ATE;
                    }
                });
            }
            ev::Major::Funeral => {
                // with nobody to watch the show, a cleric of the village gives the day at once; else the cleric has to reach the bell
                let bell = self.vox_nearest_bell(center.0, center.1, center.2, radius.max(16) + 8);
                if !bell.is_some_and(|b| self.vox_player_near(b, cfg.events_show_range)) {
                    let mut cleric = false;
                    self.vox_villagers_in(center, radius, |m| cleric |= m.vil.vox.as_deref().is_some_and(|v| v.prof == Prof::Cleric));
                    if cleric {
                        if let Some(vox) = self.vox.as_mut() {
                            ev::funeral_shorten(&mut vox.villages[vi].mourning, now, cfg);
                            let k = key(vid, K_STEPS);
                            let st = vox.rt.show_step.get(&k).copied().unwrap_or(0);
                            vox.rt.show_step.insert(k, ev::with_flags(st, 1));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Runs `f` on every villager within the village (horizontal distance of the radius plus 16 from its centre).
    pub(super) fn vox_villagers_in(&mut self, center: (i32, i32, i32), radius: i32, mut f: impl FnMut(&mut crate::entity::PathMob)) {
        let lim = ((radius + 16) as f64).powi(2);
        for e in self.entity_map.values_mut() {
            if let Entity::PathMob(m) = e {
                if m.kind == MobKind::Villager {
                    let (dx, dz) = (m.base.x - center.0 as f64, m.base.z - center.2 as f64);
                    if dx * dx + dz * dz <= lim {
                        f(m);
                    }
                }
            }
        }
    }

    /// The feast takes a quarter of the food points out of the bell chests, from the last slots first.
    fn vox_feast_take(&mut self, cfg: &VoxConfig, vi: usize) {
        let Some(rec) = self.vox.as_ref().and_then(|v| v.villages.get(vi)) else { return };
        let (chests, total) = (rec.bell_chests.clone(), rec.bell_food);
        let mut want = ev::feast_take(total, cfg);
        let mut taken = 0;
        for c in chests.iter().rev() {
            if want <= 0 {
                break;
            }
            let Some(BlockEntity::Chest(ch)) = self.get_block_entity(c.x, c.y, c.z) else { continue };
            let taken_before = taken;
            for slot in ch.inventory.iter_mut().rev() {
                while want > 0 {
                    let Some(s) = slot.as_mut() else { break };
                    let p = super::food::points_of(cfg, s.id);
                    if p == 0 || s.size <= 0 {
                        break;
                    }
                    s.size -= 1;
                    want -= p;
                    taken += p;
                    if s.size <= 0 {
                        *slot = None;
                    }
                }
            }
            if taken > taken_before {
                self.vox_chest_changed(c.x, c.y, c.z);
            }
        }
        if let Some(rec) = self.vox.as_mut().and_then(|v| v.villages.get_mut(vi)) {
            rec.bell_food = (rec.bell_food - taken).max(0);
        }
    }

    /// A siege starts at the village (hook of `village_siege_tick`, vanilla village index): the alarm bell (also called by E4's own night check).
    pub(in crate::world) fn vox_events_alarm(&mut self, arena_village: usize) {
        let Some(cfg) = self.vox.as_ref().map(|v| v.cfg.clone()) else { return };
        if !cfg.parts.village_life {
            return;
        }
        if let Some(ri) = self.vox_rec_of_arena(arena_village) {
            // VOX-GUARD (playtest 0.7.16 item 6): a siege is an attack: the guards wake and arm
            if let Some(c) = self.vox.as_ref().and_then(|v| v.villages.get(ri)).map(|r| r.center) {
                self.vox_guard_alert(arena_village, c);
            }
            self.vox_alarm_look(&cfg, ri);
        }
    }

    /// Looks for a hostile within the village radius (only with a player near the bell): it keeps a ringing alarm up, and tells the threats what is inside
    /// (VOX-THREATS: the alarm itself is rung only by the Consul or a player).
    pub(in crate::world) fn vox_alarm_look(&mut self, cfg: &VoxConfig, ri: usize) {
        let now = self.time;
        let Some(rec) = self.vox.as_ref().and_then(|v| v.villages.get(ri)) else { return };
        let (vid, center, radius) = (rec.id, rec.center, rec.radius.max(16));
        let Some(bell) = self.vox_nearest_bell(center.0, center.1, center.2, radius + 8) else { return };
        if !self.vox_player_near(bell, cfg.events_show_range) {
            return;
        }
        let r2 = (radius as f64).powi(2);
        // (A4-5: the monsters are listed once per tick for every village's look, not scanned out of the entity map by each)
        let stamp = (now, self.entity_map.len());
        if self.vox.as_ref().and_then(|v| v.rt.hostiles.as_ref()).is_none_or(|h| (h.0, h.1) != stamp) {
            let list: Vec<(f64, f64, f64)> = self
                .entity_map
                .values()
                .filter_map(|e| match e {
                    Entity::PathMob(m) if crate::world::targets::is_monster_kind(m.kind) && !m.living.minion && !m.base.removed && m.living.health > 0.0 => Some((m.base.x, m.base.y, m.base.z)),
                    _ => None,
                })
                .collect();
            let Some(vox) = self.vox.as_mut() else { return };
            vox.rt.hostiles = Some((stamp.0, stamp.1, list));
        }
        let Some(vox) = self.vox.as_mut() else { return };
        let found = vox.rt.hostiles.as_ref().and_then(|h| {
            h.2.iter().copied().find(|&(x, y, z)| {
                let (dx, dy, dz) = (x - center.0 as f64, y - center.1 as f64, z - center.2 as f64);
                dx * dx + dz * dz <= r2 && dy.abs() <= 24.0
            })
        });
        let hostile = found.is_some();
        // (VOX-GUARD playtest review: a monster merely inside the radius (cave mobs, unlit-village zombies) is NOT an alert source: it kept every guard
        // awake all night. Only a monster hurting a villager, a siege start and a ringing alarm wake and arm the guards.)
        // VOX-THREATS hook 6 (THREATS.md section 3): nobody rings by himself any more. A ringing alarm is kept up while monsters are inside (never
        // shortened); a new alarm only comes from the Consul or a player (`World::vox_threat_bell_rung`). What is inside is the Consul's to see.
        if hostile {
            vox.rt.threat.seen.insert(vid, now);
        }
        let state = vox.rt.alarm.get(&vid).copied();
        if ev::alarm_active(state, now) {
            if hostile {
                let end = state.map_or(0, |s| s.0).max(now + i64::from(cfg.events_alarm_end));
                vox.rt.alarm.insert(vid, (end, end + i64::from(cfg.events_alarm_cooldown)));
            }
            return;
        }
        if hostile {
            self.vox_threat_hostile_seen(ri);
        }
        // VOX-THREATS hook 6 end
    }

    /// VOX-THREATS: the ringer of a village's alarm (the Consul's bed; `None`: nobody tolls, a player rang) and a fresh toll count.
    pub(in crate::world) fn vox_alarm_set_ringer(&mut self, vid: i32, bed: Option<[i32; 3]>) {
        let Some(vox) = self.vox.as_mut() else { return };
        match bed {
            Some(b) => vox.rt.show_step.insert(key(vid, K_RINGER), bed_key(b)),
            None => vox.rt.show_step.remove(&key(vid, K_RINGER)),
        };
        vox.rt.show_step.insert(key(vid, K_RING), 0);
    }

    /// The night look of the alarm, once per village and every 20th tick (every villager of the village passes here, in its pick or, between two picks, in its goal's
    /// continue check). Returns the village's record index; `None` when no event can run (nothing showing, no alarm, daylight) or the villager has no village.
    pub(in crate::world) fn vox_events_night_look(&mut self, cfg: &VoxConfig, ax: &AnimalCtx, tod: i32) -> Option<usize> {
        let vox = self.vox.as_ref()?;
        let dark = night(tod);
        if vox.rt.show.is_empty() && vox.rt.alarm.is_empty() && !dark && !vox.rt.moments.has_visits() {
            return None;
        }
        let ri = self.vox_rec_of_arena(ax.vil.village?)?;
        let now = self.time;
        if dark && now % 20 == 0 {
            let k = key(vox.villages[ri].id, K_SCAN);
            if vox.rt.show_step.get(&k) != Some(&(now as i32)) {
                self.vox.as_mut()?.rt.show_step.insert(k, now as i32);
                self.vox_alarm_look(cfg, ri);
            }
        }
        Some(ri)
    }

    /// Whether any village's alarm is ringing now (a goal then re-picks every tick: the ringer and the sleepers change at once).
    /// The alarm of the village of this villager rings (the one it re-picks every tick for; another village's alarm does not concern it, audit F9).
    pub(in crate::world) fn vox_alarm_of(&self, ax: &AnimalCtx) -> bool {
        let Some(vox) = self.vox.as_ref() else { return false };
        match ax.vil.village.and_then(|a| self.vox_rec_of_arena(a)).map(|ri| vox.villages[ri].id) {
            Some(vid) => ev::alarm_active(vox.rt.alarm.get(&vid).copied(), self.time),
            None => self.vox_alarm_any(),
        }
    }

    pub(in crate::world) fn vox_alarm_any(&self) -> bool {
        self.vox.as_ref().is_some_and(|v| v.rt.alarm.values().any(|s| ev::alarm_active(Some(*s), self.time)))
    }

    /// The schedule override of an event (the alarm: bed early, run to the bell; the gather shows): `Some((PHASE_EVENT, bell))`. Called first in `vox_override_pick`.
    pub(in crate::world) fn vox_events_pick(&mut self, cfg: &VoxConfig, e: &EntityBase, v: &VoxVillager, ax: &AnimalCtx, tod: i32) -> Option<(u8, (i32, i32, i32))> {
        let ri = self.vox_events_night_look(cfg, ax, tod)?;
        let now = self.time;
        let vox = self.vox.as_ref()?;
        let vid = vox.villages[ri].id;
        let pos = |p: [i32; 3]| (p[0], p[1], p[2]);
        if ev::alarm_active(vox.rt.alarm.get(&vid).copied(), now) {
            let ringer = vox.rt.show_step.get(&key(vid, K_RINGER)).copied();
            if let (Some(b), Some(bell)) = (v.bed, v.bell) {
                if ringer == Some(bed_key(b)) {
                    return Some((super::schedule::PHASE_EVENT, pos(bell)));
                }
            }
            // everyone else is in bed early
            return v.bed.map(|b| (super::schedule::PHASE_SLEEP, pos(b)));
        }
        let Some((kind, end)) = vox.rt.show.get(&vid).copied() else { return self.vox_birth_pick(cfg, v, ax, vid, tod) };
        let Some(bell) = v.bell else { return self.vox_birth_pick(cfg, v, ax, vid, tod) };
        // (a gather a player called with a bell: only the villagers of that bell, `bell.rs`)
        if kind == show_kind::CALL && !self.vox_call_covers(vid, bell) {
            return None;
        }
        // VOX-MOMENTS hook 3: a moment is not for everyone (the puddles are the children's)
        if crate::vox_ext::moments::is_moment(kind) && !crate::vox_ext::moments::joins(kind, ax.age, v.prof) {
            return self.vox_birth_pick(cfg, v, ax, vid, tod);
        }
        let (from, to) = ev::window(kind, cfg);
        if now < end && tod >= from && tod < to && self.vox_player_near(bell, cfg.events_show_range) {
            // (VOX places P4: attended "most, by need": the busy keep their work, the hurt go home, everyone else comes; the seat is claimed by `vox_goto`)
            return match self.vox_attend(cfg, e, v, super::attend::Gathering::Show(kind)) {
                None => Some((super::schedule::PHASE_EVENT, pos(bell))),
                Some(super::attend::Away::Home) => v.bed.map(|b| (super::schedule::PHASE_EVENT, pos(b))),
                Some(super::attend::Away::Busy) => None,
            };
        }
        self.vox_birth_pick(cfg, v, ax, vid, tod)
    }

    /// The cell a `PHASE_EVENT` goal walks to (VOX places P3, audit F5): at the villager's own bell a seat of the places service, never the bell block or the floor under it:
    /// the ringer of the alarm and the Consul on his errand take the rope's seat, the garrison an outer seat of the heart (it looks outward), the wedding pair the two front
    /// seats (each looks at the other), everyone else a seat of the heart of its gather group; a village with no area uses the ring round the bell. `None`: the place is full
    /// (or not built yet this tick): the goal does not start and the villager keeps its own day. Every other target (a refuge house, a home, a post) is walked to as it is.
    pub(in crate::world) fn vox_event_goto(&mut self, e: &EntityBase, ax: &AnimalCtx, t: (i32, i32, i32)) -> Option<(i32, i32, i32)> {
        self.vox_event_goto_as(e, ax, t, false)
    }

    /// [`Self::vox_event_goto`]; `muster`: the guard's line-up (`PHASE_MUSTER`) takes the garrison's outer seats of the heart like the alarm does (VOX places P6: the muster stands on
    /// the places' seats, never crowding the bell).
    pub(in crate::world) fn vox_event_goto_as(&mut self, e: &EntityBase, ax: &AnimalCtx, t: (i32, i32, i32), muster: bool) -> Option<(i32, i32, i32)> {
        let Some(v) = ax.vil.vox.as_deref() else { return Some(t) };
        let Some(bell) = v.bell.filter(|b| (b[0], b[1], b[2]) == t) else { return Some(t) };
        let Some(ri) = ax.vil.village.and_then(|a| self.vox_rec_of_arena(a)) else { return Some(t) };
        let Some(vox) = self.vox.as_ref() else { return Some(t) };
        // (audit S5: the places service is internal to village life and village work: with both off the show, the alarm and the muster walk to the bell as before)
        if !vox.cfg.parts.village_life && !vox.cfg.parts.work {
            return Some(t);
        }
        let (cfg, vid, now, day) = (vox.cfg.clone(), vox.villages[ri].id, self.time, self.day_time / 24000);
        let alarm = ev::alarm_active(vox.rt.alarm.get(&vid).copied(), now);
        let ringer = vox.rt.show_step.get(&key(vid, K_RINGER)).copied();
        let show = vox.rt.show.get(&vid).copied();
        let ringing = alarm && ringer.is_some() && v.bed.map(bed_key) == ringer;
        let consul = !muster && v.prof == Prof::Consul && (alarm || show.is_none());
        let garrison = (alarm || muster) && v.prof == Prof::Guard;
        let pair = show.is_some_and(|(k, _)| k == show_kind::WEDDING) && vox.rt.moments.pairs.get(&vid).is_some_and(|p| p.contains(&e.id));
        let vk = super::plaza::plaza_key(bell);
        let at = |c: super::places::PCell| Some((c[0], c[1], c[2]));
        let seat = |c: Claim| match c {
            Claim::Seat { cell, .. } | Claim::Queue { cell, .. } => at(cell),
            _ => None,
        };
        if ringing || consul {
            let rope = AnchorKey { kind: Kind::Rope, at: bell };
            let r = self.place_claim(vk, e.id, rope, Prio::Role, 0, 0);
            // (audit S6: a bell with no standable cell beside its floor has no rope seat: the ringer walks to the floor, as before the places)
            return seat(r).or_else(|| (r == Claim::Full && self.places_anchor_empty(vk, rope)).then_some(t));
        }
        if cfg.parts.work {
            self.plaza_ensure(&cfg, bell, day);
        }
        let Some((group, centre)) = self.plaza_show_group(bell, e) else {
            return seat(self.vox_ring_claim(e, t)).or_else(|| muster.then_some(t));
        };
        let heart = AnchorKey { kind: Kind::Heart, at: bell };
        let claim = if pair {
            self.place_claim(vk, e.id, AnchorKey { kind: Kind::Front, at: bell }, Prio::Role, super::places::STALL_GROUP - 1 - (vid as u16 & 0x3fff), 0)
        } else if garrison {
            self.place_ask(vk, e.id, heart, Prio::Role, group, centre, Ask { outer: true, ..Ask::default() })
        } else {
            self.place_claim(vk, e.id, heart, Prio::Social, group, centre)
        };
        // (audit S3: a muster with no seat to give (the heart is full of ones that stay, the area has not got its heart yet) lines up at the bell like before the places: the
        // refresh of the goal asks for a seat again)
        seat(claim).or_else(|| muster.then_some(t))
    }

    /// The cell a show's guest looks at from its seat: the bell for the ringer, the toll and the funeral, the other of the pair at a wedding, outward for the garrison, else
    /// the nearest villager (`places.rs` `place_face`).
    fn vox_event_face(&self, e: &EntityBase, show: Option<(u8, i64)>, ringing: bool, bell: (i32, i32, i32)) -> Option<(i32, i32, i32)> {
        let rope = matches!(self.place_of(e.id), Some((k, _)) if k.kind == Kind::Rope);
        if ringing || rope || show.is_some_and(|(k, _)| k == show_kind::FUNERAL) {
            return Some(bell);
        }
        self.place_face(e, e.id).map(|c| (c[0], c[1], c[2]))
    }

    /// The guards' part of an event, called first in `vox_guard_pick` (E1's pick): while the alarm rings the garrison guards, and the billeted guards in their sleep
    /// hours, converge on the bell (`PHASE_EVENT`: walk there and stand); at a promotion the members of a patrol line up at the bell behind their Centurion
    /// (`PHASE_MUSTER`, E1's group walk). `None` leaves the guard's own pick.
    pub(in crate::world) fn vox_events_guard_pick(&mut self, cfg: &VoxConfig, v: &VoxVillager, ax: &AnimalCtx, tod: i32) -> Option<(u8, (i32, i32, i32))> {
        let g = v.guard.as_ref()?;
        let vox = self.vox.as_ref()?;
        if vox.rt.show.is_empty() && vox.rt.alarm.is_empty() {
            return None;
        }
        let ri = self.vox_rec_of_arena(ax.vil.village?)?;
        let vid = vox.villages[ri].id;
        let bell = v.bell?;
        let pos = (bell[0], bell[1], bell[2]);
        if ev::alarm_active(vox.rt.alarm.get(&vid).copied(), self.time) {
            let asleep = tod >= cfg.patrol_sleep_start || tod < cfg.patrol_sleep_end;
            return (g.garrison || (g.billet.is_some() && asleep)).then_some((super::schedule::PHASE_EVENT, pos));
        }
        let (kind, end) = vox.rt.show.get(&vid).copied()?;
        let (from, to) = ev::window(kind, cfg);
        if kind == show_kind::PROMOTION && g.patrol != 0 && super::patrols::eligible(cfg, g) && self.time < end && tod >= from && tod < to && self.vox_player_near(bell, cfg.events_show_range) {
            return Some((super::schedule::PHASE_MUSTER, pos));
        }
        None
    }

    /// The goal tick of `PHASE_EVENT` (`spot` and `timer` are the goal's scratch fields): the walk to the bell, then the activity and the sounds of the show.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_event_tick(
        &mut self,
        cfg: &VoxConfig,
        e: &EntityBase,
        l: &mut LivingBase,
        nav: &mut Navigation,
        ax: &mut AnimalCtx,
        target: (i32, i32, i32),
        goto_out: &mut (i32, i32, i32),
        spot: &mut Option<(i32, i32, i32)>,
        timer: &mut i32,
    ) {
        let goto = *goto_out;
        let Some(ri) = ax.vil.village.and_then(|a| self.vox_rec_of_arena(a)) else {
            // (audit S9: a villager with no vanilla village object (a lone house: the hurt one resting at its bed) has no show to join: the plain walk to the target, then it stands)
            if super::schedule::dist2(e, target.0 as f64 + 0.5, target.1 as f64, target.2 as f64 + 0.5) > 25.0 {
                *timer -= 1;
                if *timer <= 0 || nav.is_done() {
                    *timer = 40;
                    if !self.vox_walk_to(e, l, nav, (target.0 as f64 + 0.5, target.1 as f64, target.2 as f64 + 0.5), self.vox_pace(e, ax), ax.safe_fall) && self.vox_walk_gave_up(e.id) {
                        self.vox_unreach_set(e.id, super::walk::unreach::EVENT);
                    }
                }
            } else {
                nav.path = None;
            }
            super::show::set_event_activity(ax, act::IDLE);
            return;
        };
        let (now, tod) = (self.time, (self.day_time % 24_000) as i32);
        let Some(vox) = self.vox.as_ref() else { return };
        let vid = vox.villages[ri].id;
        let show = vox.rt.show.get(&vid).copied();
        let ringer = vox.rt.show_step.get(&key(vid, K_RINGER)).copied();
        let ringing = ringer.is_some() && ev::alarm_active(vox.rt.alarm.get(&vid).copied(), now) && ax.vil.vox.as_deref().and_then(|v| v.bed).map(bed_key) == ringer;
        // (VOX-BELL-SPREAD: a show gathers on the floor under a hanging bell, not at the bell block up in the air)
        // (only for the village's own bell: `PHASE_EVENT` is also the walk to a refuge house, a child's far cell, a garrison post)
        let at_bell = ax.vil.vox.as_deref().and_then(|v| v.bell).is_some_and(|b| (b[0], b[1], b[2]) == target);
        // (VOX places P3: at the own bell the goal's `goto` is the villager's seat, reached to a block; the bell's floor is only the walk of a village with no seat to give)
        let seated = at_bell && goto != target;
        let (bx, by, bz) = if seated { goto } else if at_bell { self.vox_bell_floor(target) } else { target };
        if super::schedule::dist2(e, bx as f64 + 0.5, by as f64, bz as f64 + 0.5) > if seated { 1.0 } else { 25.0 } {
            *timer -= 1;
            if *timer <= 0 || nav.is_done() {
                *timer = 40;
                // (P2-7: the walk to the show was given up: the event pick leaves this villager alone for the wait of `unreach::EVENT`)
                if !self.vox_walk_to(e, l, nav, (bx as f64 + 0.5, by as f64, bz as f64 + 0.5), self.vox_pace(e, ax), ax.safe_fall) && self.vox_walk_gave_up(e.id) {
                    // (review R6: a seat at the show another villager blocks costs that seat only: the goal walks on to another seat of the place)
                    if let Some(c) = if seated { self.vox_walk_reseat(e) } else { None } {
                        *goto_out = (c[0], c[1], c[2]);
                        (*spot, *timer) = (None, 0);
                        return;
                    }
                    self.vox_unreach_set(e.id, super::walk::unreach::EVENT);
                }
            }
            super::show::set_event_activity(ax, act::IDLE);
            return;
        }
        // audit M1: at its bed (the sick rest of the work hours, the hurt's walk home from a gathering) it heals
        if ax.vil.vox.as_deref().and_then(|v| v.bed).is_some_and(|b| (b[0], b[1], b[2]) == target) {
            self.vox_rest_heal(e, l, ax);
        }
        if seated {
            // (on its seat the walk is over; it looks where the seat says, asked again every 40 ticks)
            nav.path = None;
            if spot.is_none() || (now + e.id as i64) % 40 == 0 {
                *spot = self.vox_event_face(e, show, ringing, target);
            }
        }
        // VOX-THREATS hook 7b: the Consul who knows reaches the rope: the alarm (or, hurt, he goes home)
        if self.vox_threat_consul_at_bell(e, l, ax, ri, target) {
            return;
        }
        // (VOX-BELL-SPREAD, audit F5: a villager that is at the show stands where it is: its walk is over, it does not keep going into the bell; the alarm's
        // garrison and the ringer walk on)
        if at_bell && !ringing && !ev::alarm_active(self.vox.as_ref().and_then(|w| w.rt.alarm.get(&vid).copied()), now) {
            nav.path = None;
        }
        if ringing {
            super::show::set_event_activity(ax, act::RING);
            if self.vox_step(key(vid, K_RING), now, 20, cfg.events_alarm_rings).is_some() {
                self.vox_sound_at(target, BELL_RING, 3.0, 0.9);
            }
            return;
        }
        if self.vox_birth_stand(cfg, e, ax, vid, target) {
            return;
        }
        // (a goal to a refuge or a home has no part in the show)
        if !at_bell {
            return;
        }
        let Some((kind, _)) = show else { return };
        let steps_key = key(vid, K_STEPS);
        match kind {
            show_kind::WEDDING => {
                // (A4-2) the pair gets the hearts, the cleric or the Consul stands before them, the rest celebrate; two rings
                let prof = ax.vil.vox.as_deref().map(|v| v.prof);
                let pair = self.vox.as_ref().and_then(|w| w.rt.moments.pairs.get(&vid).copied());
                let act_now = if matches!(prof, Some(Prof::Cleric | Prof::Consul)) { act::GATHER } else { act::CELEBRATE };
                super::show::set_event_activity(ax, act_now);
                if pair.is_some_and(|p| p.contains(&e.id)) && (now + e.id as i64) % 40 == 0 {
                    self.entity_notify(EntityEvent::Status { entity: e.network_id, status: 12 });
                }
                if self.vox_step(steps_key, now, 40, 2).is_some() {
                    self.vox_sound_at(target, WEDDING_RING, 3.0, 1.0);
                }
            }
            show_kind::FUNERAL => {
                super::show::set_event_activity(ax, act::MOURN);
                // a cleric at the bell: the newest mourning ends a day earlier (once)
                if ax.vil.vox.as_deref().is_some_and(|v| v.prof == Prof::Cleric) {
                    let st = self.vox.as_ref().and_then(|w| w.rt.show_step.get(&steps_key).copied()).unwrap_or(0);
                    if ev::state_flags(st) & 1 == 0 {
                        if let Some(w) = self.vox.as_mut() {
                            ev::funeral_shorten(&mut w.villages[ri].mourning, now, cfg);
                            w.rt.show_step.insert(steps_key, ev::with_flags(st, 1));
                        }
                    }
                }
                if self.vox_step(steps_key, now, 40, cfg.events_funeral_tolls).is_some() {
                    self.vox_sound_at(target, BELL_RING, 3.0, 0.5);
                }
            }
            show_kind::PROMOTION | show_kind::FEAST | show_kind::FESTIVAL => {
                super::show::set_event_activity(ax, if kind == show_kind::PROMOTION { act::GATHER } else { act::CELEBRATE });
                let (from, n) = ev::fireworks(kind);
                if tod >= from {
                    if let Some(i) = self.vox_step(steps_key, now, 40, n) {
                        if kind == show_kind::PROMOTION {
                            self.vox_sound_at(target, crate::villager_sound::tagged(crate::villager_sound::Kind::Bell, "random.levelup"), 1.0, 1.0);
                        }
                        self.vox_launch_rocket(target, i as usize);
                    }
                }
            }
            // VOX-MOMENTS hook 3: the village-life moments (`moments.rs`)
            k if crate::vox_ext::moments::is_moment(k) => self.vox_moment_show_tick(e, ax, vid, target, k),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vox_ext::types::tier;
    use crate::vox_ext::{VoxVillage, VoxVillager, VoxWorld};
    use std::sync::Arc;

    fn world_with(rec: VoxVillage) -> (World, Arc<VoxConfig>) {
        let mut w = World::new(true);
        let cfg = Arc::new(VoxConfig::default());
        let mut vox = VoxWorld::new(cfg.clone());
        vox.villages.push(rec);
        w.vox = Some(Box::new(vox));
        (w, cfg)
    }

    fn town() -> VoxVillage {
        VoxVillage {
            id: 1,
            happiness: 60,
            center: (0, 64, 0),
            radius: 32,
            adults: 22,
            professions: 7,
            ledger: Some(crate::chunk::BlockPos { x: 1, y: 64, z: 1 }),
            tier: tier::TOWN,
            ..Default::default()
        }
    }

    fn rec(w: &World) -> &VoxVillage {
        &w.vox.as_ref().expect("VOX").villages[0]
    }

    #[test]
    fn the_keys_of_one_village_do_not_meet() {
        let ks = [K_STEPS, K_SCAN, K_RING, K_RINGER, K_FUNERAL].map(|k| key(7, k));
        let mut sorted = ks.to_vec();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), ks.len());
        assert_ne!(key(7, K_STEPS), key(8, K_STEPS));
        assert_ne!(bed_key([1, 64, 2]), bed_key([2, 64, 1]));
    }

    #[test]
    fn it_is_night_when_hostiles_walk() {
        assert!(!night(6_000) && !night(12_000) && night(14_000) && !night(23_900));
    }

    #[test]
    fn a_tier_up_queues_one_title_and_a_tier_down_waits_three_dawns() {
        let (mut w, cfg) = world_with(VoxVillage { tier: tier::VILLAGE, ..town() });
        w.vox_tiers_dawn(&cfg, 0, 3);
        assert_eq!(rec(&w).tier, tier::TOWN);
        assert_eq!(w.vox.as_ref().expect("VOX").rt.titles.len(), 1);
        w.vox_tiers_dawn(&cfg, 0, 4);
        assert_eq!(w.vox.as_ref().expect("VOX").rt.titles.len(), 1, "no title without a change");
        w.vox.as_mut().expect("VOX").villages[0].happiness = 10;
        for _ in 0..2 {
            w.vox_tiers_dawn(&cfg, 0, 5);
        }
        assert_eq!(rec(&w).tier, tier::TOWN);
        w.vox_tiers_dawn(&cfg, 0, 7);
        assert_eq!(rec(&w).tier, tier::VILLAGE);
        assert_eq!(w.vox.as_ref().expect("VOX").rt.titles.len(), 1, "a tier-down sends no title");
    }

    #[test]
    fn one_event_a_day_in_priority_order_and_the_rest_wait() {
        let (mut w, cfg) = world_with(VoxVillage { rank_changed: true, funeral_due: true, bell_food: 80, bell_food_kinds: 4, ..town() });
        w.vox_events_dawn(&cfg, 0, 10);
        let vox = w.vox.as_ref().expect("VOX");
        assert_eq!(vox.rt.show.get(&1).map(|s| s.0), Some(show_kind::FUNERAL));
        assert!(!vox.villages[0].funeral_due && vox.villages[0].rank_changed, "the promotion waits a day");
        assert_eq!(vox.villages[0].last_feast, 0, "no feast on a funeral day");
        w.vox_events_dawn(&cfg, 0, 11);
        assert_eq!(w.vox.as_ref().expect("VOX").rt.show.get(&1).map(|s| s.0), Some(show_kind::PROMOTION));
        w.vox_events_dawn(&cfg, 0, 12);
        let vox = w.vox.as_ref().expect("VOX");
        assert_eq!(vox.rt.show.get(&1).map(|s| s.0), Some(show_kind::FEAST));
        // the feast is remembered: leisure for 2 days from its evening, and not again for 8 days
        assert_eq!(vox.villages[0].last_feast, 12);
        assert!(vox.villages[0].feast_until > w.time + 2 * 24_000);
        w.vox_events_dawn(&cfg, 0, 13);
        assert!(!w.vox.as_ref().expect("VOX").rt.show.contains_key(&1));
    }

    #[test]
    fn a_festival_after_three_happy_dawns_sets_the_rare_roll_and_ends_with_the_cycle() {
        let (mut w, cfg) = world_with(VoxVillage { happiness: 80, ..town() });
        for day in 20..22 {
            w.vox_events_dawn(&cfg, 0, day);
            assert!(w.vox.as_ref().expect("VOX").rt.show.is_empty());
        }
        w.vox_events_dawn(&cfg, 0, 22);
        let vox = w.vox.as_ref().expect("VOX");
        assert_eq!(vox.rt.show.get(&1).map(|s| s.0), Some(show_kind::FESTIVAL));
        assert!(vox.villages[0].extra_rare && vox.villages[0].last_festival == 22 && vox.villages[0].h_streak == 0);
        // the flag stays through the next re-roll (day 24 with 2-day cycles) and is gone a day after it
        let c = cfg.economy_cycle_days.max(1) as i64;
        let boundary = (22 / c + 1) * c;
        w.vox_events_dawn(&cfg, 0, boundary);
        assert!(w.vox.as_ref().expect("VOX").villages[0].extra_rare);
        w.vox_events_dawn(&cfg, 0, boundary + 1);
        assert!(!w.vox.as_ref().expect("VOX").villages[0].extra_rare);
    }

    #[test]
    fn a_death_makes_one_funeral_and_a_cleric_shortens_the_mourning_only_with_nobody_to_watch() {
        let (mut w, cfg) = world_with(VoxVillage { tier: tier::VILLAGE, ..town() });
        w.time = 10 * 24_000 + 200;
        w.day_time = w.time;
        let now = w.time;
        crate::vox_ext::happiness::add_mourning(&mut w.vox.as_mut().expect("VOX").villages[0].mourning, now - 500, (1, 2), false, &cfg);
        let until = w.vox.as_ref().expect("VOX").villages[0].mourning[0].until;
        w.vox_events_dawn(&cfg, 0, 10);
        assert_eq!(w.vox.as_ref().expect("VOX").rt.show.get(&1).map(|s| s.0), Some(show_kind::FUNERAL));
        // (no cleric in the world: the mourning keeps its length)
        assert_eq!(rec(&w).mourning[0].until, until);
        // the same death does not make a second funeral the next dawn
        w.time += 24_000;
        w.day_time = w.time;
        w.vox_events_dawn(&cfg, 0, 11);
        assert!(!w.vox.as_ref().expect("VOX").rt.show.contains_key(&1));
    }

    fn wedding_world(rec: VoxVillage) -> (World, Arc<VoxConfig>) {
        let (mut w, cfg) = world_with(rec);
        w.time = 10 * 24_000 + 100;
        w.day_time = w.time;
        (w, cfg)
    }

    #[test]
    fn a_wedding_ranks_below_a_funeral_and_a_promotion_and_above_a_feast() {
        let (mut w, cfg) = wedding_world(VoxVillage { wedding_due: true, rank_changed: true, bell_food: 80, bell_food_kinds: 4, ..town() });
        w.vox_events_dawn(&cfg, 0, 10);
        assert_eq!(w.vox.as_ref().expect("VOX").rt.show.get(&1).map(|s| s.0), Some(show_kind::PROMOTION));
        assert!(rec(&w).wedding_due, "the wedding waits a day");
        w.vox_events_dawn(&cfg, 0, 11);
        let vox = w.vox.as_ref().expect("VOX");
        assert_eq!(vox.rt.show.get(&1).map(|s| s.0), Some(show_kind::WEDDING));
        assert!(!vox.villages[0].wedding_due && vox.villages[0].last_feast == 0, "a wedding day holds no feast");
        assert_eq!(vox.villages[0].chronicle.iter().map(|r| (r.day, r.kind)).collect::<Vec<_>>(), vec![(11, chronicle::kind::WEDDING)]);
        w.vox_events_dawn(&cfg, 0, 12);
        assert_eq!(w.vox.as_ref().expect("VOX").rt.show.get(&1).map(|s| s.0), Some(show_kind::FEAST));
        assert_eq!(rec(&w).chronicle.last().map(|r| r.kind), Some(chronicle::kind::FEAST));
    }

    #[test]
    fn with_both_of_the_pair_gone_there_is_no_wedding_and_with_moments_off_none_either() {
        let (mut w, cfg) = wedding_world(VoxVillage { wedding_due: true, ..town() });
        w.vox.as_mut().expect("VOX").rt.moments.pairs.insert(1, [900, 901]);
        w.vox_events_dawn(&cfg, 0, 10);
        assert!(!w.vox.as_ref().expect("VOX").rt.show.contains_key(&1) && !rec(&w).wedding_due);
        assert!(rec(&w).chronicle.is_empty());
        assert!(!w.vox.as_ref().expect("VOX").rt.moments.pairs.contains_key(&1), "the pair is forgotten");
        let off = Arc::new(VoxConfig { events_moments: false, ..VoxConfig::default() });
        let (mut w, _) = wedding_world(VoxVillage { wedding_due: true, ..town() });
        w.vox_events_dawn(&off, 0, 10);
        assert!(!w.vox.as_ref().expect("VOX").rt.show.contains_key(&1));
        // a reload forgot the pair: the wedding still happens
        let (mut w, cfg) = wedding_world(VoxVillage { wedding_due: true, ..town() });
        w.vox_events_dawn(&cfg, 0, 10);
        assert_eq!(w.vox.as_ref().expect("VOX").rt.show.get(&1).map(|s| s.0), Some(show_kind::WEDDING));
    }

    #[test]
    fn a_birth_makes_a_row_a_wedding_and_a_visit_the_neighbours_walk_to_in_the_gather_window() {
        let (mut w, cfg) = wedding_world(town());
        w.vox_birth_moment(0, 5, 6, [10, 61, 10]);
        let vox = w.vox.as_ref().expect("VOX");
        assert!(vox.villages[0].wedding_due);
        assert_eq!(vox.rt.moments.pairs.get(&1), Some(&[5, 6]));
        assert_eq!(vox.villages[0].chronicle.iter().map(|r| r.kind).collect::<Vec<_>>(), vec![chronicle::kind::BIRTH]);
        let mut near = VoxVillager::fresh(-1);
        near.bed = Some([4, 61, 6]);
        let mut far = VoxVillager::fresh(-1);
        far.bed = Some([50, 61, 6]);
        let gather = cfg.schedule_gather_start + 10;
        // born in the morning (day 10, tick 100): the visit is today's gather
        w.time = 10 * 24_000 + i64::from(gather);
        assert_eq!(w.vox_birth_home(&cfg, &near, 0, 1, gather), Some([10, 61, 10]));
        assert_eq!(w.vox_birth_home(&cfg, &far, 0, 1, gather), None, "beds within 16 only");
        assert_eq!(w.vox_birth_home(&cfg, &near, -1000, 1, gather), None, "no children");
        assert_eq!(w.vox_birth_home(&cfg, &near, 0, 2, gather), None, "another village's newborn");
        assert_eq!(w.vox_birth_home(&cfg, &near, 0, 1, cfg.schedule_meal_start), None, "after the gather");
        let mut guard = near.clone();
        guard.prof = Prof::Guard;
        assert_eq!(w.vox_birth_home(&cfg, &guard, 0, 1, gather), None, "guards keep their post");
        // nobody asks for the visit with nobody near it (no player in this world)
        assert!(!w.vox_player_near([10, 61, 10], cfg.events_show_range));
        // the dawn drops a visit that is over
        w.time = 11 * 24_000;
        w.day_time = w.time;
        w.vox_events_dawn(&cfg, 0, 11);
        assert!(!w.vox.as_ref().expect("VOX").rt.moments.has_visits());
        // with moments off a birth only makes its row
        let off = VoxConfig { events_moments: false, ..VoxConfig::default() };
        let (mut w, _) = world_with(town());
        w.vox.as_mut().expect("VOX").cfg = Arc::new(off);
        w.vox_birth_moment(0, 5, 6, [10, 61, 10]);
        assert!(!rec(&w).wedding_due && !w.vox.as_ref().expect("VOX").rt.moments.has_visits());
        assert_eq!(rec(&w).chronicle.len(), 1);
    }

    #[test]
    fn a_death_is_a_row_with_the_profession_the_level_and_the_cause_and_a_bandit_has_none() {
        let (mut w, _cfg) = wedding_world(town());
        let a = w.villages.new_village();
        w.villages.arena[a].center = (0, 64, 0);
        w.villages.arena[a].radius = 32;
        let mut v = w.new_villager(0, 1.5, 64.0, 1.5);
        v.living.village = Some(a);
        let mut rec1 = VoxVillager::fresh(-1);
        rec1.prof = Prof::Farmer;
        rec1.level = 3;
        w.vox.as_mut().expect("VOX").snap.insert(v.base.network_id, crate::world::vox::share(rec1));
        let by_player = super::super::mobs::Attacker { id: 99, x: 0.0, y: 0.0, z: 0.0, player: true, living: true, looting: 0 };
        w.vox_chron_death(&v.base, &v.living, Some(by_player));
        v.base.on_fire_timer = 40;
        w.vox_chron_death(&v.base, &v.living, None);
        let rows = rec(&w).chronicle.clone();
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].kind, rows[0].arg, chronicle::death_level(&rows[0]), chronicle::death_cause(&rows[0])), (chronicle::kind::DEATH, Prof::Farmer.id(), 3, chronicle::cause::PLAYER));
        assert_eq!((chronicle::death_cause(&rows[1]), rows[1].day), (chronicle::cause::FIRE, 10));
        // a bandit is not mourned and not remembered
        let mut b = VoxVillager::fresh(-1);
        b.bandit = true;
        w.vox.as_mut().expect("VOX").snap.insert(v.base.network_id, crate::world::vox::share(b));
        w.vox_chron_death(&v.base, &v.living, None);
        assert_eq!(rec(&w).chronicle.len(), 2);
        // no village: no row, no crash
        v.living.village = None;
        w.vox_chron_death(&v.base, &v.living, None);
        assert_eq!(rec(&w).chronicle.len(), 2);
    }

    #[test]
    fn a_tier_change_is_a_row_either_way_and_the_chronicle_switch_stops_the_rows() {
        let (mut w, cfg) = world_with(VoxVillage { tier: tier::VILLAGE, ..town() });
        w.vox_tiers_dawn(&cfg, 0, 5);
        assert_eq!(rec(&w).chronicle.iter().map(|r| (r.day, r.kind, r.arg)).collect::<Vec<_>>(), vec![(5, chronicle::kind::TIER, tier::TOWN)]);
        let off = Arc::new(VoxConfig { events_chronicle: false, ..VoxConfig::default() });
        let (mut w, _) = world_with(VoxVillage { tier: tier::VILLAGE, ..town() });
        w.vox_tiers_dawn(&off, 0, 5);
        assert!(rec(&w).chronicle.is_empty());
        w.vox_chron(Some(0), |d| Some(chronicle::plain_row(d, chronicle::kind::FEAST)));
        w.vox.as_mut().expect("VOX").cfg = off;
        w.vox_chron(Some(0), |d| Some(chronicle::plain_row(d, chronicle::kind::FEAST)));
        assert_eq!(rec(&w).chronicle.len(), 1, "only the row made with the switch on");
        w.vox_chron(Some(9), |d| Some(chronicle::plain_row(d, chronicle::kind::FEAST)));
        w.vox_chron(None, |d| Some(chronicle::plain_row(d, chronicle::kind::FEAST)));
    }

    #[test]
    fn no_alarm_without_a_player_or_a_village_and_nothing_crashes_in_an_empty_world() {
        let (mut w, cfg) = world_with(town());
        w.vox_events_alarm(0);
        w.vox_events_alarm(7);
        let k = w.vox_rec_of_arena(0);
        assert!(k.is_none(), "no vanilla village");
        w.vox_alarm_look(&cfg, 0);
        assert!(w.vox.as_ref().expect("VOX").rt.alarm.is_empty());
    }
}
