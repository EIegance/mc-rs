//! Differential test (D22x): a wither fight (oracle/golden/worldwitherfight.golden, ScenarioWitherfight). A wither (300 health, no
//! summoning) against a player in iron armour and a handful of mobs at hard difficulty: the heads' targets and skulls (charged ones
//! too), the wither effect, the arrows (one that hurts, those that bounce off the wither at half health), the sword, the block
//! breaking after it was hurt, its death (the nether star, the experience). The packets and every entity's state (with its Random)
//! match the original's.

mod common;
mod stage;

use mc_core::entity::{Entity, MobKind};

#[test]
fn witherfight_matches_oracle() {
    let mut seen = false;
    let mut dead = false;
    let mut star = false;
    let mut skulls = 0usize;
    let mut nbts = 0usize;
    stage::run_stage("worldwitherfight.golden", 380, "witherfight", |run, t| {
        nbts += stage::wither::check_nbt(run, t);
        let w = &run.server.world;
        let alive = w.entity_map.values().any(|e| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Wither && !m.base.removed));
        seen |= alive;
        if seen && !alive {
            dead = true;
        }
        star |= w.entity_map.values().any(|e| matches!(e, Entity::Item(i) if i.stack.id == 399));
        skulls = skulls.max(w.entity_map.values().filter(|e| matches!(e, Entity::Fireball(f) if f.wither)).count());
    });
    assert!(seen && skulls >= 1, "seen {seen}, skulls {skulls}");
    assert!(dead && star, "dead {dead}, star {star}");
    assert!(nbts >= 3, "{nbts} saved entities");
}
