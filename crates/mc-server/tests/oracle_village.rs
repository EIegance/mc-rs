//! Differential test (D150): villagers in a village built beside the player (five huts with doors, six villagers of the
//! five professions): the village collection (doors found around the villagers, the village's centre, radius and
//! population, every tick), the villagers' goals and navigation (wandering, opening and closing doors, going indoors
//! at dusk, looking at the players and each other, mating and playing), the sounds and entity events; a second player
//! (joined at 40) watches; both connections and every entity's state match the original's (oracle/golden/worldvillage*.golden,
//! ScenarioVillage / ScenarioVillagenight).

mod common;
use common::*;
use mc_core::entity::Entity;

fn run_village(file: &str, ticks_wanted: usize, time_of_day: Option<i64>) {
    let mut run = start(file);
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, ticks_wanted);
    let limit = std::env::var("VILLAGE_TICKS").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(ticks);
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    #[allow(clippy::needless_range_loop)]
    for k in 0..limit {
        let t = k as i32 + 1;
        if t == 1 {
            if let Some(d) = time_of_day {
                run.server.world.day_time = d;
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
        // the village collection as the original had it before this tick
        let want = run.records.iter().find(|r| r.op == "villages" && r.v(0).i() == t).expect("villages record").clone();
        let w = &run.server.world;
        let have: Vec<i32> = std::iter::once(w.villages.list.len() as i32)
            .chain(w.villages.list.iter().flat_map(|&v| {
                let v = &w.villages.arena[v];
                [v.center.0, v.center.1, v.center.2, v.radius, v.doors.len() as i32, v.population_size]
            }))
            .collect();
        let wanted: Vec<i32> = (1..want.tokens.len()).map(|i| want.v(i).i()).collect();
        assert_eq!(have, wanted, "tick {t}: the villages (count, then centre, radius, doors, population each)");
        // the probe's building (flags 2, in order), before the tick it is recorded at
        for r in run.records.iter().filter(|r| r.op == "wfill" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let w = &mut run.server.world;
            for x in r.v(1).i()..=r.v(4).i() {
                for y in r.v(2).i()..=r.v(5).i() {
                    for z in r.v(3).i()..=r.v(6).i() {
                        w.set_block_with_metadata(x, y, z, r.v(7).i(), r.v(8).i(), 2);
                    }
                }
            }
        }
        // the villagers placed
        for r in run.records.iter().filter(|r| r.op == "vil" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (prof, x, y, z, yaw) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
            let w = &mut run.server.world;
            let mut m = w.new_villager(prof, x, y, z);
            mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
            assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
        }
        // a villager removed by the probe (Entity.remove(): flagged dead, the world drops it in its pass; variant leftvillager)
        for r in run.records.iter().filter(|r| r.op == "mkill" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let nid = r.v(1).i();
            let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).expect("the mob to remove").0;
            run.server.world.entity_map.get_mut(&id).expect("the mob").base_mut().removed = true;
        }
        // the zombie in its pen (variant villageflee)
        for r in run.records.iter().filter(|r| r.op == "zom" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (x, y, z, yaw) = (r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f());
            let w = &mut run.server.world;
            let mut m = w.new_animal(mc_core::entity::MobKind::Zombie, x, y, z);
            mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
            assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        if std::env::var("VILLAGE_DEBUG").is_ok() {
            for e in run.server.world.entities() {
                if let Entity::PathMob(m) = e {
                    eprintln!(
                        "dbg {t} {} {:?} seed {} target {:?} active {:?} tgt {:?} nav {:?} pos {:.3} {:.3} {:.3}",
                        m.base.network_id,
                        m.kind,
                        m.living.random.internal_seed(),
                        m.mob.attack_target,
                        m.goals.active.iter().map(|&i| format!("{:?}", m.goals.goals[i].1).chars().take(24).collect::<String>()).collect::<Vec<_>>(),
                        m.targets.active,
                        m.nav.path.as_ref().map(|p| (p.current, p.length)),
                        m.base.x,
                        m.base.y,
                        m.base.z
                    );
                }
            }
        }
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        if let Some((_, eid)) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    eprintln!("{file}: {total} packets in {limit} ticks identical");
}

#[test]
fn village_matches_oracle() {
    run_village("worldvillage.golden", 880, None);
}

#[test]
fn village_night_matches_oracle() {
    run_village("worldvillagenight.golden", 800, Some(12600));
}

#[test]
fn village_mate_matches_oracle() {
    run_village("worldvillagemate.golden", 880, None);
}

#[test]
fn village_flee_matches_oracle() {
    run_village("worldvillageflee.golden", 880, Some(12600));
}

/// `worldleftvillager` (ScenarioLeftvillager): the mate of a mating villager leaves the world; the mating goal goes on with it.
#[test]
fn village_left_mate_matches_oracle() {
    run_village("worldleftvillager.golden", 880, None);
}
