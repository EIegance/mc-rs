//! Structure layout oracle (struct*.golden, StructureProbe, D38): fresh structure features run over the same
//! 81x81-chunk grid as getChunk calls them; every start as created (pieces, bounds, piece data) compared as NBT bytes
//! in the HashMap's iteration order.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::biome_source::BiomeSource;
use mc_core::nbt::{self, Nbt, NbtCompound};
use mc_core::structure::{StartContext, StartKind, StructureFeature};
use mc_golden::{load, Token};
use mc_jvm::{JString, JavaRandom};

fn children(c: &NbtCompound) -> Vec<String> {
    match c.get("Children") {
        Some(Nbt::List(l)) => l.elements.iter().map(|e| format!("{e:?}")).collect(),
        _ => vec![],
    }
}

/// Runs a fresh feature over the golden's grid.
fn run(file: &str, seed: i64, ty: WorldGeneratorType, kind: StartKind) -> StructureFeature {
    let records = load(file);
    let grid = records.iter().find(|r| r.op == "structgrid").unwrap();
    let (x0, z0, x1, z1) = (grid.v(0).i(), grid.v(1).i(), grid.v(2).i(), grid.v(3).i());
    let mut feature = StructureFeature::new(kind);
    let mut biome_source = BiomeSource::new(seed, ty);
    let world_random = JavaRandom::new(0);
    let mut ctx = StartContext { seed, biome_source: &mut biome_source, world_random: &world_random };
    for cx in x0..=x1 {
        for cz in z0..=z1 {
            feature.generate(seed, cx, cz, &mut ctx);
        }
    }
    feature
}

fn check(file: &str, seed: i64, ty: WorldGeneratorType, kind: StartKind, name: &str) -> usize {
    let records = load(file);
    let feature = run(file, seed, ty, kind);
    let is = |w: &Token| matches!(w, Token::Word(w) if w == name);
    let count = records.iter().find(|r| r.op == "structmap" && is(&r.tokens[0])).unwrap().v(1).i() as usize;
    let golden: Vec<_> = records.iter().filter(|r| r.op == "structstart" && is(&r.tokens[0])).collect();
    assert_eq!(golden.len(), count);
    let order = feature.in_map_order();
    assert_eq!(order.len(), count, "{file}: number of {name} starts");
    for (r, &i) in golden.iter().zip(order.iter()) {
        let s = &feature.starts[i];
        assert_eq!((s.chunk_x, s.chunk_z), (r.v(1).i(), r.v(2).i()), "{file}: {name} map order");
        let ours = s.to_nbt(s.chunk_x, s.chunk_z);
        let bytes = nbt::write_ref(&JString::from(""), &ours).unwrap();
        if bytes != r.bytes(3) {
            let theirs = nbt::read(r.bytes(3)).unwrap().compound;
            let (a, b) = (children(&ours), children(&theirs));
            let k = a.iter().zip(b.iter()).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
            panic!(
                "{file}: {name} start at chunk {},{} differs: {} vs {} pieces, first difference at piece {k}\n ours:   {}\n golden: {}",
                s.chunk_x,
                s.chunk_z,
                a.len(),
                b.len(),
                a.get(k).map_or("-", |v| v.as_str()),
                b.get(k).map_or("-", |v| v.as_str()),
            );
        }
    }
    count
}

#[test]
fn mineshaft_layouts_match_oracle() {
    let a = check("structdefault.golden", 42, WorldGeneratorType::Default, StartKind::Mineshaft, "Mineshaft");
    let b = check("structlarge.golden", -6214737271302233462, WorldGeneratorType::LargeBiomes, StartKind::Mineshaft, "Mineshaft");
    assert!(a > 0 && b > 0);
    eprintln!("structures: {} mineshaft starts identical (pieces, bounds, data, map order)", a + b);
}

#[test]
fn stronghold_layouts_match_oracle() {
    let a = check("structdefault.golden", 42, WorldGeneratorType::Default, StartKind::Stronghold, "Stronghold");
    let b = check("structlarge.golden", -6214737271302233462, WorldGeneratorType::LargeBiomes, StartKind::Stronghold, "Stronghold");
    assert!(a > 0 && b > 0);
    eprintln!("structures: {} stronghold starts identical (pieces, bounds, data, map order)", a + b);
}

#[test]
fn temple_layouts_match_oracle() {
    let a = check("structdefault.golden", 42, WorldGeneratorType::Default, StartKind::Temple, "Temple");
    let b = check("structlarge.golden", -6214737271302233462, WorldGeneratorType::LargeBiomes, StartKind::Temple, "Temple");
    // seed 42 has none within the 81x81 chunks; the large-biomes world has three
    assert!(a + b >= 3);
    eprintln!("structures: {} temple starts identical (pieces, bounds, data, map order)", a + b);
}

/// Where villages start. Their pieces are not ported yet (start creation panics, naming the chunk), so this
/// compares the first start the scan reaches with the original's.
#[test]
fn other_start_chunks_match_oracle() {
    let mut checked = 0;
    for (file, seed, ty) in [
        ("structdefault.golden", 42i64, WorldGeneratorType::Default),
        ("structlarge.golden", -6214737271302233462, WorldGeneratorType::LargeBiomes),
    ] {
        let records = load(file);
        {
            let (kind, name) = (StartKind::Village, "Village");
            let is = |w: &Token| matches!(w, Token::Word(w) if w == name);
            let want: Vec<(i32, i32)> =
                records.iter().filter(|r| r.op == "structstart" && is(&r.tokens[0])).map(|r| (r.v(1).i(), r.v(2).i())).collect();
            let got = std::panic::catch_unwind(|| run(file, seed, ty, kind).start_chunks());
            match got {
                Ok(chunks) => assert!(chunks.is_empty() && want.is_empty(), "{file}: {name}: {chunks:?} vs {want:?}"),
                Err(e) => {
                    let msg = e.downcast_ref::<String>().cloned().unwrap_or_default();
                    assert!(
                        want.iter().any(|w| msg.contains(&format!("chunk {},{})", w.0, w.1))),
                        "{file}: {name}: {msg} is not one of the original's starts {want:?}"
                    );
                    checked += 1;
                }
            }
        }
    }
    assert!(checked >= 1);
    eprintln!("structures: {checked} village start chunks are the original's");
}

/// Single starts from a seeded Random at chunks anywhere (`structlayout`): the layout as NBT bytes and the Random's
/// state after.
fn check_layouts(name: &str, create: impl Fn(&JavaRandom, i32, i32) -> mc_core::structure::StructureStart) -> usize {
    let mut n = 0;
    for file in ["structdefault.golden", "structlarge.golden"] {
        for r in load(file).iter().filter(|r| r.op == "structlayout" && matches!(&r.tokens[0], Token::Word(w) if w == name)) {
            let (seed, cx, cz) = (r.v(1).l(), r.v(2).i(), r.v(3).i());
            let random = JavaRandom::new(seed);
            let s = create(&random, cx, cz);
            let ours = s.to_nbt(cx, cz);
            let bytes = nbt::write_ref(&JString::from(""), &ours).unwrap();
            if bytes != r.bytes(4) {
                let theirs = nbt::read(r.bytes(4)).unwrap().compound;
                let (a, b) = (children(&ours), children(&theirs));
                let k = a.iter().zip(b.iter()).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
                panic!(
                    "{file} line {}: {name} seed {seed} at {cx},{cz}: {} vs {} pieces, first difference at piece {k}\n ours:   {}\n golden: {}",
                    r.line,
                    a.len(),
                    b.len(),
                    a.get(k).map_or("-", |v| v.as_str()),
                    b.get(k).map_or("-", |v| v.as_str()),
                );
            }
            assert_eq!(random.next_long(), r.v(5).l(), "{file} line {}: Random after the {name} start", r.line);
            n += 1;
        }
    }
    n
}

#[test]
fn stronghold_layouts_from_seeds_match_oracle() {
    let n = check_layouts("Stronghold", mc_core::structure::stronghold::create_start);
    assert_eq!(n, 600);
    eprintln!("structures: {n} seeded stronghold starts identical (pieces, data, Random after)");
}
