//! Differential test (parity-read-player 3): the level's default game mode is adventure (`gamemode=2`), so a respawn does not
//! scatter the player around the world spawn point: `ServerPlayerEntity.<init>` skips the two draws of its Random and the surface
//! height (oracle/golden/worldadvrespawn.golden, ScenarioAdvrespawn). Three deaths and respawns; every packet and the player's
//! state match the original's.

mod common;
mod stage;

use mc_core::entity::Entity;

#[test]
fn advrespawn_matches_oracle() {
    let mut at_spawn = 0;
    let mut last_eid = 0;
    stage::run_stage("worldadvrespawn.golden", 140, "advrespawn", |run, t| {
        stage::compare_pstate(run, t);
        let eid = run.server.net().players[run.idx].eid;
        if eid != 0 && eid != last_eid {
            if last_eid != 0 {
                // a respawn: the new player stands on the spawn block itself
                let spawn = run.server.world.spawn_point;
                if let Some(Entity::Player(p)) = run.server.world.entity_map.get(&eid) {
                    assert_eq!((p.base.x.floor() as i32, p.base.z.floor() as i32), (spawn.0, spawn.2), "tick {t}: the respawn is not scattered");
                    at_spawn += 1;
                }
            }
            last_eid = eid;
        }
    });
    assert_eq!(at_spawn, 3, "three respawns");
}
