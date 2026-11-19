//! The records of the wither scenarios (`ScenarioWitherbuild`, `ScenarioWitherfight`; `oracle/java/server-src/oracle/WitherBase.java`):
//! `wdiff i:tick i:difficulty`, `wmob i:tick i:kind d:x d:y d:z f:yaw` (a mob made by its entity id and added, not initialized),
//! `wsummon i:tick d:x d:y d:z f:yaw i:summoned` (a wither, with `onSummoned()` when the last field is 1),
//! `wmove i:tick i:networkId d:x d:y d:z f:yaw` and `whealth i:tick i:networkId f:health`.

use crate::common::*;
use mc_core::entity::{Entity, MobKind};
use mc_core::world::World;

fn make_mob(w: &mut World, kind: i32, x: f64, y: f64, z: f64, yaw: f32) -> Entity {
    if kind == 65 {
        let mut b = w.new_bat(x, y, z);
        World::set_position_and_angles(&mut b.base, &mut b.living, x, y, z, yaw, 0.0);
        return Entity::Bat(b);
    }
    let mk = match kind {
        50 => MobKind::Creeper,
        51 => MobKind::Skeleton,
        52 => MobKind::Spider,
        54 => MobKind::Zombie,
        57 => MobKind::ZombiePigman,
        58 => MobKind::Enderman,
        59 => MobKind::CaveSpider,
        66 => MobKind::Witch,
        90 => MobKind::Pig,
        91 => MobKind::Sheep,
        92 => MobKind::Cow,
        93 => MobKind::Chicken,
        97 => MobKind::SnowGolem,
        99 => MobKind::IronGolem,
        120 => MobKind::Villager,
        k => panic!("mob kind {k} is not ported in the wither stage"),
    };
    let mut m = w.new_animal(mk, x, y, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
    Entity::PathMob(Box::new(m))
}

/// Replays this tick's records (before the tick).
pub fn apply(run: &mut Run, t: i32) {
    let recs: Vec<_> = run.records.at_tick(t).filter(|r| matches!(r.op.as_str(), "wdiff" | "wmob" | "wsummon" | "wmove" | "whealth") && r.v(0).i() == t).cloned().collect();
    for r in recs {
        match r.op.as_str() {
            "wdiff" => run.server.world.difficulty = r.v(1).i(),
            "wmob" => {
                let (kind, x, y, z, yaw) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
                let e = make_mob(&mut run.server.world, kind, x, y, z, yaw);
                assert!(run.server.add_entity_at(e, t));
            }
            "wsummon" => {
                let (x, y, z, yaw, summoned) = (r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f(), r.v(5).i() != 0);
                let mut m = run.server.world.new_animal(MobKind::Wither, x, y, z);
                World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                if summoned {
                    m.living.wither.as_mut().expect("a wither").invulnerability = 220;
                    m.living.health = m.living.max_health / 3.0f32;
                }
                assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
            }
            "wmove" => {
                let (nid, x, y, z, yaw) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
                run.server.world_edit_at(t, |w| {
                    let id = *w.entity_order.iter().find(|id| w.entity_map[*id].base().network_id == nid).expect("the entity");
                    match w.entity_map.get_mut(&id) {
                        Some(Entity::PathMob(m)) => World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0),
                        other => panic!("not a mob: {other:?}"),
                    }
                });
            }
            "whealth" => {
                let (nid, health) = (r.v(1).i(), r.v(2).f());
                run.server.world_edit_at(t, |w| {
                    let id = *w.entity_order.iter().find(|id| w.entity_map[*id].base().network_id == nid).expect("the wither");
                    let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) else { panic!("not a mob") };
                    m.living.health = health.clamp(0.0, m.living.max_health);
                });
            }
            _ => unreachable!(),
        }
    }
}

/// The saved NBT of an entity the probe recorded (`wnbt i:tick i:networkId x:<bytes>`, the state after tick `tick`): the port's entity
/// writes the same bytes, and the original's bytes read into a world of their own and written again are the same.
#[allow(dead_code)]
pub fn check_nbt(run: &mut Run, t: i32) -> usize {
    use mc_core::nbt;
    use mc_jvm::JString;
    let recs: Vec<_> = run.records.at_tick(t).filter(|r| r.op == "wnbt" && r.v(0).i() == t).cloned().collect();
    for r in &recs {
        let nid = r.v(1).i();
        let want = r.bytes(2).to_vec();
        let w = &run.server.world;
        let e = w.entity_map.values().find(|e| e.base().network_id == nid).expect("the entity");
        let out = mc_core::entity_nbt::write_entity(e).expect("a written entity");
        let ours = nbt::write_ref(&JString::from(""), &out).expect("encodes");
        if ours != want {
            let theirs = nbt::read(&want).unwrap().compound;
            let mut diff = Vec::new();
            for (k, v) in theirs.iter() {
                match out.get_j(k) {
                    None => diff.push(format!("missing {k}")),
                    Some(o) if format!("{o:?}") != format!("{v:?}") => diff.push(format!("{k}: want {v:?} have {o:?}")),
                    _ => {}
                }
            }
            for (k, _) in out.iter() {
                if theirs.get_j(k).is_none() {
                    diff.push(format!("extra {k}"));
                }
            }
            panic!("tick {t}: the saved NBT of entity {nid} differs: {}", diff.join("; "));
        }
        // read back into a world of its own and written again
        let root = nbt::read(&want).expect("entity nbt");
        let mut world = World::new(true);
        let back = world.read_entity(&root.compound).expect("the entity is read");
        let again = mc_core::entity_nbt::write_entity(&back).expect("a written entity");
        let again = nbt::write_ref(&JString::from(""), &again).expect("encodes");
        assert_eq!(again, want, "tick {t}: the NBT of entity {nid} read and written again");
    }
    recs.len()
}
