//! Differential test (COV3b): block entities of every kind made from tags (a tagged chest, a furnace mid-smelt, a brewing stand mid-brew,
//! a hopper over a chest, a dispenser, a dropper, a sign, a skull with an owner, a note block, a jukebox with a disc, a beacon with
//! effects, an enchanting table, an ender chest, a comparator, a command block, a daylight detector, two spawners with `SpawnData`):
//! the tag each writes back, the saved chunks (`bechunk`) at ticks 4, 60, 100 and 149 and each of them read by the chunk loader and
//! written again (`bechunk2`), and the packets / entities while they tick match the original's (oracle/golden/worldbentnbt.golden,
//! ScenarioBentnbt).

#[allow(dead_code)]
mod common;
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

/// `AnvilChunkStorage.loadChunk(world, cx, cz, nbt)` and `writeChunkToNbt` of the chunk made.
fn reloaded_bytes(world: &mc_core::world::World, saved: &NbtCompound, cx: i32, cz: i32) -> Vec<u8> {
    let mut ticks = Vec::new();
    let chunk = mc_core::chunk::Chunk::load_nbt(saved, cx, cz, true, &mut ticks).expect("the chunk reads").expect("a chunk");
    let mut level = chunk.write_nbt(world.time, true, &[]);
    level.remove("TileTicks");
    let mut root = NbtCompound::new();
    root.put("Level", Nbt::Compound(level));
    nbt::write(&NamedCompound { name: JString::new(), compound: root }).unwrap()
}

#[test]
fn bentnbt_matches_oracle() {
    let mut saved = 0;
    stage::run_stage("worldbentnbt.golden", 150, "bentnbt", |run, t| {
        if let Some(r) = run.records.at_tick(t + 1).find(|r| r.op == "bestat" && r.v(0).i() == t + 1).cloned() {
            let (px, py, pz) = (run.records.iter().find(|q| q.op == "benbt").map(|q| q.v(1).i() + 9).unwrap(), run.records.iter().find(|q| q.op == "benbt").unwrap().v(2).i(), run.records.iter().find(|q| q.op == "benbt").unwrap().v(3).i() - 3);
            let w = &mut run.server.world;
            let timer = match w.get_block_entity(px - 5, py, pz + 3) {
                Some(mc_core::block_entity::BlockEntity::BrewingStand(b)) => b.timer,
                other => panic!("not a brewing stand: {other:?}"),
            };
            let have = [w.get_block_metadata(px - 5, py, pz + 3), w.get_block(px - 7, py, pz + 3), w.get_block_metadata(px - 7, py, pz + 3), timer];
            let want = [r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i()];
            if have != want {
                for q in run.records.iter().filter(|q| q.op == "bedebug") {
                    eprintln!("bedebug hasPotion {} findHasPotion {} removed {}", q.v(1).i(), q.v(2).i(), q.v(3).i());
                }
                for q in run.records.iter().filter(|q| q.op == "bestat").take(12) {
                    eprintln!("bestat {} {} {} {} {}", q.v(0).i(), q.v(1).i(), q.v(2).i(), q.v(3).i(), q.v(4).i());
                }
            }
            assert_eq!(have, want, "tick {t}: the brewing stand's metadata, the furnace's id and metadata");
        }
        // the chunks the probe saved before tick t + 1 (the state after tick t), and what reading them back makes
        for r in run.records.at_tick(t + 1).filter(|r| r.op == "bechunk" && r.v(0).i() == t + 1).cloned().collect::<Vec<_>>() {
            let (cx, cz) = (r.v(1).i(), r.v(2).i());
            let tree = nbt::read(r.bytes(3)).unwrap().compound;
            if chunk_bytes(&run.server.world, cx, cz) != without_ticks(tree.clone()) {
                let have = nbt::read(&chunk_bytes(&run.server.world, cx, cz)).unwrap().compound;
                let (hl, wl) = (have.get_compound("Level").unwrap(), tree.get_compound("Level").unwrap());
                let n = |l: &NbtCompound| l.get_list("TileEntities").map_or(0, |x| x.elements.len());
                eprintln!("tick {t}: chunk {cx},{cz}: tile entities want {} have {}", n(wl), n(hl));
                for k in ["Sections", "HeightMap", "LastUpdate", "InhabitedTime", "TerrainPopulated", "Biomes", "xPos", "zPos"] {
                    if format!("{:?}", hl.get(k)) != format!("{:?}", wl.get(k)) {
                        eprintln!("  field {k} differs");
                        if k == "Sections" {
                            let (ws, hs) = (wl.get_list("Sections").unwrap(), hl.get_list("Sections").unwrap());
                            eprintln!("  sections want {} have {}", ws.elements.len(), hs.elements.len());
                            for (a, b) in ws.elements.iter().zip(hs.elements.iter()) {
                                let (Nbt::Compound(a), Nbt::Compound(b)) = (a, b) else { continue };
                                for key in ["Y", "Blocks", "Data", "BlockLight", "SkyLight", "Add"] {
                                    if format!("{:?}", a.get(key)) != format!("{:?}", b.get(key)) {
                                        let (Some(Nbt::ByteArray(x)), Some(Nbt::ByteArray(y))) = (a.get(key), b.get(key)) else { eprintln!("   section key {key} differs ({:?} / {:?})", a.get(key).map(|_| 1), b.get(key).map(|_| 1)); continue };
                                        let d: Vec<_> = x.iter().zip(y.iter()).enumerate().filter(|(_, (p, q))| p != q).take(6).map(|(i, (p, q))| (i, *p, *q)).collect();
                                        eprintln!("   section key {key}: first diffs (index, want, have) {d:?}");
                                    }
                                }
                            }
                        }
                    }
                }
                panic!("tick {t}: the saved chunk {cx},{cz} differs");
            }
            let again = run.records.at_tick(t + 1).find(|q| q.op == "bechunk2" && q.v(0).i() == t + 1 && q.v(1).i() == cx && q.v(2).i() == cz).cloned().expect("the bechunk2 record");
            assert!(reloaded_bytes(&run.server.world, &tree, cx, cz) == without_ticks(nbt::read(again.bytes(3)).unwrap().compound), "tick {t}: the chunk {cx},{cz} read back and saved again differs");
            saved += 1;
        }
    });
    assert!(saved >= 8, "chunks were compared");
    eprintln!("bentnbt: {saved} saved chunks, each read back");
}
