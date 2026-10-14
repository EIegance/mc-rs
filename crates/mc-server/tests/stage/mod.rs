//! The replay driver of the D187 stage scenarios (`oracle/java/server-src/oracle/StageBase.java`): the stage's `put` /
//! `fill` records are set at tick 2, `give` / `food` / `armor` at their ticks, the recorded client packets are queued,
//! and every tick's packets and entity states are compared with the original's (the second player joins at 40).

mod carts;

use crate::common::*;
use mc_core::entity::Entity;

fn player_mut(run: &mut Run) -> &mut mc_core::entity::PlayerEntity {
    let eid = run.eid;
    match run.server.world.entity_map.get_mut(&eid) {
        Some(Entity::Player(p)) => p,
        _ => panic!("the player"),
    }
}

fn enchanted(id: i32, count: i32, damage: i32, r: &mc_golden::Record, first: usize, n: usize) -> mc_core::item::ItemStack {
    let mut st = mc_core::item::ItemStack::new(id, count, damage);
    for k in 0..n {
        mc_core::enchant::add_enchantment(&mut st, r.v(first + 2 * k).i(), r.v(first + 2 * k + 1).i());
    }
    st
}

/// Replays `golden` (`ticks` ticks); `check` runs after each tick with the tick number.
pub fn run_stage(golden: &str, ticks_expected: usize, name: &str, mut check: impl FnMut(&mut Run, i32)) {
    let mut run = start(golden);
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    if let Some(r) = run.records.iter().find(|r| r.op == "itemrandom") {
        let seed = r.v(0).l();
        run.server.world.item_random = Some(mc_jvm::JavaRandom::new(seed));
    }
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, ticks_expected);
    let mut second: Option<u64> = None;
    let mut total = 0usize;
    for k in 0..ticks {
        let t = k as i32 + 1;
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            second = Some(run.server.net().players[i].eid);
        }
        if t == 2 {
            for r in run.records.iter().filter(|r| r.op == "fill" || r.op == "put").cloned().collect::<Vec<_>>() {
                if r.op == "fill" {
                    for x in r.v(0).i()..=r.v(3).i() {
                        for y in r.v(1).i()..=r.v(4).i() {
                            for z in r.v(2).i()..=r.v(5).i() {
                                set_block_at(&mut run, t, x, y, z, r.v(6).i(), 0, 2);
                            }
                        }
                    }
                } else {
                    set_block_at(&mut run, t, r.v(0).i(), r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), 2);
                }
            }
        }
        // the game mode the scenario sets before the tick (D193: ServerPlayerEntity.setGameMode)
        for r in run.records.iter().filter(|r| r.op == "gamemode" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            run.server.set_game_mode_at(run.idx, t, r.v(1).i());
        }
        for r in run.records.iter().filter(|r| matches!(r.op.as_str(), "give" | "givenamed" | "food" | "armor") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            match r.op.as_str() {
                "give" => {
                    let st = enchanted(r.v(2).i(), r.v(3).i(), r.v(4).i(), &r, 6, r.v(5).i() as usize);
                    player_mut(&mut run).inventory.items[r.v(1).i() as usize] = Some(st);
                }
                "givenamed" => {
                    let mut st = enchanted(r.v(2).i(), r.v(3).i(), r.v(4).i(), &r, 6, 0);
                    mc_core::anvil::set_name(&mut st, &String::from_utf16(r.units(5)).expect("a name"));
                    player_mut(&mut run).inventory.items[r.v(1).i() as usize] = Some(st);
                }
                "armor" => {
                    let st = enchanted(r.v(2).i(), 1, 0, &r, 4, r.v(3).i() as usize);
                    player_mut(&mut run).inventory.armor[r.v(1).i() as usize] = Some(st);
                }
                _ => player_mut(&mut run).food_level = r.v(1).i(),
            }
        }
        carts::apply(&mut run, t);
        // the time of day the scenario sets (`wtime i:tick l:time`) and the mobs it adds with worn pieces (D194: `mobeq i:tick
        // i:kind d:x d:y d:z f:yaw i:n (i:slot i:id i:damage i:ench i:level){n}`, ench -1: none; not initialized)
        for r in run.records.iter().filter(|r| r.op == "wtime" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            run.server.world.day_time = r.v(1).l();
        }
        for r in run.records.iter().filter(|r| r.op == "mobeq" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (kind, x, y, z, yaw) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
            let mk = match kind {
                54 => mc_core::entity::MobKind::Zombie,
                51 => mc_core::entity::MobKind::Skeleton,
                k => panic!("placed entity {k} is not known"),
            };
            let mut m = run.server.world.new_animal(mk, x, y, z);
            mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
            for k in 0..r.v(6).i() as usize {
                let o = 7 + 5 * k;
                let mut st = mc_core::item::ItemStack::new(r.v(o + 1).i(), 1, r.v(o + 2).i());
                if r.v(o + 3).i() >= 0 {
                    mc_core::world::World::item_add_enchantment(&mut st, r.v(o + 3).i(), r.v(o + 4).i());
                }
                mc_core::world::World::mob_set_equipment(&mut m, r.v(o).i() as usize, Some(st));
            }
            assert!(run.server.add_entity_at(mc_core::entity::Entity::PathMob(m), t));
        }
        // a pig the scenario adds before the tick (D194: `pig i:tick d:x d:y d:z f:yaw`, not initialized)
        for r in run.records.iter().filter(|r| r.op == "pig" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (x, y, z, yaw) = (r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f());
            let mut m = run.server.world.new_animal(mc_core::entity::MobKind::Pig, x, y, z);
            mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
            assert!(run.server.add_entity_at(mc_core::entity::Entity::PathMob(m), t));
        }
        set_identities(&mut run, k);
        if t % 100 == 0 {
            eprintln!("stage: tick {t}");
        }
        run.server.tick();
        // MinecraftServer.tick: every 900 ticks the worlds and players are saved (after the tick): the stacks' tags are
        // renamed, which the next menu update sends again
        if t % 900 == 0 {
            run.server.world.touch_saved_tags();
        }
        check(&mut run, t);
        check_world(&mut run, k);
        compare_estates(&run.records, &run.server.world, t);
        compare(&mut run, t, &[]);
        if let Some(eid) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    eprintln!("{name}: {total} packets in {ticks} ticks identical");
}
