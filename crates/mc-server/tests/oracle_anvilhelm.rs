//! Differential test (B4c): an anvil falling on living entities that wear a helmet (`anvilhelm`: ScenarioAnvilhelm). The helmet takes
//! `(int)(amount * 4.0F + random.nextFloat() * amount * 2.0F)` of wear (it may break) before the invulnerability timer is looked at,
//! and the blow is three quarters of the damage; both connections, every entity's state and the player's state match the original's
//! (oracle/golden/worldanvilhelm.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

use mc_core::entity::Entity;
use mc_core::item::ItemStack;

/// The stack of a `mhelm` / `phelm` record: id, damage, enchantment id (-1: none), level.
fn helmet(id: i32, damage: i32, ench: i32, lvl: i32) -> ItemStack {
    let mut s = ItemStack::new(id, 1, damage);
    if ench >= 0 {
        mc_core::enchant::add_enchantment(&mut s, ench, lvl);
    }
    s
}

#[test]
fn anvilhelm_matches_oracle() {
    let hooks = d164::Hooks {
        before: Box::new(|run, t| {
            let mobs: Vec<_> = run.records.iter().filter(|r| r.op == "mhelm" && r.v(0).i() == t).cloned().collect();
            for r in mobs {
                let (nid, st) = (r.v(1).i(), helmet(r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i()));
                let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).map(|(id, _)| id).expect("the mob");
                match run.server.world.entity_map.get_mut(&id) {
                    Some(Entity::PathMob(m)) => mc_core::world::World::mob_set_equipment(m, 4, Some(st)),
                    Some(Entity::Bat(b)) => b.living.equipment[4] = Some(st),
                    _ => panic!("no mob"),
                }
            }
            let players: Vec<_> = run.records.iter().filter(|r| r.op == "phelm" && r.v(0).i() == t).cloned().collect();
            for r in players {
                let eid = run.eid;
                if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                    p.inventory.armor[3] = Some(helmet(r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i()));
                }
            }
        }),
        after: Box::new(|_, _| {}),
    };
    d164::run_scenario("worldanvilhelm.golden", 110, "anvilhelm", hooks);
}
