//! Differential test (playtest: "an angry enderman does not come for a player in a space too low for it, it wanders"): one enderman outside a
//! one-wide, two-high tunnel, the player inside it (oracle/golden/worldenderlow.golden, ScenarioEnderlow, 800 ticks = 40 s): the stare makes it
//! angry, it cannot reach the player, the player goes deeper (out of the 16 of its search, then of the far-away count), comes back and stares
//! again. Every packet and every entity's position, velocity and yaw match the original's each tick, so what the enderman does there is what
//! the original 1.6.4 does. The test prints a trace of the enderman (position, yaw, angry, target) and a summary per phase.

mod common;
use common::*;
use mc_core::entity::Entity;

/// One row of the enderman trace: tick, x, y, z, yaw, angry, has a target, and the two distances to the player.
type TraceRow = (i32, f64, f64, f64, f32, bool, bool, f64, f64);

// (ignored until the golden is captured: `/capture worldenderlow`, then remove this line. The golden was never promoted into oracle/golden, so the test
// cannot run on any VM; the coordinator captures it before the parity gate.)
#[test]
#[ignore = "needs oracle/golden/worldenderlow.golden: capture it with /capture worldenderlow, then drop this ignore"]
fn enderman_in_front_of_a_low_tunnel_matches_oracle() {
    let mut run = start("worldenderlow.golden");
    run.server.world.spawn_animals = true;
    run.server.world.do_mob_spawning = false;
    run.server.world.pvp = true;
    let mut attr: Vec<(i32, i32, i32, i32)> = Vec::new();
    let mut seen = 0;
    for r in &run.records {
        if r.op == "tickstate" {
            seen += 1;
        } else if r.op == "attrhash" {
            attr.push((seen + 1, r.v(0).i(), r.v(1).i(), r.v(2).i()));
        }
    }
    for &(_, nid, h, sp) in attr.iter().filter(|a| a.0 <= 1) {
        run.server.net().attr_hashes.insert(nid, (h, sp));
    }
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 800);
    // the trace: (tick, x, y, z, yaw, angry, has target, player x, player z)
    let mut trace: Vec<TraceRow> = Vec::new();
    let mut mouth_x = f64::NAN;
    for k in 0..ticks {
        let t = k as i32 + 1;
        for &(_, nid, h, sp) in attr.iter().filter(|a| a.0 == t && t > 1) {
            run.server.net().attr_hashes.insert(nid, (h, sp));
        }
        if t == 1 {
            run.server.world.day_time = 6000;
        }
        let ops = ["wfill", "cmob", "health", "ptp"];
        for r in run.records.iter().filter(|r| ops.contains(&r.op.as_str()) && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let eid = run.eid;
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
                "cmob" => {
                    assert_eq!(r.v(1).i(), 58);
                    let (x, y, z) = (r.v(2).d(), r.v(3).d(), r.v(4).d());
                    let mut m = run.server.world.new_enderman(x, y, z);
                    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
                    assert!(run.server.add_entity_at(Entity::PathMob(m), t));
                    let id = *run.server.world.entity_order.last().expect("the mob");
                    assert_eq!(run.server.world.entity_map[&id].base().network_id, r.v(5).i(), "tick {t}: the network id of the new mob");
                }
                "health" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.living.health = r.v(1).f();
                    }
                }
                _ => {
                    if t == 4 {
                        // (the player is put 10.5 east of the platform's centre: the tunnel's mouth is 6 east of it)
                        mouth_x = (r.v(1).d() - 10.5).floor() + 6.0;
                    }
                    let idx = run.idx;
                    run.server.teleport_player_at(idx, t, r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f(), r.v(5).f());
                }
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        let (mut px, mut pz) = (f64::NAN, f64::NAN);
        for e in run.server.world.entity_map.values() {
            if let Entity::Player(p) = e {
                (px, pz) = (p.base.x, p.base.z);
            }
        }
        for e in run.server.world.entity_map.values() {
            if let Entity::PathMob(m) = e {
                if m.kind == mc_core::entity::MobKind::Enderman {
                    trace.push((t, m.base.x, m.base.y, m.base.z, m.base.yaw, m.living.ender_angry, m.mob.walk_target.is_some(), px, pz));
                }
            }
        }
    }
    // the trace, every 20 ticks
    let mut report = String::new();
    for s in trace.iter().filter(|s| s.0 % 20 == 0) {
        report.push_str(&format!(
            "t{:4} enderman ({:7.2}, {:5.2}, {:7.2}) yaw {:7.1} angry {} target {} | player ({:6.2}, {:6.2}) | dist {:5.1}
",
            s.0, s.1, s.2, s.3, s.4, s.5 as u8, s.6 as u8, s.7, s.8, ((s.1 - s.7).powi(2) + (s.3 - s.8).powi(2)).sqrt()
        ));
    }
    // a summary per phase
    for (name, lo, hi) in [("stare 8..30", 8, 30), ("stuck outside 30..300", 30, 300), ("player deeper 300..450", 300, 450), ("player far 450..600", 450, 600), ("player back 600..800", 600, 800)] {
        let ph: Vec<_> = trace.iter().filter(|s| s.0 > lo && s.0 <= hi).collect();
        if ph.is_empty() {
            continue;
        }
        let (mut walked, mut jumps, mut moved_ticks) = (0.0f64, 0, 0);
        for w in ph.windows(2) {
            let d = (w[1].1 - w[0].1).hypot(w[1].3 - w[0].3);
            if d > 4.0 {
                jumps += 1;
            } else {
                walked += d;
                moved_ticks += (d > 1.0e-3) as i32;
            }
        }
        let last = ph[ph.len() - 1];
        let bearing = ((last.7 - last.1).atan2(last.8 - last.3) * -180.0 / std::f64::consts::PI) as f32;
        let off = ((last.4 - bearing + 540.0) % 360.0) - 180.0;
        let (minx, maxx) = ph.iter().fold((f64::MAX, f64::MIN), |a, s| (a.0.min(s.1), a.1.max(s.1)));
        report.push_str(&format!(
            "phase {name}: walked {walked:.1} blocks in {moved_ticks} ticks, {jumps} teleports, x range {minx:.1}..{maxx:.1}, ends at ({:.1}, {:.1}) = {:.1} from the tunnel mouth (x {mouth_x}), {:.1} from the player, yaw {:.0} (bearing to the player {bearing:.0}, off by {off:.0}), angry {} target {}
",
            last.1, last.3, mouth_x - last.1, ((last.1 - last.7).powi(2) + (last.3 - last.8).powi(2)).sqrt(), last.4, last.5 as u8, last.6 as u8
        ));
    }
    eprintln!("{report}");
    // (a run on a machine whose log keeps only failures: ENDERLOW_DUMP=1 makes the test fail with the report as its message)
    assert!(std::env::var("ENDERLOW_DUMP").is_err(), "{report}");
    assert!(trace.iter().any(|s| s.6), "the stare gave the enderman a target");
}
