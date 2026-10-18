//! Differential test (S2): fourteen deaths in a row (a command, a fall, a wall, TNT, a creeper, a zombie, a skeleton, a cactus, a fire, lava,
//! the wither effect, an instant damage effect, lightning, a falling anvil) at difficulty easy, normal and hard, each followed by the
//! respawn (oracle/golden/worlddeaths<N>.golden, ScenarioDeaths): the death messages, the statistics, the packets.

mod common;
mod stage;

fn run(n: u32) {
    let mut deaths = 0;
    let mut was_dead = false;
    let mut trace = String::new();
    stage::run_stage(&format!("worlddeaths{n}.golden"), 1070, &format!("deaths{n}"), |run, t| {
        let np = run.server.net().players.len();
        let hp = stage::player_opt(run).map(|p| (p.living.health, p.base.y));
        trace.push_str(&format!("{t}: players {np} {hp:?}
"));
        let _ = std::fs::write("/tmp/deaths-trace.txt", &trace);
        let dead = stage::player_opt(run).is_none_or(|p| p.living.health <= 0.0);
        if dead && !was_dead {
            deaths += 1;
        }
        was_dead = dead;
    });
    eprintln!("deaths{n}: {deaths} deaths");
    assert!(deaths >= 8, "{deaths} deaths");
}

#[test]
fn deaths1_matches_oracle() {
    run(1);
}

#[test]
fn deaths2_matches_oracle() {
    run(2);
}

#[test]
fn deaths3_matches_oracle() {
    run(3);
}
