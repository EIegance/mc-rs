//! Differential test (D233): water and lava meeting - flowing lava of metadata 0..7 with water beside / above it, lava above
//! water, a lava source beside flowing water - against the original (oracle/golden/worldliquidmix.golden,
//! ScenarioLiquidmix). The probe's block sets (`setb`) are replayed at their ticks.

mod common;
use common::*;
use mc_core::entity::Entity;

#[test]
fn liquidmix_matches_oracle() {
    let mut run = start("worldliquidmix.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 160);
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    let (mut cobble, mut obsidian, mut stone_above) = (0usize, 0usize, 0usize);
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
        if t == 100 {
            let w = &mut run.server.world;
            let b = w.entity_map[&run.eid].base().clone();
            let (bx, by, bz) = (b.x.floor() as i32, b.y.floor() as i32, b.z.floor() as i32 + 5);
            for x in bx - 14..=bx + 12 {
                for z in bz - 2..=bz + 14 {
                    match w.get_block(x, by, z) {
                        4 => cobble += 1,
                        49 => obsidian += 1,
                        _ => {}
                    }
                    if w.get_block(x, by + 1, z) == 1 {
                        stone_above += 1;
                    }
                }
            }
        }
    }
    assert!(cobble > 0 && obsidian > 0, "lava hardened");
    eprintln!("liquidmix: {total} packets in {ticks} ticks identical ({cobble} cobblestone, {obsidian} obsidian at the floor level, {stone_above} stone above at tick 100)");
}
