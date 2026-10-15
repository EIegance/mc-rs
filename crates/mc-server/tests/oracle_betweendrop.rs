//! Differential test (D151): a block set between ticks that drops an item (a skull without the bit-8 flag removed to air or
//! stone, and not the bit-8 skull) sends the item's SpawnObject / metadata at that tick with the velocity vanilla gave it,
//! as the same drop inside a tick does (a torch mined by the bare hand). A second player watches from 40
//! (oracle/golden/worldbetweendrop.golden, ScenarioBetweendrop).

#[allow(dead_code)]
mod common;
use common::*;
use mc_core::entity::Entity;

#[test]
fn betweendrop_matches_oracle() {
    let mut run = start("worldbetweendrop.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off at its first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 60);
    let states: Vec<_> = run.records.iter().filter(|r| r.op == "pstate").cloned().collect();
    assert_eq!(states.len(), 60);
    let mut second: Option<(usize, u64)> = None;
    let mut sets = 0;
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
        // the probe's block sets of this iteration (flags 2), in order, before the tick
        for r in run.records.iter().filter(|r| r.op == "put" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (x, y, z, id, meta) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i());
            set_block_at(&mut run, t, x, y, z, id, meta, 2);
            sets += 1;
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        // the first player's state: position, velocity, fall distance, health, food, saturation, exhaustion
        let s = &states[k];
        match run.server.world.entity_map.get(&run.eid) {
            Some(Entity::Player(p)) => {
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
    }
    assert_eq!(sets, run.records.iter().filter(|r| r.op == "put").count(), "every block set of the probe was applied");
    eprintln!("betweendrop: {sets} block sets in {ticks} ticks identical");
}
