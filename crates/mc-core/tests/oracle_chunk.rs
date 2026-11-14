//! Differential test: chunk state after generation, Anvil chunk NBT writing and loading (incl. damaged data) vs.
//! the original game (oracle/golden/chunknbt.golden).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::chunk::{Chunk, StoredTick, TickEntry};
use mc_core::nbt::{self, NamedCompound, Nbt, NbtCompound};
use mc_core::overworld::OverworldGenerator;
use mc_golden::{load, Record, Token, Value};
use mc_jvm::JString;

const TYPES: [WorldGeneratorType; 3] =
    [WorldGeneratorType::Default, WorldGeneratorType::LargeBiomes, WorldGeneratorType::Default11];

/// `getChunk` up to the chunk object: blocks -> sections, biome bytes, populateHeightMap.
fn generated(g: &mut OverworldGenerator, cx: i32, cz: i32) -> Chunk {
    let raw = g.generate(cx, cz);
    let mut c = Chunk::from_blocks(&raw.blocks, cx, cz, true);
    c.biomes = raw.biomes.to_vec();
    c.populate_height_map(true);
    c
}

fn sections_of(c: &Chunk) -> Vec<i32> {
    c.sections.iter().flatten().flat_map(|s| [s.offset_y() >> 4, s.non_air_block_count(), s.random_ticking_block_count()]).collect()
}

fn ints(t: &[Token]) -> Vec<i32> {
    t.iter()
        .map(|t| match t {
            Token::Val(Value::I(v)) => *v,
            other => panic!("not an int: {other:?}"),
        })
        .collect()
}

fn write_root(level: NbtCompound) -> Vec<u8> {
    let mut root = NbtCompound::new();
    root.put("Level", Nbt::Compound(level));
    nbt::write(&NamedCompound { name: JString::new(), compound: root }).unwrap()
}

/// What `ServerWorld.loadScheduledTick` leaves in the world for the stored ticks: de-duplicated by position and
/// block (`ScheduledTick.equals`; distinct ids here), time `delay + worldTime` only for block > 0, iterated in
/// TreeSet order (time, priority, insertion id). As (block, x, y, z, time, priority).
/// (block, x, y, z, time, priority)
type Tick = (i32, i32, i32, i32, i64, i32);

fn world_ticks(stored: &[StoredTick], world_time: i64) -> Vec<Tick> {
    let mut set: Vec<(i64, i32, usize, Tick)> = Vec::new();
    for (id, t) in stored.iter().enumerate() {
        if set.iter().any(|e| (e.3 .1, e.3 .2, e.3 .3, e.3 .0) == (t.x, t.y, t.z, t.block)) {
            continue;
        }
        let time = t.world_time(world_time);
        set.push((time, t.priority, id, (t.block, t.x, t.y, t.z, time, t.priority)));
    }
    set.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    set.into_iter().map(|e| e.3).collect()
}

fn word(r: &Record, n: usize) -> &str {
    match &r.tokens[n] {
        Token::Word(w) => w,
        other => panic!("line {}: token {n} is not a word: {other:?}", r.line),
    }
}

#[test]
fn chunks_match_oracle() {
    mc_core::fallback::set_oracle_vanilla(true); // the original erases / drops ids it lacks (F2 keeps them in play)
    let records = load("chunknbt.golden");
    let mut gen: Option<((i64, i32), OverworldGenerator)> = None;
    let (mut states, mut writes, mut loads) = (0, 0, 0);
    let mut outcomes = std::collections::BTreeMap::new();
    for r in &records {
        let ctx = format!("line {}: {}", r.line, r.op);
        match r.op.as_str() {
            "chunkstate" | "chunknbt" => {
                let key = (r.v(0).l(), r.v(1).i());
                if gen.as_ref().map(|g| g.0) != Some(key) {
                    gen = Some((key, OverworldGenerator::new(key.0, TYPES[key.1 as usize])));
                }
                let g = &mut gen.as_mut().unwrap().1;
                let (cx, cz) = (r.v(2).i(), r.v(3).i());
                let mut c = generated(g, cx, cz);
                if r.op == "chunkstate" {
                    assert_eq!(c.lowest_height, r.v(4).i(), "{ctx}: lowestHeight");
                    assert_eq!(c.height_map, ints(r.tokens_between("heights", Some("sections"))), "{ctx}: heights");
                    assert_eq!(sections_of(&c), ints(r.tokens_between("sections", Some("sky"))), "{ctx}: sections");
                    let sky: Vec<&[u8]> = r
                        .tokens_between("sky", None)
                        .iter()
                        .map(|t| match t {
                            Token::Bytes(b) => &b[..],
                            other => panic!("{other:?}"),
                        })
                        .collect();
                    let got: Vec<&[u8]> = c.sections.iter().flatten().map(|s| &s.sky_light.as_ref().unwrap()[..]).collect();
                    assert_eq!(got, sky, "{ctx}: sky light");
                    states += 1;
                } else {
                    let time = r.v(4).l();
                    c.terrain_populated = r.v(5).z();
                    c.inhabited_time = r.v(6).l();
                    let mut ticks = Vec::new();
                    let has_ticks = r.tokens.iter().any(|t| matches!(t, Token::Word(w) if w == "thistick"));
                    let parts = if has_ticks {
                        vec![r.tokens_between("ticks", Some("thistick")), r.tokens_between("thistick", Some("nbt"))]
                    } else {
                        vec![]
                    };
                    for part in parts {
                        let vals: Vec<Value> = part
                            .iter()
                            .map(|t| match t {
                                Token::Val(v) => *v,
                                other => panic!("{other:?}"),
                            })
                            .collect();
                        for t in vals.chunks(6) {
                            ticks.push(TickEntry {
                                block: t[0].i(),
                                x: t[1].i(),
                                y: t[2].i(),
                                z: t[3].i(),
                                time: t[4].l(),
                                priority: t[5].i(),
                            });
                        }
                    }
                    let got = write_root(c.write_nbt(time, true, &ticks));
                    let want = match r.tokens.last().unwrap() {
                        Token::Bytes(b) => b,
                        other => panic!("{other:?}"),
                    };
                    assert!(got == *want, "{ctx}: chunk {cx},{cz}: written NBT differs ({} vs {} bytes)", got.len(), want.len());
                    writes += 1;
                }
            }
            "chunkload" => {
                let (variant, cx, cz, time) = (r.v(0).i(), r.v(3).i(), r.v(4).i(), r.v(5).l());
                let root = nbt::read(r.bytes(7)).expect("input parses").compound;
                let sky = variant != 21; // variant 21: a world without sky light
                let mut stored = Vec::new();
                let got = Chunk::load_nbt(&root, cx, cz, sky, &mut stored);
                let result = word(r, 9);
                let want_ticks: Vec<Tick> = r
                    .tokens_between("worldticks", None)
                    .chunks(6)
                    .map(|t| {
                        let v = |k: usize| match &t[k] {
                            Token::Val(v) => *v,
                            other => panic!("{other:?}"),
                        };
                        (v(0).i(), v(1).i(), v(2).i(), v(3).i(), v(4).l(), v(5).i())
                    })
                    .collect();
                assert_eq!(world_ticks(&stored, time), want_ticks, "{ctx} variant {variant}: world ticks");
                match got {
                    Ok(None) => assert_eq!(result, "null", "{ctx} variant {variant}"),
                    Err(e) => assert_eq!(result, format!("err:{}", e.java_name()), "{ctx} variant {variant}"),
                    Ok(Some(c)) => {
                        assert_eq!(result, "ok", "{ctx} variant {variant}");
                        assert_eq!((c.x, c.z), (r.v(10).i(), r.v(11).i()), "{ctx} variant {variant}: position");
                        assert_eq!(sections_of(&c), ints(r.tokens_between("sections", Some("nbt"))), "{ctx} variant {variant}");
                        // re-written with the world's (loaded) ticks, as the original's writeChunkToNbt sees them
                        let ticks: Vec<TickEntry> = want_ticks
                            .iter()
                            .map(|&(block, x, y, z, time, priority)| TickEntry { block, x, y, z, time, priority })
                            .collect();
                        let got = write_root(c.write_nbt(time, sky, &ticks));
                        let want = match &r.tokens_between("nbt", Some("worldticks"))[0] {
                            Token::Bytes(b) => b,
                            other => panic!("{other:?}"),
                        };
                        assert!(got == *want, "{ctx} variant {variant}: re-written NBT differs");
                    }
                }
                *outcomes.entry(result.to_string()).or_insert(0) += 1;
                loads += 1;
            }
            other => panic!("unknown op {other}"),
        }
    }
    assert_eq!((states, writes, loads), (24, 24, 384));
    eprintln!("chunknbt: {states} chunk states, {writes} written chunks (byte-identical NBT), {loads} loads {outcomes:?}");
}
