//! Differential test (Q24b): the projectile impacts that used to stop the port. A wither skull with no shooter (what a skull is once its
//! chunk was unloaded and loaded again) hits a player and pigs on normal and hard: `DamageSource.MAGIC` 5 and the wither effect; a
//! skull whose shooter was removed meanwhile (`DamageSource.mob` from the place it was); a ghast's fireball a player punched back (the
//! player becomes its shooter: the pig it hits dies for him, the second player it hits is hurt as a player's victim, the second
//! player it kills has the first as its killer); shooterless fireballs against a boat, a minecart and a bat and a skull against another
//! bat (`takeDamage` of each kind): oracle/golden/worldprojhit.golden, ScenarioProjhit. The packets of both connections and every
//! entity's state match the original's.

mod common;
use common::*;
use mc_core::entity::{ArrowEntity, Entity, MobKind};

#[test]
fn projhit_matches_oracle() {
    let mut run = start("worldprojhit.golden");
    run.server.world.spawn_animals = true;
    run.server.world.do_mob_spawning = false;
    let seed = run.records.iter().find(|r| r.op == "itemrandom").expect("the pinned seed").v(0).l();
    run.server.world.item_random = Some(mc_jvm::JavaRandom::new(seed));
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 320);
    let ops = ["rule", "hdiff", "pvp", "wfill", "cmob", "cproj", "oent", "held", "bmarrow", "mkill", "health", "p2at", "p2health"];
    let script: Vec<mc_golden::Record> = run.records.iter().filter(|r| ops.contains(&r.op.as_str())).cloned().collect();
    let find = |run: &Run, nid: i32| *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).map(|(id, _)| id).expect("the entity");
    let mut second: Option<u64> = None;
    let mut total = 0usize;
    let mut projectiles = 0;
    let mut min_health2 = 20.0f32;
    // what happened: the first player hurt in each window, the wither effect, the pigs killed, the second player hurt before its end
    let mut windows = [20.0f32; 4];
    let mut withered = false;
    let mut pigs_dead = std::collections::HashSet::new();
    let mut p2_hurt = false;
    let mut bats_hurt = 0;
    let mut p2_hp = std::collections::BTreeMap::new();
    let mut deflected = std::collections::HashSet::new();
    for k in 0..ticks {
        let t = k as i32 + 1;
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            second = Some(run.server.net().players[i].eid);
            for r in run.records.iter().filter(|r| r.op == "clientpkt2").cloned().collect::<Vec<_>>() {
                run.server.queue_incoming(i, r.v(0).i(), r.bytes(1).to_vec());
            }
        }
        for r in script.iter().filter(|r| r.v(0).i() == t) {
            let eid = run.eid;
            match r.op.as_str() {
                "hdiff" => run.server.world.difficulty = r.v(1).i(),
                "pvp" => run.server.world.pvp = r.v(1).i() != 0,
                "rule" => run.server.world.mob_griefing = false,
                "wfill" => {
                    let (x0, y0, z0, x1, y1, z1, id) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i(), r.v(7).i());
                    run.server.world_edit_at(t, |w| {
                        for x in x0..=x1 {
                            for y in y0..=y1 {
                                for z in z0..=z1 {
                                    w.set_block_with_metadata(x, y, z, id, 0, 2);
                                }
                            }
                        }
                    });
                }
                "cmob" => {
                    let (x, y, z) = (r.v(2).d(), r.v(3).d(), r.v(4).d());
                    assert_eq!(r.v(1).i(), 90, "a pig");
                    let mut m = run.server.world.new_animal(MobKind::Pig, x, y, z);
                    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
                    assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
                    let id = *run.server.world.entity_order.last().expect("the mob");
                    assert_eq!(run.server.world.entity_map[&id].base().network_id, r.v(5).i(), "tick {t}: the network id of the pig");
                }
                "cproj" => {
                    let shooter = match r.v(2).i() {
                        0 => None,
                        nid => Some(find(&run, nid)),
                    };
                    let mut f = run.server.world.probe_projectile(r.v(1).i(), shooter, r.v(3).d(), r.v(4).d(), r.v(5).d(), r.v(6).d(), r.v(7).d(), r.v(8).d());
                    f.base.velocity_x = r.v(9).d();
                    assert!(run.server.add_entity_at(Entity::Fireball(f), t));
                    projectiles += 1;
                }
                "oent" => {
                    let (kind, x, y, z) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d());
                    run.server.world_edit_at(t, |w| add_probe_entity(w, kind, x, y, z, (0.0, 0.0, 0.0), r.v(8).i()));
                }
                "held" => {
                    let (slot, id, count, dmg) = (r.v(1).i() as usize, r.v(2).i(), r.v(3).i(), r.v(4).i());
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.inventory.items[slot] = Some(mc_core::item::ItemStack::new(id, count, dmg));
                    }
                }
                "bmarrow" => {
                    let mut a = ArrowEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d(), run.server.world.entity_randoms);
                    a.dispense(r.v(4).d(), r.v(5).d(), r.v(6).d(), r.v(7).f(), r.v(8).f());
                    if r.v(9).i() == 1 {
                        a.shooter = Some(eid);
                        a.shooter_network_id = run.server.world.entity_map[&eid].base().network_id;
                    }
                    assert!(run.server.add_entity_at(Entity::Arrow(a), t));
                }
                "mkill" => {
                    let id = find(&run, r.v(1).i());
                    run.server.world.entity_map.get_mut(&id).expect("the mob").base_mut().removed = true;
                }
                "health" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.living.health = r.v(1).f();
                    }
                }
                "p2at" => {
                    let eid2 = second.expect("the second player");
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid2) {
                        mc_core::world::World::set_position_and_angles(&mut p.base, &mut p.living, r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f(), r.v(5).f());
                    }
                    run.server.world.sync_player_pos_from_map(eid2);
                }
                "p2health" => {
                    let eid2 = second.expect("the second player");
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid2) {
                        p.living.health = r.v(1).f();
                    }
                }
                other => unreachable!("{other}"),
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        if let Some(e2) = second {
            if let Some(Entity::Player(p)) = run.server.world.entity_map.get(&e2) {
                min_health2 = min_health2.min(p.living.health);
            }
        }
        if let Some(Entity::Player(p)) = run.server.world.entity_map.get(&run.eid) {
            withered |= p.living.has_effect(20);
            for (w, (a, b)) in [(70, 80), (110, 120), (150, 160), (180, 190)].into_iter().enumerate() {
                if t >= a && t < b {
                    windows[w] = windows[w].min(p.living.health);
                }
            }
        }
        for (id, e) in run.server.world.entity_map.iter() {
            if matches!(e, Entity::PathMob(m) if m.kind == MobKind::Pig && m.living.health <= 0.0) {
                pigs_dead.insert(*id);
            }
        }
        if let Some(Entity::Player(p)) = second.and_then(|e| run.server.world.entity_map.get(&e)) {
            if (203..213).contains(&t) && p.living.health < 20.0 {
                p2_hurt = true;
            }
        }
        for (id, e) in run.server.world.entity_map.iter() {
            if matches!(e, Entity::Fireball(f) if f.shooter == Some(run.eid)) {
                deflected.insert(*id);
            }
        }
        if let Some(Entity::Player(p)) = second.and_then(|e| run.server.world.entity_map.get(&e)) {
            p2_hp.insert(t, p.living.health);
        }
        if t == 250 {
            bats_hurt = run.server.world.entity_map.values().filter(|e| matches!(e, Entity::Bat(b) if b.living.health < 6.0)).count();
        }
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        if let Some(eid) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    assert_eq!(projectiles, 17);
    assert!(withered, "the skulls gave the first player the wither effect");
    assert!(windows[0] < 20.0 && windows[1] < 20.0 && windows[2] < 20.0, "the first player was hurt by the skulls: {windows:?}");
    assert!(!pigs_dead.is_empty(), "a pig died");
    let vehicles = run.server.world.entity_map.values().filter(|e| matches!(e, Entity::Boat(b) if !b.base.removed) || matches!(e, Entity::Minecart(m) if !m.base.removed)).count();
    assert_eq!(vehicles, 0, "the fireballs broke the boat and the minecart");
    assert!(bats_hurt >= 2, "the fireball and the skull hurt two bats: {bats_hurt}");
    let bats: Vec<f32> = run.server.world.entity_map.values().filter_map(|e| if let Entity::Bat(b) = e { Some(b.living.health) } else { None }).collect();
    assert!(bats.iter().any(|h| *h < 6.0), "the potions hurt a bat: {bats:?}");
    assert_eq!(deflected.len(), 6, "the first player deflected six fireballs: four punched, one by a snowball, one by an arrow");
    assert_eq!(p2_hp[&208], p2_hp[&217], "the fireball a player punched at the second player with pvp off did nothing");
    assert!(p2_hurt, "the punched fireball hurt the second player before it was killed");
    assert!(min_health2 <= 0.0, "the second player was killed by the last fireball");
    eprintln!("projhit: {total} packets in {ticks} ticks identical ({} pigs died, first player lowest {windows:?})", pigs_dead.len());
}
