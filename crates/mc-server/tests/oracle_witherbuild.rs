//! Differential test (D22x): building a wither and its first minutes (oracle/golden/worldwitherbuild.golden, ScenarioWitherbuild).
//! The client puts six T shapes of soul sand (four along x, two along z) and wither skeleton skulls on them: a complete T at difficulty
//! peaceful (nothing happens), two with a skeleton skull in the middle (nothing), and three that summon a wither, in both orientations and
//! three windows (sand above their skulls falls when they are cleared) (`SkullBlock.trySpawn`: ten blocks cleared, the wither summoned, 120 particles' draws); the withers' 220 ticks of invulnerability
//! (hit by the client: refused; the health ramp, the explosion and the global event at the end), then their heads, skulls (charged ones
//! too, after a long time without targets), targets, the wither effect, kills and block breaking against animals and other mobs; the
//! saved NBT of the first wither three times. The packets and every entity's state (with its Random) match the original's.

mod common;
mod stage;

use mc_core::entity::{Entity, MobKind};

#[test]
fn witherbuild_matches_oracle() {
    let first = mc_golden::load("worldwitherbuild.golden").iter().find(|r| r.op == "fill").cloned().expect("a fill");
    let (px, py, pz) = (first.v(0).i() + 8, first.v(1).i() + 1, first.v(2).i() + 4);
    let mut withers = 0usize;
    let mut skulls = 0usize;
    let mut charged = 0usize;
    let mut nbts = 0usize;
    stage::run_stage("worldwitherbuild.golden", 780, "witherbuild", |run, t| {
        nbts += stage::wither::check_nbt(run, t);
        let w = &mut run.server.world;
        withers = withers.max(w.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Wither && !m.base.removed)).count());
        skulls = skulls.max(w.entity_map.values().filter(|e| matches!(e, Entity::Fireball(f) if f.wither)).count());
        charged = charged.max(w.entity_map.values().filter(|e| matches!(e, Entity::Fireball(f) if f.wither && f.charged)).count());
        if t == 58 {
            // B was built at difficulty peaceful: nothing came of it
            assert_eq!(w.get_block(px, py + 1, pz + 6), 88);
            for dx in -1..=1 {
                assert_eq!(w.get_block(px + dx, py + 2, pz + 6), 144, "a skull of the peaceful T");
            }
        }
        let gone = |w: &mut mc_core::world::World, cells: &[(i32, i32, i32)], what: &str| {
            for &(x, y, z) in cells {
                assert_eq!(w.get_block(x, y, z), 0, "{what} at {x} {y} {z}");
            }
        };
        if t == 80 {
            // D (a skeleton skull in the middle) stands; A (along x) is gone: the stem, the arm and the skulls
            assert_eq!(w.get_block(px - 4, py + 2, pz + 3), 144);
            gone(w, &[(px, py, pz + 3), (px - 1, py + 1, pz + 3), (px, py + 1, pz + 3), (px + 1, py + 1, pz + 3), (px - 1, py + 2, pz + 3), (px, py + 2, pz + 3), (px + 1, py + 2, pz + 3)], "the x-axis T");
        }
        if t == 86 {
            // C (along z, the middle skull last) is gone too
            gone(w, &[(px + 4, py, pz + 3), (px + 4, py + 1, pz + 2), (px + 4, py + 1, pz + 3), (px + 4, py + 1, pz + 4), (px + 4, py + 2, pz + 2), (px + 4, py + 2, pz + 3), (px + 4, py + 2, pz + 4)], "the z-axis T");
        }
        if t == 114 {
            // F (a skeleton skull in the middle, along x) stands: three skulls
            for dx in 2..=4 {
                assert_eq!(w.get_block(px + dx, py + 2, pz + 5), 144, "a skull of the decoy F");
            }
        }
        if t == 94 {
            // E (along x, the west end last) too
            gone(w, &[(px - 3, py, pz + 6), (px - 4, py + 1, pz + 6), (px - 3, py + 1, pz + 6), (px - 2, py + 1, pz + 6), (px - 4, py + 2, pz + 6), (px - 3, py + 2, pz + 6), (px - 2, py + 2, pz + 6)], "the second x-axis T");
        }
    });
    assert!(withers >= 3, "{withers} withers");
    assert!(skulls >= 1, "{skulls} skulls");
    assert!(charged >= 1, "{charged} charged skulls");
    assert!(nbts >= 3, "{nbts} saved entities");
}
