//! Differential test (D125): beds - placing one with the item, right-clicking it by day ("tile.bed.noSleep"), sleeping
//! (the teleport, the sleep packets, the client's echo), an occupied bed, a bed removed under a sleeper, the leave-bed
//! packet, the night skipped when both players have slept 100 ticks, the spawn point
//! (oracle/golden/worldbeds.golden, ScenarioBeds).

mod common;
use common::*;
use mc_core::entity::Entity;

#[test]
fn beds_matches_oracle() {
    let mut run = start("worldbeds.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 270);
    let states: Vec<_> = run.records.iter().filter(|r| r.op == "pstate").cloned().collect();
    assert_eq!(states.len(), 270);
    // the identity hashes of the attribute instances, by the tick they were made at (a respawned player keeps its network
    // id and gets new instances): (tick, network id, max health, movement speed)
    let mut attr: Vec<(i32, i32, i32, i32)> = Vec::new();
    let mut seen = 0;
    for r in &run.records {
        if r.op == "tickstate" {
            seen += 1;
        } else if r.op == "attrhash" {
            attr.push((seen + 1, r.v(0).i(), r.v(1).i(), r.v(2).i()));
        }
    }
    for &(tick, nid, h, sp) in attr.iter().filter(|a| a.0 <= 1) {
        let _ = tick;
        run.server.net().attr_hashes.insert(nid, (h, sp));
    }
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    #[allow(clippy::needless_range_loop)]
    for k in 0..ticks {
        let t = k as i32 + 1;
        for r in run.records.iter().filter(|r| r.op == "settime" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            run.server.world.day_time = r.v(1).l();
        }
        for &(_, nid, h, sp) in attr.iter().filter(|a| a.0 == t && t > 1) {
            run.server.net().attr_hashes.insert(nid, (h, sp));
        }
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            let eid = run.server.net().players[i].eid;
            for r in run.records.iter().filter(|r| r.op == "clientpkt2").cloned().collect::<Vec<_>>() {
                run.server.queue_incoming(i, r.v(0).i(), r.bytes(1).to_vec());
            }
            second = Some((i, eid));
        }
        if t == 2 {
            // the beds in the first slot, as the probe gives them
            let eid = run.eid;
            if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                p.inventory.items[0] = Some(mc_core::item::ItemStack::new(355, 3, 0));
            }
        }
        // the probe's blocks, set before the tick they are recorded at
        for r in run.records.iter().filter(|r| r.op == "bset" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (x, y, z, id, meta, flags) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i());
            run.server.world_edit_at(t, |w| {
                w.set_block_with_metadata(x, y, z, id, meta, flags);
            });
        }
        // the first player takes the void damage between ticks (its entity is the current one: a respawn replaces it)
        for r in run.records.iter().filter(|r| r.op == "damaged" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let idx = run.server.net().players.iter().position(|p| p.name == "probe").expect("the first player");
            let took = run.server.damage_player_at(idx, t, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0);
            assert_eq!(took, r.v(1).z(), "the damage is taken");
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        // the first player's state: position, velocity, fall distance, health, food, saturation, exhaustion
        let s = &states[k];
        #[allow(clippy::single_match)]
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
            _ => {}
        }
        compare(&mut run, t, &[]);
        if let Some((_, eid)) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    eprintln!("beds: {total} packets in {ticks} ticks identical");
}
