//! VOX AI-6 tests (`beats.rs`, `beat_free`): the free time of an adult in a wander window: deterministic per slot, only with an audience, and the four places it goes to.

use super::beats::BUILDS;
use super::schedule::PHASE_BEAT;
use super::walk_tests::{at, dist, flat, put, run, spawn, vox_of};
use super::*;
use crate::entity::Goal;
use crate::vox_ext::beats::{K_DOOR, K_SIT, K_VISIT, K_WATCH};
use crate::vox_ext::types::flag;
use crate::vox_ext::VoxVillager;
use mc_backports::ids;

fn cfg_free() -> VoxConfig {
    // (day 0 is a full moon: the plain day; slots of 600 ticks that are all beat, so the choice is the only thing that varies)
    VoxConfig {
        schedule_offset: 0,
        moon_full_watch: false,
        moon_rest_day: false,
        beats_free_chance: 100,
        beats_slot_ticks: 600,
        beats_min_ticks: 600,
        beats_max_ticks: 600,
        ..Default::default()
    }
}

fn player(w: &mut World, x: f64, z: f64) {
    let mut p = w.new_server_player("free", (0, 60, 0), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, x, 61.0, z, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    p.living.max_health = 1000.0;
    p.living.health = 1000.0;
    let id = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(id);
    w.players.push((x, 61.0, z));
}

fn phase(w: &World, id: u64) -> u8 {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m.goals.goals.iter().find_map(|(_, g)| if let Goal::VoxSchedule { phase, .. } = g { Some(*phase) } else { None }).unwrap_or(0),
        _ => 0,
    }
}

/// A village: the bell at (0, 0), a door at (12, 61, 0) with the inside to the east, a second at (-12, 61, 4) with the inside to the west, three shepherds at work at
/// their looms, and `n` adults without a job (a locked mason: no mason's station, so no claim).
fn village(cfg: VoxConfig, n: usize) -> (World, Vec<u64>) {
    let mut w = flat(cfg);
    put(&mut w, 0, 61, 0, ids::BELL as i32, 1);
    put(&mut w, 0, 62, 0, 1, 0);
    let vs = &mut w.villages;
    vs.doors.push(crate::village::VillageDoor::new(12, 61, 0, 1, 0, 0));
    vs.doors.push(crate::village::VillageDoor::new(-12, 61, 4, -1, 0, 0));
    let mut vil = crate::village::Village::new();
    vil.doors = vec![0, 1];
    vil.center = (0, 61, 0);
    vil.radius = 40;
    vs.arena.push(vil);
    vs.list.push(0);
    for (i, (x, z)) in [(20, 8), (22, 8), (24, 8)].into_iter().enumerate() {
        put(&mut w, x, 61, z, ids::LOOM as i32, 0);
        let mut v = VoxVillager::fresh(0);
        v.prof = Prof::Shepherd;
        v.locked = true;
        v.job = Some([x, 61, z]);
        v.flags |= flag::WORKED;
        spawn(&mut w, x as f64 + 0.5, z as f64 - 1.5 + i as f64 * 0.0, v);
    }
    let mut ids = Vec::new();
    for i in 0..n {
        let mut v = VoxVillager::fresh(0);
        v.prof = Prof::Mason;
        v.locked = true;
        ids.push(spawn(&mut w, 3.5 + i as f64 * 2.0, 5.5, v));
    }
    (w, ids)
}

fn cur_of(w: &World, id: u64) -> Option<crate::vox_ext::beats::Cur> {
    w.vox.as_ref().unwrap().rt.beats.cur.get(&id).copied()
}

#[test]
fn no_audience_no_beat() {
    let (mut w, ids) = village(cfg_free(), 4);
    for t in 100..2600 {
        run(&mut w, t, 1);
        for &id in &ids {
            assert_ne!(phase(&w, id), PHASE_BEAT, "tick {t}");
        }
    }
    let rt = &w.vox.as_ref().unwrap().rt.beats;
    assert!(ids.iter().all(|id| !rt.cur.contains_key(id)), "nothing was decided without a player");
}

#[test]
fn off_with_a_zero_chance() {
    let (mut w, ids) = village(VoxConfig { beats_free_chance: 0, ..cfg_free() }, 4);
    player(&mut w, 0.5, 0.5);
    for t in 100..2600 {
        run(&mut w, t, 1);
        for &id in &ids {
            assert_ne!(phase(&w, id), PHASE_BEAT, "tick {t}");
        }
    }
}

#[test]
fn the_beat_is_the_same_in_every_run() {
    let go = || {
        let (mut w, ids) = village(cfg_free(), 4);
        player(&mut w, 0.5, 0.5);
        let mut seen = Vec::new();
        for t in 100..3300 {
            run(&mut w, t, 1);
            if t % 100 == 0 {
                for &id in &ids {
                    seen.push(cur_of(&w, id).map(|c| (c.key, c.pt, c.kind, c.aim)));
                }
            }
        }
        seen
    };
    let (a, b) = (go(), go());
    assert!(a.iter().any(|c| c.is_some()), "beats were made");
    assert_eq!(a, b);
}

#[test]
fn a_wanderer_with_an_audience_goes_to_the_four_places() {
    let (mut w, ids) = village(cfg_free(), 14);
    player(&mut w, 0.5, 0.5);
    let mut arrived = std::collections::BTreeMap::<u8, i32>::new();
    let mut lookers = 0;
    for t in 100..4300 {
        run(&mut w, t, 1);
        if t % 5 != 0 {
            continue;
        }
        for &id in &ids {
            let Some(c) = cur_of(&w, id).filter(|c| c.pt != crate::vox_ext::beats::DEAD) else { continue };
            assert!(matches!(c.kind, K_DOOR | K_SIT | K_WATCH | K_VISIT), "{c:?}");
            if c.kind == K_DOOR {
                // (M10: one cell further in than the cell behind the door: the doorways at x = 12 (inside 13) and -12 (inside -13) stay free)
                assert!(c.pt[0] >= 14 || c.pt[0] <= -14, "the door scene stands at the doorway: {c:?}");
            }
            if phase(&w, id) == PHASE_BEAT {
                // (M6: a free-time scene is no walk to work: no work cue, so no tool in hand)
                assert_ne!(vox_of(&w, id).intent & !crate::vox_ext::types::intent::NOD, crate::vox_ext::types::intent::TO_WORK, "{c:?}");
            }
            if phase(&w, id) == PHASE_BEAT && dist(at(&w, id), c.pt[0] as f64 + 0.5, c.pt[2] as f64 + 0.5) <= 2.6 {
                *arrived.entry(c.kind).or_default() += 1;
                if vox_of(&w, id).activity == crate::vox_ext::types::act::SIT {
                    assert_eq!(c.kind, K_SIT);
                    lookers += 1;
                }
            }
        }
    }
    for k in [K_DOOR, K_SIT, K_WATCH, K_VISIT] {
        assert!(arrived.get(&k).copied().unwrap_or(0) > 0, "nobody stood at a place of kind {k}: {arrived:?}");
    }
    assert!(lookers > 0, "the one at the bell sat");
}

#[test]
fn a_village_without_doors_bell_or_workers_leaves_the_wander_alone() {
    let mut w = flat(cfg_free());
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Mason;
    v.locked = true;
    let id = spawn(&mut w, 3.5, 3.5, v);
    player(&mut w, 0.5, 0.5);
    for t in 100..1800 {
        run(&mut w, t, 1);
        assert_ne!(phase(&w, id), PHASE_BEAT, "tick {t}");
    }
    // the scenes had no place: the slot is cached as given up, a few entity queries only
    assert!(BUILDS.with(|c| c.get()) < 100);
}

#[test]
fn zz_debug_watch() {
    let (mut w, ids) = village(cfg_free(), 14);
    player(&mut w, 0.5, 0.5);
    let mut out = Vec::new();
    for t in 100..4300 {
        run(&mut w, t, 1);
        if t % 50 != 0 {
            continue;
        }
        for &id in &ids {
            let Some(c) = cur_of(&w, id) else { continue };
            if c.kind != K_WATCH {
                continue;
            }
            let g = match &w.entity_map[&id] {
                Entity::PathMob(m) => m.goals.goals.iter().find_map(|(_, g)| if let Goal::VoxSchedule { phase, target, goto, .. } = g { Some((*phase, *target, *goto)) } else { None }),
                _ => None,
            };
            out.push(format!("t{t} id{id} pt{:?} dead{} goal{:?} pos{:?} place{:?}", c.pt, c.pt == crate::vox_ext::beats::DEAD, g, at(&w, id), w.place_of(id)));
        }
    }
    panic!("DBG\n{}", out.join("\n"));
}
