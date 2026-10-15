//! The saved chunks of the minecart scenarios (`CartBase.saveCartChunk`, `cartchunk i:tick i:cx i:cz <hex>`): the chunk as the
//! original saves it, with the minecarts as the only entities and without TileTicks, against the port's.

use mc_core::nbt::{self, NamedCompound, Nbt, NbtCompound};
use mc_jvm::JString;

/// The chunk as the port saves it, with the minecarts as the only entities, and without TileTicks.
pub fn chunk_bytes(world: &mc_core::world::World, cx: i32, cz: i32) -> Vec<u8> {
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

/// Compares the chunks recorded before iteration `t + 1` (the state after tick `t`) with the port's.
pub fn check(saved: &[mc_golden::Record], world: &mc_core::world::World, t: i32, compared: &mut usize) {
    for r in saved.iter().filter(|r| r.v(0).i() == t + 1) {
        let (cx, cz) = (r.v(1).i(), r.v(2).i());
        let want = without_ticks(nbt::read(r.bytes(3)).unwrap().compound);
        let have = chunk_bytes(world, cx, cz);
        if have != want {
            let w = nbt::read(&want).unwrap().compound;
            let h = nbt::read(&have).unwrap().compound;
            let ents = |c: &NbtCompound| format!("{:?}", c.get_compound("Level").and_then(|l| l.get_list("Entities").cloned()));
            eprintln!("want entities: {}", ents(&w));
            eprintln!("have entities: {}", ents(&h));
            panic!("tick {t}: the saved chunk {cx},{cz} differs (its minecarts)");
        }
        *compared += 1;
    }
}
