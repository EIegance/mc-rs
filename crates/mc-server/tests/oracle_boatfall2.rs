//! Differential test (T10a, NP4b: a boat's fall resets its rider's love; oracle/golden/worldboatfall2.golden, ScenarioBoatfall2). Ten
//! boats with a pig on top land from 5 blocks, the pigs in ten different phases of their love timer (`lovePlayer()` at 4 + k): the
//! fall damage the boat passes to the rider is `AnimalEntity.takeDamage`'s too (`inLoveTimer = 0`, at the boat's tick, before the
//! pig's own love tick). The packets of both connections and every entity's state match the original's.

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

use mc_core::entity::{Entity, MobKind};
use mc_core::world::EntityEvent;

#[test]
fn boatfall2_matches_oracle() {
    let (mut hurt, mut reset) = (0, 0);
    let hooks = d164::Hooks {
        before: Box::new(|run, t| {
            let recs: Vec<_> = run.records.iter().filter(|r| matches!(r.op.as_str(), "bfl" | "bflove") && r.v(0).i() == t).cloned().collect();
            for r in recs {
                if r.op == "bfl" {
                    let (x, y, z) = (r.v(1).d(), r.v(2).d(), r.v(3).d());
                    let boat = run.server.world.new_boat(x, y, z);
                    assert!(run.server.add_entity_at(boat, t));
                    let boat_id = *run.server.world.entity_order.last().expect("the new boat");
                    let mut m = run.server.world.new_animal(MobKind::Pig, x, y, z);
                    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
                    assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
                    let mob_id = *run.server.world.entity_order.last().expect("the new pig");
                    // Entity.startRiding(boat)
                    run.server.world_edit_at(t, |w| {
                        let e = w.entity_map.get_mut(&mob_id).expect("the pig").base_mut();
                        e.riding_pitch_delta = 0.0;
                        e.riding_yaw_delta = 0.0;
                        e.vehicle = Some(boat_id);
                        w.entity_map.get_mut(&boat_id).expect("the boat").base_mut().rider = Some(mob_id);
                    });
                } else {
                    // AnimalEntity.lovePlayer(): 600 ticks, no walk target, entity event 18
                    let nid = r.v(1).i();
                    run.server.world_edit_at(t, |w| {
                        let id = *w.entity_map.iter().find(|(_, e)| e.base().network_id == nid).expect("the pig").0;
                        let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) else { panic!("not a mob") };
                        m.in_love = 600;
                        m.mob.walk_target = None;
                        w.entity_notify(EntityEvent::Status { entity: nid, status: 18 });
                    });
                }
            }
        }),
        after: Box::new(|run, _| {
            for e in run.server.world.entity_map.values() {
                if let Entity::PathMob(m) = e {
                    if m.base.vehicle.is_some() && m.living.health < m.living.max_health {
                        hurt += 1;
                        if m.in_love == 0 {
                            reset += 1;
                        }
                    }
                }
            }
        }),
    };
    d164::run_scenario("worldboatfall2.golden", 260, "boatfall2", hooks);
    eprintln!("boatfall2: {hurt} pig-ticks hurt on a boat, {reset} of them out of love");
    assert!(hurt >= 10 && reset >= 10, "the boats' falls never hurt the pigs");
}
