//! Differential test (T6, N8): endermen with every Random free-running for 2000 ticks (oracle/golden/worldenderman.golden,
//! ScenarioEnderman): sixteen endermen in eight gardens (grass, sand, gravel, TNT under a roof; pumpkin, flowers, melon, clay in the
//! open) pick blocks up and put them down, teleport in the sun and in rain, are stared at by the player (the sixth tick of the
//! stare makes one angry; a pumpkin on the head stops it), teleport beside a player who left their reach, and one that carries a block
//! is saved to NBT, removed and read back. Every packet, the player's state and every entity's state match the original's.

mod common;
use common::*;
use mc_core::entity::Entity;

#[test]
fn enderman_matches_oracle() {
    let mut run = start("worldenderman.golden");
    run.server.world.spawn_animals = true;
    run.server.world.do_mob_spawning = false;
    run.server.world.pvp = true;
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
    assert_eq!(ticks, 2000);
    let mut total = 0usize;
    let (mut reloads, mut angry, mut carrying) = (0, false, false);
    // what the endermen did (a golden without these would prove little): pick-ups, put-downs, teleports (a jump of 8 blocks), deaths
    let mut last: std::collections::HashMap<i32, (i32, f64, f64, f64)> = Default::default();
    let (mut picked, mut placed, mut jumps, mut stared) = (0, 0, 0, 0);
    let mut kinds_picked: std::collections::BTreeSet<i32> = Default::default();
    for k in 0..ticks {
        let t = k as i32 + 1;
        for &(_, nid, h, sp) in attr.iter().filter(|a| a.0 == t && t > 1) {
            run.server.net().attr_hashes.insert(nid, (h, sp));
        }
        if t == 1 {
            run.server.world.day_time = 6000;
        }
        let ops = ["wfill", "cmob", "mkill", "dnbt", "health", "ptp", "garmor", "wweather", "wtime", "epin"];
        for r in run.records.iter().filter(|r| ops.contains(&r.op.as_str()) && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let eid = run.eid;
            match r.op.as_str() {
                "wfill" => {
                    for x in r.v(1).i()..=r.v(4).i() {
                        for y in r.v(2).i()..=r.v(5).i() {
                            for z in r.v(3).i()..=r.v(6).i() {
                                set_block_at(&mut run, t, x, y, z, r.v(7).i(), 0, 2);
                            }
                        }
                    }
                }
                "cmob" => {
                    assert_eq!(r.v(1).i(), 58);
                    let (x, y, z) = (r.v(2).d(), r.v(3).d(), r.v(4).d());
                    let mut m = run.server.world.new_enderman(x, y, z);
                    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
                    assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
                    let id = *run.server.world.entity_order.last().expect("the mob");
                    assert_eq!(run.server.world.entity_map[&id].base().network_id, r.v(5).i(), "tick {t}: the network id of the new mob");
                }
                "mkill" => {
                    // Entity.remove() between ticks: flagged dead; the world's pass drops it
                    let nid = r.v(1).i();
                    let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).expect("the mob to remove").0;
                    run.server.world.entity_map.get_mut(&id).expect("the mob").base_mut().removed = true;
                }
                "dnbt" => {
                    // the saved enderman read back (`Entities.create(nbt, world)`) and added
                    let nbt = mc_core::nbt::read(r.bytes(2)).expect("the entity's NBT").compound;
                    run.server.world_edit_at(t, |w| {
                        let e = w.read_entity(&nbt).expect("the entity reads back");
                        if let Entity::PathMob(m) = &e {
                            carrying |= m.ender.carried_block != 0;
                        }
                        // (read_entity made the constructor's effects; the probe has no prepared entity to burn)
                        assert!(w.add_existing_entity(e).is_some());
                    });
                    // (the original's new enderman has the network id its attribute hashes were recorded under)
                    let id = *run.server.world.entity_order.last().expect("the new enderman");
                    let want = attr.iter().find(|a| a.0 == t).map(|a| a.1);
                    assert_eq!(Some(run.server.world.entity_map[&id].base().network_id), want, "tick {t}: the network id of the enderman read back");
                    reloads += 1;
                }
                "health" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.living.health = r.v(1).f();
                    }
                }
                "garmor" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        let id = r.v(2).i();
                        p.inventory.armor[r.v(1).i() as usize] = if id == 0 { None } else { Some(mc_core::item::ItemStack::new(id, 1, 0)) };
                    }
                }
                "wweather" => {
                    run.server.world.weather.raining = r.v(1).i() != 0;
                    run.server.world.weather.rain_time = r.v(2).i();
                }
                "epin" => {
                    // an enderman's own Random pinned (`PinRandom.entity`; bound 0: unpinned)
                    let nid = r.v(1).i();
                    if let Some(Entity::PathMob(m)) = run.server.world.entity_map.values().find(|e| e.base().network_id == nid) {
                        m.living.random.pin_next_int(r.v(2).i(), r.v(3).i());
                    } else {
                        panic!("tick {t}: the pinned entity {nid} is gone");
                    }
                }
                "wtime" => {
                    run.server.world.day_time = r.v(1).l();
                }
                _ => {
                    let idx = run.idx;
                    run.server.teleport_player_at(idx, t, r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f(), r.v(5).f());
                }
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        angry |= run.server.world.entity_map.values().any(|e| matches!(e, Entity::PathMob(m) if m.living.ender_angry));
        for e in run.server.world.entity_map.values() {
            if let Entity::PathMob(m) = e {
                if m.kind != mc_core::entity::MobKind::Enderman {
                    continue;
                }
                let nid = m.base.network_id;
                let (cb, x, y, z) = (m.ender.carried_block, m.base.x, m.base.y, m.base.z);
                if let Some(&(pcb, px, py, pz)) = last.get(&nid) {
                    picked += (pcb == 0 && cb != 0) as i32;
                    if pcb == 0 && cb != 0 {
                        kinds_picked.insert(cb);
                    }
                    placed += (pcb != 0 && cb == 0) as i32;
                    jumps += ((x - px).abs() + (y - py).abs() + (z - pz).abs() > 8.0) as i32;
                }
                stared += m.living.ender_angry as i32;
                last.insert(nid, (cb, x, y, z));
            }
        }
        total += want_for(&run.records, t).len();
    }
    eprintln!("enderman: {picked} blocks picked up (ids {kinds_picked:?}), {placed} put down, {jumps} teleports, {stared} angry enderman-ticks");
    assert!(picked > 0 && jumps > 0, "the endermen picked up blocks and teleported");
    assert!(reloads >= 1 && angry, "reloads {reloads}, angry {angry}");
    eprintln!("enderman: {total} packets in {ticks} ticks identical ({reloads} reloads, one carrying: {carrying})");
}
