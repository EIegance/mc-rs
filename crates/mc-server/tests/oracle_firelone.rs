//! Differential test (Q24): fireballs with no shooter (a large one a chunk reload left without its shooter, a dispenser's fire
//! charge): `DamageSource.fireball(fireball, null)` is `ProjectileDamageSource("onFire", fireball, fireball)`, so the fireball is
//! its own attacker. They hit a player (the damage, the knockback away from the fireball, no revenge, the fire of a small one), a
//! pig, and each other (`ProjectileEntity.takeDamage` with a fireball as the attacker), and kill the player (the death message
//! names the fireball): oracle/golden/worldfirelone.golden, ScenarioFirelone. The packets and every entity's state match the original's.

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind};

#[test]
fn firelone_matches_oracle() {
    let mut run = start("worldfirelone.golden");
    run.server.world.spawn_animals = true;
    run.server.world.do_mob_spawning = false;
    let seed = run.records.iter().find(|r| r.op == "itemrandom").expect("the pinned seed").v(0).l();
    run.server.world.item_random = Some(mc_jvm::JavaRandom::new(seed));
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 240);
    let ops = ["rule", "hdiff", "wfill", "dfill", "dmeta", "ditem", "cmob", "cfire2", "health"];
    let script: Vec<mc_golden::Record> = run.records.iter().filter(|r| ops.contains(&r.op.as_str())).cloned().collect();
    let mut total = 0usize;
    let mut fireballs = 0;
    let mut min_health = 20.0f32;
    for k in 0..ticks {
        let t = k as i32 + 1;
        for r in script.iter().filter(|r| r.v(0).i() == t) {
            let eid = run.eid;
            match r.op.as_str() {
                "hdiff" => run.server.world.difficulty = r.v(1).i(),
                "rule" => run.server.world.mob_griefing = false,
                "wfill" | "dfill" => {
                    let (x0, y0, z0, x1, y1, z1, id) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i(), r.v(7).i());
                    let (meta, flags) = if r.op == "dfill" { (r.v(8).i(), r.v(9).i()) } else { (0, 2) };
                    run.server.world_edit_at(t, |w| {
                        for x in x0..=x1 {
                            for y in y0..=y1 {
                                for z in z0..=z1 {
                                    w.set_block_with_metadata(x, y, z, id, meta, flags);
                                }
                            }
                        }
                    });
                }
                "dmeta" => {
                    let (x, y, z, m, f) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i());
                    run.server.world_edit_at(t, |w| {
                        w.set_block_metadata(x, y, z, m, f);
                    });
                }
                "ditem" => {
                    let (x, y, z, slot) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i());
                    let c = mc_core::nbt::read(r.bytes(5)).expect("a compound").compound;
                    let st = mc_core::chunk::read_item_stack_pub(&c).expect("a stack").expect("a registered item");
                    run.server.world_edit_at(t, |w| w.dispenser_set_item(x, y, z, slot, st));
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
                "cfire2" => {
                    // a large fireball: `ProjectileEntity(world, x, y, z, ax, ay, az)` by hand; a small one: the constructor
                    let f = run.server.world.probe_projectile(r.v(1).i(), None, r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).d(), r.v(6).d(), r.v(7).d());
                    assert!(run.server.add_entity_at(Entity::Fireball(f), t));
                    fireballs += 1;
                }
                "health" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.living.health = r.v(1).f();
                    }
                }
                other => unreachable!("{other}"),
            }
        }
        // the dispenser's own Random, pinned at the stage (`circpin i:x i:y i:z l:seed`, no tick)
        if t == 6 {
            for r in run.records.iter().filter(|r| r.op == "circpin") {
                run.server.world.pin_dispenser_random(r.v(0).i(), r.v(1).i(), r.v(2).i(), r.v(3).l());
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        if let Some(Entity::Player(p)) = run.server.world.entity_map.get(&run.eid) {
            min_health = min_health.min(p.living.health);
        }
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        total += want_for(&run.records, t).len();
    }
    assert_eq!(fireballs, 6);
    assert!(min_health <= 0.0, "the player was killed by the last fireball");
    eprintln!("firelone: {total} packets in {ticks} ticks identical");
}
