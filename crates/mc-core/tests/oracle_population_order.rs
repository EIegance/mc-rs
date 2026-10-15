//! Population depends on the ORDER chunks are loaded (play-test 2026-10-15: "different trees in oak forests" between the
//! original single-player and the Rust sandbox, same seed). A feature spills into the neighbour chunks and sees what
//! is already there, and the big oak generator keeps per-biome state (D31). Two load orders of the same chunks
//! (ServerProbe mode "popworld", `PopOrderProbe.java`), seed 570934497, structures on, after the spawn area:
//!
//! * `vanilla`: `ChunkMap.addPlayer` / `movePlayer` for a view radius 8 player moving one chunk east per step along
//!   chunk z = -16 from x = 42 to 56 (the whole square at the start, then the entering chunks, x outer, z inner);
//! * `ring`: the Rust sandbox's single-player loop (nearest Chebyshev ring first at every position).
//!
//! Each golden is the ORIGINAL server's saved world after that order. The port, loading the same chunks in the same
//! order, must reproduce every saved chunk byte for byte (so the port's population is right in either order), and the
//! two goldens must differ from each other (so the order alone changes the world, in the original).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::nbt::{self, Nbt};
use mc_core::server;
use mc_core::world::World;
use mc_golden::{load, Record};
use mc_jvm::JString;
use std::collections::BTreeMap;

const SEED: i64 = 570934497;
const VIEW: i32 = 8;
const START_X: i32 = 42;
const END_X: i32 = 56;
const Z: i32 = -16;

fn within(cx: i32, cz: i32, px: i32, pz: i32, v: i32) -> bool {
    let (dx, dz) = (cx - px, cz - pz);
    if dx < -v || dx > v {
        false
    } else {
        dz >= -v && dz <= v
    }
}

/// The chunks in load order of a variant (the same lists as `PopOrderProbe.load`).
fn order(variant: &str) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    match variant {
        "vanilla" => {
            for gx in START_X - VIEW..=START_X + VIEW {
                for gz in Z - VIEW..=Z + VIEW {
                    out.push((gx, gz));
                }
            }
            for cx in START_X + 1..=END_X {
                let ox = cx - 1;
                for gx in cx - VIEW..=cx + VIEW {
                    for gz in Z - VIEW..=Z + VIEW {
                        if !within(gx, gz, ox, Z, VIEW) {
                            out.push((gx, gz));
                        }
                    }
                }
            }
        }
        "ring" => {
            for cx in START_X..=END_X {
                for r in 0..=VIEW {
                    for dx in -r..=r {
                        for dz in -r..=r {
                            if dx.abs().max(dz.abs()) == r {
                                out.push((cx + dx, Z + dz));
                            }
                        }
                    }
                }
            }
        }
        _ => panic!("variant {variant}"),
    }
    out
}

/// The block ids (y * 256 + z * 16 + x) of a saved chunk's NBT.
fn blocks_of(bytes: &[u8]) -> Vec<u8> {
    let root = nbt::read(bytes).expect("chunk nbt").compound;
    let level = root.get_compound("Level").expect("Level");
    let mut out = vec![0u8; 16 * 16 * 256];
    if let Some(Nbt::List(l)) = level.get("Sections") {
        for e in &l.elements {
            let Nbt::Compound(s) = e else { panic!() };
            let y = match s.get("Y") {
                Some(Nbt::Byte(b)) => *b as usize,
                _ => panic!(),
            };
            let Some(Nbt::ByteArray(b)) = s.get("Blocks") else { panic!() };
            out[y * 4096..y * 4096 + 4096].copy_from_slice(b);
        }
    }
    out
}

fn kind(id: u8) -> &'static str {
    match id {
        17 => "log",
        18 => "leaves",
        0 => "air",
        _ => "other",
    }
}

fn check_variant(variant: &str, file: &str) -> BTreeMap<(i32, i32), Vec<u8>> {
    let records = load(file);
    let golden: Vec<&Record> = records.iter().filter(|r| r.op == "worldchunk").collect();
    let loads = order(variant);
    let want = records.iter().find(|r| r.op == "poploads").expect("poploads").v(0).i() as usize;
    let distinct: std::collections::BTreeSet<_> = loads.iter().copied().collect();
    assert_eq!(distinct.len(), want, "{variant}: the probe's number of distinct loads");
    let started = server::start_with(SEED, WorldGeneratorType::Default, true);
    let mut world: World = started.world;
    for &(x, z) in &loads {
        world.load_chunk(x, z);
    }
    let mut gold_set: Vec<(i32, i32)> = golden.iter().map(|r| (r.v(0).i(), r.v(1).i())).collect();
    gold_set.sort();
    let mut ours_set: Vec<(i32, i32)> = world.source.as_ref().unwrap().load_order.clone();
    ours_set.sort();
    assert_eq!(ours_set, gold_set, "{variant}: the set of loaded chunks");
    let ticks: Vec<_> = world.scheduled_ticks().copied().collect();
    let mut bad = Vec::new();
    let mut blocks = BTreeMap::new();
    let mut populated = 0;
    for r in &golden {
        let (cx, cz) = (r.v(0).i(), r.v(1).i());
        let root = nbt::read(r.bytes(2)).expect("chunk nbt").compound;
        let level = root.get_compound("Level").expect("Level");
        let time = level.get_long("LastUpdate").unwrap();
        let chunk = world.chunk(cx, cz).unwrap();
        populated += chunk.terrain_populated as usize;
        let ours = chunk.write_nbt(time, true, &ticks);
        let mut ours_root = nbt::NbtCompound::new();
        ours_root.put("Level", Nbt::Compound(ours));
        let bytes = nbt::write_ref(&JString::from(""), &ours_root).unwrap();
        if bytes != r.bytes(2) {
            bad.push((cx, cz));
        }
        blocks.insert((cx, cz), blocks_of(r.bytes(2)));
    }
    eprintln!("{variant}: {} loads, {} saved chunks ({populated} populated), {} differ from the original", loads.len(), golden.len(), bad.len());
    assert!(bad.is_empty(), "{variant}: {} of {} chunks differ, e.g. {:?}", bad.len(), golden.len(), &bad[..bad.len().min(8)]);
    blocks
}

/// The tracker the sandbox's single-player loop uses (`mc_core::view_order`) yields exactly the vanilla order the
/// golden was captured with: a player at the centre of chunk (42, -16) (as `addPlayer`), then 16 blocks east per step.
#[test]
fn view_tracker_is_the_vanilla_order() {
    let mut t = mc_core::view_order::ViewTracker::new();
    let mut got = Vec::new();
    for cx in START_X..=END_X {
        t.update(cx as f64 * 16.0 + 8.0, Z as f64 * 16.0 + 8.0, VIEW, &mut got);
    }
    assert_eq!(got, order("vanilla"));
}

#[test]
fn population_order_matches_oracle() {
    let van = check_variant("vanilla", "worldpopvan.golden");
    let ring = check_variant("ring", "worldpopring.golden");
    // the two original worlds: the same chunks, populated in another order
    let mut by_kind: BTreeMap<String, usize> = BTreeMap::new();
    let (mut common, mut differing, mut differing_blocks) = (0, 0, 0usize);
    let mut around = Vec::new();
    for (pos, a) in &van {
        let Some(b) = ring.get(pos) else { continue };
        common += 1;
        let n = a.iter().zip(b.iter()).filter(|(p, q)| p != q).count();
        if n > 0 {
            differing += 1;
            differing_blocks += n;
            for (p, q) in a.iter().zip(b.iter()) {
                if p != q {
                    *by_kind.entry(format!("{}->{}", kind(*p), kind(*q))).or_default() += 1;
                }
            }
        }
        if (50..=60).contains(&pos.0) && (-20..=-12).contains(&pos.1) {
            around.push((*pos, n));
        }
    }
    eprintln!("vanilla order vs ring order, ORIGINAL server: {common} common chunks, {differing} differ, {differing_blocks} blocks");
    eprintln!("  by kind (vanilla -> ring): {by_kind:?}");
    eprintln!("  chunks 50..60 x -20..-12 (the play-test spot is 55,-16): {around:?}");
    assert!(differing > 0, "the load order must change the population in the original");
}
