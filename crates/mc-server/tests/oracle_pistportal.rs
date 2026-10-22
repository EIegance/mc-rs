//! Differential test (the piston-moved entities' `Entity.move` tail, nether portal; oracle/golden/worldpistportal.golden, ScenarioPistportal): a piston's
//! head pushes a primed TNT, falling sand, a firework rocket, an arrow, an item, an experience orb and a burning TNT into a nether portal block
//! (`MovingBlockEntity.moveEntities` -> `Entity.move` -> `PortalBlock.onEntityCollision`); the ones with a base tick change dimension in their next
//! tick. The entities of both worlds, the Nether's additions and every packet the player in the Nether is sent match the original's.

mod common;
use common::nether::run_nether;

#[test]
fn pistportal_matches_oracle() {
    let mut adds: std::collections::BTreeMap<&'static str, usize> = Default::default();
    let (total, in_nether) = run_nether("worldpistportal.golden", 260, &["built", "found", "cached", "cached", "cached", "cached", "cached"], &mut |run, _t| {
        run.server.with_nether(|w| {
            for (_, kind) in &w.entity_add_log {
                *adds.entry(kind).or_default() += 1;
            }
        });
    });
    eprintln!("pistportal: additions to the Nether by kind {adds:?}");
    eprintln!("pistportal: {total} packets in 260 ticks identical ({in_nether} ticks in the Nether)");
}
