//! Differential test (REVIEW_2026-10-15 3.1, the `MC|AdvCdm` plugin channel): the command block editor's payload.
//! `advcdm` (oracle/golden/worldadvcdm.golden, ScenarioAdvcdm, `enable-command-block=true`, `op-permission-level=2`: the level the editor asks for): a survival player who is no operator,
//! an operator in survival ("advMode.notAllowed"), an operator in creative mode setting the command of a command block
//! ("advMode.setCommand.success", the block and its block entity sent to the watcher), a stone block and a position out of the
//! world (nothing), payloads that cannot be read (nothing), characters the chat JSON escapes, the longest command and an empty
//! one; the saved chunk (the `Command` of the block entities) is compared with the original's. `advcdm2` (worldadvcdm2,
//! ScenarioAdvcdm2): on a server without command blocks every payload is answered with "advMode.notEnabled". The packets of
//! the connection and every entity's state match the original's.

#[allow(dead_code)]
mod common;
mod stage;

use mc_core::nbt::{self, NamedCompound, Nbt, NbtCompound};
use mc_jvm::JString;

/// The chunk's NBT as `writeChunkToNbt` writes it: the Level compound, without TileTicks.
fn chunk_bytes(world: &mc_core::world::World, cx: i32, cz: i32) -> Vec<u8> {
    let mut root = NbtCompound::new();
    let mut level = world.chunk(cx, cz).expect("the saved chunk is loaded").write_nbt(world.time, true, &[]);
    level.remove("TileTicks");
    root.put("Level", Nbt::Compound(level));
    nbt::write(&NamedCompound { name: JString::new(), compound: root }).unwrap()
}

fn without_ticks(mut root: NbtCompound) -> Vec<u8> {
    let mut level = root.get_compound("Level").unwrap().copy();
    level.remove("TileTicks");
    root.put("Level", Nbt::Compound(level));
    nbt::write(&NamedCompound { name: JString::new(), compound: root }).unwrap()
}

fn run(golden: &str, ticks: usize, name: &str, enabled: bool, op_level: i32, saves: usize) {
    let records = mc_golden::load(golden);
    let saved: Vec<_> = records.iter().filter(|r| r.op == "bechunk").cloned().collect();
    assert_eq!(saved.len(), saves);
    let mut compared = 0;
    stage::run_stage(golden, ticks, name, |run, t| {
        if t == 1 {
            run.server.net().command_blocks = enabled;
            run.server.net().op_level = op_level;
        }
        // a chunk recorded before iteration i is the state after tick i - 1
        for r in saved.iter().filter(|r| r.v(0).i() == t + 1) {
            let (cx, cz) = (r.v(1).i(), r.v(2).i());
            let want = without_ticks(nbt::read(r.bytes(3)).unwrap().compound);
            let have = chunk_bytes(&run.server.world, cx, cz);
            assert!(have == want, "tick {t}: the saved chunk {cx},{cz} differs (its block entities)");
            compared += 1;
        }
    });
    assert_eq!(compared, saves, "every saved chunk of the probe was compared");
}

#[test]
fn advcdm_matches_oracle() {
    run("worldadvcdm.golden", 36, "advcdm", true, 2, 2);
}

#[test]
fn advcdm2_matches_oracle() {
    run("worldadvcdm2.golden", 20, "advcdm2", false, 4, 1);
}
