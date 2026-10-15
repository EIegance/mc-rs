//! Differential test (D22x): arrows and teams (oracle/golden/worldsboard3.golden, ScenarioSboard3) - the shooter's team decides
//! whether its arrows hit its own members (an arrow flies through them with friendly fire off), the arrows kill the victim
//! ("death.attack.arrow" with display names, playerKillCount / totalKillCount of the shooter, deathCount of the victim).

mod common;
mod stage;

fn nbt_bytes(sb: &mc_core::scoreboard::Scoreboard) -> Vec<u8> {
    mc_core::nbt::write_ref(&mc_jvm::JString::new(), &sb.to_nbt()).expect("the scoreboard NBT")
}

#[test]
fn sboard3_matches_oracle() {
    stage::run_stage("worldsboard3.golden", 230, "sboard3", |run, t| {
        let recs: Vec<_> = run.records.iter().filter(|r| r.op == "sbnbt" && r.v(0).i() == t + 1).cloned().collect();
        for r in recs {
            assert_eq!(nbt_bytes(&run.server.world.scoreboard), r.bytes(1).to_vec(), "tick {t}: scoreboard.dat as the server writes it");
        }
    });
}
