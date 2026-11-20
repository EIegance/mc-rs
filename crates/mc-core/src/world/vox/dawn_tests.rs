//! A3-3 tests: the dawn queue (read budget, the village pass first), billets giving gear the same day, the re-roll show.

use super::*;
use crate::chunk::{Chunk, Section};
use crate::entity::PathMob;
use crate::world::vox::scan::WalkBuild;
use crate::vox_ext::{VoxVillage, VoxWorld};

fn put(w: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32) {
    let c = w.chunks.get_mut(&(x >> 4, z >> 4)).expect("chunk");
    let s = c.sections[(y >> 4) as usize].get_or_insert_with(|| Box::new(Section::new((y >> 4) << 4, true)));
    s.set_block(x & 15, y & 15, z & 15, id);
    if meta != 0 {
        s.set_metadata(x & 15, y & 15, z & 15, meta);
    }
}

/// Stone up to y 60 over chunks -2..=2, the overhaul on with `cfg`.
fn world(cfg: VoxConfig) -> World {
    let mut w = World::new(true);
    for cx in -2..=2 {
        for cz in -2..=2 {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    for x in -32..32 {
        for z in -32..32 {
            for y in 0..=60 {
                put(&mut w, x, y, z, 1, 0);
            }
        }
    }
    w.difficulty = 2;
    w.vox = Some(Box::new(VoxWorld::new(Arc::new(cfg))));
    w
}

/// One village, the vanilla one and the VOX record matched to it.
fn village(w: &mut World, c: (i32, i32, i32)) {
    let v = w.villages.new_village();
    w.villages.arena[v].center = c;
    w.villages.arena[v].radius = 20;
    w.villages.list.push(v);
    w.vox.as_mut().expect("VOX").villages.push(VoxVillage { id: 1, happiness: 50, last_day: -1, last_cycle: -1, center: c, radius: 20, ..Default::default() });
}

fn spawn(w: &mut World, x: f64, z: f64, make: impl FnOnce(&mut PathMob)) -> u64 {
    let mut m = w.new_villager(0, x, 61.0, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
    make(&mut m);
    w.add_entity_id(Entity::PathMob(Box::new(m))).expect("the chunk is loaded")
}

fn vox_of(w: &World, id: u64) -> VoxVillager {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => (**m.vil.vox.as_ref().expect("a VOX villager")).clone(),
        _ => panic!("a mob"),
    }
}

fn tick(w: &mut World, t: i64) {
    w.time = t;
    w.day_time = t;
    w.vox_tick();
    w.tick_entities();
}

/// `n` masons, each at its own stonecutter (a 17 x 17 x 5 tally of reads at the dawn).
fn masons(w: &mut World, n: i32) -> Vec<u64> {
    (0..n)
        .map(|i| {
            let (x, z) = (1 + i, 2);
            put(w, x, 61, z + 2, 200, 0);
            spawn(w, f64::from(x) + 0.5, f64::from(z) + 0.5, |m| {
                let mut v = VoxVillager::fresh(-1);
                v.prof = Prof::Mason;
                v.job = Some([x, 61, z + 2]);
                v.locked = true;
                m.vil.vox = Some(crate::world::vox::share(v));
            })
        })
        .collect()
}

/// The most dawn evaluations one tick finished, and the number of ticks until all `n` masons were judged (None: not within 300 ticks).
fn dawn_run(budget: i32, n: i32) -> (usize, Option<i64>) {
    let mut w = world(VoxConfig { dawn_read_budget: budget, ..Default::default() });
    let ids = masons(&mut w, n);
    let (mut seen, mut most, mut all_at) = (0usize, 0usize, None);
    for t in 24040..24340 {
        tick(&mut w, t);
        let done = ids.iter().filter(|id| vox_of(&w, **id).eval_day == 1).count();
        most = most.max(done - seen);
        seen = done;
        if done == ids.len() && all_at.is_none() {
            all_at = Some(t - 24040);
        }
    }
    (most, all_at)
}

#[test]
fn the_read_budget_holds_and_every_villager_is_still_judged() {
    // a mason's dawn reads over a thousand cells: with a budget of 64 no tick starts a second one; with a big budget the 12 go together
    let (most, all) = dawn_run(64, 12);
    assert_eq!(most, 1, "one dawn evaluation per tick over budget");
    assert!(all.is_some_and(|t| (8..=60).contains(&t)), "all judged in a few dozen ticks: {all:?}");
    let (most, all) = dawn_run(1_000_000, 12);
    assert!(most > 1, "an unlimited budget evaluates several villagers in one tick, {most}");
    assert!(all.is_some_and(|t| t <= 3), "{all:?}");
}

#[test]
fn a_villager_waits_for_the_village_pass_of_the_day() {
    let mut w = world(VoxConfig::default());
    let ids = masons(&mut w, 1);
    // the entities tick without the world's village pass: no dawn yet
    for t in 24100..24110 {
        w.time = t;
        w.day_time = t;
        w.tick_entities();
    }
    assert_eq!(vox_of(&w, ids[0]).eval_day, -1);
    tick(&mut w, 24110);
    tick(&mut w, 24111);
    assert_eq!(vox_of(&w, ids[0]).eval_day, 1);
    // a pass that never runs does not hold the dawn back for ever
    let mut w = world(VoxConfig::default());
    let ids = masons(&mut w, 1);
    for t in 25100..25110 {
        w.time = t;
        w.day_time = t;
        w.tick_entities();
    }
    assert_eq!(vox_of(&w, ids[0]).eval_day, 1);
}

/// A hall with the guard post at (0, 61, 0) and four beds, an armorer with an anvil and a kiln, and a guard.
fn barracks_world() -> (World, u64) {
    // (alpha 2's gear of a billet: with the alpha-5 work switch the gear is the post store's)
    let mut cfg = VoxConfig::default();
    cfg.parts.work = false;
    let mut w = world(cfg);
    village(&mut w, (5, 61, 5));
    for x in -1..=10 {
        for z in -1..=6 {
            for y in 61..=64 {
                if y == 64 || x == -1 || x == 10 || z == -1 || z == 6 {
                    put(&mut w, x, y, z, 5, 0);
                }
            }
        }
    }
    put(&mut w, 0, 61, 0, 217, 0);
    for i in 0..4 {
        put(&mut w, 2 + i, 61, 1, 26, 8);
    }
    put(&mut w, 8, 61, 4, 208, 0);
    put(&mut w, 9, 61, 4, 145, 0);
    spawn(&mut w, 7.5, 3.5, |m| {
        let mut v = VoxVillager::fresh(-1);
        v.prof = Prof::Armorer;
        v.level = 2;
        v.locked = true;
        v.job = Some([8, 61, 4]);
        m.vil.vox = Some(crate::world::vox::share(v));
    });
    let cfg = w.vox.as_ref().expect("VOX").cfg.clone();
    let guard = spawn(&mut w, 3.5, 3.5, |m| {
        let mut v = VoxVillager::fresh(-1);
        v.prof = Prof::Guard;
        v.locked = true;
        v.job = Some([0, 61, 0]);
        v.guard = Some(crate::world::vox::guards::new_guard(&cfg, 0));
        m.vil.vox = Some(crate::world::vox::share(v));
    });
    (w, guard)
}

#[test]
fn a_billeted_guard_gets_its_gear_the_same_day() {
    let (mut w, guard) = barracks_world();
    // day 1: the village pass (barracks: billets, forge caps) runs before the guard's dawn, so the gear of the billet is on at once
    for t in 24040..24400 {
        tick(&mut w, t);
    }
    let v = vox_of(&w, guard);
    assert_eq!(v.eval_day, 1);
    let g = v.guard.expect("a guard");
    assert!(g.billet.is_some(), "billeted at the dawn: {g:?}");
    assert_eq!(g.armour_tier, 1, "the armorer's level 2 and the forge's quality 1 cap the gear at chain, on the first day: {g:?}");
    assert_eq!(w.vox.as_ref().expect("VOX").villages[0].forge_armour, 1);
}

fn player(w: &mut World, x: f64, z: f64) {
    let mut p = w.new_server_player("dawn", (0, 60, 0), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, x, 61.0, z, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    p.living.max_health = 1000.0;
    p.living.health = 1000.0;
    let id = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(id);
    w.players.push((x, 61.0, z));
}

#[test]
fn the_reroll_day_shows_to_a_player_within_32_blocks() {
    // (the first mason stands at x 1.5; an entity ticks where the 65 x 65 columns around it are loaded: x 0..15)
    for (px, shown) in [(3.5, true), (-31.5, false)] {
        let mut w = world(VoxConfig::default());
        let ids = masons(&mut w, 1);
        player(&mut w, px, 2.5);
        w.log_changes = true;
        for t in 24040..24060 {
            tick(&mut w, t);
        }
        assert_eq!(vox_of(&w, ids[0]).eval_day, 1);
        let status = w.entity_events.iter().filter(|e| matches!(e, EntityEvent::Status { status: 14, .. })).count();
        let yes = w.entity_events.iter().filter(|e| matches!(e, EntityEvent::Sound { name: "mob.villager.yes", .. })).count();
        assert_eq!((status > 0, yes > 0), (shown, shown), "player at {px}: {} events", w.entity_events.len());
    }
}

#[test]
fn the_dawn_walk_is_dropped_when_the_dawn_window_is_over() {
    let (mut w, _guard) = barracks_world();
    for t in 24040..24300 {
        tick(&mut w, t);
    }
    assert!(!w.vox.as_ref().expect("VOX").rt.dawn.walks.is_empty(), "the village's walk exists in the dawn window");
    tick(&mut w, 24000 + 3100);
    let d = &w.vox.as_ref().expect("VOX").rt.dawn;
    assert!(d.walks.is_empty() && d.builds.is_empty());
}

/// A hut: floor y 60, interior x 0..4, z 0..3, y 61..=63, planks walls and roof, a door gap at (-1, 61..62, 1) when `door`, a bed at (1, 61, 1).
fn hut(w: &mut World, ox: i32, oz: i32, door: bool) {
    for x in -1..=4 {
        for z in -1..=3 {
            for y in 61..=64 {
                if y == 64 || x == -1 || x == 4 || z == -1 || z == 3 {
                    put(w, ox + x, y, oz + z, 5, 0);
                }
            }
        }
    }
    if door {
        put(w, ox - 1, 61, oz + 1, 64, 0);
        put(w, ox - 1, 62, oz + 1, 64, 8);
    }
    put(w, ox + 1, 61, oz + 1, 26, 8);
}

/// The village walk answers like the per-villager flood of every bed (Testville: a bell on the plaza, huts with doors, one sealed hut, a workstation).
#[test]
fn the_village_walk_matches_the_per_villager_flood_on_testville() {
    let mut w = world(VoxConfig::default());
    village(&mut w, (10, 61, 10));
    put(&mut w, 10, 61, 10, 216, 0);
    put(&mut w, 14, 61, 12, 200, 0);
    let huts = [(0, 0, true), (18, 0, true), (0, 18, false), (22, 22, true)];
    for (x, z, door) in huts {
        hut(&mut w, x, z, door);
    }
    // (the bounds keep the open ground under the cap of 3072 cells, so the per-villager flood is complete too)
    let bounds = ((10, 61, 10), 20);
    let bell = [10, 61, 10];
    let job = [14, 61, 12];
    // built in slices of a few hundred reads, like the dawn queue does it
    let mut b = WalkBuild::new(bounds, (10, 61, 10));
    let mut slices = 0;
    while !w.vox_walk_build_step(&mut b, 500) {
        slices += 1;
        assert!(slices < 5000, "the flood ends");
    }
    assert!(slices > 5, "the flood needed several ticks of budget: {slices}");
    let walk = b.finish();
    let one_go = {
        let mut b = WalkBuild::new(bounds, (10, 61, 10));
        assert!(w.vox_walk_build_step(&mut b, 100_000_000));
        b.finish()
    };
    assert_eq!((walk.comp.len(), walk.comps.len()), (one_go.comp.len(), one_go.comps.len()), "slices do not change the result");
    w.vox.as_mut().expect("VOX").rt.dawn.walks.insert(1, (0, walk));
    let mut sealed = 0;
    for (x, z, door) in huts {
        let bed = [x + 1, 61, z + 1];
        let old = w.vox_walk(bed, &[bell, job], bounds, 3072);
        let new = w.vox_walk_dawn(Some(0), bed, &[bell, job], bounds, 3072, false);
        assert_eq!((new.reached, new.capped, new.unknown), (old.reached, old.capped, old.unknown), "hut {x},{z}: {old:?} {new:?}");
        assert_eq!((new.cells, new.far), (old.cells, old.far), "hut {x},{z}: {old:?} {new:?}");
        assert_eq!(old.reached[0] && old.reached[1], door, "the fixture: a hut with a door reaches the bell and the workstation");
        sealed += usize::from(!door);
    }
    assert_eq!(sealed, 1);
    // the guards' way out: from the workstation block (no targets)
    let old = w.vox_walk(job, &[], bounds, 3072);
    let new = w.vox_walk_dawn(Some(0), job, &[], bounds, 3072, true);
    assert_eq!((new.capped, new.unknown, new.far), (old.capped, old.unknown, old.far));
}
