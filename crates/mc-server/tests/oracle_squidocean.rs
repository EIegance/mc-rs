//! Differential test (P1): water creatures around a standing player on seed 3 (the spawn area borders the sea) over 890
//! ticks, spawn-animals on, monsters off: the squid cap (`5 * chunks / 256`, the count taken once per tick, so one tick
//! overshoots by whole groups), the group spawns and `checkDespawn` (128 blocks at once; 32 blocks after 600 ticks, 1 in
//! 800), bats and the animals every 400 ticks; the spawner's chunk map uses the original's identity hashes (`spawnorder`,
//! recorded after each tick, so the last tick is not run); the connection and every entity's state and NBT match the
//! original's (oracle/golden/worldsquidocean.golden, ScenarioSquidocean).

mod common;
use common::*;

#[test]
fn squidocean_matches_oracle() {
    let mut run = start("worldsquidocean.golden");
    run.server.world.spawn_animals = true;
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
    let limit = std::env::var("SQUID_TICKS").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(ticks - 1);
    let mut total = 0usize;
    let mut entities = 0usize;
    // the census: the most squid at once and how many were ever added / removed (a tick's count against the cap)
    let (mut peak, mut last, mut added, mut removed) = (0usize, 0usize, 0usize, 0usize);
    #[allow(clippy::needless_range_loop)]
    for k in 0..limit {
        let t = k as i32 + 1;
        let o = &orders[k];
        run.server.world.spawn_identity_override =
            Some((0..(o.tokens.len() - 1) / 3).map(|j| ((o.v(1 + 3 * j).i(), o.v(2 + 3 * j).i()), o.v(3 + 3 * j).i())).collect());
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        entities = compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        let squid = run.server.world.entities().filter(|e| matches!(e, mc_core::entity::Entity::PathMob(m) if m.kind == mc_core::entity::MobKind::Squid)).count();
        peak = peak.max(squid);
        added += squid.saturating_sub(last);
        removed += last.saturating_sub(squid);
        last = squid;
        total += want_for(&run.records, t).len();
    }
    eprintln!("squidocean: {total} packets in {limit} ticks identical, {entities} entities at the end; squid peak {peak}, +{added} -{removed}, {last} at the end");
    if limit == ticks - 1 {
        // the original's census (the run above is identical to it): whole groups overshoot the cap of 5, some squid despawn
        assert_eq!((peak, added, removed, last), (20, 26, 6, 20), "the squid census");
    }
}
