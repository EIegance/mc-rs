//! Differential test (D181): snowballs thrown at a boat on a stone floor (oracle/golden/worldsnowboat.golden,
//! ScenarioSnowboat). A snowball that meets the boat calls `BoatEntity.takeDamage(thrown, 0)`: the boat swings and its
//! damage timer is set, and it is still there afterwards. The second player joins at 40 (as in every scenario). The
//! throw sound's pitch (the static Item.random) is pinned. The packets of both connections and every entity's state
//! match the original's.

mod common;
use common::*;
use mc_core::entity::Entity;

#[test]
fn snowboat_matches_oracle() {
    let mut run = start("worldsnowboat.golden");
    run.server.world.spawn_animals = true;
    // the scenario turns the gamerule doMobSpawning off before the first tick and pins Item.random
    run.server.world.do_mob_spawning = false;
    let seed = run.records.iter().find(|r| r.op == "itemrandom").expect("the pinned seed").v(0).l();
    run.server.world.item_random = Some(mc_jvm::JavaRandom::new(seed));
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 40);
    let mut second: Option<u64> = None;
    let mut total = 0usize;
    let mut hits = 0usize;
    for k in 0..ticks {
        let t = k as i32 + 1;
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            second = Some(run.server.net().players[i].eid);
        }
        for r in run.records.iter().filter(|r| matches!(r.op.as_str(), "wfill" | "give" | "boatat") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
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
                "give" => {
                    let eid = run.eid;
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.inventory.items[r.v(1).i() as usize] = Some(mc_core::item::ItemStack::new(r.v(2).i(), r.v(3).i(), 0));
                    }
                }
                _ => {
                    let (x, y, z) = (r.v(1).d(), r.v(2).d(), r.v(3).d());
                    let boat = run.server.world.new_boat(x, y, z);
                    assert!(run.server.add_entity_at(boat, t), "the boat is added at tick {t}");
                }
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        // the boat: a swing (its damage timer set) and no damage
        if (6..=25).contains(&t) {
            if let Some(Entity::Boat(b)) = run.server.world.entity_map.values().find(|e| matches!(e, Entity::Boat(_))) {
                assert_eq!(b.damage, 0.0, "tick {t}: a snowball adds no damage to a boat");
                if b.damaged_timer > 0 {
                    hits += 1;
                }
            }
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
    assert!(hits > 0, "a snowball hit the boat");
    eprintln!("snowboat: {total} packets in {ticks} ticks identical; the boat was swung {hits} ticks");
}
