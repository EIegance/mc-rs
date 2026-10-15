//! Differential test (D156): zombie pigmen made by nether portals. A whole section of portal blocks (set without neighbour
//! updates) over a stone floor: every random tick of a portal block draws `nextInt(2000)`, and a draw below the difficulty makes a
//! pigman below it (`SpawnEggItem.spawnEntity`: constructed, placed with a random yaw, initialized, added, its ambient
//! sound, the portal cooldown). Every packet and every entity's state match the original's
//! (oracle/golden/worldportalpig.golden, ScenarioPortalpig).

mod common;
use common::*;
use mc_core::entity::Entity;

#[test]
fn portalpig_matches_oracle() {
    let mut run = start("worldportalpig.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 240);
    let second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    for k in 0..ticks {
        let t = k as i32 + 1;
        for r in run.records.iter().filter(|r| r.op == "fill" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            for x in r.v(1).i()..=r.v(4).i() {
                for y in r.v(2).i()..=r.v(5).i() {
                    for z in r.v(3).i()..=r.v(6).i() {
                        set_block_at(&mut run, t, x, y, z, r.v(7).i(), 0, 2);
                    }
                }
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        if let Some((_, eid)) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    let pigmen = run.server.world.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.kind == mc_core::entity::MobKind::ZombiePigman)).count();
    assert!(pigmen > 0, "the portals made pigmen");
    eprintln!("portalpig: {total} packets in {ticks} ticks identical ({pigmen} pigmen at the end)");
}
