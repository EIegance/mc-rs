//! Differential test (S4, G4): `DedicatedServer.isSpawnProtected` / `World.canModify` (oracle/golden/worldspawnprot*.golden,
//! ScenarioSpawnprot). A non-operator may not dig, use blocks or items on blocks, or empty a bucket / fill a bottle / place a lily pad /
//! use a spawn egg within `spawn-protection` blocks (Chebyshev) of the world spawn point in the overworld, unless the operator list is
//! empty, the radius is not positive or the player is an operator. The world spawn point is moved to the block a player stands on
//! (`wspawn`), the second player's stacks are `give2`. Every packet of both connections and every entity's state match the original's.

mod common;
mod stage;

use common::Ticks;
use mc_core::entity::Entity;

fn spawnprot(golden: &str, name: &str) {
    stage::run_stage(golden, 1900, name, |run, t| {
        // the records of the next tick are applied now: the probe does them between ticks
        let next = t + 1;
        let recs: Vec<_> = run.records.at_tick(next).filter(|r| matches!(r.op.as_str(), "wspawn" | "give2")).cloned().collect();
        for r in recs {
            if r.op == "wspawn" {
                run.server.world.spawn_point = (r.v(1).i(), r.v(2).i(), r.v(3).i());
            } else {
                let eid = run.server.net().players.iter().find(|p| p.name == "probe2").expect("the second player").eid;
                if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                    p.inventory.items[r.v(1).i() as usize] = Some(mc_core::item::ItemStack::new(r.v(2).i(), r.v(3).i(), r.v(4).i()));
                }
            }
        }
    });
}

#[test]
fn spawnprot_matches_oracle() {
    spawnprot("worldspawnprot.golden", "spawnprot");
}

#[test]
fn spawnprot0_matches_oracle() {
    spawnprot("worldspawnprot0.golden", "spawnprot0");
}
