//! Differential test (D200): a thunderstorm at difficulty normal. The weather is set to rain and thunder at the first
//! tick (the gradients ramp up, it thunders from about tick 96); the probe makes lightning bolts - at the player (5 fire
//! damage, burning), at a pig, a creeper and a villager (a zombie pigman, a charged creeper that comes and blows up with
//! twice the power, 5 fire damage), at the zombie pigman, on a wooden house (fire at difficulty 2 and its spreading in the
//! rain) -, and at tick 320 pins the thunder roll `nextInt(100000)` to 0 for one tick, so a bolt strikes in each of the
//! 225 ticking chunks at the LCG position (`ServerWorld.tickChunks`). The bolts (stage, fire attempts, seeds, their own
//! Random), `AddGlobalEntityPacket`s (71), thunder sounds, fire, and both players' packet streams (a second player joins
//! at 40) and every entity's state match the original's (oracle/golden/worldstorm.golden, ScenarioStorm).

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind};

#[test]
fn storm_matches_oracle() {
    let mut run = start("worldstorm.golden");
    run.server.world.spawn_animals = false;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 680);
    let ops = ["hdiff", "wstorm", "wfill", "wbolt", "mobat", "effect", "wpin"];
    let script: Vec<mc_golden::Record> = run.records.iter().filter(|r| ops.contains(&r.op.as_str())).cloned().collect();
    let bolt_records: Vec<mc_golden::Record> = run.records.iter().filter(|r| r.op == "gbolt").cloned().collect();
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    let mut bolts_seen = 0usize;
    let mut max_bolts = 0usize;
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
        // what the probe does between ticks, in the order it recorded it
        for r in script.iter().filter(|r| r.v(0).i() == t) {
            let eid = run.eid;
            match r.op.as_str() {
                "hdiff" => run.server.world.difficulty = r.v(1).i(),
                "wstorm" => {
                    let w = &mut run.server.world.weather;
                    w.raining = true;
                    w.rain_time = r.v(1).i();
                    w.thundering = true;
                    w.thunder_time = r.v(2).i();
                }
                "wfill" => {
                    let (x0, y0, z0, x1, y1, z1, id, meta, flags) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i(), r.v(7).i(), r.v(8).i(), r.v(9).i());
                    for x in x0..=x1 {
                        for y in y0..=y1 {
                            for z in z0..=z1 {
                                set_block_at(&mut run, t, x, y, z, id, meta, flags);
                            }
                        }
                    }
                }
                "wbolt" => {
                    let (x, y, z) = (r.v(1).d(), r.v(2).d(), r.v(3).d());
                    run.server.world_edit_at(t, |w| w.add_lightning_bolt(x, y, z));
                }
                "mobat" => {
                    let (kind, x, y, z, yaw) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
                    let w = &mut run.server.world;
                    let mut m = match kind {
                        90 => w.new_animal(MobKind::Pig, x, y, z),
                        50 => w.new_animal(MobKind::Creeper, x, y, z),
                        120 => w.new_villager(0, x, y, z),
                        other => panic!("placed entity {other} is not known"),
                    };
                    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                    assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
                }
                "effect" => {
                    let (id, dur, amp) = (r.v(1).i(), r.v(2).i(), r.v(3).i());
                    run.server.world_edit_at(t, |w| {
                        let Some(Entity::Player(mut p)) = w.entity_map.remove(&eid) else { panic!("the player") };
                        w.player_add_effect(&mut p, mc_core::entity::EffectInstance::new(id, dur, amp));
                        w.entity_map.insert(eid, Entity::Player(p));
                    });
                }
                "wpin" => run.server.world.random.pin_next_int(r.v(1).i(), r.v(2).i()),
                other => unreachable!("{other}"),
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        // the bolts alive after this tick (the probe records them at the start of the next iteration)
        if t < ticks as i32 {
            let want: Vec<&mc_golden::Record> = bolt_records.iter().filter(|r| r.v(0).i() == t).collect();
            let have: Vec<_> = run
                .server
                .world
                .global_entities
                .iter()
                .map(|b| (b.base.network_id, b.base.x.to_bits() as i64, b.base.y.to_bits() as i64, b.base.z.to_bits() as i64, b.stage, b.fire_attempts, b.seed, b.random.internal_seed()))
                .collect();
            let want: Vec<_> = want.iter().map(|r| (r.v(1).i(), r.v(2).d().to_bits() as i64, r.v(3).d().to_bits() as i64, r.v(4).d().to_bits() as i64, r.v(5).i(), r.v(6).i(), r.v(7).l(), r.v(8).l())).collect();
            assert_eq!(have, want, "tick {t}: the lightning bolts (network id, position, stage, fire attempts, seed, Random)");
            bolts_seen += have.len();
            max_bolts = max_bolts.max(have.len());
        }
        compare(&mut run, t, &[]);
        if let Some((_, eid)) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    assert!(max_bolts >= 225, "the pinned thunder roll struck in every ticking chunk");
    eprintln!("storm: {total} packets in {ticks} ticks identical, {bolts_seen} bolt-ticks (at most {max_bolts} at once)");
}
