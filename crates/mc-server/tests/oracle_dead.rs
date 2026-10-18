//! Differential test (S2): the dead-state soak at difficulty 0, 1, 2 and 3 (oracle/golden/worlddead<N>.golden, ScenarioDead): a player killed
//! with a chest open and a bow drawn, dead for 120 ticks while effects, commands, hazards, explosions, lightning, items, mobs, a second player's
//! blows and the dead client's packets come, respawned; a second life (keepInventory) that is teleported into lava, dead, respawned. The
//! client keeps sending its position (the server ticks a player when its client's move packet comes); `dead2s` is difficulty 2 with a silent
//! dead client (no packet at all while dead).

mod common;
mod stage;

fn run(golden: &str, name: &str) {
    // (the lives: killed at 60, respawned at 180, into the lava at 256, dead at about 310, respawned at 400 with the inventory kept)
    let mut dead_ticks = 0;
    let mut lava_death = 0;
    stage::run_stage(golden, 450, name, |run, t| {
        // (a dead body is out of the world 20 ticks after the death: no entity)
        let (health, sword) = match stage::player_opt(run) {
            Some(p) => (p.living.health, p.inventory.items.iter().flatten().any(|s| s.id == 276)),
            None => (0.0, false),
        };
        if health <= 0.0 {
            dead_ticks += 1;
            if (257..300).contains(&t) {
                lava_death += 1;
            }
        }
        match t {
            70 | 150 => assert!(health <= 0.0, "tick {t}: dead"),
            185 => assert!(health > 0.0 && !sword, "tick {t}: alive, the first death dropped the inventory"),
            _ => {}
        }
    });
    eprintln!("{name}: {dead_ticks} ticks dead, {lava_death} of them the lava death");
    assert!(dead_ticks >= 120, "{dead_ticks} ticks dead");
}

#[test]
fn dead0_matches_oracle() {
    run("worlddead0.golden", "dead0");
}

#[test]
fn dead1_matches_oracle() {
    run("worlddead1.golden", "dead1");
}

#[test]
fn dead2_matches_oracle() {
    run("worlddead2.golden", "dead2");
}

#[test]
fn dead3_matches_oracle() {
    run("worlddead3.golden", "dead3");
}

#[test]
fn dead2s_matches_oracle() {
    run("worlddead2s.golden", "dead2s");
}

/// A hardcore world (dedicated server): difficulty 3 whatever `/difficulty 0` says, the respawn request is the end of the game (the player is
/// banned and kicked: "Death in Hardcore").
#[test]
fn deadhc_matches_oracle() {
    stage::run_stage("worlddeadhc.golden", 200, "deadhc", |_run, _t| {});
}

/// Difficulty 2, the player rides a boat when it is killed (the dead rider, the boat, the body's removal).
#[test]
fn deadride2_matches_oracle() {
    run("worlddeadride2.golden", "deadride2");
}
