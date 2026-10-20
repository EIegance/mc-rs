//! The bonus chest (F1-FLAT2): a Rust start of a new world with `WorldSettings.enableBonusChest` (`ServerWorld.initSpawnPoint` ->
//! `placeBonusChest`: ten tries from `World.random` around the spawn point, `BonusChestFeature` with the nine-entry loot table and ten
//! picks) against the original dedicated server's saved world (oracle/golden/worldbonus*.golden, BonusProbe). Every chunk within 3
//! of the spawn chunk is compared as NBT byte for byte (the chest's block entity with its items, the torches, the light), the others
//! by hash, then `World.random` after generation and level.dat.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::nbt::{self, Nbt, NbtCompound};
use mc_core::server::{self, StartedWorld};
use mc_golden::load;
use mc_jvm::JString;

/// BonusProbe's `worldchunkh` hash: FNV-1a over the chunk's NBT bytes.
fn fnv(b: &[u8]) -> i64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &x in b {
        h ^= x as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h as i64
}

/// The chests and torches in the chunks of the golden records, as (block, x, y, z) in the world.
fn bonus_blocks(world: &mc_core::world::World, chunks: &[(i32, i32)]) -> Vec<(i32, i32, i32, i32)> {
    let mut out = Vec::new();
    for &(cx, cz) in chunks {
        let c = world.chunk(cx, cz).unwrap();
        for (si, s) in c.sections.iter().enumerate() {
            let Some(s) = s else { continue };
            for (i, &b) in s.blocks.iter().enumerate() {
                if b == 54 || b == 50 {
                    let (lx, ly, lz) = ((i & 15) as i32, (i >> 8) as i32 + si as i32 * 16, ((i >> 4) & 15) as i32);
                    out.push((b as i32, cx * 16 + lx, ly, cz * 16 + lz));
                }
            }
        }
    }
    out
}

/// `chest`: whether the original placed the bonus chest (ten tries can all fail: seed 10).
fn check(file: &str, seed: i64, generator_name: &str, structures: bool, chest: bool, start: impl Fn() -> StartedWorld) {
    let records = load(file);
    let golden: Vec<_> = records.iter().filter(|r| r.op == "worldchunk" || r.op == "worldchunkh").collect();
    let started = start();
    let world = started.world;
    let level = records.iter().find(|r| r.op == "leveldat").expect("leveldat record");
    let gold_level = nbt::read(level.bytes(0)).unwrap().compound;
    let data = gold_level.get_compound("Data").unwrap();
    let spawn = (data.get_int("SpawnX").unwrap(), data.get_int("SpawnY").unwrap(), data.get_int("SpawnZ").unwrap());
    assert_eq!(started.spawn, spawn, "{file}: the spawn point");
    let mut gold_set: Vec<(i32, i32)> = golden.iter().map(|r| (r.v(0).i(), r.v(1).i())).collect();
    gold_set.sort();
    let mut ours_set: Vec<(i32, i32)> = world.source.as_ref().unwrap().load_order.clone();
    ours_set.sort();
    assert_eq!(ours_set, gold_set, "{file}: the set of loaded chunks");
    let ticks: Vec<_> = world.scheduled_ticks().copied().collect();
    let mut bad = Vec::new();
    for r in &golden {
        let (cx, cz) = (r.v(0).i(), r.v(1).i());
        let chunk = world.chunk(cx, cz).unwrap();
        if r.op == "worldchunkh" {
            let ours = chunk.write_nbt(0, true, &ticks);
            let mut ours_root = NbtCompound::new();
            ours_root.put("Level", Nbt::Compound(ours));
            let bytes = nbt::write_ref(&JString::from(""), &ours_root).unwrap();
            if fnv(&bytes) != r.v(2).l() {
                bad.push(format!("chunk {cx},{cz} (hash only)"));
            }
            continue;
        }
        let root = nbt::read(r.bytes(2)).expect("chunk nbt").compound;
        let time = root.get_compound("Level").expect("Level").get_long("LastUpdate").unwrap();
        let ours = chunk.write_nbt(time, true, &ticks);
        let mut ours_root = NbtCompound::new();
        ours_root.put("Level", Nbt::Compound(ours));
        let bytes = nbt::write_ref(&JString::from(""), &ours_root).unwrap();
        if bytes != r.bytes(2) {
            bad.push(format!("chunk {cx},{cz}: differs ({} bytes vs golden {})", bytes.len(), r.bytes(2).len()));
        }
    }
    if !bad.is_empty() {
        let shown: Vec<_> = bad.iter().take(12).cloned().collect();
        panic!("{file}: {} of {} chunks differ:\n{}", bad.len(), golden.len(), shown.join("\n"));
    }
    // the bonus chest is in the golden (a golden without one would prove nothing)
    let mut blocks = bonus_blocks(&world, &gold_set);
    blocks.sort();
    let chests: Vec<_> = blocks.iter().filter(|b| b.0 == 54).collect();
    let torches = blocks.iter().filter(|b| b.0 == 50).count();
    let block_entities: usize = gold_set.iter().map(|&(cx, cz)| world.chunk(cx, cz).unwrap().block_entities.iter().count()).sum();
    eprintln!("{file}: spawn {spawn:?}; chests {chests:?}, {torches} torches near them, {block_entities} block entities in all");
    if let Some(state) = records.iter().find(|r| r.op == "worldrandom") {
        assert_eq!(world.random.internal_seed(), state.v(0).l(), "{file}: World.random after generation");
    }
    let level = mc_core::level::NewLevel {
        seed,
        generator_name: generator_name.into(),
        generator_options: String::new(),
        game_type: 0,
        map_features: structures,
        spawn,
        level_name: "world".into(),
        hardcore: false,
        allow_commands: false,
        last_played: 0,
        size_on_disk: 0,
    };
    let mut root = level.to_nbt();
    let mut d = root.get_compound("Data").unwrap().copy();
    d.remove("LastPlayed");
    root.put("Data", Nbt::Compound(d));
    let ours_level = nbt::write(&nbt::NamedCompound { name: JString::new(), compound: root }).unwrap();
    assert!(ours_level == records.iter().find(|r| r.op == "leveldat").unwrap().bytes(0), "{file}: level.dat differs");
    // (natural chests - dungeons, mineshafts - are in the golden too: the bonus chest is the one within 12 blocks of the spawn point)
    let near = chests.iter().filter(|b| (b.1 - spawn.0).abs() <= 12 && (b.3 - spawn.2).abs() <= 12).count();
    assert_eq!(near > 0, chest, "{file}: a bonus chest near the spawn point (expected: {chest})");
    eprintln!("bonus: {file}: {} saved chunks identical, level.dat identical", golden.len());
}

#[test]
fn bonus_chest_seed_42_matches_oracle() {
    check("worldbonus42.golden", 42, "default", true, true, || server::start_with_bonus(42, WorldGeneratorType::Default, true, true));
}

#[test]
fn bonus_chest_seed_3_matches_oracle() {
    check("worldbonus3.golden", 3, "default", true, true, || server::start_with_bonus(3, WorldGeneratorType::Default, true, true));
}

#[test]
fn bonus_chest_seed_53_matches_oracle() {
    check("worldbonus53.golden", 53, "default", true, true, || server::start_with_bonus(53, WorldGeneratorType::Default, true, true));
}

#[test]
fn bonus_chest_seed_7_matches_oracle() {
    check("worldbonus7.golden", 7, "default", true, true, || server::start_with_bonus(7, WorldGeneratorType::Default, true, true));
}

/// Seeds whose first tries fail (`placeBonusChest` needs 7 and 4 tries; seed 10 tries ten times and places no chest).
#[test]
fn bonus_chest_seed_18_seven_tries_matches_oracle() {
    check("worldbonus18.golden", 18, "default", true, true, || server::start_with_bonus(18, WorldGeneratorType::Default, true, true));
}

#[test]
fn bonus_chest_seed_25_four_tries_matches_oracle() {
    check("worldbonus25.golden", 25, "default", true, true, || server::start_with_bonus(25, WorldGeneratorType::Default, true, true));
}

#[test]
fn bonus_chest_seed_10_ten_failed_tries_matches_oracle() {
    check("worldbonus10.golden", 10, "default", true, false, || server::start_with_bonus(10, WorldGeneratorType::Default, true, true));
}

#[test]
fn bonus_chest_large_biomes_matches_oracle() {
    check("worldbonuslarge.golden", -6214737271302233462, "largeBiomes", true, true, || {
        server::start_with_bonus(-6214737271302233462, WorldGeneratorType::LargeBiomes, true, true)
    });
}

#[test]
fn bonus_chest_superflat_matches_oracle() {
    check("worldbonusflat.golden", 42, "flat", true, true, || server::start_flat_bonus(42, "", true, true));
}
