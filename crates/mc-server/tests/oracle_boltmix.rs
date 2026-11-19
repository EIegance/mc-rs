//! Differential test (D203): lightning bolts the probe makes on the entities that have only `Entity.struckByLightning`
//! (`takeFireDamage(5)`, `onFireTimer++`) - a boat and a minecart and a chest minecart (destroyed at once: 5 * 10 is past 40), an arrow
//! in flight and one stuck in the floor, a snowball, an item, a zombie and a bat with fire resistance (the fire damage is refused), a
//! painting and an item frame (`DecorationEntity.takeDamage`: removed, the items drop), a primed TNT - and a bolt in a lava pool. The
//! packets of both connections (a second player joins at 40) and every entity's state match the original's
//! (oracle/golden/worldboltmix.golden, ScenarioBoltmix).

mod common;
use common::*;
use mc_core::entity::{ArrowEntity, Entity, MobKind, PrimedTntEntity, ThrownEntity, ThrownKind};

#[test]
fn boltmix_matches_oracle() {
    let mut run = start("worldboltmix.golden");
    run.server.world.spawn_animals = false;
    // the probe turns the gamerule doMobSpawning off before the first tick and pins Item.random
    run.server.world.do_mob_spawning = false;
    let seed = run.records.iter().find(|r| r.op == "itemrandom").expect("the pinned seed").v(0).l();
    run.server.world.item_random = Some(mc_jvm::JavaRandom::new(seed));
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 260);
    let ops = ["hdiff", "wfill", "wtime", "wbolt", "bmboat", "bmcart", "bmarrow", "bmthrow", "bmmob", "citem", "ctnt", "give", "health"];
    let script: Vec<mc_golden::Record> = run.records.iter().filter(|r| ops.contains(&r.op.as_str())).cloned().collect();
    let mut second: Option<u64> = None;
    let mut total = 0usize;
    let mut bolts = 0;
    for k in 0..ticks {
        let t = k as i32 + 1;
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            second = Some(run.server.net().players[i].eid);
            for r in run.records.iter().filter(|r| r.op == "clientpkt2").cloned().collect::<Vec<_>>() {
                run.server.queue_incoming(i, r.v(0).i(), r.bytes(1).to_vec());
            }
        }
        // what the probe does between ticks, in the order it recorded it
        for r in script.iter().filter(|r| r.v(0).i() == t) {
            let eid = run.eid;
            match r.op.as_str() {
                "hdiff" => run.server.world.difficulty = r.v(1).i(),
                "wtime" => run.server.world.day_time = r.v(1).l(),
                "wfill" => {
                    let (x0, y0, z0, x1, y1, z1, id, meta, flags) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i(), r.v(7).i(), r.v(8).i(), r.v(9).i());
                    for x in x0..=x1 {
                        for y in y0..=y1 {
                            for z in z0..=z1 {
                                set_block_at(&mut run, t, x, y, z, id, meta, flags);
                            }
                        }
                    }
                }
                "wbolt" => {
                    let (x, y, z) = (r.v(1).d(), r.v(2).d(), r.v(3).d());
                    run.server.world_edit_at(t, |w| w.add_lightning_bolt(x, y, z));
                    bolts += 1;
                }
                "bmboat" => {
                    let e = run.server.world.new_boat(r.v(1).d(), r.v(2).d(), r.v(3).d());
                    assert!(run.server.add_entity_at(e, t));
                }
                "bmcart" => {
                    let e = run.server.world.new_minecart(r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d());
                    assert!(run.server.add_entity_at(e, t));
                }
                "bmarrow" => {
                    let mut a = ArrowEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d(), run.server.world.entity_randoms);
                    a.dispense(r.v(4).d(), r.v(5).d(), r.v(6).d(), r.v(7).f(), r.v(8).f());
                    assert!(run.server.add_entity_at(Entity::Arrow(a), t));
                }
                "bmthrow" => {
                    let mut s = ThrownEntity::new(ThrownKind::Snowball, r.v(1).d(), r.v(2).d(), r.v(3).d(), run.server.world.entity_randoms);
                    s.dispense(r.v(4).d(), r.v(5).d(), r.v(6).d(), r.v(7).f(), r.v(8).f());
                    assert!(run.server.add_entity_at(Entity::Thrown(s), t));
                }
                "bmmob" => {
                    let (kind, x, y, z, yaw) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
                    let (effect, dur, amp) = (r.v(6).i(), r.v(7).i(), r.v(8).i());
                    let w = &mut run.server.world;
                    let e = match kind {
                        54 => {
                            let mut m = w.new_animal(MobKind::Zombie, x, y, z);
                            mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                            if effect >= 0 {
                                w.mob_add_effect(&mut m.living, mc_core::entity::EffectInstance::new(effect, dur, amp));
                            }
                            Entity::PathMob(Box::new(m))
                        }
                        65 => {
                            let mut b = w.new_bat(x, y, z);
                            mc_core::world::World::set_position_and_angles(&mut b.base, &mut b.living, x, y, z, yaw, 0.0);
                            if effect >= 0 {
                                w.mob_add_effect(&mut b.living, mc_core::entity::EffectInstance::new(effect, dur, amp));
                            }
                            Entity::Bat(b)
                        }
                        other => panic!("placed entity {other} is not known"),
                    };
                    assert!(run.server.add_entity_at(e, t));
                }
                "citem" => {
                    let it = mc_core::entity::ItemEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d(), mc_core::item::ItemStack::new(r.v(4).i(), r.v(5).i(), r.v(6).i()));
                    assert!(run.server.add_entity_at(Entity::Item(it), t));
                }
                "ctnt" => {
                    let mut tnt = PrimedTntEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d());
                    tnt.fuse = r.v(4).i();
                    assert!(run.server.add_entity_at(Entity::PrimedTnt(tnt), t));
                }
                "give" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.inventory.items[r.v(1).i() as usize] = Some(mc_core::item::ItemStack::new(r.v(2).i(), r.v(3).i(), r.v(4).i()));
                    }
                }
                "health" => {
                    let mut changed = None;
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        if p.living.health.to_bits() != r.v(1).f_bits() {
                            changed = Some(p.base.network_id);
                        }
                        p.living.health = r.v(1).f();
                    }
                    // (the probe's setHealth wrote the data watcher: dirty, even when the tick puts the old value back)
                    if let Some(nid) = changed {
                        run.server.net().probe_mark_synced_dirty(nid, 6);
                    }
                }
                other => unreachable!("{other}"),
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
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
    assert!(bolts >= 12, "{bolts} bolts");
    eprintln!("boltmix: {total} packets in {ticks} ticks identical, {bolts} bolts");
}
