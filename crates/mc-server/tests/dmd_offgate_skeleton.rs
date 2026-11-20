//! DMD-2 off-gate (design section 9, item 2): the extension ON with its default config, against the golden of `oracle_skeleton.rs`. The probe players are
//! level 0, so no mob gets a modifier, no Packet 44 changes, nothing moves: the packets, every entity's state and the player's state are the
//! original's, byte for byte, as with the extension off.


mod common;
use common::*;
use mc_core::entity::{Entity, MobKind};

#[test]
fn dmd_on_skeleton_matches_oracle() {
    let mut run = start("worldskeleton.golden");
    run.server.set_mob_difficulty(Some(std::sync::Arc::new(mc_core::dmd_ext::DmdConfig { ai_enabled: false, ..mc_core::dmd_ext::DmdConfig::default() })));
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 300);
    let states: Vec<_> = run.records.iter().filter(|r| r.op == "pstate").cloned().collect();
    assert_eq!(states.len(), 300);
    let mobs: Vec<(i32, f64, f64, f64, f32)> =
        run.records.iter().filter(|r| r.op == "mob").map(|r| (r.v(0).i(), r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f())).collect();
    assert_eq!(mobs.len(), 1);
    // what the probe put in the skeleton's hands before adding it: equip i:slot i:item
    let equips: Vec<(usize, i32)> = run.records.iter().filter(|r| r.op == "equip").map(|r| (r.v(0).i() as usize, r.v(1).i())).collect();
    assert_eq!(equips, vec![(0, 261)]);
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    let mut arrows_stuck = 0;
    let mut arrows = 0;
    #[allow(clippy::needless_range_loop)]
    for k in 0..ticks {
        let t = k as i32 + 1;
        if t == 1 {
            // setTimeOfDay(15000) before the first tick (the ambient darkness follows in the tick)
            run.server.world.day_time = 15000;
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
            // the iron sword in the first slot, as the probe gives it, then the skeleton with its bow
            let eid = run.eid;
            if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                p.inventory.items[0] = Some(mc_core::item::ItemStack::new(267, 1, 0));
            }
            for &(id, x, y, z, yaw) in &mobs {
                assert_eq!(id, 51);
                let w = &mut run.server.world;
                let mut m = w.new_animal(MobKind::Skeleton, x, y, z);
                mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                for &(slot, item) in &equips {
                    mc_core::world::World::mob_set_equipment(&mut m, slot, Some(mc_core::item::ItemStack::new(item, 1, 0)));
                }
                assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        // the first player's state: position, velocity, fall distance, health, food, saturation, exhaustion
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
                    assert_eq!(have[i], want[i], "tick {t}: the player state field {} (f32 / f64 as raw bits)", names[i]);
                }
                arrows_stuck = arrows_stuck.max(p.living.stuck_arrows);
            }
            _ => unreachable!(),
        }
        compare(&mut run, t, &[]);
        if let Some((_, eid)) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
        arrows = arrows.max(run.server.world.entity_map.values().filter(|e| matches!(e, Entity::Arrow(_))).count());
    }
    assert!(arrows_stuck > 0, "an arrow stuck in the player");
    assert!(arrows >= 3, "arrows in the world ({arrows})");
    let skeleton = run.server.world.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Skeleton)).count();
    eprintln!("skeleton: {total} packets in {ticks} ticks identical ({arrows_stuck} arrows stuck in the player at most, {skeleton} skeleton left)");
}
