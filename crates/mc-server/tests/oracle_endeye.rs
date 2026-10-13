//! Differential test (D163): eyes of ender. A player throws an eye (`EnderEyeItem.startUsing`: `findNearestStructure("Stronghold")`
//! and the flight of the `EnderEyeEntity`, its drop or its break after 80 ticks), inserts eyes into the twelve frames of a ring
//! (`EnderEyeItem.useOn`: the completeness check, the nine portal blocks), uses eyes on frames, stone and portal blocks, and
//! tries to throw while looking at a frame. Every packet, the player's state and the entities of the overworld and the End match
//! the original's (oracle/golden/worldendeye.golden, ScenarioEndeye).

mod common;
use common::end::run_end;
use mc_core::entity::Entity;

#[test]
fn endeye_matches_oracle() {
    let mut eyes_seen = std::collections::HashSet::new();
    let total = run_end(
        "worldendeye.golden",
        200,
        &mut |_run, _t| {},
        &mut |run, _t| {
            for e in run.server.world.entity_map.values() {
                if let Entity::EnderEye(e) = e {
                    eyes_seen.insert(e.base.network_id);
                }
            }
        },
    );
    assert!(eyes_seen.len() >= 2, "the eyes thrown: {eyes_seen:?}");
    eprintln!("endeye: {total} packets in 200 ticks identical ({} eyes)", eyes_seen.len());
}
