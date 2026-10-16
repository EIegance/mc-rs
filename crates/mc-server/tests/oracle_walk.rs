//! Differential test (D127): a walking player body. The probe (ScenarioWalk) drives the server player's own body each
//! tick - walking, sprinting, jumping, sprint-jumping with a yaw, strafing, walls, a half slab / stair / block, a ledge
//! that sneaking stops at, a pool, a ladder, creative flight and a lava pool - and records every tick's input
//! (`winput`) and the player's state (`pstate`: position, velocity, on-ground, exhaustion, ... as raw bits). The same
//! inputs go to `World::player_travel_input`; every tick's state must be bit-identical
//! (oracle/golden/worldwalk.golden).

#[allow(dead_code)]
mod common;
use common::*;
use mc_core::entity::Entity;

#[test]
fn walk_matches_oracle() {
    let mut run = start("worldwalk.golden");
    run.server.world.spawn_animals = true;
    run.server.world.do_mob_spawning = false;
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 860);
    let states: Vec<_> = run.records.iter().filter(|r| r.op == "pstate").cloned().collect();
    assert_eq!(states.len(), 860);
    let mut walked = 0;
    #[allow(clippy::needless_range_loop)]
    for k in 0..ticks {
        let t = k as i32 + 1;
        if std::env::var("WALK_DEBUG").is_ok() {
            eprintln!("tick {t}");
        }
        // the probe's blocks (flags 2), then the lane start, then the input and the body's tick
        for r in run.records.iter().filter(|r| r.op == "wfill" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            for x in r.v(1).i()..=r.v(4).i() {
                for y in r.v(2).i()..=r.v(5).i() {
                    for z in r.v(3).i()..=r.v(6).i() {
                        set_block_at(&mut run, t, x, y, z, r.v(7).i(), r.v(8).i(), 2);
                    }
                }
            }
        }
        let tp = run.records.iter().find(|r| r.op == "wtp" && r.v(0).i() == t).cloned();
        let input = run.records.iter().find(|r| r.op == "winput" && r.v(0).i() == t).cloned();
        if tp.is_some() || input.is_some() {
            let eid = run.eid;
            let mut e = run.server.world.entity_map.remove(&eid).expect("the player");
            let Entity::Player(p) = &mut e else { unreachable!() };
            if let Some(r) = &tp {
                // a client-like body: eye height 1.62, step height 0.5; moved by hand
                p.base.eye_height = 1.62;
                p.eyes_over_y = true;
                p.base.step_height = 0.5;
                mc_core::world::World::set_position_and_angles(&mut p.base, &mut p.living, r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f(), 0.0);
                p.base.velocity_x = 0.0;
                p.base.velocity_y = 0.0;
                p.base.velocity_z = 0.0;
                p.base.fall_distance = 0.0;
            }
            if let Some(r) = &input {
                let (fwd, strafe) = (f32::from_bits(r.v(1).f_bits()), f32::from_bits(r.v(2).f_bits()));
                let (jump, sneak, sprint) = (r.v(3).z(), r.v(4).z(), r.v(5).z());
                p.base.yaw = f32::from_bits(r.v(6).f_bits());
                p.abilities.flying = r.v(7).z();
                p.abilities.allow_flying = r.v(8).z();
                p.abilities.invulnerable = r.v(9).z();
                run.server.world.player_travel_input(p, fwd, strafe, jump, sneak, sprint);
                walked += 1;
            }
            // (the world's player positions follow what the packet handler would have moved)
            run.server.world.players[run.idx] = (p.base.x, p.base.y, p.base.z);
            run.server.world.entity_map.insert(eid, e);
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        // the player's save data (`pnbt`, EnbtProbe.recordPlayer): every field of what players/NAME.dat would hold
        compare_pnbt(&run.records, &mut run.server.world, t, "pnbt");
        // the player's state: position, velocity, fall distance, health, food, saturation, exhaustion
        let s = &states[k];
        match &run.server.world.entity_map[&run.eid] {
            Entity::Player(p) => {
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
                    assert_eq!(
                        have[i], want[i],
                        "tick {t}: the player state field {} (f32 / f64 as raw bits; x {} y {} z {} vy {})",
                        names[i], p.base.x, p.base.y, p.base.z, p.base.velocity_y
                    );
                }
            }
            _ => unreachable!(),
        }
    }
    assert_eq!(walked, 858);
    eprintln!("walk: {walked} player ticks of {ticks} identical");
}
