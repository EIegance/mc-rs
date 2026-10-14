//! Differential test (D194): chest minecarts with loot are saved with their chunk, reloaded from that save and saved again
//! (oracle/golden/worldcartchest.golden, ScenarioCartchest). The chunks as the original saves them (the minecarts as the
//! only entities: position, motion, the loot's slots, enchantments, a name, damage values) are compared byte for byte with
//! the port's, before and after the reload. The packets of both connections and every entity's state match the original's.

#[allow(dead_code)]
mod common;
mod stage;

use mc_core::nbt::{self, NamedCompound, Nbt, NbtCompound};
use mc_jvm::JString;

/// The chunk as the port saves it, with the minecarts as the only entities, and without TileTicks.
fn chunk_bytes(world: &mc_core::world::World, cx: i32, cz: i32) -> Vec<u8> {
    let mut root = world.saved_chunk_root(cx, cz);
    let mut level = root.get_compound("Level").unwrap().copy();
    level.remove("TileTicks");
    let mut kept = nbt::NbtList::new();
    if let Some(list) = level.get_list("Entities") {
        for e in &list.elements {
            if let Nbt::Compound(c) = e {
                if c.get_string("id").is_some_and(|id| id.to_string().starts_with("Minecart")) {
                    kept.elements.push(e.clone());
                }
            }
        }
    }
    level.put("Entities", Nbt::List(kept));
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
fn cartchest_matches_oracle() {
    let records = mc_golden::load("worldcartchest.golden");
    let saved: Vec<_> = records.iter().filter(|r| r.op == "cartchunk").cloned().collect();
    assert_eq!(saved.len(), 3);
    let mut compared = 0;
    stage::run_stage("worldcartchest.golden", 44, "cartchest", |run, t| {
        // a chunk recorded before iteration i is the state after tick i - 1
        for r in saved.iter().filter(|r| r.v(0).i() == t + 1) {
            let (cx, cz) = (r.v(1).i(), r.v(2).i());
            let want = without_ticks(nbt::read(r.bytes(3)).unwrap().compound);
            let have = chunk_bytes(&run.server.world, cx, cz);
            assert!(have == want, "tick {t}: the saved chunk {cx},{cz} differs (its minecarts)");
            compared += 1;
        }
    });
    assert_eq!(compared, saved.len());
}
