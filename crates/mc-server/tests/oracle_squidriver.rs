//! Differential test (D172, D180): squids spawned in a natural river (seed 3), pushed apart by Entity.push (addVelocity y += 0.0 turns -0.0 into +0.0). Scaffolding: natural spawning of ocelots in a jungle (oracle/golden/worldsquidriver.golden, ScenarioNaturalocelot,
//! the scaffolding of oracle_nightspawn, D133): the biome of the chunks round the player set to jungle, the spawner's pick of
//! entries pinned to the ocelot for two ticks: `OcelotEntity.canSpawn`, `initialize` (kittens), the spawner's chunk map in the
//! original's identity-hash order; both connections and every entity's state match the original's.

mod common;
use common::*;

#[test]
fn squidriver_matches_oracle() {
    let mut run = start("worldsquidriver.golden");
    run.server.world.spawn_animals = true;
    run.server.world.spawn_monsters = true;
    run.server.world.do_mob_spawning = false;
    let cal = run.records.iter().find(|r| r.op == "calendar").expect("calendar").clone();
    run.server.world.calendar = (cal.v(0).i(), cal.v(1).i());
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 300);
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
            run.server.world.day_time = 6000;
            run.server.world.difficulty = 2;
        }
        // the biomes the probe set before this tick (wbiome), and the pin of World.random's nextInt (wpin)
        for rec in run.records.iter().filter(|r| r.op == "wbiome" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (cx, cz, biome) = (rec.v(1).i(), rec.v(2).i(), rec.v(3).i());
            run.server.world.chunk_mut(cx, cz).expect("a loaded chunk").biomes.fill(biome as u8);
        }
        for rec in run.records.iter().filter(|r| r.op == "wrule" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            run.server.world.do_mob_spawning = rec.v(1).i() != 0;
        }
        for rec in run.records.iter().filter(|r| r.op == "wpin" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            run.server.world.random.pin_next_int(rec.v(1).i(), rec.v(2).i());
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
    eprintln!("naturalocelot: {total} packets in {limit} ticks identical, {entities} entities at the end");
}
