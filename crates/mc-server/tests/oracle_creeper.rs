//! Differential test (D122): creepers target the player, walk up to it and swell within 3 blocks (`CreeperIgniteGoal`:
//! fuse direction 1, the hiss, the synced data 16), explode after 30 ticks (`Explosion` with the creeper as source:
//! damage scaled with the difficulty, knockback, the `ExplosionPacket` with the player's own velocity, the destroyed
//! blocks and their drops); the hole under the player makes the server kick it for flying (80 ticks later); a second
//! creeper is killed by the player's iron sword (gunpowder, kill stats) (oracle/golden/worldcreeper.golden,
//! ScenarioCreeper).

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind};

#[test]
fn creeper_matches_oracle() {
    let mut run = start("worldcreeper.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 240);
    let states: Vec<_> = run.records.iter().filter(|r| r.op == "pstate").cloned().collect();
    assert_eq!(states.len(), 240);
    // mob i:kind d:x d:y d:z f:yaw i:tick: the creepers and the iteration they are added before
    let mobs: Vec<(i32, f64, f64, f64, f32, i32)> =
        run.records.iter().filter(|r| r.op == "mob").map(|r| (r.v(0).i(), r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f(), r.v(5).i())).collect();
    assert_eq!(mobs.len(), 2);
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    let mut explosions = 0;
    let mut gunpowder = false;
    let mut min_health = f32::MAX;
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
            // the iron sword in the first slot, as the probe gives it
            let eid = run.eid;
            if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                p.inventory.items[0] = Some(mc_core::item::ItemStack::new(267, 1, 0));
            }
        }
        for &(id, x, y, z, yaw, at) in &mobs {
            if at != t {
                continue;
            }
            assert_eq!(id, 50);
            let w = &mut run.server.world;
            let mut m = w.new_animal(MobKind::Creeper, x, y, z);
            mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
            assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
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
                min_health = min_health.min(p.living.health);
            }
            // kicked for flying at 143 (the hole under it): the probe's state goes on
            _ => assert!(t >= 143, "the first player is gone at tick {t}"),
        }
        compare(&mut run, t, &[]);
        if let Some((_, eid)) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
        explosions += want_for(&run.records, t).iter().filter(|w| w.0 == 60).count();
        gunpowder |= run.server.world.entity_map.values().any(|e| matches!(e, Entity::Item(i) if i.stack.id == 289));
    }
    assert!(min_health < 20.0, "the player was hurt by an explosion");
    assert!(explosions >= 1, "an explosion packet was sent");
    assert!(gunpowder, "gunpowder dropped");
    let left = run.server.world.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Creeper)).count();
    eprintln!("creeper: {total} packets in {ticks} ticks identical ({explosions} explosion packets to the first player, {left} creepers left)");
}
