//! Differential test (D22x): building a wither and its first minutes (oracle/golden/worldwitherbuild.golden, ScenarioWitherbuild).
//! The client puts three T shapes of soul sand (an x-axis one, a z-axis one and a decoy with a skeleton skull in the middle) and
//! wither skeleton skulls on them: `SkullBlock.trySpawn` in both orientations (ten blocks cleared, the wither summoned, 120
//! particles' draws), nothing for the decoy; the withers' 220 ticks of invulnerability (the health ramp, the explosion and the
//! global event at the end), then their heads, skulls, targets, the wither effect, kills and block breaking against animals and
//! other mobs. The packets and every entity's state (with its Random) match the original's.

mod common;
mod stage;

use mc_core::entity::{Entity, MobKind};

#[test]
fn witherbuild_matches_oracle() {
    let first = mc_golden::load("worldwitherbuild.golden").iter().find(|r| r.op == "fill").cloned().expect("a fill");
    let (px, py, pz) = (first.v(0).i() + 8, first.v(1).i() + 1, first.v(2).i() + 4);
    let mut withers = 0usize;
    let mut skulls = 0usize;
    stage::run_stage("worldwitherbuild.golden", 400, "witherbuild", |run, t| {
        let w = &mut run.server.world;
        withers = withers.max(w.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Wither && !m.base.removed)).count());
        skulls = skulls.max(w.entity_map.values().filter(|e| matches!(e, Entity::Fireball(f) if f.wither)).count());
        if t == 53 {
            // the x-axis T is gone: the stem, the arm and the skulls
            for (x, y, z) in [(px, py, pz + 3), (px - 1, py + 1, pz + 3), (px, py + 1, pz + 3), (px + 1, py + 1, pz + 3), (px - 1, py + 2, pz + 3), (px, py + 2, pz + 3), (px + 1, py + 2, pz + 3)] {
                assert_eq!(w.get_block(x, y, z), 0, "the x-axis T at {x} {y} {z}");
            }
            // the decoy stays: sand and three skulls
            assert_eq!(w.get_block(px, py + 1, pz + 6), 88);
            assert_eq!(w.get_block(px, py + 2, pz + 6), 144);
        }
    });
    assert!(withers >= 2, "{withers} withers");
    assert!(skulls >= 1, "{skulls} skulls");
}
