//! The records of the NP4b fall scenario (`ScenarioNpfall`): `nfplayer i:tick d:x d:y d:z f:yaw f:pitch` (the player put
//! somewhere: setPositionAndAngles), `nfmob i:tick i:networkId i:kind d:x d:y d:z f:yaw` (an animal made by its entity id, not
//! initialized, and added), `nfmove i:tick i:networkId d:x d:y d:z f:yaw` (an animal put somewhere) and `nfkill i:tick
//! i:networkId` (Entity.remove()). Replayed in record order, before the tick.

use crate::common::*;
use mc_core::entity::{Entity, MobKind};

fn find_by_network_id(run: &Run, nid: i32) -> u64 {
    *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).expect("the entity with that network id").0
}

/// Replays this tick's records (before the tick).
pub fn apply(run: &mut Run, t: i32) {
    let recs: Vec<_> = run.records.iter().filter(|r| matches!(r.op.as_str(), "nfplayer" | "nfmob" | "nfmove" | "nfkill") && r.v(0).i() == t).cloned().collect();
    for r in recs {
        match r.op.as_str() {
            "nfplayer" => {
                let eid = run.eid;
                if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                    mc_core::world::World::set_position_and_angles(&mut p.base, &mut p.living, r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f(), r.v(5).f());
                }
                run.server.world.sync_player_pos_from_map(eid);
            }
            "nfmob" => {
                let (nid, kind, x, y, z, yaw) = (r.v(1).i(), r.v(2).i(), r.v(3).d(), r.v(4).d(), r.v(5).d(), r.v(6).f());
                let w = &mut run.server.world;
                let mut m = match kind {
                    90 => w.new_animal(MobKind::Pig, x, y, z),
                    91 => w.new_animal(MobKind::Sheep, x, y, z),
                    92 => w.new_animal(MobKind::Cow, x, y, z),
                    93 => w.new_animal(MobKind::Chicken, x, y, z),
                    95 => w.new_animal(MobKind::Wolf, x, y, z),
                    k => panic!("placed entity {k} is not known"),
                };
                mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
                assert_eq!(run.server.world.entity_map[&find_by_network_id(run, nid)].base().network_id, nid);
            }
            "nfmove" => {
                let id = find_by_network_id(run, r.v(1).i());
                if let Some(Entity::PathMob(m)) = run.server.world.entity_map.get_mut(&id) {
                    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f(), 0.0);
                }
            }
            _ => {
                let id = find_by_network_id(run, r.v(1).i());
                run.server.world.entity_map.get_mut(&id).expect("the entity to remove").base_mut().removed = true;
            }
        }
    }
}
