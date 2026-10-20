//! Differential test (F1-FLAT; oracle/golden/worldflatwalk.golden, ScenarioFlatwalk): a superflat world (`level-type=FLAT`,
//! `generator-settings` `2;7,2x3,2;1;village(distance=9),decoration,lake`) streaming in while a creative player flies east at 3 blocks
//! a tick for 150 ticks and hovers until tick 300. Every tick's packets (the chunk packets carry the blocks, metadata, light and biome
//! bytes of the fixed biome; the villages and lakes the flat generator's population makes) and every entity's state (the villages'
//! own villagers and golems) are compared with the original's.

mod common;
use common::*;

#[test]
fn flatwalk_matches_oracle() {
    let file = "worldflatwalk.golden";
    let records = mc_golden::load(file);
    let started = mc_core::server::start_flat(42, "2;7,2x3,2;1;village(distance=9),decoration,lake", true);
    let mut run = start_records_in(records, 42, started, "flat");
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "horsehash") {
        run.server.net().jump_hashes.insert(r.v(0).i(), r.v(1).i());
    }
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 300);
    let (mut total, mut entities) = (0usize, 0usize);
    #[allow(clippy::needless_range_loop)]
    for k in 0..ticks {
        let t = k as i32 + 1;
        for r in run.records.iter().filter(|r| r.op == "gamemode" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            run.server.set_game_mode_at(run.idx, t, r.v(1).i());
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        entities = compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        total += want_for(&run.records, t).len();
    }
    eprintln!("{file}: {total} packets in {ticks} ticks identical, {entities} entities at the end");
}
