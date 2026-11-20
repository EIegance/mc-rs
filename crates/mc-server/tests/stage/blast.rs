//! The records of the B3 blast scenarios (`ScenarioTntcarts`, `ScenarioBlastknock`): `bmob i:tick i:kind d:x d:y d:z f:yaw` (a mob made
//! and added, not initialized), `bctnt i:tick d:x d:y d:z i:fuse i:lit` (a primed TNT, lit by the first player or by nobody), `bitem
//! i:tick d:x d:y d:z i:id i:count i:damage`, `bhealth i:tick f:hp` / `bp2health i:tick f:hp` (the players' health, as the probe's
//! `setHealth` does: the watcher entry is dirty when the value changed).

use crate::common::*;
use mc_core::entity::{Entity, MobKind};

fn set_health(run: &mut Run, eid: u64, hp: f32) {
    let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) else { panic!("the player") };
    let changed = p.living.health != hp;
    let nid = p.base.network_id;
    p.living.health = hp;
    if changed {
        run.server.net().probe_mark_synced_dirty(nid, 6);
    }
}

/// Replays this tick's records (before the tick).
pub fn apply(run: &mut Run, t: i32, second: Option<u64>) {
    let recs: Vec<_> = run.records.at_tick(t).filter(|r| matches!(r.op.as_str(), "bmob" | "bkill" | "bctnt" | "bitem" | "bhealth" | "bp2health" | "beffect") && r.v(0).i() == t).cloned().collect();
    for r in recs {
        match r.op.as_str() {
            // an entity removed between ticks (`bkill i:tick i:networkId`: `Entity.remove()`)
            "bkill" => {
                let nid = r.v(1).i();
                let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).map(|(id, _)| id).expect("the entity to remove");
                run.server.world.entity_map.get_mut(&id).expect("the entity").base_mut().removed = true;
            }
            "bmob" => {
                let r1 = r.v(1).i();
                if r1 == 99 || r1 == 120 {
                    let (x, y, z, yaw) = (r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
                    let mut m = if r1 == 99 { run.server.world.new_iron_golem(x, y, z) } else { run.server.world.new_villager(0, x, y, z) };
                    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                    assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
                    continue;
                }
                let kind = match r.v(1).i() {
                    90 => MobKind::Pig,
                    91 => MobKind::Sheep,
                    92 => MobKind::Cow,
                    93 => MobKind::Chicken,
                    95 => MobKind::Wolf,
                    54 => MobKind::Zombie,
                    50 => MobKind::Creeper,
                    51 => MobKind::Skeleton,
                    52 => MobKind::Spider,
                    k => panic!("mob kind {k} is not ported in the blast test"),
                };
                let (x, y, z, yaw) = (r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
                let mut m = run.server.world.new_animal(kind, x, y, z);
                mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
            }
            "bctnt" => {
                let mut tnt = mc_core::entity::PrimedTntEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d());
                tnt.fuse = r.v(4).i();
                if r.v(5).i() == 1 {
                    tnt.igniter = Some(run.eid);
                }
                assert!(run.server.add_entity_at(Entity::PrimedTnt(tnt), t));
            }
            "bitem" => {
                let it = mc_core::entity::ItemEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d(), mc_core::item::ItemStack::new(r.v(4).i(), r.v(5).i(), r.v(6).i()));
                assert!(run.server.add_entity_at(Entity::Item(it), t));
            }
            "bhealth" => {
                let conn = run.conn;
                let eid = run.server.net().players.iter().find(|p| p.conn == conn).map_or(run.eid, |p| p.eid);
                set_health(run, eid, r.v(1).f());
            }
            // Resistance and the like (`beffect i:tick i:who i:id i:duration i:amplifier`, who 0 the first player, 1 the second)
            "beffect" => {
                let conn = run.conn;
                let eid = if r.v(1).i() == 0 { run.server.net().players.iter().find(|p| p.conn == conn).map_or(run.eid, |p| p.eid) } else { second.expect("the second player") };
                let (id, dur, amp) = (r.v(2).i(), r.v(3).i(), r.v(4).i());
                run.server.world_edit_at(t, |w| {
                    let Some(Entity::Player(mut p)) = w.entity_map.remove(&eid) else { panic!("the player") };
                    w.player_add_effect(&mut p, mc_core::entity::EffectInstance::new(id, dur, amp));
                    w.entity_map.insert(eid, Entity::Player(p));
                });
            }
            "bp2health" => set_health(run, second.expect("the second player"), r.v(1).f()),
            other => unreachable!("{other}"),
        }
    }
}
