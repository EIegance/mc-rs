//! Differential test (D22x): the scoreboard - `/scoreboard` in all its forms (objectives, players, teams and their errors),
//! the packets 206 / 207 / 208 / 209 it sends and what a joining player is sent, the selector arguments `score_x`,
//! `score_x_min` and `team`, a team's prefix and suffix in names, the tab completion, and `scoreboard.dat` written, read back
//! and written again (oracle/golden/worldsboard.golden, ScenarioSboard).

mod common;
mod stage;

/// `NbtIo.write(compound, output)` of the data compound: the root's name is empty.
fn nbt_bytes(sb: &mc_core::scoreboard::Scoreboard) -> Vec<u8> {
    mc_core::nbt::write_ref(&mc_jvm::JString::new(), &sb.to_nbt()).expect("the scoreboard NBT")
}

/// Checks `scoreboard.dat` against the records `sbnbt` / `sbnbt2` of the probe's tick `t + 1` (the state before that tick).
pub fn check_dat(run: &mut common::Run, t: i32) {
    let recs: Vec<_> = run.records.iter().filter(|r| r.op == "sbnbt" && r.v(0).i() == t + 1).cloned().collect();
    for r in recs {
        let want = r.bytes(1).to_vec();
        let have = nbt_bytes(&run.server.world.scoreboard);
        assert_eq!(have, want, "tick {t}: scoreboard.dat as the server writes it");
        // read back by a plain Scoreboard (`SavedScoreboardData.readNbt`) and written again
        let want2 = run.records.iter().find(|q| q.op == "sbnbt2" && q.v(0).i() == t + 1).expect("the sbnbt2 record").bytes(1).to_vec();
        let mut sb = mc_core::scoreboard::Scoreboard::new();
        for h in run.records.iter().filter(|q| q.op == "objhash2" && q.v(0).i() == t + 1) {
            let name = String::from_utf16(h.units(1)).expect("an objective name");
            sb.hash_hints.entry(name).or_default().push_back(h.v(2).i());
        }
        let parsed = mc_core::nbt::read(&want).expect("the recorded NBT");
        sb.read_nbt(&parsed.compound);
        assert_eq!(nbt_bytes(&sb), want2, "tick {t}: scoreboard.dat read back and written again");
    }
}

#[test]
fn sboard_matches_oracle() {
    stage::run_stage("worldsboard.golden", 160, "sboard", |run, t| check_dat(run, t));
}
