//! Differential test (F1-FLAT; oracle/golden/worldflatslime.golden, ScenarioFlatslime): the slimes of a default superflat world.
//! `SlimeEntity.canSpawn` lets a slime through in a FLAT world only on a draw of `nextInt(4) == 1`; the probe runs 400 ticks of free
//! mob spawning by day (no other monster passes its light check) round a creative player standing still, with the spawner's chunk map
//! in the original's identity-hash order. The packets and every entity's state match the original's.

mod common;
use common::*;

#[test]
fn flatslime_matches_oracle() {
    let file = "worldflatslime.golden";
    let records = mc_golden::load(file);
    let started = mc_core::server::start_flat(42, "", true);
    let mut run = start_records_in(records, 42, started, "flat");
    run.server.world.spawn_animals = false;
    run.server.world.spawn_monsters = true;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 400);
    let orders: Vec<mc_golden::Record> = run.records.iter().filter(|r| r.op == "spawnorder").cloned().collect();
    assert_eq!(orders.len(), ticks - 1);
    let (mut total, mut entities) = (0usize, 0usize);
    let mut kinds: std::collections::BTreeMap<String, usize> = Default::default();
    #[allow(clippy::needless_range_loop)]
    for k in 0..ticks - 1 {
        let t = k as i32 + 1;
        if t == 1 {
            // setTimeOfDay(6000) and difficulty 1 before the first tick
            run.server.world.day_time = 6000;
            run.server.world.difficulty = 1;
        }
        for r in run.records.iter().filter(|r| r.op == "gamemode" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            run.server.set_game_mode_at(run.idx, t, r.v(1).i());
        }
        let o = &orders[k];
        run.server.world.spawn_identity_override =
            Some((0..(o.tokens.len() - 1) / 3).map(|j| ((o.v(1 + 3 * j).i(), o.v(2 + 3 * j).i()), o.v(3 + 3 * j).i())).collect());
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        entities = compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        for e in run.server.world.entity_map.values() {
            if let mc_core::entity::Entity::PathMob(m) = e {
                *kinds.entry(format!("{:?}", m.kind)).or_default() += 1;
            }
        }
        total += want_for(&run.records, t).len();
    }
    eprintln!("{file}: {total} packets in {} ticks identical, {entities} entities at the end; kinds seen (entity-ticks) {kinds:?}", ticks - 1);
    assert!(kinds.contains_key("Slime"), "a run without a slime proves nothing: {kinds:?}");
}
