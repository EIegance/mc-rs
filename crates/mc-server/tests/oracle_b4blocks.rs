//! Differential test (B4): nether portal blocks where vanilla never puts them (`b4blocks`: ScenarioB4blocks): across a chunk border, at the
//! world's bottom and top, in columns of five, lone, on stone, in a field of four sections at hard difficulty (zombie pigmen from the
//! random ticks), and what `PortalBlock.neighborChanged` removes when an obsidian block is broken or a stone block is set beside them.
//! Every packet, the cells watched, the entities and Randoms of all three worlds match the original's (oracle/golden/worldb4blocks.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4blocks_matches_oracle() {
    let mut pigmen = std::collections::BTreeSet::new();
    let seen = run_dims("worldb4blocks.golden", 400, &mut |_run, _t| {}, &mut |run, _t| {
        for e in run.server.world.entity_map.values() {
            if let mc_core::entity::Entity::PathMob(m) = e {
                if m.kind == mc_core::entity::MobKind::ZombiePigman {
                    pigmen.insert(m.base.network_id);
                }
            }
        }
    });
    eprintln!("b4blocks: {seen:?}, pigmen {pigmen:?}");
    assert!(!pigmen.is_empty(), "no zombie pigman came out of the portal field");
    eprintln!("b4blocks: {} packets in 400 ticks identical", seen.packets);
}
