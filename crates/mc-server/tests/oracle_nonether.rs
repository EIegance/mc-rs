//! Differential test (S4): `allow-nether=false` (oracle/golden/worldnonether.golden, ScenarioNonether). `MinecraftServer.tickWorlds` ticks the
//! Nether only when it is allowed, and `Entity.baseTick` leaves `inPortal` set and takes nobody through a portal: a player and a pig stand in
//! a lit portal for 200 ticks and stay in the overworld; every packet, the player's state, the entities' states and the Nether's own state
//! (never ticked) match the original's.

mod common;
mod stage;

#[test]
fn nonether_matches_oracle() {
    stage::run_stage_with(
        "worldnonether.golden",
        220,
        "nonether",
        |run| {
            let nether_random = run.records.iter().find(|r| r.op == "netherrandom").expect("netherrandom").v(0).l();
            run.server.enable_nether(3, nether_random, common::TICK_LCG, common::TICK_SOUND_COOLDOWN);
            run.server.net().nether_allowed = false;
            run.server.world.nether_allowed = false;
            run.server.with_nether(|w| w.nether_allowed = false);
            // the chunk the probe loaded in the Nether (`nload i:cx i:cz`)
            for r in run.records.iter().filter(|r| r.op == "nload").cloned().collect::<Vec<_>>() {
                run.server.with_nether(|w| w.load_chunk(r.v(0).i(), r.v(1).i()));
            }
            // the block the probe set there (`nfill i:tick x0 y0 z0 x1 y1 z1 id`, flags 2)
            for r in run.records.iter().filter(|r| r.op == "nfill").cloned().collect::<Vec<_>>() {
                run.server.with_nether(|w| w.set_block_with_metadata(r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(7).i(), 0, 2));
            }
        },
        |run, t| {
            // the Nether as the probe saw it before the next tick
            if let Some(s) = run.records.iter().find(|r| r.op == "nstate" && r.v(0).i() == t).cloned() {
                run.server.with_nether(|w| {
                    assert_eq!(w.random.internal_seed(), s.v(1).l(), "tick {t}: the Nether's World.random");
                    assert_eq!(w.scheduled_ticks().count() as i32, s.v(2).i(), "tick {t}: the Nether's pending scheduled ticks");
                    assert_eq!(w.random_tick_lcg, s.v(3).i(), "tick {t}: the Nether's randomTickLCG");
                });
            }
            // the player never left the overworld
            let net = run.server.net();
            assert_eq!(net.players[0].dim, 0, "tick {t}: the player's dimension");
            stage::compare_pstate(run, t);
        },
    );
}
