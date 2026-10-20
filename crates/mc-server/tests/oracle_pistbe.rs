//! Differential test (COV3b): pistons next to every block entity block (pushed, pulled by a sticky piston, behind a stone block,
//! in front of one), pistons powered from the places only quasi-connectivity reaches, three sticky-piston clocks with a primed TNT
//! each (the explosion meets a moving block), and the chunks of the area saved with their block entities at ticks 60 and 140; the
//! blocks of the area (`cdelta`), the packets, every entity's state and the saved chunks match the original's
//! (oracle/golden/worldpistbe.golden, ScenarioPistbe).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
mod stage;

use common::Ticks;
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

#[test]
fn pistbe_matches_oracle() {
    let mut cells: Option<cells::Cells> = None;
    let mut saved = 0;
    stage::run_stage("worldpistbe.golden", 150, "pistbe", |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, 150);
        // the chunks the probe saved before tick t + 1 (the state after tick t)
        for r in run.records.at_tick(t + 1).filter(|r| r.op == "bechunk" && r.v(0).i() == t + 1).cloned().collect::<Vec<_>>() {
            let (cx, cz) = (r.v(1).i(), r.v(2).i());
            let want = without_ticks(nbt::read(r.bytes(3)).unwrap().compound);
            let have = chunk_bytes(&run.server.world, cx, cz);
            assert!(have == want, "tick {t}: the saved chunk {cx},{cz} differs");
            saved += 1;
        }
    });
    let c = cells.expect("cells");
    assert!(c.changes > 100, "the pistons moved something");
    assert!(saved > 4, "chunks were compared");
    eprintln!("pistbe: {} cell changes, {saved} saved chunks", c.changes);
}
