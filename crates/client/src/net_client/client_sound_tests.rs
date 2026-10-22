//! What a vanilla client makes audible from its own ticks of the entities a server game shows (S2). `World.playSound(entity, ...)`
//! and the 6-argument `World.playSound(x, y, z, ...)` only call the event listeners, and the client's listener (`WorldRenderer`) is
//! empty: an entity's `playSound` on a client is silent, and what is heard is the server's packet 62. Only `ClientWorld`'s 7-argument
//! `playSound` (the dragon's wings, the fireworks, the ambience) and the local player's own override make noise.
//!
//! The sounds a tick makes reach the game's world log (`log_sounds`, the audio tick's `heard`), so every tick here runs with it on and
//! must leave it empty.

use super::entities::Entities;
use mc_core::world::World;
use mc_net::packets::{SyncedEntry, SyncedValue};

const WATER: i32 = 9;
const LAVA: i32 = 11;

fn world() -> World {
    let mut w = World::new(true);
    for cx in -2..4 {
        for cz in -2..4 {
            w.insert_chunk(mc_core::chunk::Chunk::empty(cx, cz));
        }
    }
    for x in -32..48 {
        for z in -32..48 {
            w.set_block_with_metadata(x, 3, z, 1, 0, 0);
        }
    }
    // a pool of water and one of lava on the floor, at y = 4
    for x in 6..12 {
        for z in 6..12 {
            w.set_block_with_metadata(x, 4, z, WATER, 0, 0);
            w.set_block_with_metadata(x + 20, 4, z, LAVA, 0, 0);
        }
    }
    for cx in -2..4 {
        for cz in -2..4 {
            w.chunk_mut(cx, cz).expect("a chunk").biomes.iter_mut().for_each(|b| *b = 1);
        }
    }
    w.log_sounds = true;
    w
}

fn data(entries: &[(i32, SyncedValue)]) -> Option<Vec<Option<SyncedEntry>>> {
    Some(
        entries
            .iter()
            .map(|(id, v)| Some(SyncedEntry { type_: if matches!(v, SyncedValue::Int(_)) { 2 } else { 0 }, id: *id, value: Some(v.clone()), dirty: true }))
            .collect(),
    )
}

/// Ticks `ticks` times and returns what the world heard over all of them (the names) and how many of the entities' own sounds there were.
fn run(w: &mut World, e: &mut Entities, ticks: usize) -> (Vec<String>, usize) {
    let mut own = 0;
    let mut heard = Vec::new();
    for _ in 0..ticks {
        w.heard.clear();
        e.sounds.clear();
        let _ = e.tick(w);
        own += e.sounds.len();
        for ev in &w.heard {
            if let mc_core::world::EntityEvent::Sound { name, .. } = ev {
                heard.push(name.to_string());
            }
        }
    }
    (heard, own)
}

#[test]
fn the_client_ticks_of_projectiles_boats_and_carts_are_silent() {
    // (kind, type id, data): a boat, a minecart, a snowball, an arrow, a large fireball, a firework, an ender eye, a falling sand
    let kinds: &[(&str, i32, i32)] = &[("boat", 1, 0), ("minecart", 10, 0), ("snowball", 61, 3), ("arrow", 60, 3), ("fireball", 63, 3), ("firework", 76, 0), ("ender eye", 72, 3), ("falling sand", 70, 0)];
    let mut leaks = Vec::new();
    for &(name, type_id, owner) in kinds {
        let mut w = world();
        let mut e = Entities::new();
        // (the owner is a player of the table: the bobber and the arrow read it; the velocity falls half a block a tick, so each
        // lands in the water pool and makes its splash if it makes one)
        let made = e.add_object(1000 + type_id, type_id, (8 * 32, 6 * 32, 8 * 32), 0, 0, (0, -4000, 0), owner);
        assert!(made && e.map.contains_key(&(1000 + type_id)), "{name} is made on the client");
        let (heard, own) = run(&mut w, &mut e, 60);
        if !heard.is_empty() || own > 0 {
            leaks.push(format!("{name}: heard {heard:?}, own {own}"));
        }
    }
    assert!(leaks.is_empty(), "client ticks that make audible sound:\n{}", leaks.join("\n"));
}

#[test]
fn a_client_bobber_and_an_orb_in_lava_and_water_are_silent() {
    let mut w = world();
    let mut e = Entities::new();
    e.add_player(7, "owner", (8 * 32, 6 * 32, 8 * 32), 0, 0, 0, &None);
    let _ = e.add_object(90, 90, (9 * 32, 6 * 32, 9 * 32), 0, 0, (0, -4000, 0), 7);
    e.add_orb(91, (8 * 32, 6 * 32, 8 * 32), 5);
    e.add_orb(92, (28 * 32, 6 * 32, 8 * 32), 5);
    let (heard, own) = run(&mut w, &mut e, 80);
    assert!(heard.is_empty(), "a bobber's splash and an orb's fizz are the server's: heard {heard:?}");
    assert_eq!(own, 0, "the orbs' sounds go to the entities' list only in the lava (the client's orb is silent)");
}

#[test]
fn a_client_mob_in_water_or_lava_is_silent_except_the_dragons_wings() {
    // (mob type id): blaze, bat, ghast, pig, zombie, the ender dragon (its wings are a 7-argument `ClientWorld.playSound`)
    let kinds: &[(&str, i32)] = &[("blaze", 61), ("bat", 65), ("ghast", 56), ("pig", 90), ("zombie", 54), ("dragon", 63)];
    let mut leaks = Vec::new();
    for &(name, type_id) in kinds {
        let mut w = world();
        let mut e = Entities::new();
        let _ = e.add_mob(1, type_id, (8 * 32, 5 * 32, 8 * 32), 0, 0, 0, &data(&[(0, SyncedValue::Byte(0))]));
        let (heard, _) = run(&mut w, &mut e, 60);
        if !heard.is_empty() {
            leaks.push(format!("{name}: heard {heard:?}"));
        }
    }
    assert!(leaks.is_empty(), "client mob ticks that reach the world's log:\n{}", leaks.join("\n"));
}

/// S3 (sound audit): an arrow's client tick that runs into a block or a mob (`ArrowEntity.tick`'s `random.bowhit` is
/// `Entity.playSound`: the server's packet is what is heard) and one that a player could pick up (`random.pop`) make no sound.
#[test]
fn a_client_arrow_that_hits_a_wall_or_a_mob_is_silent() {
    let mut w = world();
    for y in 4..9 {
        for z in 4..14 {
            w.set_block_with_metadata(24, y, z, 1, 0, 0);
        }
    }
    let mut e = Entities::new();
    e.add_player(7, "owner", (8 * 32, 6 * 32, 3 * 32), 0, 0, 0, &None);
    // the wall at x = 24 is hit after 32 ticks at half a block a tick; the pig stands in the way of the second arrow
    assert!(e.add_object(40, 60, (8 * 32, 5 * 32, 8 * 32), 0, 0, (4000, 0, 0), 7));
    assert!(e.add_object(41, 60, (8 * 32, 5 * 32, 11 * 32), 0, 0, (4000, 0, 0), 7));
    let _ = e.add_mob(5, 90, (14 * 32, 4 * 32, 11 * 32), 0, 0, 0, &None);
    let (heard, own) = run(&mut w, &mut e, 90);
    assert!(heard.is_empty(), "heard {heard:?}");
    assert_eq!(own, 0);
}

/// S3 (sound audit): the whole mob table on a client: every kind, dry, in water and in lava, shoved about by velocity packets, through
/// every entity status. Whatever its `playSound`s are (steps, splash, swim, fizz, ambient, hurt, death, attack, fuse, the fall), the
/// client's listener is empty: nothing may reach the world's log. What a client does play for a mob is a 7-argument `ClientWorld.playSound`
/// of its own (the dragon's wings, the zombie cure of status 16), which goes to the entities' own list.
#[test]
fn every_client_mob_is_silent_dry_wet_and_through_every_status() {
    let ids = [50, 51, 52, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 90, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100, 120];
    let mut leaks = Vec::new();
    for &type_id in &ids {
        // (where it stands: the dry floor, the water pool, the lava pool; the pools are at y = 4, the floor top is at y = 4 elsewhere)
        for (place, x) in [("dry", 14), ("water", 8), ("lava", 28)] {
            let mut w = world();
            let mut e = Entities::new();
            let _ = e.add_mob(1, type_id, (x * 32, 6 * 32, 8 * 32), 0, 0, 0, &data(&[(0, SyncedValue::Byte(0))]));
            let mut heard: Vec<String> = Vec::new();
            let mut own: Vec<&'static str> = Vec::new();
            for status in 0..=24i8 {
                // (a status 3 leaves it dead: the later statuses and ticks still run)
                e.event(1, status);
                for k in 0..12 {
                    if k % 4 == 0 {
                        e.velocity(1, (1500, if k == 8 { 3000 } else { 0 }, -1000));
                    }
                    w.heard.clear();
                    let _ = e.tick(&mut w);
                    for ev in &w.heard {
                        if let mc_core::world::EntityEvent::Sound { name, .. } = ev {
                            heard.push(format!("{name} (status {status})"));
                        }
                    }
                    own.extend(e.sounds.drain(..).map(|s| s.name));
                }
            }
            own.retain(|n| !matches!(*n, "mob.enderdragon.wings" | "mob.zombie.remedy"));
            if !heard.is_empty() || !own.is_empty() {
                leaks.push(format!("type {type_id} {place}: heard {heard:?} own {own:?}"));
            }
        }
    }
    assert!(leaks.is_empty(), "client mob ticks that make audible sound:\n{}", leaks.join("\n"));
}
