//! Differential test (SNDAUDIT): the server-sent sounds no other oracle reached - a donkey, a mule, a zombie horse and a skeleton horse hurt
//! and killed, a ghast hurt and killed, a wet wolf that shakes, a tame ocelot in love (the purr), a chicken whose egg is due (the plop) -
//! with a second player watching (oracle/golden/worldsndmisc.golden, ScenarioSndmisc).

mod common;
use common::*;
use mc_core::entity::Entity;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn sndmisc_matches_oracle() {
    let before = |run: &mut Run, t: i32| {
        for r in run.records.at_tick(t).filter(|r| r.op == "sndset" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (nid, what, value) = (r.v(1).i(), r.v(2).i(), r.v(3).i());
            let id = *run
                .server
                .world
                .entity_map
                .iter()
                .find(|(_, e)| matches!(e, Entity::PathMob(m) if m.base.network_id == nid))
                .map(|(id, _)| id)
                .expect("the mob");
            if let Some(Entity::PathMob(m)) = run.server.world.entity_map.get_mut(&id) {
                match what {
                    1 => m.tame.wet = true,
                    2 => m.lay_egg_cooldown = value,
                    3 => {
                        m.tame.tamed = true;
                        m.tame.owner = "probe".to_string();
                        m.in_love = value;
                    }
                    4 => m.living.health = (value as f32).min(m.living.max_health),
                    _ => unreachable!(),
                }
            }
        }
    };
    let hooks = d164::Hooks { before: Box::new(before), after: Box::new(|_, _| {}) };
    d164::run_scenario("worldsndmisc.golden", 300, "sndmisc", hooks);
}
