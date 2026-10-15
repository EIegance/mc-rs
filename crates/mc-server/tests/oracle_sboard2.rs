//! Differential test (D22x): the criteria and the teams in play (oracle/golden/worldsboard2.golden, ScenarioSboard2) - a
//! kill, Absorption and damage under the `health` criterion, `/kill` and the respawn under `deathCount`, a player killed by a
//! player under `playerKillCount` and `totalKillCount`, friendly fire refused and allowed by the victim's team, a
//! player of another team hit, a team's prefix and suffix in chat, join and death messages, and `scoreboard.dat`.

mod common;
mod stage;

/// `NbtIo.write(compound, output)` of the data compound: the root's name is empty.
fn nbt_bytes(sb: &mc_core::scoreboard::Scoreboard) -> Vec<u8> {
    mc_core::nbt::write_ref(&mc_jvm::JString::new(), &sb.to_nbt()).expect("the scoreboard NBT")
}

#[test]
fn sboard2_matches_oracle() {
    stage::run_stage("worldsboard2.golden", 300, "sboard2", |run, t| {
        let recs: Vec<_> = run.records.iter().filter(|r| r.op == "sbnbt" && r.v(0).i() == t + 1).cloned().collect();
        for r in recs {
            assert_eq!(nbt_bytes(&run.server.world.scoreboard), r.bytes(1).to_vec(), "tick {t}: scoreboard.dat as the server writes it");
        }
    });
}
