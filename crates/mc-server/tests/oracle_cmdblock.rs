//! Differential test (S6, COVERAGE_GAPS): command blocks that run.
//! `cmdblock` (oracle/golden/worldcmdblock.golden, ScenarioCmdblock, `enable-command-block=true`, `op-permission-level=2`): five
//! command blocks (a lab block powered by a redstone block, one by a lever, one by a button, a named one, one read by a
//! comparator) whose commands the operator sets with `MC|AdvCdm`; rising edges only, neighbour updates beside blocks that are on and
//! off, a piston facing a command block, pulses that end before the block's tick, a list of 48 commands (say, tp, give, testfor,
//! gamerule commandBlockOutput, invalid, empty, time, kill, effect, gamemode, selectors with arguments, scoreboard, commands above
//! permission level 2, ...) and the second player as witness of the operators' messages. `cmdblock2` (worldcmdblock2,
//! ScenarioCmdblock2): the same block on a server without command blocks: the tick runs, the command does not. The packets of both
//! connections, every entity's state and the saved chunks' block entities (`Command`, `SuccessCount`, `CustomName`) match the
//! original's.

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

fn run(golden: &str, ticks: usize, name: &str, enabled: bool, saves: usize) -> Vec<String> {
    let records = mc_golden::load(golden);
    let saved: Vec<_> = records.iter().filter(|r| r.op == "bechunk").cloned().collect();
    assert_eq!(saved.len(), saves);
    let mut compared = 0;
    let mut console = Vec::new();
    stage::run_stage(golden, ticks, name, |run, t| {
        console = run.server.net().console_lines.clone();
        if t == 1 {
            run.server.net().command_blocks = enabled;
            run.server.net().op_level = 2;
        }
        // a chunk recorded before iteration i is the state after tick i - 1
        for r in saved.iter().filter(|r| r.v(0).i() == t + 1) {
            let (cx, cz) = (r.v(1).i(), r.v(2).i());
            let want = without_ticks(nbt::read(r.bytes(3)).unwrap().compound);
            let have = chunk_bytes(&run.server.world, cx, cz);
            assert!(have == want, "tick {t}: the saved chunk {cx},{cz} differs (its block entities)");
            compared += 1;
        }
        // the probe set a command itself between ticks (`cbcmd i:tick i:x i:y i:z u:<command>`)
        let sets: Vec<_> = run.records.iter().filter(|r| r.op == "cbcmd" && r.v(0).i() == t + 1).cloned().collect();
        for r in sets {
            let (x, y, z) = (r.v(1).i(), r.v(2).i(), r.v(3).i());
            let command = String::from_utf16(r.units(4)).expect("a command");
            run.server.world_edit_at(t + 1, |w| assert!(w.command_block_set_command(x, y, z, JString::from(command.as_str()))));
        }
    });
    assert_eq!(compared, saves, "every saved chunk of the probe was compared");
    eprintln!("{name}: {ticks} ticks identical, {compared} saved chunks, {} console lines", console.len());
    console
}

#[test]
fn cmdblock_matches_oracle() {
    let saves = mc_golden::load("worldcmdblock.golden").iter().filter(|r| r.op == "bechunk").count();
    let console = run("worldcmdblock.golden", 362, "cmdblock", true, saves);
    // (the packets are the original's, so the original ran these: the commands of the blocks really executed)
    // (the console log holds the translation keys: the test has no language file)
    let said = console.iter().filter(|l| *l == "chat.type.announcement").count();
    let admin = console.iter().filter(|l| *l == "chat.type.admin").count();
    eprintln!("cmdblock: {said} announcements, {admin} admin messages on the console");
    assert!(said >= 10, "the blocks' say commands were run: {said}");
    assert!(admin >= 25, "the blocks' other commands were run: {admin}");
}

#[test]
fn cmdblock2_matches_oracle() {
    let saves = mc_golden::load("worldcmdblock2.golden").iter().filter(|r| r.op == "bechunk").count();
    let console = run("worldcmdblock2.golden", 42, "cmdblock2", false, saves);
    assert!(!console.iter().any(|l| l == "chat.type.announcement"), "a disabled command block says nothing: {console:?}");
}
