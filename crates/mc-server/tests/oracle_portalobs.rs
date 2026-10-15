//! Differential test (D233): nether portals lit next to unrelated obsidian (oracle/golden/worldportalobs.golden,
//! ScenarioPortalobs): obsidian on both axes of the fire cell means no portal (vanilla). Block sets (`setb`) and held stack
//! (`held`) are replayed at their ticks.

mod common;
use common::*;
use mc_core::entity::Entity;

#[test]
fn portalobs_matches_oracle() {
    let mut run = start("worldportalobs.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    let seed = run.records.iter().find(|r| r.op == "itemrandom").expect("the pinned seed").v(0).l();
    run.server.world.item_random = Some(mc_jvm::JavaRandom::new(seed));
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 100);
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    let mut portal_blocks = 0usize;
    let mut at30 = 0usize;
    for k in 0..ticks {
        let t = k as i32 + 1;
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            let eid = run.server.net().players[i].eid;
            for r in run.records.iter().filter(|r| r.op == "clientpkt2").cloned().collect::<Vec<_>>() {
                run.server.queue_incoming(i, r.v(0).i(), r.bytes(1).to_vec());
            }
            second = Some((i, eid));
        }
        for r in run.records.iter().filter(|r| r.op == "setb" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            set_block_at(&mut run, t, r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i());
        }
        let eid = run.eid;
        for r in run.records.iter().filter(|r| r.op == "held" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                p.inventory.items[0] = Some(mc_core::item::ItemStack::new(r.v(1).i(), r.v(2).i(), r.v(3).i()));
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
        if t == 30 || t == 60 || t == 100 {
            let w = &mut run.server.world;
            let b = w.entity_map[&run.eid].base().clone();
            let (bx, by, bz) = (b.x.floor() as i32, b.y.floor() as i32, b.z.floor() as i32 + 5);
            for x in bx - 12..=bx + 12 {
                for y in by - 1..=by + 4 {
                    for z in bz - 4..=bz + 4 {
                        if w.get_block(x, y, z) == 90 {
                            portal_blocks += 1;
                            if t == 30 {
                                at30 += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(portal_blocks > 0, "portals were made");
    // frames 1 and 2 light at once (6 portal blocks each); frame 0 (obsidian on both axes) and 3 stay plain fire until 0 is cleared
    assert_eq!(at30, 12, "vanilla lights two of the four frames");
    eprintln!("portalobs: {total} packets in {ticks} ticks identical ({portal_blocks} portal blocks seen at ticks 20 and 100)");
}
