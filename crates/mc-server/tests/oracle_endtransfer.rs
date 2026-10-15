//! Differential test (D22x): entities touching an end portal block (`endtransfer`: ScenarioEndtransfer). An item, a pig, an
//! experience orb, a boat, a minecart, a firework rocket, a falling block, primed TNT and an arrow are made over a patch of end
//! portal blocks in the overworld: `EndPortalBlock.onEntityCollision` calls `changeDimension(1)` in the middle of their move (the
//! End's forced spawn point, the End's `PortalForcer`, a copy from the NBT). Every packet, the player's state, and the entities and
//! Randoms of both worlds match the original's (oracle/golden/worldendtransfer.golden).

mod common;
use common::end::{player_of, run_end};
use mc_core::entity::Entity;

#[test]
fn endtransfer_matches_oracle() {
    let mut in_end = 0;
    let mut kinds = std::collections::BTreeSet::new();
    let total = run_end(
        "worldendtransfer.golden",
        200,
        &mut |_run, _t| {},
        &mut |run, _t| {
            if player_of(run).base.dimension == 1 {
                in_end += 1;
            }
            run.server.with_end(|w| {
                for e in w.entity_map.values() {
                    if !e.base().removed {
                        kinds.insert(match e {
                            Entity::Item(_) => "item",
                            Entity::PathMob(m) if m.kind == mc_core::entity::MobKind::Pig => "pig",
                            Entity::XpOrb(_) => "orb",
                            Entity::Boat(_) => "boat",
                            Entity::Minecart(_) => "minecart",
                            Entity::Firework(_) => "firework",
                            Entity::FallingBlock(_) => "falling",
                            Entity::PrimedTnt(_) => "tnt",
                            Entity::Arrow(_) => "arrow",
                            _ => continue,
                        });
                    }
                }
            });
        },
    );
    eprintln!("endtransfer: kinds seen in the End {kinds:?}");
    eprintln!("endtransfer: {total} packets in 200 ticks identical ({in_end} ticks in the End)");
}
