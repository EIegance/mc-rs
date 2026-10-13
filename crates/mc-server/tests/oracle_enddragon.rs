//! Differential test (D163): the dragon fight and the way out. The player, invulnerable and armed, hits the parts of an ender dragon
//! put next to the End platform with one health (the damage goes through the part, the dragon turns away; its death lasts 200
//! ticks: experience, the global sound, the exit portal and the egg), steps on the exit portal (the credits' game event), answers
//! with the respawn request and is back in the overworld with everything it had. Every packet, the player's state and the
//! entities, the dragon's fields and the Randoms of both worlds match the original's (oracle/golden/worldenddragon.golden,
//! ScenarioEnddragon).

mod common;
use common::end::{player_of, run_end};
use mc_core::entity::{Entity, MobKind};

#[test]
fn enddragon_matches_oracle() {
    let mut dead = false;
    let mut portal = false;
    let mut egg = false;
    let mut back = false;
    let total = run_end(
        "worldenddragon.golden",
        300,
        &mut |_run, _t| {},
        &mut |run, _t| {
            run.server.with_end(|w| {
                // (reading a block of an unloaded chunk would generate it: only the loaded ones are looked at)
                if !dead && !w.entity_map.values().any(|e| matches!(e, Entity::PathMob(m) if m.kind == MobKind::EnderDragon && !m.base.removed)) {
                    dead = true;
                }
                if dead && w.is_chunk_loaded_at(6, 0) {
                    for x in 90..110 {
                        for z in -5..15 {
                            if w.get_block(x, 64, z) == 119 {
                                portal = true;
                            }
                            if w.get_block(x, 68, z) == 122 {
                                egg = true;
                            }
                        }
                    }
                }
            });
            let dim = run.server.net().players[run.idx].dim;
            if dim == 0 && player_of(run).base.dimension == 0 {
                back = true;
            }
        },
    );
    assert!(dead && portal && egg && back, "dead {dead}, portal {portal}, egg {egg}, back {back}");
    eprintln!("enddragon: {total} packets in 300 ticks identical");
}
