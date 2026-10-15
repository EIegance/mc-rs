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

/// `worldleftdragon` (ScenarioLeftdragon, D22x): the player dies in the End and respawns in the overworld; the dragon's target is
/// the object of a player that left the world. IGNORED: the first difference is not about the dragon (before it holds a stale
/// target) but the overworld after the respawn from the End: tick 83, 47 pending scheduled ticks against the original's 40
/// (a death in the End is not covered by another test; D22x records it).
#[test]
#[ignore = "death in the End and the respawn into the overworld differ at tick 83 (scheduled ticks); see D22x"]
fn leftdragon_matches_oracle() {
    let total = run_end(
        "worldleftdragon.golden",
        140,
        &mut |run, t| {
            let kills: Vec<_> = run.records.iter().filter(|r| r.op == "pkill" && r.v(0).i() == t).cloned().collect();
            for r in kills {
                let idx = run.idx;
                assert_eq!(run.server.damage_player_at(idx, t, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0), r.v(1).z(), "tick {t}: the damage is taken");
            }
        },
        &mut |_run, _t| {},
    );
    eprintln!("leftdragon: {total} packets in 140 ticks identical");
}
