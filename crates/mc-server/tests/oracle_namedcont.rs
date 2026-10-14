//! Differential test (D193): containers placed from an item with a display name keep it as their custom name
//! (oracle/golden/worldnamedcont.golden, ScenarioNamedcont): a furnace, a dispenser, a dropper, a hopper, a brewing stand,
//! chests (single, double with a name on one half or both, trapped) and a furnace with the empty name are placed, opened
//! with the empty hand (the window's name and custom-name flag) and closed; the saved chunks (the `CustomName` of each block
//! entity) are compared with the original's. The packets of both connections and every entity's state match the original's.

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

#[test]
fn namedcont_matches_oracle() {
    let records = mc_golden::load("worldnamedcont.golden");
    let saved: Vec<_> = records.iter().filter(|r| r.op == "bechunk").cloned().collect();
    assert!(!saved.is_empty());
    let mut compared = 0;
    stage::run_stage("worldnamedcont.golden", 152, "namedcont", |run, t| {
        // a chunk recorded before iteration i is the state after tick i - 1
        for r in saved.iter().filter(|r| r.v(0).i() == t + 1) {
            let (cx, cz) = (r.v(1).i(), r.v(2).i());
            let want = without_ticks(nbt::read(r.bytes(3)).unwrap().compound);
            let have = chunk_bytes(&run.server.world, cx, cz);
            assert!(have == want, "tick {t}: the saved chunk {cx},{cz} differs (its block entities)");
            compared += 1;
        }
    });
    assert!(compared > 0);
}
