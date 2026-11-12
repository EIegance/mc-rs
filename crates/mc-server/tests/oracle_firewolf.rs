//! Differential test (parity audit, combat): a dispenser's fire charge hits a wild wolf (oracle/golden/worldfirewolf.golden,
//! ScenarioFirewolf). The shooterless fireball is its own attacker: not a player, not an arrow, so the wolf halves the damage
//! (`(5 + 1) / 2 = 3`). Three pulses; the packets of both connections and every entity's state match the original's.

mod common;
use mc_core::entity::{Entity, MobKind};
#[path = "common/d164.rs"]
mod d164;

#[test]
fn firewolf_matches_oracle() {
    let mut lowest = f32::MAX;
    let before = |run: &mut common::Run, t: i32| {
        for r in run.records.at_tick(t).filter(|r| matches!(r.op.as_str(), "dset" | "dpin") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (x, y, z) = (r.v(1).i(), r.v(2).i(), r.v(3).i());
            if r.op == "dpin" {
                run.server.world.pin_dispenser_random(x, y, z, r.v(4).l());
            } else {
                let st = mc_core::item::ItemStack::new(r.v(5).i(), r.v(6).i(), r.v(7).i());
                run.server.world_edit_at(t, |w| w.dispenser_set_item(x, y, z, r.v(4).i(), st));
            }
        }
    };
    let after = |run: &mut common::Run, _t: i32| {
        for e in run.server.world.entity_map.values() {
            if let Entity::PathMob(m) = e {
                if m.kind == MobKind::Wolf {
                    lowest = lowest.min(m.living.health);
                }
            }
        }
    };
    d164::run_scenario("worldfirewolf.golden", 100, "firewolf", d164::Hooks { before: Box::new(before), after: Box::new(after) });
    assert!(lowest < 8.0, "the wolf was hurt by a fire charge (lowest health {lowest})");
}
