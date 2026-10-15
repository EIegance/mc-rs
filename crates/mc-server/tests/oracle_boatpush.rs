//! Differential test (D186): two boats on still water, overlapping by 0.6 blocks, pushing each other apart
//! (oracle/golden/worldboatpush.golden, ScenarioBoatpush). `BoatEntity.tick` calls `push` on every other boat in its box
//! grown by 0.2: the velocities in x and z move them apart, and the y term (`addVelocity(..., 0.0, ...)`) is part of
//! the push. The second player joins at 40 (as in every scenario). The packets of both connections and every entity's
//! state match the original's.

mod common;
use common::*;
use mc_core::entity::Entity;

#[test]
fn boatpush_matches_oracle() {
    let mut run = start("worldboatpush.golden");
    run.server.world.spawn_animals = true;
    // the scenario turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 60);
    let mut second: Option<u64> = None;
    let mut total = 0usize;
    let mut first_gap: Option<f64> = None;
    let mut last_gap = 0.0f64;
    for k in 0..ticks {
        let t = k as i32 + 1;
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            second = Some(run.server.net().players[i].eid);
        }
        for r in run.records.iter().filter(|r| matches!(r.op.as_str(), "wfill" | "boatat") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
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
                _ => {
                    let (x, y, z) = (r.v(1).d(), r.v(2).d(), r.v(3).d());
                    let boat = run.server.world.new_boat(x, y, z);
                    assert!(run.server.add_entity_at(boat, t), "the boat is added at tick {t}");
                }
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        // the two boats: their horizontal gap (they start 0.6 apart and must move apart)
        let mut xs: Vec<(u64, f64, f64)> = run
            .server
            .world
            .entity_map
            .values()
            .filter_map(|e| match e {
                Entity::Boat(b) => Some((b.base.id, b.base.x, b.base.z)),
                _ => None,
            })
            .collect();
        xs.sort_by_key(|b| b.0);
        if xs.len() == 2 {
            let gap = (xs[1].1 - xs[0].1).abs().max((xs[1].2 - xs[0].2).abs());
            if first_gap.is_none() {
                first_gap = Some(gap);
            }
            last_gap = gap;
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
    let first_gap = first_gap.expect("two boats in the world");
    assert!(last_gap > first_gap, "the boats pushed each other apart ({first_gap} -> {last_gap})");
    eprintln!("boatpush: {total} packets in {ticks} ticks identical; the boats' gap went from {first_gap} to {last_gap}");
}
