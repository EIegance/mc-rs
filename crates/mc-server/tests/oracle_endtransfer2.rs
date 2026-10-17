//! Differential test (P13b): mobs through an end portal (`endtransfer2`: ScenarioEndtransfer2). A bat (the end-portal path of
//! `bat_tick`), a pig and a bat with health 0 (a mob in its death throes is not `isAlive()`: `PlayerManager.changeDimension` neither
//! adds it to the End nor builds the platform for it, only the copy made from its NBT arrives) and a live pig are made over a patch of end
//! portal blocks in the overworld. Every packet, the player's state, and the entities and Randoms of both worlds match the original's
//! (oracle/golden/worldendtransfer2.golden).

mod common;
use common::end::run_end;

#[test]
fn endtransfer2_matches_oracle() {
    let mut adds: std::collections::BTreeMap<&'static str, usize> = Default::default();
    let total = run_end(
        "worldendtransfer2.golden",
        150,
        &mut |_run, _t| {},
        &mut |run, _t| {
            run.server.with_end(|w| {
                for (_, kind) in &w.entity_add_log {
                    *adds.entry(kind).or_default() += 1;
                }
            });
        },
    );
    eprintln!("endtransfer2: additions to the End by kind {adds:?}");
    // the bat and the live pig: the old object and its copy; the dying pig and bat: the copy only
    assert_eq!(adds.get("Bat"), Some(&3), "bats added to the End");
    // (and the ender dragon the End makes when the player arrives)
    assert_eq!(adds.get("PathMob"), Some(&4), "pigs and the dragon added to the End");
    eprintln!("endtransfer2: {total} packets in 150 ticks identical");
}
