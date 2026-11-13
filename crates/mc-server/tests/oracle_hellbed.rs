//! Differential test (parity, `BedBlock.use`: `dimension.hasSpawnPoint() && getBiome(x, z) != Biome.HELL`): in a superflat OVERWORLD
//! whose biome is Hell (`2;7,60x20;8`, glass all the way up) a bed explodes like one in the Nether - both halves removed, a power-5
//! blast with fire - instead of letting the player sleep. Every packet, the player's state and the blocks match the original's
//! (oracle/golden/worldhellbed.golden, ScenarioHellbed).

mod common;
use common::*;

#[test]
fn hellbed_matches_oracle() {
    let file = "worldhellbed.golden";
    let records = mc_golden::load(file);
    let beds: Vec<(i32, i32, i32)> = records.iter().filter(|r| r.op == "bset" && r.v(4).i() == 26).map(|r| (r.v(1).i(), r.v(2).i(), r.v(3).i())).collect();
    assert_eq!(beds.len(), 4);
    let started = mc_core::server::start_flat(42, "2;7,60x20;8", true);
    let mut run = start_records_in(records, 42, started, "flat");
    run.server.world.do_mob_spawning = false;
    // (the probe turns doTileDrops off at tick 1: the bed's foot drops no item)
    run.server.world.game_rules.set("doTileDrops", "false");
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 30);
    let (mut total, mut entities) = (0usize, 0usize);
    #[allow(clippy::needless_range_loop)]
    for k in 0..ticks {
        let t = k as i32 + 1;
        for r in run.records.iter().filter(|r| r.op == "gamemode" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            run.server.set_game_mode_at(run.idx, t, r.v(1).i());
        }
        for r in run.records.iter().filter(|r| r.op == "bset" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (x, y, z, id, meta, flags) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i());
            run.server.world_edit_at(t, |w| {
                w.set_block_with_metadata(x, y, z, id, meta, flags);
            });
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        entities = compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        total += want_for(&run.records, t).len();
    }
    let left: Vec<i32> = beds.iter().map(|&(x, y, z)| run.server.world.get_block(x, y, z)).collect();
    assert_eq!(&left[..2], &[0, 0], "the clicked bed's two halves are gone: {left:?}");
    eprintln!("{file}: {total} packets in {ticks} ticks identical, {entities} entities at the end");
}
