//! Differential test (S2): natural monster spawning at night (the nightspawn scenario, D133) at difficulty peaceful, easy and hard, nothing pinned
//! (oracle/golden/worldnatdiff<N>.golden, ScenarioNatdiff): the spawner's `canSpawn` and `initialize` with the regional difficulty, placed
//! slimes / spider / enderman, a second player watching; both connections and every entity's state match the original's.

mod common;
use common::*;

fn run_natdiff(golden: &str, name: &str) {
    let mut run = start(golden);
    run.server.world.spawn_animals = false;
    run.server.world.spawn_monsters = true;
    let cal = run.records.iter().find(|r| r.op == "calendar").expect("calendar").clone();
    run.server.world.calendar = (cal.v(0).i(), cal.v(1).i());
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 890);
    let orders: Vec<mc_golden::Record> = run.records.iter().filter(|r| r.op == "spawnorder").cloned().collect();
    assert_eq!(orders.len(), ticks - 1);
    let limit = std::env::var("NIGHT_TICKS").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(ticks - 1);
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    let mut entities = 0usize;
    #[allow(clippy::needless_range_loop)]
    for k in 0..limit {
        let t = k as i32 + 1;
        if t == 1 {
            // setTimeOfDay(13800) and difficulty 2 before the first tick
            run.server.world.day_time = 13800;
            run.server.world.difficulty = run.records.iter().find(|r| r.op == "hdiff").expect("hdiff").v(1).i();
        }
        // the probe's placed mobs (mobat records), before their tick
        for r in run.records.iter().filter(|r| r.op == "mobat" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (kind, x, y, z, yaw, size) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f(), r.v(6).i());
            let w = &mut run.server.world;
            let mut m = match kind {
                55 => w.new_slime(x, y, z),
                52 => w.new_animal(mc_core::entity::MobKind::Spider, x, y, z),
                58 => w.new_enderman(x, y, z),
                other => panic!("placed entity {other} is not known"),
            };
            if size > 0 {
                mc_core::world::World::slime_set_size(&mut m, size);
            }
            mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
            assert!(run.server.add_entity_at(mc_core::entity::Entity::PathMob(Box::new(m)), t));
        }
        if t == 2 {
            // the iron sword in the first slot, as the probe gives it
            let eid = run.eid;
            if let Some(mc_core::entity::Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                p.inventory.items[0] = Some(mc_core::item::ItemStack::new(267, 1, 0));
            }
        }
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            let eid = run.server.net().players[i].eid;
            for r in run.records.iter().filter(|r| r.op == "clientpkt2").cloned().collect::<Vec<_>>() {
                run.server.queue_incoming(i, r.v(0).i(), r.bytes(1).to_vec());
            }
            second = Some((i, eid));
        }
        // the probe's box and its opening, set (flags 2) before the tick they are recorded at
        for r in run.records.iter().filter(|r| r.op == "wfill" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            for x in r.v(1).i()..=r.v(4).i() {
                for y in r.v(2).i()..=r.v(5).i() {
                    for z in r.v(3).i()..=r.v(6).i() {
                        set_block_at(&mut run, t, x, y, z, r.v(7).i(), 0, 2);
                    }
                }
            }
        }
        let o = &orders[k];
        run.server.world.spawn_identity_override =
            Some((0..(o.tokens.len() - 1) / 3).map(|j| ((o.v(1 + 3 * j).i(), o.v(2 + 3 * j).i()), o.v(3 + 3 * j).i())).collect());
        set_identities(&mut run, k);
        run.server.tick();
        // MinecraftServer.tick: every 900 ticks the worlds are saved (after the tick; the golden stops short of it, its
        // identity hashes are not reproducible past the first save)
        if t % 900 == 0 {
            run.server.world.touch_saved_tags();
        }
        check_world(&mut run, k);
        entities = compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        if let Some((_, eid)) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    eprintln!("{name}: {total} packets in {limit} ticks identical, {entities} entities at the end");
}

#[test]
fn natdiff0_matches_oracle() {
    run_natdiff("worldnatdiff0.golden", "natdiff0");
}

#[test]
fn natdiff1_matches_oracle() {
    run_natdiff("worldnatdiff1.golden", "natdiff1");
}

#[test]
fn natdiff3_matches_oracle() {
    run_natdiff("worldnatdiff3.golden", "natdiff3");
}
