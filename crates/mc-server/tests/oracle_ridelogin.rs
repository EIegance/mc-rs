//! Differential tests (D199): a player who left riding comes back on a new vehicle (oracle/golden/worldridelogin.golden,
//! ScenarioRidelogin; `worldridelogin2`, ScenarioRidelogin2). `PlayerManager.onLogin` makes the vehicle from the save file's
//! `Riding` compound, adds it with `teleporting` set (whatever its chunk) and the player starts riding it; the tracker shows it
//! to the players that are in range. The rider's input packets (27) steer a boat across a chunk boundary; a sneak flag gets
//! it off. `ridelogin2`: a rideable minecart 400 blocks away in an unloaded chunk (which `teleporting` loads) and a boat that is
//! not teleporting is refused there. The packets of both connections, every entity's state and the rider's vehicle and
//! position before each tick match the original's.

mod common;
mod stage;

use mc_core::entity::Entity;

fn run(golden: &str, name: &str, ticks: usize) {
    stage::run_stage(golden, ticks, name, |run, t| {
        // the rider before the next tick (`p2ride i:tick i:vehicle-network-id d:x d:y d:z`, recorded before tick t + 1)
        let Some(want) = run.records.iter().find(|r| r.op == "p2ride" && r.v(0).i() == t + 1).cloned() else { return };
        let Some(eid) = run.server.net().players.iter().find(|p| p.name == "probe2").map(|p| p.eid) else { panic!("probe2") };
        let Some(Entity::Player(p)) = run.server.world.entity_map.get(&eid) else { panic!("the second player") };
        let vehicle = p.base.vehicle.map_or(-1, |v| run.server.world.entity_map[&v].base().network_id);
        assert_eq!(vehicle, want.v(1).i(), "tick {}: the rider's vehicle", t + 1);
        assert_eq!(
            [p.base.x.to_bits(), p.base.y.to_bits(), p.base.z.to_bits()],
            [want.v(2).d_bits(), want.v(3).d_bits(), want.v(4).d_bits()],
            "tick {}: the rider's position",
            t + 1
        );
    });
}

#[test]
fn ridelogin_matches_oracle() {
    run("worldridelogin.golden", "ridelogin", 100);
}

#[test]
fn ridelogin2_matches_oracle() {
    run("worldridelogin2.golden", "ridelogin2", 60);
}
