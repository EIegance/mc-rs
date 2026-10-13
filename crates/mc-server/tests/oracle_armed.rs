//! Differential test (D152): tools and weapons in the hands of mobs and of the player - their attack damage attribute
//! modifiers (`LivingEntity.tick`'s equipment sync, `MonsterEntity.tryDamage`, `PlayerEntity.attack`): pigs hit with
//! the hand, a pickaxe, an axe, a wooden sword and in a critical fall; zombies holding an iron sword, a stone shovel
//! and an enchanted diamond sword hitting the player (sharpness / smite on the player's own swords); a zombie picking
//! up an iron sword mid-run; both connections, every entity's state and the first player's state match the original's
//! (oracle/golden/worldarmed.golden, ScenarioArmed).

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind};

#[test]
fn armed_matches_oracle() {
    let mut run = start("worldarmed.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 540);
    let states: Vec<_> = run.records.iter().filter(|r| r.op == "pstate").cloned().collect();
    assert_eq!(states.len(), 540);
    let mobs: Vec<(i32, f64, f64, f64, f32)> =
        run.records.iter().filter(|r| r.op == "mob").map(|r| (r.v(0).i(), r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f())).collect();
    assert_eq!(mobs.len(), 3);
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    let mut zombie_died = false;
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
        // what the probe set before this tick, in order
        let eid = run.eid;
        for r in run.records.iter().filter(|r| matches!(r.op.as_str(), "aitem" | "amob" | "adrop" | "ahealth" | "mob") && (r.op == "mob" || r.v(0).i() == t)).cloned().collect::<Vec<_>>() {
            if r.op == "mob" {
                // the pigs, placed at tick 2
                if t != 2 {
                    continue;
                }
                assert_eq!(r.v(0).i(), 90);
                let (x, y, z, yaw) = (r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f());
                let mut m = run.server.world.new_animal(MobKind::Pig, x, y, z);
                mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                assert!(run.server.add_entity_at(Entity::PathMob(m), t));
                continue;
            }
            match r.op.as_str() {
                "aitem" => {
                    let (slot, id, ench, lvl) = (r.v(1).i() as usize, r.v(2).i(), r.v(3).i(), r.v(4).i());
                    let mut st = mc_core::item::ItemStack::new(id, 1, 0);
                    if ench >= 0 {
                        mc_core::world::World::item_add_enchantment(&mut st, ench, lvl);
                    }
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.inventory.items[slot] = Some(st);
                    }
                }
                "amob" => {
                    assert_eq!(r.v(1).i(), 54);
                    let (x, y, z, yaw) = (r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
                    let (hand, ench, lvl, pickup) = (r.v(6).i(), r.v(7).i(), r.v(8).i(), r.v(9).i());
                    let mut m = run.server.world.new_animal(MobKind::Zombie, x, y, z);
                    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                    if hand >= 0 {
                        let mut st = mc_core::item::ItemStack::new(hand, 1, 0);
                        if ench >= 0 {
                            mc_core::world::World::item_add_enchantment(&mut st, ench, lvl);
                        }
                        mc_core::world::World::mob_set_equipment(&mut m, 0, Some(st));
                    }
                    m.living.pickup_loot = pickup != 0;
                    assert!(run.server.add_entity_at(Entity::PathMob(m), t));
                }
                "adrop" => {
                    let it = mc_core::entity::ItemEntity::new(r.v(2).d(), r.v(3).d(), r.v(4).d(), mc_core::item::ItemStack::new(r.v(1).i(), 1, 0));
                    assert!(run.server.add_entity_at(Entity::Item(it), t));
                }
                "ahealth" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.living.health = r.v(1).f();
                    }
                }
                _ => unreachable!(),
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &run.server.world, t);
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
    }
    eprintln!("armed: {total} packets in {ticks} ticks identical");
}
