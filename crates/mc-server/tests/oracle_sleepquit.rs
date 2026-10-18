//! Differential tests (S1 crash sweep): a player who quit while asleep comes back (oracle/golden/worldsleepquit.golden,
//! ScenarioSleepquit; `worldsleepquit2`, ScenarioSleepquit2). The save file has `Sleeping` 1, `SleepTimer` 60 and a position in the
//! head of an occupied bed: `PlayerEntity.readCustomNbt` sets `sleepingPos` and calls `wakeUp(true, true, false)` - the bed becomes
//! free and the player is put on the free block beside it, the timer is 0. `sleepquit2`: the bed is gone before he comes back, he
//! stays where the file put him. The packets of both connections and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn sleepquit_matches_oracle() {
    stage::run_stage("worldsleepquit.golden", 100, "sleepquit", |run, t| {
        if t == 45 {
            let eid = run.server.net().players.iter().find(|p| p.name == "probe2").map(|p| p.eid).expect("probe2");
            let Some(mc_core::entity::Entity::Player(p)) = run.server.world.entity_map.get(&eid) else { panic!("the second player") };
            assert!(!p.living.sleeping && p.sleeping_time == 0, "woken, the timer reset");
        }
    });
}

#[test]
fn sleepquit2_matches_oracle() {
    stage::run_stage("worldsleepquit2.golden", 100, "sleepquit2", |_, _| {});
}
