//! ENT-COLLIDE: the fused crowd push (`World::push_away_fused`) does exactly what the plain path does - the same velocities (bit for
//! bit, the dirty flags too), the same draws of the pusher's Random, the same attack target of an iron golem - on random crowds of mobs,
//! players, boats, items and minecarts across chunk and section borders; the cases that take the plain path (a minecart, a spectator)
//! still give the same answer; and nothing crashes on an empty world or an unloaded chunk.
use super::*;
use crate::entity::{Entity, EntityBase, ItemEntity, LivingBase, MobKind};
use crate::item::ItemStack;

struct Lcg(u64);

impl Lcg {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
    fn f(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * (self.next(1_000_000) as f64 / 1_000_000.0)
    }
}

fn empty_world() -> World {
    let mut w = World::new(true);
    for cx in -2..2 {
        for cz in -2..2 {
            w.insert_chunk(crate::chunk::Chunk::empty(cx, cz));
        }
    }
    w
}

/// `n` entities in a `side` x `side` area round the corner of four chunks, y 10..24 (a section border at 16).
fn crowd(rng: &mut Lcg, n: usize, side: f64, boats: bool, carts: bool, players: bool) -> World {
    let mut w = empty_world();
    for _ in 0..n {
        let (x, y, z) = (rng.f(-side, side), rng.f(10.0, 24.0), rng.f(-side, side));
        let e = match rng.next(10) {
            0 if boats => w.new_boat(x, y, z),
            1 if carts => w.new_minecart(0, x, y, z),
            2 => Entity::Item(ItemEntity::new(x, y, z, ItemStack::new(1, 1, 0))),
            3 if players => {
                let mut p = w.new_server_player("p", (0, 64, 0), 0, 2);
                p.base.set_position(x, y, z);
                Entity::Player(Box::new(p))
            }
            k => {
                let kind = [MobKind::Zombie, MobKind::Pig, MobKind::Creeper, MobKind::Villager][k as usize % 4];
                let mut m = w.new_animal(kind, x, y, z);
                World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
                // (a mob that is removed but still listed is not pushable)
                m.base.removed = rng.next(12) == 0;
                Entity::PathMob(Box::new(m))
            }
        };
        w.add_loaded_entity(e);
    }
    w
}

type Snap = Vec<(u64, [u64; 3], bool, Option<u64>)>;

fn snapshot(w: &World) -> Snap {
    let mut v: Snap = w
        .entity_map
        .iter()
        .map(|(id, e)| {
            let b = e.base();
            (*id, [b.velocity_x.to_bits(), b.velocity_y.to_bits(), b.velocity_z.to_bits()], b.velocity_dirty, b.rider)
        })
        .collect();
    v.sort();
    v
}

fn restore(w: &mut World, s: &Snap) {
    for (id, v, d, r) in s {
        let b = w.entity_map.get_mut(id).unwrap().base_mut();
        b.velocity_x = f64::from_bits(v[0]);
        b.velocity_y = f64::from_bits(v[1]);
        b.velocity_z = f64::from_bits(v[2]);
        b.velocity_dirty = *d;
        b.rider = *r;
    }
}

struct Pusher {
    id: u64,
    golem: bool,
    rider: Option<u64>,
    vehicle: Option<u64>,
}

/// One push of the mob `p.id` (a working copy of the one in the map) on `w`; what it leaves: every velocity, the pusher's own, the
/// next draw of its Random and its attack target.
fn run(w: &mut World, p: &Pusher, fused: bool) -> (Snap, [u64; 3], bool, i32, Option<u64>, Option<u64>) {
    w.push_fused = fused;
    let (mut e, mut l): (EntityBase, LivingBase) = match w.entity_map.get(&p.id) {
        Some(Entity::PathMob(m)) => (m.base.clone(), m.living.clone()),
        _ => panic!("a mob"),
    };
    l.is_iron_golem = p.golem;
    e.rider = p.rider;
    e.vehicle = p.vehicle;
    w.push_away_colliding(&mut e, &mut l);
    let draw = l.random.next_int_bounded(1_000_000);
    (snapshot(w), [e.velocity_x.to_bits(), e.velocity_y.to_bits(), e.velocity_z.to_bits()], e.velocity_dirty, draw, l.push_attack_target, e.vehicle)
}

fn mob_ids(w: &World) -> Vec<u64> {
    let mut v: Vec<u64> = w.entity_map.iter().filter(|(_, e)| matches!(e, Entity::PathMob(_))).map(|(id, _)| *id).collect();
    v.sort();
    v
}

fn fuzz(seed: u64, n: usize, side: f64, boats: bool, carts: bool, players: bool) -> usize {
    let mut rng = Lcg(seed);
    let mut w = crowd(&mut rng, n, side, boats, carts, players);
    assert_eq!(w.minecart_listed, w.entity_map.values().any(|e| matches!(e, Entity::Minecart(_))));
    let ids = mob_ids(&w);
    let all: Vec<u64> = w.entity_map.keys().copied().collect();
    let mut pushed = 0;
    for trial in 0..60 {
        let id = ids[rng.next(ids.len() as u64) as usize];
        let pick = |rng: &mut Lcg| if rng.next(6) == 0 { Some(all[rng.next(all.len() as u64) as usize]) } else { None };
        let p = Pusher { id, golem: rng.next(3) == 0, rider: pick(&mut rng), vehicle: pick(&mut rng) };
        let before = snapshot(&w);
        let fast = run(&mut w, &p, true);
        restore(&mut w, &before);
        let plain = run(&mut w, &p, false);
        assert_eq!(fast, plain, "seed {seed} trial {trial}");
        pushed += (before != plain.0) as usize;
        // (go on from the pushed state, so velocities of later trials differ)
        if trial % 3 == 0 {
            let m = w.entity_map.get_mut(&id).unwrap().base_mut();
            let (x, y, z) = (rng.f(-side, side), rng.f(10.0, 24.0), rng.f(-side, side));
            m.set_position(x, y, z);
            w.tick_entity_unforced(id);
        }
    }
    pushed
}

#[test]
fn the_fused_push_equals_the_plain_push_on_random_crowds() {
    let mut pushed = 0;
    for seed in 0..12 {
        // mobs, items and players only (the fused path), a few boats, and carts (the plain path both ways)
        pushed += fuzz(seed, 40, 3.0, false, false, true);
        pushed += fuzz(100 + seed, 60, 8.0, true, false, true);
        pushed += fuzz(200 + seed, 50, 4.0, true, true, true);
        pushed += fuzz(300 + seed, 150, 2.0, false, false, false);
    }
    assert!(pushed > 400, "the crowds pushed ({pushed})");
}

/// The push scan looks its entries up 4 ahead of the visits (a ring of 8 raw slot pointers): every list length from 1 to 45 (the ring's start, wrap-around and
/// end, class filters and removed mobs in the lists) gives the plain path's answer, in one cell so that every entry is a neighbour. In a checked build the scan's
/// `debug_assert` also verifies each slot pointer against the table.
#[test]
fn the_lookahead_gives_the_plain_answer_for_every_list_length() {
    let mut checked = 0;
    for n in 2..=45usize {
        for seed in 0..3u64 {
            if mob_ids(&crowd(&mut Lcg(700 + seed + 10 * n as u64), n, 1.0, false, false, true)).is_empty() {
                continue;
            }
            fuzz(700 + seed + 10 * n as u64, n, 1.0, false, false, true);
            checked += 1;
        }
    }
    assert!(checked > 100, "lengths checked ({checked})");
}

#[test]
fn a_crammed_cell_pushes_every_pair_both_ways() {
    // 9 mobs on one block: each push gives every other mob a velocity, `n - 1` times over a round of pushes
    let mut w = empty_world();
    for i in 0..9 {
        let (x, z) = (0.2 + 0.1 * (i % 3) as f64, 0.2 + 0.1 * (i / 3) as f64);
        let mut m = w.new_animal(MobKind::Zombie, x, 20.0, z);
        World::set_position_and_angles(&mut m.base, &mut m.living, x, 20.0, z, 0.0, 0.0);
        w.add_loaded_entity(Entity::PathMob(Box::new(m)));
    }
    let ids = mob_ids(&w);
    let before = snapshot(&w);
    let mut out = Vec::new();
    for fused in [true, false] {
        restore(&mut w, &before);
        for &id in &ids {
            run(&mut w, &Pusher { id, golem: false, rider: None, vehicle: None }, fused);
        }
        out.push(snapshot(&w));
    }
    assert_eq!(out[0], out[1]);
    assert!(out[0].iter().all(|(_, _, dirty, _)| *dirty), "every mob was pushed");
}

#[test]
fn a_spectator_in_the_world_gives_the_plain_answer() {
    let mut rng = Lcg(5);
    let mut w = crowd(&mut rng, 30, 2.0, false, false, false);
    let mut p = w.new_server_player("s", (0, 64, 0), 0, 3);
    p.base.set_position(0.0, 20.0, 0.0);
    let id = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(id);
    assert!(w.has_spectator());
    let ids = mob_ids(&w);
    for &m in ids.iter().take(8) {
        let before = snapshot(&w);
        let fast = run(&mut w, &Pusher { id: m, golem: false, rider: None, vehicle: None }, true);
        restore(&mut w, &before);
        let plain = run(&mut w, &Pusher { id: m, golem: false, rider: None, vehicle: None }, false);
        assert_eq!(fast, plain);
        // the spectator is not pushed
        assert_eq!(fast.0.iter().find(|s| s.0 == id), before.iter().find(|s| s.0 == id));
    }
}

#[test]
fn a_lonely_mob_and_an_unloaded_chunk_push_nothing_and_do_not_crash() {
    let mut w = empty_world();
    let mut m = w.new_animal(MobKind::Zombie, 0.5, 20.0, 0.5);
    World::set_position_and_angles(&mut m.base, &mut m.living, 0.5, 20.0, 0.5, 0.0, 0.0);
    w.add_loaded_entity(Entity::PathMob(Box::new(m)));
    let id = mob_ids(&w)[0];
    let before = snapshot(&w);
    assert_eq!(run(&mut w, &Pusher { id, golem: false, rider: None, vehicle: None }, true).0, before);
    // a mob in a chunk that is not loaded (a box over the edge of the loaded square)
    let mut far = w.new_animal(MobKind::Zombie, 40.5, 20.0, 40.5);
    World::set_position_and_angles(&mut far.base, &mut far.living, 40.5, 20.0, 40.5, 0.0, 0.0);
    w.add_loaded_entity(Entity::PathMob(Box::new(far)));
    let id2 = mob_ids(&w).into_iter().find(|i| *i != id).unwrap();
    let before = snapshot(&w);
    assert_eq!(run(&mut w, &Pusher { id: id2, golem: false, rider: None, vehicle: None }, true).0, before);
    // an empty world
    let mut e = empty_world();
    let (mut b, mut l) = (EntityBase::default(), e.new_animal(MobKind::Zombie, 0.5, 20.0, 0.5).living);
    b.set_size(0.6, 1.8);
    b.set_position(0.5, 20.0, 0.5);
    e.push_away_colliding(&mut b, &mut l);
    assert!(!b.velocity_dirty);
}

/// SRV-MOB-MOVE: `entities_in_box_of_by` is the full box list filtered by the entity in the map, the same ids in the same order.
#[test]
fn the_filtered_box_scan_equals_the_filtered_list() {
    let is_zombie = |e: &Entity| matches!(e, Entity::PathMob(m) if matches!(m.kind, MobKind::Zombie));
    let mut found = 0;
    for seed in 0..10 {
        let mut rng = Lcg(900 + seed);
        let mut w = crowd(&mut rng, 80, 10.0, true, false, true);
        if seed % 2 == 1 {
            // a spectator hides from every area query
            let mut p = w.new_server_player("s", (0, 64, 0), 0, 3);
            p.base.set_position(0.0, 20.0, 0.0);
            let id = w.add_player_entity(Entity::Player(Box::new(p)));
            w.player_ids.push(id);
            assert!(w.has_spectator());
        }
        for _ in 0..40 {
            let (x, y, z) = (rng.f(-12.0, 12.0), rng.f(8.0, 26.0), rng.f(-12.0, 12.0));
            let b = crate::entity::Aabb::new(x, y, z, x + rng.f(0.5, 9.0), y + rng.f(0.5, 6.0), z + rng.f(0.5, 9.0));
            let except = if rng.next(3) == 0 { w.entity_map.keys().copied().next() } else { None };
            let want: Vec<u64> = w.entities_in_box_of(except, &b, section_class::MOB).into_iter().filter(|id| w.entity_map.get(id).is_some_and(is_zombie)).collect();
            let got = w.entities_in_box_of_by(except, &b, section_class::MOB, is_zombie);
            assert_eq!(got, want, "seed {seed} {b:?}");
            found += want.len();
        }
    }
    assert!(found > 40, "zombies found ({found})");
}

/// SRV-MOB-MOVE: an empty world and a box over unloaded chunks give an empty list, and nothing crashes.
#[test]
fn the_filtered_box_scan_of_nothing_is_empty() {
    let w = empty_world();
    let b = crate::entity::Aabb::new(-100.0, 0.0, -100.0, 100.0, 300.0, 100.0);
    assert!(w.entities_in_box_of_by(None, &b, section_class::MOB, |_| true).is_empty());
}
