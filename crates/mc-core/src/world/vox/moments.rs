//! VOX village-life moments, the world side (`docs/extensions/villagers/MOMENTS.md`; rules: `vox_ext/moments.rs`): the feast of thanks or the vigil after a
//! threat, the harvest dance on the moon week's rest day, the children after the rain, the new master's day.
//!
//! A moment is a show kind on the alpha-2 gather machinery (`events.rs`): it becomes *due* (`VoxRuntime::life`), starts in its window once the village's
//! show slot is free and a player is near the village, and then every villager that joins walks to its bell (`PHASE_EVENT`) and plays its part.
//! Everything is behind `events.moments` and `vox-village-life`; nothing here draws a Random.
//!
//! Cost: the dawn slot reads a few fields per village; the 20-tick step is one weather compare and, only while a moment is due or the rain just stopped,
//! one pass over the village records; the show tick runs only for villagers already standing at a bell.
//!
//! The hooks in shared files, each marked `VOX-MOMENTS hook`:
//!  1. `village_data.rs` `vox_tick`: the 20-tick step ([`World::vox_moments_tick`]).
//!  2. `village_data.rs` `vox_village_dawn_slots`: the dawn slot, after the events' ([`World::vox_moments_dawn`]).
//!  3. `events.rs` `vox_events_pick`: who joins (`moments::joins`); `vox_event_tick`: the part at the bell ([`World::vox_moment_show_tick`]).
//!  4. `vox_ext/events.rs` `window`: the moments' windows.
//!  5. `show.rs` `tick_held` / `is_show_item`: the food or the torch in the hand (`moments::held`).
//!  6. `eval.rs` `vox_dawn_eval`: a level-up to the top level ([`World::vox_moments_mastered`]).
//!  7. `vox_ext/mod.rs`: `VoxRuntime::life`, `pub mod moments`; `world/vox/mod.rs`: `pub mod moments`.
//!
//! NOT COMPILED YET (written code-only, 2026-11-17).

use super::*;
use crate::vox_ext::events as ev;
use crate::vox_ext::moments::{self as mo, kind, Due};
use crate::vox_ext::threat::Act;
use crate::vox_ext::types::{act, flag};
use crate::vox_ext::work::{day_kind, DayKind};

/// The moment's tick puts the food or the torch in the hand (`show.rs` `tick_held` reads the bit; the goal's stop clears it).
fn carry(ax: &mut AnimalCtx) {
    if ax.vil.vox.as_deref().is_some_and(|v| v.flags & flag::CARRY == 0) {
        super::schedule::vox_mut(ax).flags |= flag::CARRY;
    }
}

impl World {
    /// Hook 2, the village dawn slot (after `vox_events_dawn`, before `vox_threat_dawn` ends an aftermath): what became due overnight.
    pub(in crate::world) fn vox_moments_dawn(&mut self, cfg: &VoxConfig, vi: usize, day: i64) {
        if !cfg.events_moments {
            return;
        }
        let Some(vox) = self.vox.as_deref_mut() else { return };
        let (life, Some(rec)) = (&mut vox.rt.life, vox.villages.get(vi)) else { return };
        let vid = rec.id;
        life.expire(vid, day);
        if rec.hostile {
            return;
        }
        // the end of a threat, answered once (the aftermath may last several dawns while off-screen results wait for the chunks)
        let t = &rec.threat;
        if t.act == Act::Aftermath && life.seen_threat.get(&vid) != Some(&t.day) {
            life.seen_threat.insert(vid, t.day);
            let toll = mo::Toll {
                villagers: t.lost_villagers + t.pending_villagers,
                guards: t.lost_guards + t.pending_guards,
                livestock: t.lost_livestock + t.pending_livestock,
                // (this threat's broken blocks only: the ledger outlives the threat that filled it, and ramp dirt is no damage)
                blocks: t.ledger.entries.iter().filter(|e| !e.added && e.event == (t.day & 0xFFF) as i32).count() as i32 + t.pending_blocks,
            };
            if let Some(k) = mo::mood(t.kind, toll).and_then(mo::moment_of) {
                life.offer(vid, Due { kind: k, until_day: day + mo::KEEP_DAYS, star: 0 });
            }
        }
        // the rest day of the moon week: was it a good week for the bell chests?
        if day_kind(cfg, day) == DayKind::Rest {
            let food = rec.bell_food;
            if life.harvest.insert(vid, food).is_some_and(|prev| mo::harvest_good(prev, food, rec.adults)) {
                life.offer(vid, Due { kind: kind::HARVEST, until_day: day, star: 0 });
            }
        }
    }

    /// Hook 6: the villager `id` of village `vi` (record index) reached `level` at this dawn; the top level is a moment.
    pub(in crate::world) fn vox_moments_mastered(&mut self, vi: Option<usize>, id: u64, level: i32) {
        if level < mo::TOP_LEVEL {
            return;
        }
        let day = self.day_time / 24_000;
        let Some(vox) = self.vox.as_deref_mut() else { return };
        if !vox.cfg.events_moments {
            return;
        }
        let Some(vid) = vi.and_then(|i| vox.villages.get(i)).map(|r| r.id) else { return };
        vox.rt.life.offer(vid, Due { kind: kind::MASTER, until_day: day + mo::KEEP_DAYS, star: id });
    }

    /// Hook 1, every 20th tick: the rain mark, and the start of a due moment (in its window, the show slot free, no strike, no alarm, a player near the village).
    pub(in crate::world) fn vox_moments_tick(&mut self) {
        let raining = self.is_raining();
        let (now, tod, day) = (self.time, (self.day_time % 24_000) as i32, self.day_time / 24_000);
        let mut starts = Vec::new();
        let (cfg, broke) = {
            let Some(vox) = self.vox.as_deref_mut() else { return };
            let cfg = vox.cfg.clone();
            if !cfg.events_moments || !cfg.parts.village_life {
                return;
            }
            let broke = vox.rt.life.rain.is_some_and(|was| mo::rain_broke(was, raining, tod, &cfg));
            vox.rt.life.rain = Some(raining);
            if !broke && vox.rt.life.due.is_empty() {
                return;
            }
            if broke {
                for rec in vox.villages.iter().filter(|r| !r.hostile) {
                    vox.rt.life.offer(rec.id, Due { kind: kind::PUDDLES, until_day: day, star: 0 });
                }
            }
            for rec in vox.villages.iter() {
                let Some(d) = vox.rt.life.due.get(&rec.id) else { continue };
                let (from, to) = mo::window(d.kind, &cfg);
                if tod < from || tod >= to || matches!(rec.threat.act, Act::Tell | Act::Strike) {
                    continue;
                }
                if ev::alarm_active(vox.rt.alarm.get(&rec.id).copied(), now) || vox.rt.show.get(&rec.id).is_some_and(|s| s.1 > now) {
                    continue;
                }
                starts.push((rec.id, d.kind, rec.center, rec.radius, to));
            }
            (cfg, broke)
        };
        for (vid, k, c, r, to) in starts {
            if self.nearest_player(c.0 as f64, c.1 as f64, c.2 as f64, (r + cfg.events_show_range) as f64).is_none() {
                continue;
            }
            let Some(vox) = self.vox.as_deref_mut() else { return };
            let left = (to - tod) as i64;
            let len = if k == kind::PUDDLES { left.min(mo::PUDDLES_TICKS) } else { left };
            vox.rt.life.begin(vid);
            vox.rt.show.insert(vid, (k, now + len));
        }
        // the children play now or not at all: a rain that stopped with nobody to see is no moment later in the day
        if broke {
            if let Some(vox) = self.vox.as_deref_mut() {
                vox.rt.life.due.retain(|_, d| d.kind != kind::PUDDLES);
            }
        }
    }

    fn vox_moment_step(&mut self, vid: i32, per: i64, max: i32) -> Option<i32> {
        let now = self.time;
        self.vox.as_deref_mut()?.rt.life.step(vid, now, per, max)
    }

    /// Hook 3, the part of a villager that stands at its bell (`target`) while the moment `k` of its village `vid` runs.
    pub(in crate::world) fn vox_moment_show_tick(&mut self, e: &EntityBase, ax: &mut AnimalCtx, vid: i32, target: (i32, i32, i32), k: u8) {
        let now = self.time;
        match k {
            kind::THANKS => {
                super::show::set_event_activity(ax, act::CELEBRATE);
                carry(ax);
                if let Some(i) = self.vox_moment_step(vid, 60, 2) {
                    self.vox_launch_rocket(target, i as usize);
                }
                if (now + e.id as i64) % 100 == 0 {
                    self.vox_moment_gift(e, ax, vid);
                }
            }
            kind::VIGIL => {
                super::show::set_event_activity(ax, act::MOURN);
                carry(ax);
                if self.vox_moment_step(vid, 60, 3).is_some() {
                    self.vox_sound_at(target, super::events::BELL_RING, 3.0, 0.5);
                }
            }
            kind::HARVEST => {
                super::show::set_event_activity(ax, act::CELEBRATE);
                carry(ax);
                if self.vox_moment_step(vid, 60, 1).is_some() {
                    self.vox_sound_at(target, super::events::BELL_RING, 3.0, 1.0);
                }
            }
            kind::PUDDLES => super::show::set_event_activity(ax, act::CELEBRATE),
            kind::MASTER => {
                // the master works its craft at the bell (the work pose puts its tool in the hand, `tick_held`), the rest cheer; one rocket
                let star = self.vox.as_ref().is_some_and(|w| w.rt.life.star.get(&vid) == Some(&e.id));
                super::show::set_event_activity(ax, if star { act::WORK } else { act::CELEBRATE });
                if let Some(i) = self.vox_moment_step(vid, 60, 1) {
                    self.vox_sound_at(target, "random.levelup", 1.0, 1.0);
                    self.vox_launch_rocket(target, i as usize);
                }
            }
            _ => {}
        }
    }

    /// The thanks in the world: an adult at the feast hands the nearest player (within 6 blocks) something of its trade, once, [`mo::GIFTS`] gifts a feast.
    fn vox_moment_gift(&mut self, e: &EntityBase, ax: &AnimalCtx, vid: i32) {
        let Some(prof) = ax.vil.vox.as_deref().map(|v| v.prof) else { return };
        if ax.age < 0 {
            return;
        }
        let Some(pid) = self.nearest_player(e.x, e.y, e.z, 6.0) else { return };
        let Some((px, pz)) = self.entity_map.get(&pid).map(|p| (p.base().x, p.base().z)) else { return };
        let Some(vox) = self.vox.as_deref_mut() else { return };
        if !vox.rt.life.take_gift(vid, e.id) {
            return;
        }
        let (id, n) = mo::gift(prof);
        // (the item appears a step towards the player, at the height of the hands)
        let (dx, dz) = (px - e.x, pz - e.z);
        let d = (dx * dx + dz * dz).sqrt().max(0.01);
        let mut it = crate::entity::ItemEntity::new(e.x + dx / d * 0.8, e.y + 1.0, e.z + dz / d * 0.8, ItemStack::new(id, n, 0));
        it.pickup_delay = 20;
        self.add_entity(Entity::Item(it));
    }
}

#[cfg(test)]
mod tests {
    use super::super::walk_tests::flat;
    use super::*;
    use crate::vox_ext::threat::Kind;
    use crate::vox_ext::VoxVillage;

    fn village(id: i32) -> VoxVillage {
        VoxVillage { id, happiness: 60, center: (0, 61, 0), radius: 32, adults: 10, ..Default::default() }
    }

    fn world(cfg: VoxConfig, recs: Vec<VoxVillage>) -> World {
        let mut w = flat(cfg);
        w.vox.as_mut().expect("VOX").villages = recs;
        w
    }

    fn player(w: &mut World, x: f64, z: f64) {
        let mut p = w.new_server_player("moments", (0, 60, 0), 0, 0);
        World::set_position_and_angles(&mut p.base, &mut p.living, x, 61.0, z, 0.0, 0.0);
        let id = w.add_player_entity(Entity::Player(Box::new(p)));
        w.player_ids.push(id);
        w.players.push((x, 61.0, z));
    }

    fn at(w: &mut World, t: i64) {
        w.time = t;
        w.day_time = t;
    }

    fn rain(w: &mut World, on: bool) {
        let r = if on { 1.0 } else { 0.0 };
        w.weather.rain = r;
        w.weather.prev_rain = r;
    }

    fn aftermath(w: &mut World, kind: Kind, day: i64, guards: i32) {
        let t = &mut w.vox.as_mut().expect("VOX").villages[0].threat;
        t.kind = kind;
        t.act = Act::Aftermath;
        t.day = day;
        t.lost_guards = guards;
    }

    fn due(w: &World, vid: i32) -> Option<Due> {
        w.vox.as_ref().expect("VOX").rt.life.due.get(&vid).copied()
    }

    fn show(w: &World, vid: i32) -> Option<(u8, i64)> {
        w.vox.as_ref().expect("VOX").rt.show.get(&vid).copied()
    }

    #[test]
    fn a_defended_siege_makes_a_feast_of_thanks_due_once_and_a_costly_one_a_vigil() {
        let cfg = VoxConfig::default();
        let mut w = world(cfg.clone(), vec![village(1)]);
        aftermath(&mut w, Kind::Siege, 10, 0);
        w.vox_moments_dawn(&cfg, 0, 11);
        assert_eq!(due(&w, 1), Some(Due { kind: kind::THANKS, until_day: 11 + mo::KEEP_DAYS, star: 0 }));
        // the aftermath lasts another dawn (off-screen results wait): no second feast after the first was held
        w.vox.as_mut().expect("VOX").rt.life.begin(1);
        w.vox_moments_dawn(&cfg, 0, 12);
        assert_eq!(due(&w, 1), None);
        // the next threat costs a guard
        aftermath(&mut w, Kind::Siege, 18, 1);
        w.vox_moments_dawn(&cfg, 0, 19);
        assert_eq!(due(&w, 1).map(|d| d.kind), Some(kind::VIGIL));
    }

    #[test]
    fn broken_walls_or_lost_livestock_mean_no_feast_and_a_hostile_village_or_moments_off_none_at_all() {
        let cfg = VoxConfig::default();
        let mut w = world(cfg.clone(), vec![village(1)]);
        aftermath(&mut w, Kind::Wolves, 10, 0);
        w.vox.as_mut().expect("VOX").villages[0].threat.lost_livestock = mo::SUBDUED_LIVESTOCK;
        w.vox_moments_dawn(&cfg, 0, 11);
        assert_eq!(due(&w, 1), None, "a subdued day");
        let mut w = world(cfg.clone(), vec![VoxVillage { hostile: true, ..village(1) }]);
        aftermath(&mut w, Kind::Siege, 10, 0);
        w.vox_moments_dawn(&cfg, 0, 11);
        assert_eq!(due(&w, 1), None);
        let off = VoxConfig { events_moments: false, ..VoxConfig::default() };
        let mut w = world(off.clone(), vec![village(1)]);
        aftermath(&mut w, Kind::Siege, 10, 0);
        w.vox_moments_dawn(&off, 0, 11);
        w.vox_moments_mastered(Some(0), 7, 5);
        at(&mut w, 24_000 * 11 + 11_200);
        w.vox_moments_tick();
        assert_eq!((due(&w, 1), show(&w, 1)), (None, None));
    }

    #[test]
    fn a_due_moment_starts_in_its_window_with_a_player_near_and_never_during_a_strike() {
        let cfg = VoxConfig::default();
        let mut w = world(cfg.clone(), vec![village(1)]);
        aftermath(&mut w, Kind::Siege, 10, 0);
        w.vox_moments_dawn(&cfg, 0, 11);
        let (from, to) = mo::window(kind::THANKS, &cfg);
        let day = 24_000 * 11;
        at(&mut w, day + from as i64 + 20);
        w.vox_moments_tick();
        assert_eq!(show(&w, 1), None, "nobody to see it");
        assert!(due(&w, 1).is_some(), "it waits");
        player(&mut w, 8.5, 2.5);
        at(&mut w, day + from as i64 - 40);
        w.vox_moments_tick();
        assert_eq!(show(&w, 1), None, "before the window");
        // a new threat gathers: no feast now
        w.vox.as_mut().expect("VOX").villages[0].threat.act = Act::Strike;
        at(&mut w, day + from as i64 + 40);
        w.vox_moments_tick();
        assert_eq!(show(&w, 1), None);
        w.vox.as_mut().expect("VOX").villages[0].threat.act = Act::Idle;
        // the slot is taken by a running show
        w.vox.as_mut().expect("VOX").rt.show.insert(1, (ev::show_kind::FEAST, day + from as i64 + 100));
        w.vox_moments_tick();
        assert_eq!(show(&w, 1).map(|s| s.0), Some(ev::show_kind::FEAST));
        at(&mut w, day + from as i64 + 100);
        w.vox_moments_tick();
        assert_eq!(show(&w, 1), Some((kind::THANKS, day + to as i64)));
        assert_eq!(due(&w, 1), None);
    }

    #[test]
    fn the_rain_that_stops_by_day_sends_the_children_out_now_or_never() {
        let cfg = VoxConfig::default();
        let mut w = world(cfg, vec![village(1), VoxVillage { center: (2000, 61, 0), ..village(2) }]);
        player(&mut w, 8.5, 2.5);
        rain(&mut w, true);
        at(&mut w, 6000);
        w.vox_moments_tick();
        assert_eq!(show(&w, 1), None, "the first look only remembers");
        rain(&mut w, false);
        at(&mut w, 6020);
        w.vox_moments_tick();
        assert_eq!(show(&w, 1), Some((kind::PUDDLES, 6020 + mo::PUDDLES_TICKS)));
        assert_eq!((show(&w, 2), due(&w, 2)), (None, None), "nobody near the other village: no moment, and none later");
        at(&mut w, 6040);
        w.vox_moments_tick();
        assert_eq!(show(&w, 1), Some((kind::PUDDLES, 6020 + mo::PUDDLES_TICKS)), "once");
        // at night nothing
        rain(&mut w, true);
        at(&mut w, 14_000);
        w.vox_moments_tick();
        rain(&mut w, false);
        at(&mut w, 14_020);
        w.vox_moments_tick();
        assert_eq!(show(&w, 1).map(|s| s.1), Some(6020 + mo::PUDDLES_TICKS));
    }

    #[test]
    fn the_top_level_is_a_moment_with_its_star_and_a_good_week_a_dance_on_the_rest_day() {
        let cfg = VoxConfig::default();
        let mut w = world(cfg.clone(), vec![village(1)]);
        w.vox_moments_mastered(Some(0), 7, 4);
        w.vox_moments_mastered(None, 7, 5);
        assert_eq!(due(&w, 1), None);
        at(&mut w, 24_000 * 3 + 100);
        w.vox_moments_mastered(Some(0), 7, 5);
        assert_eq!(due(&w, 1), Some(Due { kind: kind::MASTER, until_day: 3 + mo::KEEP_DAYS, star: 7 }));
        player(&mut w, 8.5, 2.5);
        at(&mut w, 24_000 * 3 + cfg.schedule_gather_start as i64 + 20);
        w.vox_moments_tick();
        assert_eq!(show(&w, 1).map(|s| s.0), Some(kind::MASTER));
        assert_eq!(w.vox.as_ref().expect("VOX").rt.life.star.get(&1), Some(&7));
        // the harvest: the first rest day only takes the mark, the next compares
        let rest = (0..8).find(|d| day_kind(&cfg, *d) == DayKind::Rest).expect("the moon week has a rest day");
        let mut w = world(cfg.clone(), vec![VoxVillage { bell_food: 40, ..village(1) }]);
        w.vox_moments_dawn(&cfg, 0, rest);
        assert_eq!(due(&w, 1), None);
        w.vox.as_mut().expect("VOX").villages[0].bell_food = 44;
        w.vox_moments_dawn(&cfg, 0, rest + 8);
        assert_eq!(due(&w, 1), None, "an ordinary week");
        w.vox.as_mut().expect("VOX").villages[0].bell_food = 90;
        w.vox_moments_dawn(&cfg, 0, rest + 1);
        assert_eq!(due(&w, 1), None, "not a rest day");
        w.vox_moments_dawn(&cfg, 0, rest + 16);
        assert_eq!(due(&w, 1).map(|d| (d.kind, d.until_day)), Some((kind::HARVEST, rest + 16)));
        w.vox_moments_dawn(&cfg, 0, rest + 17);
        assert_eq!(due(&w, 1), None, "the dance is for the rest day only");
    }

    #[test]
    fn nothing_crashes_without_vox_villages_or_players() {
        let mut w = World::new(true);
        w.vox_moments_tick();
        w.vox_moments_dawn(&VoxConfig::default(), 0, 5);
        w.vox_moments_mastered(Some(3), 1, 5);
        let mut w = world(VoxConfig::default(), vec![]);
        rain(&mut w, true);
        w.vox_moments_tick();
        rain(&mut w, false);
        at(&mut w, 6000);
        w.vox_moments_tick();
        w.vox_moments_dawn(&VoxConfig::default(), 0, 5);
        w.vox_moments_mastered(Some(0), 1, 5);
        assert!(w.vox.as_ref().expect("VOX").rt.show.is_empty());
    }
}
