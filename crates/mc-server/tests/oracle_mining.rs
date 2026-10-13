//! Differential test (D134 part I): a survival player mines the blocks whose classes override a mining hook (leaves,
//! tall grass, dead bush, tripwire, vine with shears or the bare hand; TNT, snow, ice, note block, doors, trapdoor,
//! stairs, redstone ore, repeaters, comparators, piston head) with the shears, the pickaxe, the shovel or the bare hand,
//! and a second player (joined at 40) watches. The block updates, block events, sounds, drops, stats and every entity's
//! state match the original's (oracle/golden/worldmining.golden, ScenarioMining). The north row of doors (facings 1, 2, 3,
//! an open one, two with the hinge on the other side; their upper halves mined at the end) and the dirt blocks over them
//! (their items fall onto the doors) are part of the same stage.

mod common;
use common::*;

#[test]
fn mining_match_oracle() {
    let mut run = start("worldmining.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 1100);
    let states: Vec<_> = run.records.iter().filter(|r| r.op == "pstate").cloned().collect();
    assert_eq!(states.len(), 1100);
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    #[allow(clippy::needless_range_loop)]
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
        if t == 2 {
            // the stage the probe built (flags 2: no neighbour updates), and the stone in hotbar slot 1
            for r in run.records.iter().filter(|r| r.op == "fill" || r.op == "put").cloned().collect::<Vec<_>>() {
                let w = &mut run.server.world;
                if r.op == "fill" {
                    for x in r.v(0).i()..=r.v(3).i() {
                        for y in r.v(1).i()..=r.v(4).i() {
                            for z in r.v(2).i()..=r.v(5).i() {
                                w.set_block_with_metadata(x, y, z, r.v(6).i(), 0, 2);
                            }
                        }
                    }
                } else {
                    w.set_block_with_metadata(r.v(0).i(), r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), 2);
                }
            }
            let eid = run.eid;
            if let Some(mc_core::entity::Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                p.inventory.items[0] = Some(mc_core::item::ItemStack::new(359, 1, 0));
                p.inventory.items[1] = Some(mc_core::item::ItemStack::new(257, 1, 0));
                p.inventory.items[2] = Some(mc_core::item::ItemStack::new(256, 1, 0));
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &run.server.world, t);
        // the first player's state: position, velocity, fall distance, health, food, saturation, exhaustion (the
        // fatigue of the mined blocks: none for the shears branches and the snow layer)
        let s = &states[k];
        match run.server.world.entity_map.get(&run.eid) {
            Some(mc_core::entity::Entity::Player(p)) => {
                let have: Vec<u64> = vec![
                    p.base.x.to_bits(),
                    p.base.y.to_bits(),
                    p.base.z.to_bits(),
                    p.base.yaw.to_bits() as u64,
                    p.living.pitch.to_bits() as u64,
                    p.base.velocity_x.to_bits(),
                    p.base.velocity_y.to_bits(),
                    p.base.velocity_z.to_bits(),
                    p.base.fall_distance.to_bits() as u64,
                    p.base.on_ground as u64,
                    p.living.health.to_bits() as u64,
                    p.food_level as u64,
                    p.saturation.to_bits() as u64,
                    p.exhaustion.to_bits() as u64,
                ];
                let want: Vec<u64> = vec![
                    s.v(1).d_bits(),
                    s.v(2).d_bits(),
                    s.v(3).d_bits(),
                    s.v(4).f_bits() as u64,
                    s.v(5).f_bits() as u64,
                    s.v(7).d_bits(),
                    s.v(8).d_bits(),
                    s.v(9).d_bits(),
                    s.v(10).f_bits() as u64,
                    s.v(11).z() as u64,
                    s.v(12).f_bits() as u64,
                    s.v(13).i() as u64,
                    s.v(14).f_bits() as u64,
                    s.v(15).f_bits() as u64,
                ];
                let names = ["x", "y", "z", "yaw", "pitch", "vx", "vy", "vz", "fall", "onGround", "health", "food", "saturation", "exhaustion"];
                for i in 0..have.len() {
                    assert_eq!(have[i], want[i], "tick {t}: the player state field {} (f32 / f64 as raw bits)", names[i]);
                }
            }
            _ => panic!("the first player is gone at tick {t}"),
        }
        compare(&mut run, t, &[]);
        if let Some((_, eid)) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    eprintln!("mining: {total} packets in 1100 ticks identical");
}
