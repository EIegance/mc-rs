//! Differential test (D132): armour and the gaps of the survival test - iron / leather / chain / diamond armour worn
//! when a zombie, an arrow and a TNT hurt (reduction, wear, a piece breaking, a fall bypassing it), right-clicking armour
//! on, sword blocking, suffocation, the void, a fall onto a ladder, burning out and walking into water, the damage
//! tracker (a combat window of 300, a reset after 100), a sleeper hit by an explosion - each life ending in its death
//! message and a respawn (oracle/golden/worldsurvival2.golden, ScenarioSurvival2). The player's hurt time, attack time,
//! fire and air are compared as well (`lstate`).

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind};

#[test]
fn survival2_matches_oracle() {
    let mut run = start("worldsurvival2.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    let states: Vec<_> = run.records.iter().filter(|r| r.op == "pstate").cloned().collect();
    assert_eq!(states.len(), ticks);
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
    for &(_, nid, h, sp) in attr.iter().filter(|a| a.0 <= 1) {
        run.server.net().attr_hashes.insert(nid, (h, sp));
    }
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    let mut deaths = 0;
    #[allow(clippy::needless_range_loop)]
    for k in 0..ticks {
        let t = k as i32 + 1;
        if t == 1 {
            // setTimeOfDay(15000) before the first tick (the ambient darkness follows in the tick)
            run.server.world.day_time = 15000;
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
        // the current body as the probe saw it before the tick: position, velocity, health, food, exhaustion, fall, ground
        for r in run.records.iter().filter(|r| r.op == "hstate" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let idx = run.server.net().players.iter().position(|p| p.name == "probe").expect("the first player");
            let eid = run.server.net().players[idx].eid;
            let Some(Entity::Player(p)) = run.server.world.entity_map.get(&eid) else { panic!("the first player's body") };
            let have: Vec<u64> = vec![
                p.base.x.to_bits(),
                p.base.y.to_bits(),
                p.base.z.to_bits(),
                p.base.velocity_x.to_bits(),
                p.base.velocity_y.to_bits(),
                p.base.velocity_z.to_bits(),
                p.living.health.to_bits() as u64,
                p.food_level as u64,
                p.exhaustion.to_bits() as u64,
                p.base.fall_distance.to_bits() as u64,
                p.base.on_ground as u64,
            ];
            let want: Vec<u64> = vec![
                r.v(1).d_bits(),
                r.v(2).d_bits(),
                r.v(3).d_bits(),
                r.v(4).d_bits(),
                r.v(5).d_bits(),
                r.v(6).d_bits(),
                r.v(7).f_bits() as u64,
                r.v(8).i() as u64,
                r.v(9).f_bits() as u64,
                r.v(10).f_bits() as u64,
                r.v(11).z() as u64,
            ];
            let names = ["x", "y", "z", "vx", "vy", "vz", "health", "food", "exhaustion", "fall", "onGround"];
            for i in 0..have.len() {
                assert_eq!(have[i], want[i], "before tick {t}: the current body's {} (f32 / f64 as raw bits)", names[i]);
            }
        }
        // the hurt time, hurt timer, attack time, fire, air and invulnerability counters of the current body
        for r in run.records.iter().filter(|r| r.op == "lstate" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let idx = run.server.net().players.iter().position(|p| p.name == "probe").expect("the first player");
            let eid = run.server.net().players[idx].eid;
            let Some(Entity::Player(p)) = run.server.world.entity_map.get(&eid) else { panic!("the first player's body") };
            let have = [p.living.damaged_time, p.living.damaged_timer, p.living.attack_timer, p.base.on_fire_timer, p.living.breath, p.living.invulnerable_timer];
            let want = [r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i()];
            assert_eq!(have, want, "before tick {t}: the current body's [hurt time, hurt timer, attack time, fire, air, invulnerable timer]");
        }
        // what the probe set before this tick, in order
        let sets: Vec<_> = run.records.iter().filter(|r| r.op.starts_with('h') && r.op != "hstate" && r.v(0).i() == t).cloned().collect();
        let equips: Vec<(usize, i32)> = sets.iter().filter(|r| r.op == "hequip").map(|r| (r.v(1).i() as usize, r.v(2).i())).collect();
        for r in &sets {
            let eid = {
                let idx = run.server.net().players.iter().position(|p| p.name == "probe").expect("the first player");
                run.server.net().players[idx].eid
            };
            match r.op.as_str() {
                "hfill" => {
                    let (x0, y0, z0, x1, y1, z1, id, meta) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i(), r.v(7).i(), r.v(8).i());
                    run.server.world_edit_at(t, |w| {
                        for x in x0..=x1 {
                            for y in y0..=y1 {
                                for z in z0..=z1 {
                                    w.set_block_with_metadata(x, y, z, id, meta, 2);
                                }
                            }
                        }
                    });
                }
                "hhealth" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.living.health = r.v(1).f();
                    }
                }
                "hbreath" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.living.breath = r.v(1).i();
                    }
                }
                "hfood" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.food_level = r.v(1).i();
                    }
                }
                "hdiff" => run.server.world.difficulty = r.v(1).i(),
                "hmob" => {
                    let kind = match r.v(1).i() {
                        54 => MobKind::Zombie,
                        51 => MobKind::Skeleton,
                        50 => MobKind::Creeper,
                        k => panic!("mob {k}"),
                    };
                    let (x, y, z, yaw) = (r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
                    let w = &mut run.server.world;
                    let mut m = w.new_animal(kind, x, y, z);
                    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                    for &(slot, item) in &equips {
                        mc_core::world::World::mob_set_equipment(&mut m, slot, Some(mc_core::item::ItemStack::new(item, 1, 0)));
                    }
                    assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
                }
                "hequip" => {}
                "hitem" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        let slot = r.v(1).i() as usize;
                        let st = Some(mc_core::item::ItemStack::new(r.v(2).i(), r.v(3).i(), r.v(4).i()));
                        if slot >= 36 {
                            p.inventory.armor[slot - 36] = st;
                        } else {
                            p.inventory.items[slot] = st;
                        }
                    }
                }
                "hrain" => {
                    // WorldData.setRaining(on) / setRainTime(20000)
                    run.server.world.weather.raining = r.v(1).i() != 0;
                    run.server.world.weather.rain_time = 20000;
                }
                "hfire" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        // Entity.setOnFireFor(seconds)
                        p.base.on_fire_timer = p.base.on_fire_timer.max(r.v(1).i() * 20);
                    }
                }
                "hkill" => {
                    let idx = run.server.net().players.iter().position(|p| p.name == "probe").expect("the first player");
                    run.server.damage_player_at(idx, t, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0);
                }
                "hclear" => {
                    for e in run.server.world.entity_map.values_mut() {
                        if matches!(e, Entity::PathMob(_) | Entity::Bat(_) | Entity::Item(_)) {
                            e.base_mut().removed = true;
                        }
                    }
                }
                "htnt" => {
                    let tnt = mc_core::entity::PrimedTntEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d());
                    assert!(run.server.add_entity_at(Entity::PrimedTnt(tnt), t));
                }
                op => panic!("unknown record {op}"),
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        // the first player's state while its first body exists: position, velocity, fall distance, health, food, ...
        let s = &states[k];
        if let Some(Entity::Player(p)) = run.server.world.entity_map.get(&run.eid) {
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
        compare(&mut run, t, &[]);
        if let Some((_, eid)) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
        deaths += want_for(&run.records, t).iter().filter(|w| w.0 == 3).count();
    }
    // the second player's login message is the first chat packet; the others are the deaths
    assert!(deaths >= 14, "{deaths} chat packets");
    eprintln!("survival2: {total} packets in {ticks} ticks identical");
}
