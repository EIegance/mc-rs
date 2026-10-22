//! Particle source audit (docs/decisions/pending/particle-source-audit.md): the particles a vanilla client makes from its own tick of the
//! entities a server tells it about. Each test puts the entity in a small world with a pool of water and counts the particles the client's
//! tick asks the manager for (`Entities::tick`'s return, plus anything the world kept for later: that would be a leak).

use super::entities::Entities;
use mc_core::entity::Entity;
use mc_core::world::World;
use mc_net::packets::{SyncedEntry, SyncedValue};
use std::collections::BTreeMap;

const WATER: i32 = 9;

/// A client world: a stone floor with its top at y = 4, a pool of water on it (x and z 6 to 11, two blocks deep).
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
    for x in 6..12 {
        for z in 6..12 {
            w.set_block_with_metadata(x, 4, z, WATER, 0, 0);
            w.set_block_with_metadata(x, 5, z, WATER, 0, 0);
        }
    }
    for cx in -2..4 {
        for cz in -2..4 {
            w.chunk_mut(cx, cz).expect("a chunk").biomes.iter_mut().for_each(|b| *b = 1);
        }
    }
    w.is_multiplayer = true;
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

/// Ticks `ticks` times; the particles of every tick, in order, and what the world kept back (`remote_particles`: the client's mob and projectile
/// ticks put theirs there for their caller; nothing may be left once a tick is over).
fn run(w: &mut World, e: &mut Entities, ticks: usize) -> (Vec<mc_core::world::client_ticks::ClientParticle>, usize) {
    let mut all = Vec::new();
    for _ in 0..ticks {
        all.extend(e.tick(w));
        all.extend(std::mem::take(&mut w.client_particles));
    }
    (all, w.remote_particles.len())
}

fn named(ps: &[mc_core::world::client_ticks::ClientParticle], name: &str) -> Vec<mc_core::world::client_ticks::ClientParticle> {
    ps.iter().filter(|p| p.name == name).cloned().collect()
}

fn count(ps: &[mc_core::world::client_ticks::ClientParticle]) -> BTreeMap<String, usize> {
    let mut m = BTreeMap::new();
    for p in ps {
        *m.entry(p.name.to_string()).or_default() += 1;
    }
    m
}

/// `Entity.checkWaterCollisions` of every entity that runs `baseTick` on a client: entering the water (not on the first tick) makes `1 + width * 20`
/// bubbles and as many splashes at the surface over the box's floor, spread by `width` around it. An arrow (width 0.5) makes 11 of each, a large
/// fireball (1.0) 21; the particles reach the manager in the tick they were made in (they once stayed in the world's list for the next mob's tick).
#[test]
fn a_projectile_that_enters_water_splashes_in_the_tick_it_does() {
    for (name, type_id, data_word, want) in [("arrow", 60, 3, 11usize), ("large fireball", 63, 3, 21)] {
        let mut w = world();
        let mut e = Entities::new();
        e.add_player(7, "owner", (8 * 32, 6 * 32, 3 * 32), 0, 0, 0, &None);
        assert!(e.add_object(1000 + type_id, type_id, (8 * 32, 8 * 32, 8 * 32), 0, 0, (0, -3000, 0), data_word));
        let (ps, left) = run(&mut w, &mut e, 12);
        assert_eq!(left, 0, "{name}: nothing is left in the world's list");
        let splash = named(&ps, "splash");
        let bubbles = named(&ps, "bubble");
        assert_eq!(splash.len(), want, "{name}: {:?}", count(&ps));
        assert!(bubbles.len() >= want, "{name}: the entry's bubbles ({want}) and its trail's");
        // at the surface: `floor(minY) + 1.0F`, a whole number, over the pool's water
        assert!(splash.iter().all(|p| p.pos.1.fract() == 0.0 && (4.0..=8.0).contains(&p.pos.1)), "{name}: {:?}", splash[0]);
        assert!(splash.iter().all(|p| (p.pos.0 - 8.0).abs() <= 1.0 && (p.pos.2 - 8.0).abs() <= 1.0), "{name}");
        // (the spray keeps the entity's velocity)
        assert!(splash.iter().all(|p| p.vel.0 == 0.0 && p.vel.1 < 0.0), "{name}: {:?}", splash[0]);
    }
}

/// A boat and another player, put into the water by the server's position packets (neither falls by itself on a client), splash like any entity that
/// enters it: `1 + width * 20` of each, 31 for the boat (1.5 wide) and 13 for the player (0.6).
#[test]
fn a_boat_and_a_remote_player_moved_into_water_splash() {
    let mut w = world();
    let mut e = Entities::new();
    assert!(e.add_object(5, 1, (8 * 32, 8 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
    e.add_player(7, "other", (2 * 32, 8 * 32, 2 * 32), 0, 0, 0, &None);
    let _ = run(&mut w, &mut e, 3);
    e.teleport(&mut w, 5, (8 * 32, 5 * 32 + 16, 8 * 32), 0, 0);
    e.teleport(&mut w, 7, (8 * 32, 5 * 32, 8 * 32), 0, 0);
    let (ps, left) = run(&mut w, &mut e, 12);
    assert_eq!(left, 0);
    let splash = named(&ps, "splash");
    assert_eq!(splash.len(), 31 + 13, "{:?}", count(&ps));
    assert_eq!(named(&ps, "bubble").len(), 31 + 13);
}

/// A mob that falls into the pool: 13 bubbles and 13 splashes for a zombie (width 0.6), none while it is dry; the slime of size 2 (width 1.2)
/// lands first (size * 8 `slime` particles at its feet), the magma cube's are `flame`.
#[test]
fn a_slime_lands_in_a_ring_of_its_own_particles_and_a_magma_cube_in_flames() {
    for (name, type_id, particle) in [("slime", 55, "slime"), ("magma cube", 62, "flame")] {
        for size in [1, 2, 4] {
            let mut w = world();
            let mut e = Entities::new();
            assert!(e.add_mob(1, type_id, (2 * 32, 8 * 32, 2 * 32), 0, 0, 0, &data(&[(0, SyncedValue::Byte(0)), (16, SyncedValue::Byte(size as i8))])));
            let (ps, left) = run(&mut w, &mut e, 40);
            assert_eq!(left, 0);
            let made = named(&ps, particle);
            assert_eq!(made.len(), size * 8, "{name} of size {size}: {:?}", count(&ps));
            // at the box's floor (the stone's top, 4), within `size * 0.5` of the middle on each axis (`sin(a) * size * 0.5F * r`, r from 0.5 to 1)
            for p in &made {
                assert!((p.pos.1 - 4.0).abs() < 1e-9, "{name}: {:?}", p.pos);
                assert!((p.pos.0 - 2.0).abs() <= size as f64 * 0.5 + 0.2 && (p.pos.2 - 2.0).abs() <= size as f64 * 0.5 + 0.2, "{name} of size {size}: {:?}", p.pos);
                assert_eq!(p.vel, (0.0, 0.0, 0.0));
            }
            // not the other one's
            assert!(named(&ps, if particle == "slime" { "flame" } else { "slime" }).is_empty());
        }
    }
}

fn wither_at_height(e: &mut Entities) {
    assert!(e.add_mob(1, 64, (2 * 32, 10 * 32, 2 * 32), 0, 0, 0, &data(&[(0, SyncedValue::Byte(0))])));
}

fn wither(e: &mut Entities) -> &mut mc_core::entity::PathMob {
    match &mut e.map.get_mut(&1).expect("the wither").entity {
        Entity::PathMob(m) => m,
        other => panic!("{other:?}"),
    }
}

/// `WitherEntity.mobTick`'s particles on a client: a `smoke` puff at each of the three heads every tick (a gaussian * 0.3F off them); from half
/// health on, a `mobSpell` there one tick in four (colour 0.7 / 0.7 / 0.5); while it is summoned three `mobSpell` of 0.7 / 0.7 / 0.9 around the body.
#[test]
fn a_wither_smokes_at_its_heads_and_swirls_when_hurt_or_summoned() {
    let mut w = world();
    let mut e = Entities::new();
    wither_at_height(&mut e);
    let (ps, left) = run(&mut w, &mut e, 30);
    assert_eq!(left, 0);
    assert_eq!(named(&ps, "smoke").len(), 3 * 30, "{:?}", count(&ps));
    assert!(named(&ps, "mobSpell").is_empty(), "a healthy, summoned wither has no swirl");
    // the puffs are around the heads: within 4 gaussians (0.3) of the body's top / its sides (1.3 off) in x and z
    let m = named(&ps, "smoke");
    assert!(m.iter().all(|p| (p.pos.0 - 2.0).abs() < 1.3 + 1.5 && (p.pos.2 - 2.0).abs() < 1.3 + 1.5), "{:?}", m[0].pos);
    assert!(m.iter().all(|p| p.vel == (0.0, 0.0, 0.0)));
    // half health: the swirl, about 3 / 4 of a tick (3 heads, one in four)
    let half = wither(&mut e).living.max_health / 2.0;
    wither(&mut e).living.health = half;
    let (ps, _) = run(&mut w, &mut e, 200);
    let swirl = named(&ps, "mobSpell");
    assert!((60..250).contains(&swirl.len()), "{} swirls in 200 ticks at half health", swirl.len());
    assert!(swirl.iter().all(|p| p.vel == (0.7f32 as f64, 0.7f32 as f64, 0.5)), "{:?}", swirl[0].vel);
    assert_eq!(named(&ps, "smoke").len(), 3 * 200);
    // summoned: three more a tick, around the body up to 3.3 high
    wither(&mut e).living.health = wither(&mut e).living.max_health;
    wither(&mut e).living.wither.as_mut().expect("the wither's state").invulnerability = 100;
    let y0 = wither(&mut e).base.y;
    let (ps, _) = run(&mut w, &mut e, 20);
    let swirl = named(&ps, "mobSpell");
    assert_eq!(swirl.len(), 3 * 20, "{:?}", count(&ps));
    assert!(swirl.iter().all(|p| p.vel == (0.7f32 as f64, 0.7f32 as f64, 0.9f32 as f64)));
    assert!(swirl.iter().all(|p| p.pos.1 >= y0 - 5.0 && p.pos.1 < y0 + 3.3 + 5.0), "{:?}", swirl[0].pos);
}

/// `EnderDragonEntity` dying on a client: `mobTick` adds a `largeexplode` within 4 x 2 x 4 blocks of the body every tick, `tickPostDeath` from the 180th to
/// the 200th tick since the death a `hugeexplosion` the same way (the experience, the portal and the removal are the server's).
#[test]
fn a_dying_dragon_explodes_every_tick_and_blows_up_for_the_last_twenty() {
    let mut w = world();
    let mut e = Entities::new();
    assert!(e.add_mob(1, 63, (8 * 32, 40 * 32, 8 * 32), 0, 0, 0, &data(&[(0, SyncedValue::Byte(0))])));
    // (status 3: the death)
    e.event(1, 3);
    let mut big = Vec::new();
    let mut large = 0;
    for t in 1..=210 {
        let (ps, _) = run(&mut w, &mut e, 1);
        let b = named(&ps, "hugeexplosion");
        let l = named(&ps, "largeexplode");
        assert_eq!(l.len(), 1, "tick {t}: {:?}", count(&ps));
        large += l.len();
        if !b.is_empty() {
            big.push(t);
        }
        assert_eq!(b.len(), usize::from((180..=200).contains(&t)), "tick {t}");
        let y = match &e.map[&1].entity {
            Entity::PathMob(m) => m.base.y,
            other => panic!("{other:?}"),
        };
        for p in l.iter().chain(&b) {
            assert!((p.pos.0 - 8.0).abs() <= 4.0 + 1e-6 && (p.pos.2 - 8.0).abs() <= 4.0 + 1e-6, "tick {t}: {:?}", p.pos);
            assert!((p.pos.1 - (y + 2.0)).abs() <= 2.0 + 0.2 + 1e-6, "tick {t}: y {} over the body at {y}", p.pos.1);
            assert_eq!(p.vel, (0.0, 0.0, 0.0));
        }
    }
    assert_eq!(large, 210);
    assert_eq!(big, (180..=200).collect::<Vec<_>>());
}
