//! VOX alpha 2 soak test (the integration exit check): a village with guards and villagers and a hostile village with bandits, every VOX switch on, zombies sent
//! at the guards each night, a player standing beside a bandit, three game days with a save and a reload (a server restart) half way. No panic, and sane counts.

use super::*;
use crate::chunk::{Chunk, Section};
use crate::entity::PathMob;
use crate::vox_ext::{VoxVillage, VoxVillager, VoxWorld};
use std::sync::Arc;

const DAY: i64 = 24000;
/// The soak advances the clock this many ticks per world tick (coprime with the 20-tick staggers, so every villager still gets every slot of its own).
const STEP: i64 = 3;
const GUARDS: usize = 6;
const PLAIN: usize = 4;
const BANDITS: usize = 6;
const ZOMBIES_PER_NIGHT: usize = 3;
const NIGHTS: usize = 3;

fn put(w: &mut World, x: i32, y: i32, z: i32, id: i32) {
    let c = w.chunks.get_mut(&(x >> 4, z >> 4)).expect("chunk");
    let s = c.sections[(y >> 4) as usize].get_or_insert_with(|| Box::new(Section::new((y >> 4) << 4, true)));
    s.set_block(x & 15, y & 15, z & 15, id);
}

/// Grass over stone over chunks -10..=10, the overhaul on with every part, no village record yet.
fn blank() -> World {
    let mut w = World::new(true);
    // (an entity ticks only where the 65 x 65 columns around it are loaded: the ground is -48..48, the villagers' scans reach 80 blocks: the chunks do)
    for cx in -10..=10 {
        for cz in -10..=10 {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    for x in -48..48 {
        for z in -48..48 {
            for y in 0..=59 {
                put(&mut w, x, y, z, 1);
            }
            put(&mut w, x, 60, z, 2);
        }
    }
    w.difficulty = 2;
    w.vox = Some(Box::new(VoxWorld::new(Arc::new(VoxConfig::default()))));
    w
}

fn record(id: i32, c: (i32, i32, i32)) -> VoxVillage {
    VoxVillage { id, happiness: 50, last_day: -1, last_cycle: -1, center: c, radius: 20, ..Default::default() }
}

/// The two vanilla villages (the VOX records are matched to them): a centre and a radius each, no doors (the soak never runs the village tick).
fn vanilla_villages(w: &mut World, centres: &[(i32, i32, i32)]) {
    for &c in centres {
        let v = w.villages.new_village();
        w.villages.arena[v].center = c;
        w.villages.arena[v].radius = 20;
        w.villages.list.push(v);
    }
}

fn spawn(w: &mut World, x: f64, z: f64, make: impl FnOnce(&mut PathMob)) -> u64 {
    let mut m = w.new_villager(0, x, 61.0, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
    make(&mut m);
    w.add_entity_id(Entity::PathMob(Box::new(m))).expect("the chunk is loaded")
}

fn player(w: &mut World, x: f64, z: f64) -> u64 {
    let mut p = w.new_server_player("soak", (0, 60, 0), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, x, 61.0, z, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    // (a player that cannot die: the soak has no respawn)
    p.living.max_health = 1000.0;
    p.living.health = 1000.0;
    let id = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(id);
    // (the entity tick idles without a player position)
    w.players.push((x, 61.0, z));
    id
}

fn zombies(w: &mut World, at: (f64, f64)) {
    for i in 0..ZOMBIES_PER_NIGHT {
        let (x, z) = (at.0 + i as f64, at.1);
        let mut m = w.new_animal(MobKind::Zombie, x, 61.0, z);
        World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
        w.add_entity_id(Entity::PathMob(Box::new(m))).expect("the chunk is loaded");
    }
}

/// A server restart: a new world with the same blocks, the clock, the VOX village records and every mob read back from its NBT.
fn restart(old: World, player_at: (f64, f64)) -> (World, u64) {
    let mut w = blank();
    vanilla_villages(&mut w, &[(-30, 61, -30), (40, 61, 40)]);
    w.time = old.time;
    w.day_time = old.day_time;
    let n = old.vox_villages_nbt().expect("a VOX world saves its villages");
    assert!(w.vox_villages_load(&n), "the village records read back");
    for e in old.entity_map.values() {
        let Entity::PathMob(m) = e else { continue };
        if m.base.removed {
            continue;
        }
        let nbt = crate::entity_nbt::write_entity_for_chunk(&old, e).expect("a mob is saved");
        let back = w.read_entity(&nbt).expect("a mob is read back");
        w.add_loaded_entity(back);
    }
    let pid = player(&mut w, player_at.0, player_at.1);
    (w, pid)
}

#[derive(Debug, Default, PartialEq)]
struct Census {
    guards: usize,
    plain: usize,
    bandits: usize,
    zombies: usize,
}

fn census(w: &World) -> Census {
    let mut c = Census::default();
    for e in w.entity_map.values() {
        let Entity::PathMob(m) = e else { continue };
        if m.base.removed {
            continue;
        }
        match (m.kind, m.vil.vox.as_deref()) {
            (MobKind::Villager, Some(v)) if v.bandit => c.bandits += 1,
            (MobKind::Villager, Some(v)) if v.prof == Prof::Guard => c.guards += 1,
            (MobKind::Villager, _) => c.plain += 1,
            (MobKind::Zombie, _) => c.zombies += 1,
            _ => {}
        }
    }
    c
}

#[test]
fn three_days_with_guards_bandits_zombies_and_a_restart_in_the_middle() {
    let mut w = blank();
    let cfg = w.vox.as_ref().expect("VOX").cfg.clone();
    assert!(cfg.parts.guards && cfg.parts.patrols_on() && cfg.parts.cleric_magic && cfg.parts.village_life && cfg.parts.hostile, "every switch on");
    let (a, b) = ((-30, 61, -30), (40, 61, 40));
    {
        let vox = w.vox.as_mut().expect("VOX");
        vox.villages.push(record(1, a));
        vox.villages.push(record(2, b));
    }
    vanilla_villages(&mut w, &[a, b]);
    // the village: guards (some from an old save: no attack damage) and plain villagers
    for i in 0..GUARDS {
        spawn(&mut w, -33.5 + i as f64, -30.5, |m| {
            let mut v = VoxVillager::fresh(-1);
            v.prof = Prof::Guard;
            // (no guard post in the fixture: a locked profession is not given up at the dawn)
            v.locked = true;
            v.guard = Some(super::guards::new_guard(&cfg, 0));
            m.vil.vox = Some(share(v));
            m.living.attack_damage = None;
        });
    }
    for i in 0..PLAIN {
        spawn(&mut w, -33.5 + i as f64, -26.5, |m| m.vil.vox = Some(share(VoxVillager::fresh(-1))));
    }
    // the hostile village: bandits, a third of them guards by the hash of their cell
    for i in 0..BANDITS {
        let (x, z) = (37 + i as i32, 40);
        let id = spawn(&mut w, f64::from(x) + 0.5, f64::from(z) + 0.5, |m| m.vil.vox = Some(share(VoxVillager::fresh(-1))));
        w.vox_hostile_spawned(x, 61, z, Some(id));
    }
    let pid = player(&mut w, 40.5, 37.5);
    let start = census(&w);
    assert_eq!((start.guards, start.plain, start.bandits), (GUARDS, PLAIN, BANDITS));

    let (mut t, mut nights, mut restarted) = (1000i64, 0usize, false);
    let mut zombies_sent = 0usize;
    let (clock, mut lowest) = (std::time::Instant::now(), f32::MAX);
    while t < 1000 + 3 * DAY {
        let prev = t;
        t += STEP;
        w.time = t;
        w.day_time = t;
        // the night begins: zombies walk up to the guards of the village
        if prev % DAY < 14000 && t % DAY >= 14000 && nights < NIGHTS {
            zombies(&mut w, (-31.5, -26.5));
            zombies_sent += ZOMBIES_PER_NIGHT;
            nights += 1;
        }
        w.vox_tick();
        w.tick_entities();
        if let Some(Entity::Player(p)) = w.entity_map.get(&pid) {
            lowest = lowest.min(p.living.health);
        }
        if !restarted && t >= 1000 + DAY + DAY / 2 {
            // the bandit beside the player has hurt it by now
            // (the player regenerates: the lowest health seen counts, not the one now)
            assert!(lowest < 1000.0, "a bandit hit the player in a day and a half: {:?} after {:?}", census(&w), clock.elapsed());
            let before = census(&w);
            let (nw, _) = restart(std::mem::replace(&mut w, blank()), (40.5, 37.5));
            w = nw;
            assert_eq!(census(&w), before, "every mob comes back");
            restarted = true;
        }
    }
    assert!(restarted && nights == NIGHTS);

    // sane counts: nobody was duplicated, the records are the two villages, the caches are bounded
    let end = census(&w);
    assert!(end.guards <= GUARDS && end.plain <= PLAIN + 2 && end.bandits <= BANDITS, "{end:?}");
    assert!(end.guards + end.plain + end.bandits >= 1, "somebody lives: {end:?}");
    assert!(end.zombies <= zombies_sent, "{end:?}");
    let vox = w.vox.as_ref().expect("VOX");
    assert_eq!(vox.villages.len(), 2, "no record was invented");
    assert!(vox.rt.covered_chunks.is_empty(), "the patrols' coverage ended with the last night");
    assert!(vox.rt.titles.len() <= 16);
    // the hostile village was looked at (marked hostile, or already conquered by the guards' deaths)
    assert!(vox.villages[1].hostile || vox.villages[1].bandit_guards < 0 || end.bandits == 0, "{:?}", (vox.villages[1].hostile, vox.villages[1].bandit_guards));
}
