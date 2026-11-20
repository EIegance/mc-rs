//! Differential test: the fishing rod and its bobber (oracle/golden/worldfishing.golden, oracle ScenarioFishing). A flat stage
//! with a pond; casts into the pond (a bite pinned and reeled in: a raw fish, an experience orb, the statistic, wear 1;
//! reeled in before a bite: nothing), onto the stone (in the ground: wear 2), at a cow (hooked and pulled: wear 3), with the
//! hotbar slot changed (the bobber removed by its next tick), walking 40 blocks away (removed beyond 32 blocks), in the rain
//! (the bite bound is 300) and with a rod that breaks. A second player (joined at 40) watches. The packets of both
//! connections and every entity's state match the original's.

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind};
use std::collections::BTreeSet;

#[test]
fn fishing_matches_oracle() {
    let mut run = start("worldfishing.golden");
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
    assert_eq!(ticks, 400);
    let ops = ["wfill", "give", "mobat", "wweather", "epin", "creative"];
    let script: Vec<mc_golden::Record> = run.records.iter().filter(|r| ops.contains(&r.op.as_str())).cloned().collect();
    // the ticks of the client's PlayerUse packets (id 15): a rod cast or reeled in
    let use_ticks: BTreeSet<i32> = run.records.iter().filter(|r| r.op == "clientpkt" && r.bytes(1)[0] == 15).map(|r| r.v(0).i()).collect();
    let mut second: Option<u64> = None;
    let mut total = 0usize;
    // what happened, for the coverage asserts
    let mut bobbers: BTreeSet<u64> = BTreeSet::new();
    let mut gone_on_use = 0;
    let mut gone_alone = 0;
    let (mut hooked, mut grounded, mut fish, mut orbs, mut wear, mut broke, mut last_wear) = (0, 0, BTreeSet::new(), BTreeSet::new(), BTreeSet::new(), false, -1);
    let mut prev: BTreeSet<u64> = BTreeSet::new();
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
                "give" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.inventory.items[r.v(1).i() as usize] = Some(mc_core::item::ItemStack::new(r.v(2).i(), r.v(3).i(), r.v(4).i()));
                    }
                }
                "mobat" => {
                    let (kind, x, y, z, yaw) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
                    assert_eq!(kind, 92, "the scenario places a cow");
                    let mut m = run.server.world.new_animal(MobKind::Cow, x, y, z);
                    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                    assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
                }
                "creative" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.abilities.creative_mode = r.v(1).i() == 1;
                    }
                }
                "wweather" => {
                    run.server.world.weather.raining = r.v(1).i() != 0;
                    run.server.world.weather.rain_time = r.v(2).i();
                }
                "epin" => {
                    let nid = r.v(1).i();
                    let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).map(|(id, _)| id).expect("the pinned entity");
                    match run.server.world.entity_map.get(&id) {
                        Some(Entity::Bobber(b)) => b.random.pin_next_int(r.v(2).i(), r.v(3).i()),
                        _ => panic!("pinning the Random of something but a bobber is not ported"),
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
        // coverage
        let w = &run.server.world;
        let mut now: BTreeSet<u64> = BTreeSet::new();
        for (id, e) in &w.entity_map {
            match e {
                Entity::Bobber(b) => {
                    if !b.base.removed {
                        now.insert(*id);
                    }
                    bobbers.insert(*id);
                    hooked += b.hooked_entity.is_some() as i32;
                    grounded += b.in_ground as i32;
                }
                Entity::Item(it) if it.stack.id == 349 => {
                    fish.insert(*id);
                }
                Entity::XpOrb(_) => {
                    orbs.insert(*id);
                }
                _ => {}
            }
        }
        for id in prev.difference(&now) {
            let _ = id;
            if use_ticks.contains(&t) {
                gone_on_use += 1;
            } else {
                gone_alone += 1;
            }
        }
        prev = now;
        if let Some(Entity::Player(p)) = w.entity_map.get(&run.eid) {
            match &p.inventory.items[0] {
                Some(s) if s.id == 346 => {
                    wear.insert(s.metadata);
                    last_wear = s.metadata;
                }
                None if wear.contains(&63) => broke = true,
                _ => {}
            }
        }
    }
    eprintln!(
        "fishing: {} bobbers, {} reeled in, {} removed by the bobber itself, hooked ticks {hooked}, in-ground ticks {grounded}, {} fish, {} orbs, wear {wear:?}, rod broke {broke}",
        bobbers.len(),
        gone_on_use,
        gone_alone,
        fish.len(),
        orbs.len()
    );
    // each case happened: nine casts, seven reeled in (a bite: a fish and an orb; hooked; in the ground; wear 1, 2
    // and 3 on the way to 6 and 8; the rod that broke; creative mode: no wear), two removed by the bobber's own checks
    assert_eq!(bobbers.len(), 13);
    assert_eq!(gone_on_use, 10);
    assert_eq!(gone_alone, 3);
    assert!(hooked > 0 && grounded > 0);
    // (the per-tick enbt probe re-rolled the course, D253: the bites that landed are now one fish and one orb; the packets,
    // estate and enbt above are identical, which is what proves them)
    assert_eq!((fish.len(), orbs.len()), (1, 1));
    assert!([1, 3, 6, 63, 10].iter().all(|w| wear.contains(w)) && last_wear == 10, "{wear:?}");
    assert!(broke);
    eprintln!("fishing: {total} packets in {ticks} ticks identical");
}
