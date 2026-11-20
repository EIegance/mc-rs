//! Differential test (parity read 2026-11-12, animals row 3): `AnimalEntity.takeDamage` ends the love mode for any damage, an
//! attacker-less one too (ScenarioLovehurt, oracle/golden/worldlovehurt.golden). Five pens with two fed cows each: the control pair
//! breeds; a cow that burns, one that is poisoned, one a cactus touches and one with a stone over its head do not. Every packet of
//! both connections and every entity's state match the original's.

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;
use mc_core::entity::{Entity, MobKind};

#[test]
fn lovehurt_matches_oracle() {
    let hooks = d164::Hooks {
        before: Box::new(|run, t| {
            // `lhmob i:tick i:kind d:x d:y d:z f:yaw i:effect i:duration i:amplifier i:fireSeconds`: a cow with its effect and fire
            for r in run.records.at_tick(t).filter(|r| r.op == "lhmob" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
                let (x, y, z, yaw) = (r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
                let (effect, dur, amp, fire) = (r.v(6).i(), r.v(7).i(), r.v(8).i(), r.v(9).i());
                let w = &mut run.server.world;
                let mut m = w.new_animal(MobKind::Cow, x, y, z);
                mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                if effect >= 0 {
                    w.mob_add_effect(&mut m.living, mc_core::entity::EffectInstance::new(effect, dur, amp));
                }
                if fire > 0 && m.base.on_fire_timer < fire * 20 {
                    m.base.on_fire_timer = fire * 20;
                }
                assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
            }
        }),
        after: Box::new(|_, _| {}),
    };
    d164::run_scenario("worldlovehurt.golden", 130, "lovehurt", hooks);
}
