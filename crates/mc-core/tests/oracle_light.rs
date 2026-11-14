//! Differential test: World.setBlockWithMetadata + the light engine vs. the original server (worldlight.golden:
//! scripted edits on the live ServerWorld after spawn generation; LightProbe). Two sites: one deep inside the
//! loaded spawn area, one on its edge (chunks beyond are unloaded, so area-loaded checks skip light updates).

use mc_core::chunk::Chunk;
use mc_core::nbt::{self, NamedCompound, Nbt, NbtCompound};
use mc_core::world::World;
use mc_golden::{load, Record};
use mc_jvm::JString;

/// The probe's hash: per chunk of the 5x5 around (sx, sz), -2 if unloaded, else height map and section arrays.
fn hash(world: &World, sx: i32, sz: i32) -> i32 {
    let mut h = 1i32;
    let mut add = |v: i32| h = h.wrapping_mul(31).wrapping_add(v);
    for dx in -2..=2 {
        for dz in -2..=2 {
            let Some(c) = world.chunk(sx + dx, sz + dz) else {
                add(-2);
                continue;
            };
            for &v in &c.height_map {
                add(v);
            }
            for s in &c.sections {
                match s {
                    None => add(-1),
                    Some(s) => {
                        for arr in [&s.blocks[..], &s.data[..], &s.block_light[..], &s.sky_light.as_ref().unwrap()[..]] {
                            for &b in arr.iter() {
                                add(b as i8 as i32);
                            }
                        }
                    }
                }
            }
        }
    }
    h
}

fn without_ticks(mut root: NbtCompound) -> Vec<u8> {
    let mut level = root.get_compound("Level").unwrap().copy();
    level.remove("TileTicks");
    root.put("Level", Nbt::Compound(level));
    nbt::write(&NamedCompound { name: JString::new(), compound: root }).unwrap()
}

/// Replays one site (record prefix `p`): `<p>chunk` loads, `<p>op` edits + hash, `<p>final` NBT.
/// The site is the chunk at (centre x, centre z) given; returns (edits, final chunks).
fn replay(records: &[Record], p: &str, site: (i32, i32)) -> (usize, usize) {
    let mut world = World::new(true);
    let mut time = 0;
    let (mut ops, mut finals) = (0, 0);
    for r in records {
        let Some(kind) = r.op.strip_prefix(p) else { continue };
        match kind {
            "chunk" => {
                let root = nbt::read(r.bytes(2)).unwrap().compound;
                time = root.get_compound("Level").unwrap().get_long("LastUpdate").unwrap();
                let mut ticks = Vec::new();
                world.insert_chunk(Chunk::load_nbt(&root, r.v(0).i(), r.v(1).i(), true, &mut ticks).unwrap().unwrap());
            }
            "op" => {
                let (x, y, z, id, meta) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i());
                let ok = world.set_block_with_metadata(x, y, z, id, meta, 2);
                assert_eq!(ok, r.v(6).z(), "line {}: edit {} returned", r.line, r.v(0).i());
                assert_eq!(
                    hash(&world, site.0, site.1),
                    r.v(7).i(),
                    "line {}: state after edit {} ({x},{y},{z}) := {id}:{meta}",
                    r.line,
                    r.v(0).i()
                );
                ops += 1;
            }
            "final" => {
                let (cx, cz) = (r.v(0).i(), r.v(1).i());
                let want = without_ticks(nbt::read(r.bytes(2)).unwrap().compound);
                let mut root = NbtCompound::new();
                root.put("Level", Nbt::Compound(world.chunk(cx, cz).unwrap().write_nbt(time, true, &[])));
                let got = nbt::write(&NamedCompound { name: JString::new(), compound: root }).unwrap();
                assert!(got == want, "line {}: final chunk {cx},{cz} differs", r.line);
                finals += 1;
            }
            _ => {} // "edge..." records when p == "light"
        }
    }
    (ops, finals)
}

/// The site chunk: the centre of the 7x7 initial chunks (inner site), or for the edge site the column of the last
/// loaded chunks (x) and the centre row (z).
fn site(records: &[Record], p: &str, edge: bool) -> (i32, i32) {
    let pos: Vec<(i32, i32)> = records.iter().filter(|r| r.op == format!("{p}chunk")).map(|r| (r.v(0).i(), r.v(1).i())).collect();
    let min_z = pos.iter().map(|c| c.1).min().unwrap();
    if edge {
        (pos.iter().map(|c| c.0).max().unwrap(), min_z + 3)
    } else {
        (pos.iter().map(|c| c.0).min().unwrap() + 3, min_z + 3)
    }
}

#[test]
fn light_engine_matches_oracle() {
    let records = load("worldlight.golden");
    let inner = replay(&records, "light", site(&records, "light", false));
    let edge = replay(&records, "lightedge", site(&records, "lightedge", true));
    assert_eq!((inner, edge), ((859, 25), (300, 15)));
    eprintln!(
        "light: {} + {} edits (inner + edge of the loaded area) with identical light/height/blocks after each, {} final chunks byte-identical",
        inner.0, edge.0, inner.1 + edge.1
    );
}
