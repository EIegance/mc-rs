//! Differential test: the fishing bobber, part 2 (oracle/golden/worldfishing2.golden, oracle ScenarioFishing2). In the rain a
//! cast into a pond of lava (the bobber burns, the rain puts it out every tick: the fizz sound), reeled in; a cast onto the
//! stone that stays "in the ground" for 1200 ticks and removes itself (a cast after that casts again: the thrower's field was
//! cleared); the player dies with a bobber out and the bobber is removed by its next tick. The packets of both connections and
//! every entity's state match the original's.

mod common;
use common::*;
use mc_core::entity::Entity;
use std::collections::BTreeSet;

#[test]
fn fishing2_matches_oracle() {
    let mut run = start("worldfishing2.golden");
    run.server.world.spawn_animals = false;
    run.server.world.do_mob_spawning = false;
    let seed = run.records.iter().find(|r| r.op == "itemrandom").expect("the pinned seed").v(0).l();
    run.server.world.item_random = Some(mc_jvm::JavaRandom::new(seed));
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 1300);
    let ops = ["wfill", "give", "wweather", "damaged"];
    let script: Vec<mc_golden::Record> = run.records.iter().filter(|r| ops.contains(&r.op.as_str())).cloned().collect();
    let use_ticks: BTreeSet<i32> = run.records.iter().filter(|r| r.op == "clientpkt" && r.bytes(1)[0] == 15).map(|r| r.v(0).i()).collect();
    let mut second: Option<u64> = None;
    let mut total = 0usize;
    let mut prev: BTreeSet<u64> = BTreeSet::new();
    let mut bobbers: BTreeSet<u64> = BTreeSet::new();
    // (the tick a bobber left, whether the player used the rod that tick)
    let mut left: Vec<(i32, bool)> = Vec::new();
    let (mut burning, mut in_ground) = (0, 0);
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
                "wweather" => {
                    run.server.world.weather.raining = r.v(1).i() != 0;
                    run.server.world.weather.rain_time = r.v(2).i();
                }
                "damaged" => {
                    // the player takes the void damage between ticks
                    let idx = run.server.net().players.iter().position(|p| p.name == "probe").expect("the first player");
                    let took = run.server.damage_player_at(idx, t, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0);
                    assert_eq!(took, r.v(1).z(), "the damage is taken");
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
        let mut now: BTreeSet<u64> = BTreeSet::new();
        for (id, e) in &run.server.world.entity_map {
            if let Entity::Bobber(b) = e {
                bobbers.insert(*id);
                if !b.base.removed {
                    now.insert(*id);
                }
                burning += (b.base.on_fire_timer > 0) as i32;
                in_ground += b.in_ground as i32;
            }
        }
        for _ in prev.difference(&now) {
            left.push((t, use_ticks.contains(&t)));
        }
        prev = now;
    }
    eprintln!("fishing2: {} bobbers, left {left:?}, burning ticks {burning}, in-ground ticks {in_ground}", bobbers.len());
    // three casts: reeled in at 60, removed by itself after 1200 ticks in the ground (not by a use), removed the tick the player died
    assert_eq!(bobbers.len(), 3);
    assert_eq!(left.len(), 3);
    assert_eq!(left[0], (60, true));
    assert!(!left[1].1 && (1250..1290).contains(&left[1].0), "{left:?}");
    assert_eq!(left[2], (1290, false));
    assert!(in_ground > 1200);
    eprintln!("fishing2: {total} packets in {ticks} ticks identical");
}
