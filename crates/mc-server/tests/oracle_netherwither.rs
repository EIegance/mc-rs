//! Differential test (D158): wither skeletons. In the Nether `SkeletonEntity.initialize` makes four in five skeletons wither
//! skeletons (type 1, a stone sword, 0.72 x 2.34, immune to fire); they walk up to the player and hit him, which adds the
//! wither effect (1 damage every 40 ticks for 200), and die under his sword dropping coal (arrows for a plain skeleton) and bones.
//! Every packet the player is sent, his state, and the entities of both worlds match the original's
//! (oracle/golden/worldnetherwither.golden, ScenarioNetherwither).

mod common;
use common::nether::run_nether;
use mc_core::entity::{Entity, MobKind};

#[test]
fn netherwither_matches_oracle() {
    let mut withers = std::collections::HashSet::new();
    let mut plain = std::collections::HashSet::new();
    let mut effect = false;
    let (total, in_nether) = run_nether("worldnetherwither.golden", 440, &["built", "found"], &mut |run, _t| {
        run.server.with_nether(|w| {
            for e in w.entity_map.values() {
                if let Entity::PathMob(m) = e {
                    if m.kind == MobKind::Skeleton {
                        if m.skeleton_type == 1 {
                            withers.insert(m.base.network_id);
                        } else {
                            plain.insert(m.base.network_id);
                        }
                    }
                }
                if let Entity::Player(p) = e {
                    effect |= p.living.has_effect(20);
                }
            }
        });
    });
    assert!(!withers.is_empty() && effect, "{} wither skeletons, {} plain, wither effect on the player: {effect}", withers.len(), plain.len());
    eprintln!("netherwither: {total} packets in 440 ticks identical ({in_nether} ticks in the Nether, {} wither skeletons, {} plain)", withers.len(), plain.len());
}
