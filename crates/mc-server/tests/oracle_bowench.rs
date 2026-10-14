mod common;
mod stage;

use mc_core::entity::Entity;

#[test]
fn bowench_matches_oracle() {
    stage::run_stage("worldbowench.golden", 600, "bowench", |run, t| {
        if (501..=600).contains(&t) && t % 4 == 0 {
            for e in run.server.world.entity_map.values() {
                match e {
                    Entity::PathMob(m) if m.kind == mc_core::entity::MobKind::Zombie => eprintln!("DBG t={t} zombie {:.1} {:.1} hp {} fire {} walk {:?}", m.base.x, m.base.z, m.living.health, m.base.on_fire_timer, m.mob.walk_target),
                    Entity::Player(p) if p.base.id == run.eid => eprintln!("DBG t={t} player hp {} fire {}", p.living.health, p.base.on_fire_timer),
                    _ => {}
                }
            }
        }
    });
}
