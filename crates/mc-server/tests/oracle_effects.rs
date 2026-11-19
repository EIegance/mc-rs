//! Differential test (D148): status effects. A hungry survival player eats six raw chickens (hunger, 30 %), two rotten
//! fleshes (80 %), a spider eye (poison), drinks milk (the effects cleared, packet 42 each), eats two poisonous potatoes
//! (60 %), a golden apple and an enchanted one (regeneration, absorption, resistance, fire resistance); a zombie hits through
//! the absorption and resistance until the player kills it. Both connections (the second player joined at 40), every
//! entity's state, the first player's state and its save data (the `ActiveEffects`) match the original's
//! (oracle/golden/worldeffects.golden, ScenarioEffects).

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind};
use mc_core::item::ItemStack;

#[test]
fn effects_matches_oracle() {
    let mut run = start("worldeffects.golden");
    run.server.world.spawn_animals = true;
    // the scenario turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 600);
    let states: Vec<_> = run.records.iter().filter(|r| r.op == "pstate").cloned().collect();
    assert_eq!(states.len(), 600);
    let mobs: Vec<(i32, f64, f64, f64, f32)> =
        run.records.iter().filter(|r| r.op == "mob").map(|r| (r.v(0).i(), r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f())).collect();
    assert_eq!(mobs.len(), 1);
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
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
        // what the scenario gives the player (and how hungry it makes it) before a tick
        #[allow(clippy::type_complexity)]
        let (food, give): (Option<i32>, Option<(usize, i32, i32, i32)>) = match t {
            2 => (Some(4), Some((0, 365, 6, 0))),
            214 => (Some(6), Some((0, 367, 2, 0))),
            286 => (Some(8), Some((0, 375, 1, 0))),
            330 => (None, Some((0, 335, 1, 0))),
            365 => (Some(8), Some((0, 394, 2, 0))),
            440 => (None, Some((0, 322, 1, 0))),
            475 => (None, Some((0, 322, 1, 1))),
            530 => (None, Some((1, 267, 1, 0))),
            _ => (None, None),
        };
        if food.is_some() || give.is_some() {
            let eid = run.eid;
            if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                if let Some(f) = food {
                    p.food_level = f;
                }
                if let Some((slot, id, n, meta)) = give {
                    p.inventory.items[slot] = Some(ItemStack::new(id, n, meta));
                }
            }
        }
        if t == 465 {
            for &(id, x, y, z, yaw) in &mobs {
                assert_eq!(id, 54);
                let w = &mut run.server.world;
                let mut m = w.new_animal(MobKind::Zombie, x, y, z);
                mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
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
    // the first player's save data (players/NAME.dat): the ActiveEffects and the AbsorptionAmount
    let want = run.records.iter().find(|r| r.op == "playernbt").expect("playernbt").bytes(0).to_vec();
    let eid = run.eid;
    let mut have = match &run.server.world.entity_map[&eid] {
        Entity::Player(p) => mc_core::entity_nbt::write_player(p),
        _ => unreachable!(),
    };
    // the probe zeroes the random UUIDs of the attribute modifiers (the held sword's)
    if let Some(mc_core::nbt::Nbt::List(mut attrs)) = have.get("Attributes").cloned() {
        for e in attrs.elements.iter_mut() {
            if let mc_core::nbt::Nbt::Compound(c) = e {
                if let Some(mc_core::nbt::Nbt::List(mut ml)) = c.get("Modifiers").cloned() {
                    for m in ml.elements.iter_mut() {
                        if let mc_core::nbt::Nbt::Compound(mc) = m {
                            mc.put("UUIDMost", mc_core::nbt::Nbt::Long(0));
                            mc.put("UUIDLeast", mc_core::nbt::Nbt::Long(0));
                        }
                    }
                    c.put("Modifiers", mc_core::nbt::Nbt::List(ml));
                }
            }
        }
        have.put("Attributes", mc_core::nbt::Nbt::List(attrs));
    }
    let ours = mc_core::nbt::write_ref(&mc_jvm::JString::from(""), &have).expect("encodes");
    if ours != want {
        let w = mc_core::nbt::read(&want).unwrap().compound;
        for (k, v) in w.iter() {
            match have.get_j(k) {
                None => eprintln!("missing {k}"),
                Some(o) if format!("{o:?}") != format!("{v:?}") => eprintln!("{k}: want {v:?} have {o:?}"),
                _ => {}
            }
        }
        for (k, _) in have.iter() {
            if w.get_j(k).is_none() {
                eprintln!("extra {k}");
            }
        }
        panic!("the player's NBT differs");
    }
    eprintln!("effects: {total} packets in {ticks} ticks identical");
}
