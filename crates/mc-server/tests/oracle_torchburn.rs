//! Differential test (P9): a redstone torch that toggles eight times in 60 ticks burns out (RedstoneTorchBlock.tick) and sends
//! `random.fizz` at its block centre to the players in range (the SoundEvent packet, volume 0.5, the pitch of the torch's
//! `world.random`); its five smoke particles are not sent (ServerWorldEventListener.addParticle is empty). The toggles are
//! block sets with neighbour updates (flags 3). (oracle/golden/worldtorchburn.golden, ScenarioTorchburn.)

#[allow(dead_code)]
mod common;
use common::*;

#[test]
fn torchburn_matches_oracle() {
    let mut run = start("worldtorchburn.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off at its first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 80);
    let mut sets = 0;
    for k in 0..ticks {
        let t = k as i32 + 1;
        // the probe's block sets of this iteration, in order, before the tick (the flags are the probe's)
        for r in run.records.iter().filter(|r| r.op == "putf" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (x, y, z, id, meta, flags) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i());
            set_block_at(&mut run, t, x, y, z, id, meta, flags);
            sets += 1;
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
    }
    assert_eq!(sets, run.records.iter().filter(|r| r.op == "putf").count(), "every block set of the probe was applied");
    eprintln!("torchburn: {sets} block sets in {ticks} ticks identical");
}
