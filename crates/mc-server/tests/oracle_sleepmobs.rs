//! Differential test (parity-read-player 1): `PlayerEntity.trySleep` refuses ("You may not rest now, there are monsters nearby",
//! `tile.bed.notSafe`) when any `MonsterEntity` is within 8 x 5 x 8 blocks of the bed, not only zombies, skeletons, creepers and
//! spiders (oracle/golden/worldsleepmobs.golden, ScenarioSleepmobs): a zombie, creeper, skeleton, spider, cave spider, enderman,
//! zombie pigman, silverfish, witch and blaze in a glass cell six blocks from the bed stop the player from lying down; a slime and a
//! pig do not. Every packet and every entity's state match the original's.

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind};

#[test]
fn sleepmobs_matches_oracle() {
    let mut run = start("worldsleepmobs.golden");
    run.server.world.spawn_animals = true;
    run.server.world.do_mob_spawning = false;
    let mut attr: Vec<(i32, i32, i32, i32)> = Vec::new();
    let mut seen = 0;
    for r in &run.records {
        if r.op == "tickstate" {
            seen += 1;
        } else if r.op == "attrhash" {
            attr.push((seen + 1, r.v(0).i(), r.v(1).i(), r.v(2).i()));
        }
    }
    for &(_, nid, h, sp) in attr.iter().filter(|a| a.0 <= 1) {
        run.server.net().attr_hashes.insert(nid, (h, sp));
    }
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 200);
    let mut total = 0usize;
    // per mob kind: whether the player lay down while it was in the world
    let mut slept_with: Vec<(i32, bool)> = Vec::new();
    for k in 0..ticks {
        let t = k as i32 + 1;
        for &(_, nid, h, sp) in attr.iter().filter(|a| a.0 == t && t > 1) {
            run.server.net().attr_hashes.insert(nid, (h, sp));
        }
        if t == 2 {
            for r in run.records.iter().filter(|r| r.op == "fill" || r.op == "put").cloned().collect::<Vec<_>>() {
                if r.op == "fill" {
                    for x in r.v(0).i()..=r.v(3).i() {
                        for y in r.v(1).i()..=r.v(4).i() {
                            for z in r.v(2).i()..=r.v(5).i() {
                                set_block_at(&mut run, t, x, y, z, r.v(6).i(), 0, 2);
                            }
                        }
                    }
                } else {
                    set_block_at(&mut run, t, r.v(0).i(), r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), 2);
                }
            }
        }
        for r in run.records.at_tick(t).filter(|r| matches!(r.op.as_str(), "settime" | "mobat" | "mkill") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            match r.op.as_str() {
                "settime" => run.server.world.day_time = r.v(1).l(),
                "mobat" => {
                    let (kind, x, y, z, yaw, size) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f(), r.v(6).i());
                    let w = &mut run.server.world;
                    let mut m = match kind {
                        55 => w.new_slime(x, y, z),
                        50 => w.new_animal(MobKind::Creeper, x, y, z),
                        51 => w.new_animal(MobKind::Skeleton, x, y, z),
                        52 => w.new_animal(MobKind::Spider, x, y, z),
                        54 => w.new_animal(MobKind::Zombie, x, y, z),
                        57 => w.new_animal(MobKind::ZombiePigman, x, y, z),
                        58 => w.new_enderman(x, y, z),
                        59 => w.new_animal(MobKind::CaveSpider, x, y, z),
                        60 => w.new_animal(MobKind::Silverfish, x, y, z),
                        61 => w.new_animal(MobKind::Blaze, x, y, z),
                        66 => w.new_animal(MobKind::Witch, x, y, z),
                        90 => w.new_animal(MobKind::Pig, x, y, z),
                        other => panic!("placed entity {other} is not known"),
                    };
                    if size > 0 {
                        mc_core::world::World::slime_set_size(&mut m, size);
                    }
                    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                    assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
                    let id = *run.server.world.entity_order.last().expect("the mob");
                    assert_eq!(run.server.world.entity_map[&id].base().network_id, r.v(7).i(), "tick {t}: the network id of the new mob");
                    slept_with.push((kind, false));
                }
                _ => {
                    let nid = r.v(1).i();
                    let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).expect("the mob to remove").0;
                    run.server.world.entity_map.get_mut(&id).expect("the mob").base_mut().removed = true;
                }
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        if let Some(Entity::Player(p)) = run.server.world.entity_map.get(&run.eid) {
            if p.living.sleeping {
                if let Some(last) = slept_with.last_mut() {
                    last.1 = true;
                }
            }
        }
        total += want_for(&run.records, t).len();
    }
    eprintln!("sleepmobs: {total} packets in {ticks} ticks identical; slept with: {slept_with:?}");
    // the monsters stop the sleeper (the slime and the pig do not)
    assert_eq!(slept_with.len(), 12);
    for (kind, slept) in slept_with {
        assert_eq!(slept, kind == 55 || kind == 90, "entity {kind}: slept {slept}");
    }
}
