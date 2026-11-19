//! Differential test (B2, mutation campaign): the fireball and ghast paths the earlier scenarios never reached
//! (oracle/golden/worldfireball2.golden, ScenarioFireball2): ghasts floating in water and in lava, fireballs flying through rows of
//! lava and water (the splash, the fire a fireball catches in lava and loses in water), small fireballs into the wall in every
//! direction (the fire on the face that was hit), the sprinting player
//! punching a large fireball (knockback, slowed, the sprint ends) and a small one (refused). The packets and every entity's state
//! match the original's.

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind};

#[test]
fn fireball2_matches_oracle() {
    let mut run = start("worldfireball2.golden");
    run.server.world.spawn_animals = true;
    run.server.world.do_mob_spawning = false;
    let seed = run.records.iter().find(|r| r.op == "itemrandom").expect("the pinned seed").v(0).l();
    run.server.world.item_random = Some(mc_jvm::JavaRandom::new(seed));
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 270);
    let ops = ["rule", "hdiff", "wfill", "cmob", "cproj", "oent", "mkill", "health"];
    let script: Vec<mc_golden::Record> = run.records.iter().filter(|r| ops.contains(&r.op.as_str())).cloned().collect();
    let find = |run: &Run, nid: i32| *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).map(|(id, _)| id).expect("the entity");
    let mut total = 0usize;
    let mut projectiles = 0;
    let mut ghast_fireballs = 0;
    let mut fires = 0;
    let (mut ghast_water, mut ghast_lava) = (0, 0);
    let mut pigs_dead = std::collections::HashSet::new();
    let mut deflected = std::collections::HashSet::new();
    for k in 0..ticks {
        let t = k as i32 + 1;
        for r in script.iter().filter(|r| r.v(0).i() == t) {
            let eid = run.eid;
            match r.op.as_str() {
                "hdiff" => run.server.world.difficulty = r.v(1).i(),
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
                "mkill" => {
                    let id = find(&run, r.v(1).i());
                    run.server.world.entity_map.get_mut(&id).expect("the mob").base_mut().removed = true;
                }
                "health" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.living.health = r.v(1).f();
                    }
                }
                other => unreachable!("{other}"),
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        let ghasts: Vec<(bool, i32, i32, i32, f64, f64, f64)> = run
            .server
            .world
            .entity_map
            .values()
            .filter_map(|e| match e {
                Entity::PathMob(m) if m.kind == MobKind::Ghast && !m.base.removed => {
                    Some((m.living.in_water, m.base.x.floor() as i32, m.base.y.floor() as i32, m.base.z.floor() as i32, m.base.velocity_x, m.base.velocity_y, m.base.velocity_z))
                }
                _ => None,
            })
            .collect();
        for g in &ghasts {
            if g.0 {
                ghast_water += 1;
            }
            if [10, 11].contains(&run.server.world.get_block(g.1, g.2, g.3)) || [10, 11].contains(&run.server.world.get_block(g.1, g.2 + 1, g.3)) {
                ghast_lava += 1;
            }
        }
        for (id, e) in run.server.world.entity_map.iter() {
            if matches!(e, Entity::PathMob(m) if m.kind == MobKind::Pig && m.living.health <= 0.0) {
                pigs_dead.insert(*id);
            }
            if matches!(e, Entity::Fireball(f) if f.shooter == Some(run.eid)) {
                deflected.insert(*id);
            }
            if matches!(e, Entity::Fireball(f) if !f.small && f.shooter.is_some() && f.shooter != Some(run.eid)) {
                ghast_fireballs += 1;
            }
        }
        if t == 249 {
            let (px, py, pz) = match run.server.world.entity_map.get(&run.eid) {
                Some(Entity::Player(p)) => (p.base.x.floor() as i32, p.base.y.floor() as i32, p.base.z.floor() as i32),
                _ => unreachable!(),
            };
            for x in px - 14..=px + 14 {
                for y in py - 2..=py + 12 {
                    for z in pz - 14..=pz + 14 {
                        if run.server.world.get_block(x, y, z) == 51 {
                            fires += 1;
                        }
                    }
                }
            }
        }
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        total += want_for(&run.records, t).len();
    }
    assert_eq!(projectiles, 14);
    eprintln!("fireball2: ghast ticks in water {ghast_water}, in lava {ghast_lava}");
    assert!(ghast_water >= 10, "the ghast floated in the water: {ghast_water}");
    assert!(ghast_lava > 20, "the ghast floated in the lava: {ghast_lava}");
    eprintln!("fireball2: ghast fireballs seen {ghast_fireballs}, fires left {fires}, pigs dead {}, deflected {}", pigs_dead.len(), deflected.len());
    eprintln!("fireball2: {total} packets in {ticks} ticks identical");
}
