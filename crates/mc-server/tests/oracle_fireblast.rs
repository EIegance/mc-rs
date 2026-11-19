//! Differential test: a ghast's fireball inside a blast with a living source (oracle/golden/worldfireblast.golden, ScenarioFireblast).
//! `ProjectileEntity.takeDamage(explosion source)`: a creeper's blast, a TNT lit by the player and one lit by a skeleton turn the fireball
//! along the source's look vector (the acceleration a tenth of it) and make it the source's; an unlit TNT only marks it damaged. The
//! deflected fireballs hit a pig and a zombie with their new shooter. The packets and every entity's state match the original's.

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind, PrimedTntEntity};

fn make(run: &mut Run, kind: i32, x: f64, y: f64, z: f64, yaw: f32) -> Entity {
    let w = &mut run.server.world;
    let mut m = match kind {
        54 => w.new_animal(MobKind::Zombie, x, y, z),
        92 => w.new_animal(MobKind::Cow, x, y, z),
        90 => w.new_animal(MobKind::Pig, x, y, z),
        91 => w.new_animal(MobKind::Sheep, x, y, z),
        51 => w.new_animal(MobKind::Skeleton, x, y, z),
        50 => w.new_animal(MobKind::Creeper, x, y, z),
        other => panic!("mob {other}"),
    };
    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
    Entity::PathMob(Box::new(m))
}

#[test]
fn fireblast_matches_oracle() {
    let mut run = start("worldfireblast.golden");
    run.server.world.spawn_animals = true;
    run.server.world.do_mob_spawning = false;
    let seed = run.records.iter().find(|r| r.op == "itemrandom").expect("the pinned seed").v(0).l();
    run.server.world.item_random = Some(mc_jvm::JavaRandom::new(seed));
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 100);
    // the mobs the probe made, in order (the ordinal a `ctnt` / `cexplode` line names)
    let mut ids: Vec<u64> = Vec::new();
    let mut total = 0usize;
    let mut fireballs = 0;
    let mut deflected = std::collections::HashSet::new();
    for k in 0..ticks {
        let t = k as i32 + 1;
        if t == 1 {
            run.server.world.day_time = 15000;
        }
        for r in run.records.iter().filter(|r| matches!(r.op.as_str(), "wfill" | "cmob" | "ctnt" | "cexplode" | "cproj") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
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
                    let (x, y, z) = (r.v(2).d(), r.v(3).d(), r.v(4).d());
                    let e = make(&mut run, r.v(1).i(), x, y, z, r.v(5).i() as f32);
                    assert!(run.server.add_entity_at(e, t));
                    let id = run
                        .server
                        .world
                        .entity_map
                        .iter()
                        .find(|(_, e)| matches!(e, Entity::PathMob(m) if (m.base.x, m.base.y, m.base.z) == (x, y, z)))
                        .map(|(id, _)| *id)
                        .expect("the mob just added");
                    ids.push(id);
                }
                "ctnt" => {
                    let mut tnt = PrimedTntEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d());
                    tnt.fuse = 20;
                    tnt.igniter = match r.v(4).i() {
                        0 => None,
                        1 => Some(run.eid),
                        _ => Some(ids[r.v(5).i() as usize]),
                    };
                    assert!(run.server.add_entity_at(Entity::PrimedTnt(tnt), t));
                }
                "cproj" => {
                    let mut f = run.server.world.probe_projectile(r.v(1).i(), None, r.v(3).d(), r.v(4).d(), r.v(5).d(), r.v(6).d(), r.v(7).d(), r.v(8).d());
                    f.base.velocity_x = r.v(9).d();
                    assert!(run.server.add_entity_at(Entity::Fireball(f), t));
                    fireballs += 1;
                }
                _ => {
                    let source = ids[r.v(1).i() as usize];
                    let (x, y, z) = (r.v(2).d(), r.v(3).d(), r.v(4).d());
                    run.server.world_edit_at(t, |w| w.explode(Some(source), x, y, z, 3.0));
                }
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        total += want_for(&run.records, t).len();
        for (id, e) in run.server.world.entity_map.iter() {
            if matches!(e, Entity::Fireball(f) if f.shooter.is_some()) {
                deflected.insert(*id);
            }
        }
    }
    assert_eq!(fireballs, 4);
    assert_eq!(deflected.len(), 3, "the creeper's, the player's and the skeleton's blasts take the fireballs over");
    eprintln!("fireblast: {total} packets in {ticks} ticks identical");
}
