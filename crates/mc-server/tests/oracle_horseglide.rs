//! Differential test (P18): the horse of `horseride` ridden with the inputs a real client sends (0.98 scaled), the key let go (the glide on
//! its momentum), a turn in the middle of the glide, backwards and sideways, a jump; the same set-up otherwise. Wild horse fed wheat, mounted with an empty hand (the bond goal bucks the rider off until the horse is
//! tame), saddled by the probe, ridden (the rider's yaw, the inputs, the jump strength packet), left by sneaking and killed
//! with a diamond sword, the saddle dropping (oracle/golden/worldhorseglide.golden, ScenarioHorseglide). The packets of both
//! connections and every entity's state match the original's.

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind};

#[test]
#[allow(clippy::needless_range_loop)]
fn horseglide_matches_oracle() {
    let mut run = start("worldhorseglide.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    for r in run.records.iter().filter(|r| r.op == "horsehash") {
        run.server.net().jump_hashes.insert(r.v(0).i(), r.v(1).i());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 420);
    let states: Vec<_> = run.records.iter().filter(|r| r.op == "pstate").cloned().collect();
    let saddles: Vec<i32> = run.records.iter().filter(|r| r.op == "horsesaddle").map(|r| r.v(0).i()).collect();
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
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
        if t == 2 {
            // the stage the probe built, the stacks, and the horse placeMobs put level with the player (then initialized)
            for r in run.records.iter().filter(|r| r.op == "fill" || r.op == "give").cloned().collect::<Vec<_>>() {
                if r.op == "fill" {
                    for x in r.v(0).i()..=r.v(3).i() {
                        for y in r.v(1).i()..=r.v(4).i() {
                            for z in r.v(2).i()..=r.v(5).i() {
                                set_block_at(&mut run, t, x, y, z, r.v(6).i(), 0, 2);
                            }
                        }
                    }
                } else {
                    let eid = run.eid;
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.inventory.items[r.v(0).i() as usize] = Some(mc_core::item::ItemStack::new(r.v(1).i(), r.v(2).i(), 0));
                    }
                }
            }
            let mobs: Vec<(i32, f64, f64, f64, f32)> =
                run.records.iter().filter(|r| r.op == "mob").map(|r| (r.v(0).i(), r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f())).collect();
            assert_eq!(mobs.len(), 1);
            for &(_, x, y, z, yaw) in &mobs {
                let w = &mut run.server.world;
                let mut m = w.new_animal(MobKind::Horse, x, y, z);
                mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
            }
            let id = *run.server.world.entity_order.last().expect("the horse");
            run.server.world.horse_group = None;
            run.server.world.initialize_horse(id);
        }
        if saddles.contains(&t) {
            let id = run.server.world.entity_map.iter().find(|(_, e)| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Horse)).map(|(id, _)| *id).expect("the horse");
            run.server.world_edit_at(t, |w| w.horse_put_saddle(id, Some(mc_core::item::ItemStack::new(329, 1, 0))));
        }
        set_identities(&mut run, k);
        run.server.tick();
        compare_estates(&run.records, &mut run.server.world, t);
        // the first player's position
        if let Entity::Player(p) = &run.server.world.entity_map[&run.eid] {
            let s = &states[k];
            assert_eq!([p.base.x.to_bits(), p.base.y.to_bits(), p.base.z.to_bits()], [s.v(1).d_bits(), s.v(2).d_bits(), s.v(3).d_bits()], "tick {t}: the player's position ({}, {}, {})", p.base.x, p.base.y, p.base.z);
        }
        {
            let pend = run.server.net().players[run.idx].pending_chunks.len() as i32;
            assert_eq!(pend, states[k].v(6).i(), "tick {t}: the player's pending chunks");
        }
        compare(&mut run, t, &[]);
        check_world(&mut run, k);
        if let Some((_, eid)) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    eprintln!("horseglide: {total} packets in {ticks} ticks identical");
}
