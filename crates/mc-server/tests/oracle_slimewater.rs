//! Differential test (D234, play-test 2 "slime cannot swim"): six slimes, four on the bottom of a walled pool of still water two
//! deep and two on the floor beside it (oracle/golden/worldslimewater.golden, ScenarioSlimewater). A slime's `aiTick` sets
//! `jumping` only while it stands on the ground, and the water's lift (`motionY += 0.04`) applies only while `jumping`: the
//! slimes in the pool hop on its bottom and never swim up. Both connections and every entity's state match the original's.

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind};

#[test]
fn slimewater_matches_oracle() {
    let mut run = start("worldslimewater.golden");
    run.server.world.spawn_animals = true;
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 200);
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    // the pool slimes (the first four): the highest they get above the pool floor, and the ticks they spent in the water
    let mut pool: Vec<u64> = Vec::new();
    let mut floor_y = f64::MAX;
    let (mut highest, mut wet_ticks, mut hops) = (0.0f64, 0usize, 0usize);
    let mut last_vy: Vec<f64> = Vec::new();
    for k in 0..ticks {
        let t = k as i32 + 1;
        for r in run.records.iter().filter(|r| r.op == "mobat" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            assert_eq!(r.v(1).i(), 55);
            let (x, y, z, yaw) = (r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
            let w = &mut run.server.world;
            let mut m = w.new_slime(x, y, z);
            mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
            assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
            let w = &run.server.world;
            let id = *w.entity_order.last().expect("the slime was added");
            if pool.len() < 4 {
                pool.push(id);
                floor_y = floor_y.min(y);
            }
        }
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            let eid = run.server.net().players[i].eid;
            for r in run.records.iter().filter(|r| r.op == "clientpkt2").cloned().collect::<Vec<_>>() {
                run.server.queue_incoming(i, r.v(0).i(), r.bytes(1).to_vec());
            }
            second = Some((i, eid));
        }
        for r in run.records.iter().filter(|r| r.op == "wfill" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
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
        for (n, id) in pool.iter().enumerate() {
            if let Some(Entity::PathMob(m)) = run.server.world.entity_map.get(id) {
                if m.kind == MobKind::Slime {
                    highest = highest.max(m.base.y - floor_y);
                    wet_ticks += m.living.in_water as usize;
                    if last_vy.len() <= n {
                        last_vy.push(0.0);
                    }
                    // a hop: the upward velocity of a jump off the pool's bottom
                    if m.base.velocity_y > 0.3 && last_vy[n] <= 0.3 {
                        hops += 1;
                    }
                    last_vy[n] = m.base.velocity_y;
                }
            }
        }
        if let Some((_, eid)) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    assert!(pool.len() == 4 && wet_ticks > 100, "the pool slimes are in the water ({wet_ticks} wet slime ticks)");
    assert!(highest < 1.5, "a pool slime swam up ({highest} above the floor, the surface is at 2)");
    eprintln!("slimewater: {total} packets in 200 ticks identical; pool slimes {} reached {highest:.2} above the pool floor (water surface at 2), {wet_ticks} wet ticks, {hops} hops", pool.len());
}
