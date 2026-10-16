//! Differential test (P23): the sounds the server sends for a player's actions: a lever and two buttons clicked (their
//! `random.click` at 0.6 / 0.5), a stone item dropped into a lava pool (its `random.fizz` every 25 ticks or when it moves), an
//! experience orb picked up (`random.orb`, its own pitch), and fire punched out from the stone beside it (world event 1004).
//! The packets of both connections (a second player joins at 40) and every entity's state match the original's
//! (oracle/golden/worldsounds.golden, ScenarioSounds).

mod common;
use common::*;
use mc_core::entity::{Entity, ItemEntity, XpOrbEntity};
use mc_core::item::ItemStack;

#[test]
fn sounds_match_oracle() {
    let mut run = start("worldsounds.golden");
    run.server.world.spawn_animals = false;
    run.server.world.do_mob_spawning = false;
    let seed = run.records.iter().find(|r| r.op == "itemrandom").expect("the pinned seed").v(0).l();
    run.server.world.item_random = Some(mc_jvm::JavaRandom::new(seed));
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 120);
    let ops = ["wfill", "titem", "xporb"];
    let script: Vec<mc_golden::Record> = run.records.iter().filter(|r| ops.contains(&r.op.as_str())).cloned().collect();
    let mut second: Option<u64> = None;
    let mut total = 0usize;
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
                "titem" => {
                    let it = ItemEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d(), ItemStack::new(r.v(4).i(), r.v(5).i(), r.v(6).i()));
                    assert!(run.server.add_entity_at(Entity::Item(it), t));
                }
                "xporb" => {
                    let seed = run.server.world.entity_randoms;
                    let o = XpOrbEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).i(), seed);
                    assert!(run.server.add_entity_at(Entity::XpOrb(o), t));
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
    eprintln!("sounds: {total} packets in {ticks} ticks identical");
}
