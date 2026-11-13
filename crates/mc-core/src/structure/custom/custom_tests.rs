use super::*;
use crate::biome_layer::WorldGeneratorType;
use crate::world::ChunkSource;
use mc_content::structures::Side;
use crate::nbt::NbtCompound;
use mc_jvm::JavaRandom;

/// A 5 x 4 x 6 hut: a cobblestone floor, walls of planks, an oak stair, a chest with diamonds, a door in the middle of the north wall (z = 0).
fn hut() -> Schematic {
    let (w, h, l) = (5, 4, 6);
    let mut s = Schematic::new(w, h, l);
    for z in 0..l {
        for x in 0..w {
            s.set(x, 0, z, 4, 0);
            if x == 0 || x == w - 1 || z == 0 || z == l - 1 {
                for y in 1..=2 {
                    s.set(x, y, z, 5, 0);
                }
            }
            s.set(x, 3, z, 5, 0);
        }
    }
    s.set(2, 1, 0, 64, 0);
    s.set(2, 2, 0, 64, 8);
    s.set(1, 1, 4, 53, 0);
    s.set(3, 1, 4, 54, 2);
    let mut t = NbtCompound::new();
    t.put("id", Nbt::String(mc_jvm::JString::from("Chest")));
    schematic::set_tile_pos(&mut t, 3, 1, 4);
    let mut items = NbtList::new();
    let mut it = NbtCompound::new();
    it.put("Slot", Nbt::Byte(0));
    it.put("id", Nbt::Short(264));
    it.put("Count", Nbt::Byte(3));
    it.put("Damage", Nbt::Short(0));
    items.add(Nbt::Compound(it));
    t.put("Items", Nbt::List(items));
    s.tile_entities.push(t);
    s
}

fn plains_config(plains: bool) -> crate::gen_config::GenConfig {
    let mut cfg = crate::gen_config::GenConfig::vanilla(WorldGeneratorType::Default);
    if plains {
        cfg.layers.test_bed = Some(mc_worldgen_config::ForceBiome { biome: 1, cx: 0, cz: 0, radius: 1 << 24 });
    }
    cfg
}

fn world_with(seed: i64, cs: Option<Arc<CustomStructures>>, plains: bool) -> World {
    let mut world = World::new(true);
    let mut src = ChunkSource::with_config(seed, WorldGeneratorType::Default, true, Arc::new(plains_config(plains)));
    src.set_custom_structures(cs);
    world.source = Some(Box::new(src));
    world.seed_unpinned(seed);
    world
}

fn load(world: &mut World, cx0: i32, cz0: i32, n: i32) {
    for dz in 0..n {
        for dx in 0..n {
            world.load_chunk(cx0 + dx, cz0 + dz);
        }
    }
}

/// Only the start scan (the biome work, no terrain) over chunks -34 .. 34.
fn scan(seed: i64, cs: Option<Arc<CustomStructures>>, plains: bool) -> ChunkSource {
    let mut src = ChunkSource::with_config(seed, WorldGeneratorType::Default, true, Arc::new(plains_config(plains)));
    src.set_custom_structures(cs);
    let wr = JavaRandom::new(0);
    let ChunkSource { structures, generator, .. } = &mut src;
    for f in structures.iter_mut().flatten() {
        for cx in (-34..=34).step_by(17) {
            for cz in (-34..=34).step_by(17) {
                let mut ctx = super::super::StartContext { seed, biome_source: &mut generator.biome_source, world_random: &wr };
                f.generate(seed, cx, cz, &mut ctx);
            }
        }
    }
    src
}

fn feature(src: &ChunkSource, kind: StartKind) -> &super::super::StructureFeature {
    src.structures.iter().flatten().find(|f| f.kind == kind).expect("the feature")
}

fn village_def() -> StructureDef {
    let mut d = StructureDef::default();
    d.village.weight = 50;
    d.village.max_min = 2;
    d.village.max_max = 4;
    d
}

fn forced(def: &StructureDef) -> Arc<CustomStructures> {
    let (cs, problems) = CustomStructures::build([("p:hut", def, &hut())]);
    assert!(problems.is_empty(), "{problems:?}");
    Arc::new(cs.with_test_bed(TestBed { village_chunk: Some((0, 0)), force_piece: Some("p:hut".into()), standalone_at: None }))
}

fn customs_in(f: &super::super::StructureFeature) -> Vec<&VillagePiece> {
    f.starts.iter().flat_map(|s| s.pieces.iter()).filter_map(|p| if let Piece::Village(v) = p { Some(v) } else { None }).filter(|v| v.kind == Kind::Custom).collect()
}

#[test]
fn a_structure_is_turned_so_the_entrance_faces_the_road() {
    let def = StructureDef { entrance: Side::East, ..StructureDef::default() };
    let mut s = Schematic::new(3, 2, 4);
    s.set(2, 0, 1, 64, 0); // a door on the east face (x = 2)
    let ps = PreparedStructure::new("p:x", &def, &s).unwrap();
    // facing 0 = door to the north; 1 east, 2 south, 3 west
    let on = |v: &Variant, face: u8| -> bool {
        (0..v.length).any(|z| {
            (0..v.width).any(|x| {
                v.get(x, 0, z).0 == 64
                    && match face {
                        0 => z == 0,
                        1 => x == v.width - 1,
                        2 => z == v.length - 1,
                        _ => x == 0,
                    }
            })
        })
    };
    for f in 0..4u8 {
        assert!(on(ps.variant(f, false), f), "facing {f}");
    }
    assert_eq!((ps.variant(0, false).width, ps.variant(0, false).length), (4, 3));
}

#[test]
fn unusable_structures_are_left_out_and_reported() {
    let def = StructureDef::default();
    let mut s = hut();
    s.set(0, 0, 0, 200, 0);
    let (cs, problems) = CustomStructures::build([("p:good", &def, &hut()), ("p:bad", &def, &s)]);
    assert_eq!(cs.items.len(), 1);
    assert!(problems[0].contains("p:bad") && problems[0].contains("200"), "{problems:?}");
    // the same key twice: the later one wins
    let second = StructureDef { title: "second".into(), ..StructureDef::default() };
    let (cs, _) = CustomStructures::build([("p:a", &def, &hut()), ("p:a", &second, &hut())]);
    assert_eq!((cs.items.len(), cs.items[0].def.title.as_str()), (1, "second"));
    assert!(cs.fingerprint().contains("p:a"));
}

#[test]
fn the_replaced_vanilla_names_all_resolve_and_the_desert_swap_matches_the_villages() {
    for (name, _) in VANILLA_PIECES {
        assert!(replaced_kind(name).is_some(), "{name}");
    }
    assert!(replaced_kind("castle").is_none());
    assert_eq!(desert_variant(17, 0), (24, 0));
    assert_eq!(desert_variant(5, 0), (24, 2));
    assert_eq!(desert_variant(53, 3), (128, 3));
    assert_eq!(desert_variant(35, 3), (35, 3));
}

/// The hut at each facing: the door is on the face towards the road, the stair and the chest turned with it, the chest has its items.
#[test]
fn a_hut_is_placed_at_every_facing_with_its_door_towards_the_road() {
    let ps = PreparedStructure::new("p:hut", &village_def(), &hut()).unwrap();
    for rot in 0..4u8 {
        let mut world = world_with(77, None, true);
        load(&mut world, 0, 0, 3);
        let (w, h, l) = ps.dims(rot);
        let b = StructureBox::new(10, 90, 10, 10 + w - 1, 90 + h - 1, 10 + l - 1);
        place(&mut world, &ps, rot, false, &b, false, &StructureBox::columns(0, 0, 47, 47));
        let mut doors = Vec::new();
        for y in 90..90 + h {
            for z in 10..10 + l {
                for x in 10..10 + w {
                    if world.get_block(x, y, z) == 64 {
                        doors.push((x, y, z));
                    }
                }
            }
        }
        assert_eq!(doors.len(), 2, "facing {rot}: both halves of the door");
        let (x, _, z) = doors[0];
        let on_face = match rot {
            0 => z == 10,
            1 => x == 10 + w - 1,
            2 => z == 10 + l - 1,
            _ => x == 10,
        };
        assert!(on_face, "facing {rot}: the door is at {doors:?}");
        assert_eq!(world.get_block(10 + w / 2, 90, 10 + l / 2), 4, "the floor is cobblestone");
        let cells = || (10..10 + w).flat_map(|x| (10..10 + l).map(move |z| (x, z)));
        let stair = cells().find(|&(x, z)| world.get_block(x, 91, z) == 53).expect("the stair");
        // the stair ascended east at facing 0; turned `rot` quarter turns clockwise: east, south, west, north
        assert_eq!(world.get_block_metadata(stair.0, 91, stair.1), [0, 2, 1, 3][rot as usize], "facing {rot}");
        let chest = cells().find(|&(x, z)| world.get_block(x, 91, z) == 54).expect("the chest");
        match world.get_block_entity(chest.0, 91, chest.1) {
            Some(crate::block_entity::BlockEntity::Chest(c)) => {
                let s = c.inventory[0].as_ref().expect("the diamonds");
                assert_eq!((s.id, s.size), (264, 3));
            }
            other => panic!("no chest block entity: {other:?}"),
        }
    }
}

/// Air clears or keeps the terrain; the foundation fills down to the ground; a loot table empties the chests.
#[test]
fn terrain_fit_and_air_and_loot_table() {
    let mut def = village_def();
    let mut world = world_with(5, None, true);
    load(&mut world, 0, 0, 3);
    let ps = PreparedStructure::new("p:hut", &def, &hut()).unwrap();
    let (w, h, l) = ps.dims(0);
    let b = StructureBox::new(20, 100, 20, 20 + w - 1, 100 + h - 1, 20 + l - 1);
    world.set_block_with_metadata(22, 101, 22, 1, 0, 2); // inside the hut
    world.set_block_with_metadata(22, 104, 22, 1, 0, 2); // above the hut
    let clip = StructureBox::columns(0, 0, 47, 47);
    place(&mut world, &ps, 0, false, &b, false, &clip);
    assert_eq!(world.get_block(22, 101, 22), 0, "air in the schematic clears");
    assert_eq!(world.get_block(22, 104, 22), 0, "what is above the structure is removed");
    assert_eq!(world.get_block(22, 90, 22), 4, "the foundation reaches down through the air to the ground");
    // keep: the stone inside and above stays
    def.air = Air::Keep;
    def.fit.clear_above = false;
    def.fit.foundation = false;
    let keep = PreparedStructure::new("p:hut", &def, &hut()).unwrap();
    world.set_block_with_metadata(22, 101, 22, 1, 0, 2);
    world.set_block_with_metadata(22, 104, 22, 1, 0, 2);
    place(&mut world, &keep, 0, false, &b, false, &clip);
    assert_eq!(world.get_block(22, 101, 22), 1, "keep: the terrain inside stays");
    assert_eq!(world.get_block(22, 104, 22), 1, "no clearing above");
    // a loot table: the chest is placed empty
    def.loot_table = "p:loot".into();
    let loot = PreparedStructure::new("p:hut", &def, &hut()).unwrap();
    let b2 = StructureBox::new(30, 100, 20, 30 + w - 1, 100 + h - 1, 20 + l - 1);
    place(&mut world, &loot, 0, false, &b2, false, &clip);
    let chest = (30..30 + w).flat_map(|x| (20..20 + l).map(move |z| (x, z))).find(|&(x, z)| world.get_block(x, 101, z) == 54).expect("the chest");
    match world.get_block_entity(chest.0, 101, chest.1) {
        Some(crate::block_entity::BlockEntity::Chest(c)) => assert!(c.inventory.iter().all(Option::is_none)),
        other => panic!("{other:?}"),
    }
}

/// A foundation block that is no block of this game (160..=169; a def that skipped the validator) does not panic the population: stone stands in.
#[test]
fn a_foundation_block_the_world_cannot_place_falls_back_to_stone() {
    let def = village_def();
    let mut world = world_with(5, None, true);
    load(&mut world, 0, 0, 3);
    let mut ps = PreparedStructure::new("p:hut", &def, &hut()).unwrap();
    let (w, h, l) = ps.dims(0);
    ps.def.fit.foundation_block = 165;
    let b = StructureBox::new(20, 100, 20, 20 + w - 1, 100 + h - 1, 20 + l - 1);
    let clip = StructureBox::columns(0, 0, 47, 47);
    place(&mut world, &ps, 0, false, &b, false, &clip);
    assert_eq!(world.get_block(22, 90, 22), 1, "stone, not a panic");
}

/// ST-6: a chest of a structure with a loot table is filled from the world's table, the same every time at the same place.
#[test]
fn a_structure_chest_with_a_loot_table_is_filled_from_it() {
    use mc_content::loot::{Entry, Func, FuncKind, LootTable, Num, Pool, WorldLoot};
    let mut def = village_def();
    def.loot_table = "p:loot".into();
    let ps = PreparedStructure::new("p:hut", &def, &hut()).unwrap();
    let (w, h, l) = ps.dims(0);
    let b = StructureBox::new(30, 100, 20, 30 + w - 1, 100 + h - 1, 20 + l - 1);
    let clip = StructureBox::columns(0, 0, 47, 47);
    let mut table = Entry::item("emerald", 1);
    table.functions.push(Func::new(FuncKind::SetCount { count: Num::Const(3.0), add: false, max_per_looting: 0 }));
    let mut wl = WorldLoot::default();
    wl.tables.insert("p:loot".into(), LootTable { pools: vec![Pool { rolls: Num::Const(4.0), entries: vec![table], ..Pool::default() }], ..LootTable::default() });
    let (reg, problems) = crate::loot::LootRegistry::build(&wl);
    assert!(problems.is_empty(), "{problems:?}");
    let reg = Arc::new(reg);
    let contents = |reg: Option<Arc<crate::loot::LootRegistry>>| -> Vec<(i32, i32)> {
        let mut world = world_with(5, None, true);
        load(&mut world, 0, 0, 3);
        world.set_loot(reg);
        place(&mut world, &ps, 0, false, &b, false, &clip);
        let chest = (30..30 + w).flat_map(|x| (20..20 + l).map(move |z| (x, z))).find(|&(x, z)| world.get_block(x, 101, z) == 54).expect("the chest");
        match world.get_block_entity(chest.0, 101, chest.1) {
            Some(crate::block_entity::BlockEntity::Chest(c)) => c.inventory.iter().flatten().map(|s| (s.id, s.size)).collect(),
            other => panic!("{other:?}"),
        }
    };
    let filled = contents(Some(reg.clone()));
    assert!(!filled.is_empty() && filled.len() <= 4, "{filled:?}");
    assert!(filled.iter().all(|&(id, n)| id == 388 && n == 3), "{filled:?}");
    assert_eq!(filled, contents(Some(reg)), "the same chest at the same place");
    // a table nobody defines leaves the chest empty (the earlier behaviour)
    assert!(contents(None).is_empty());
}

/// Placing chunk by chunk gives the blocks of placing at once.
#[test]
fn placing_chunk_by_chunk_equals_placing_at_once() {
    let ps = PreparedStructure::new("p:hut", &village_def(), &hut()).unwrap();
    let (w, h, l) = ps.dims(1);
    let b = StructureBox::new(12, 90, 12, 12 + w - 1, 90 + h - 1, 12 + l - 1); // crosses the chunk border at 16
    let snapshot = |world: &mut World| -> Vec<i32> {
        let mut v = Vec::new();
        for x in 8..24 {
            for y in 80..96 {
                for z in 8..24 {
                    v.push(world.get_block(x, y, z) * 16 + world.get_block_metadata(x, y, z));
                }
            }
        }
        v
    };
    let mut a = world_with(9, None, true);
    load(&mut a, 0, 0, 3);
    place(&mut a, &ps, 1, false, &b, false, &StructureBox::columns(0, 0, 47, 47));
    let mut c = world_with(9, None, true);
    load(&mut c, 0, 0, 3);
    for cx in 0..2 {
        for cz in 0..2 {
            place(&mut c, &ps, 1, false, &b, false, &StructureBox::columns(cx * 16, cz * 16, cx * 16 + 15, cz * 16 + 15));
        }
    }
    assert_eq!(snapshot(&mut a), snapshot(&mut c));
}

/// A village with a forced custom piece has it among its buildings; a replacing piece takes the vanilla slot.
#[test]
fn a_village_gets_the_forced_custom_house() {
    let src = scan(1234, Some(forced(&village_def())), true);
    let f = feature(&src, StartKind::Village);
    let customs = customs_in(f);
    assert!(!customs.is_empty(), "the forced piece is placed");
    for v in &customs {
        let b = v.base.bounds;
        // (the box of the hut: 5 x 6 on the ground, 4 high)
        assert_eq!((b.span_x().min(b.span_z()), b.span_x().max(b.span_z()), b.span_y()), (5, 6, 4));
        assert_eq!(v.custom.as_ref().unwrap().rot as i32, v.base.facing);
    }
    let mut def = village_def();
    def.village.replaces = "small_house".into();
    let src = scan(1234, Some(forced(&def)), true);
    assert!(!customs_in(feature(&src, StartKind::Village)).is_empty());
}

/// Without a custom structure (or an empty set) the villages are exactly the vanilla ones: same starts, same pieces, same NBT.
#[test]
fn villages_are_vanilla_without_custom_structures() {
    let fingerprint = |src: &ChunkSource| -> String {
        feature(src, StartKind::Village).starts.iter().map(|s| format!("{:?}", s.to_nbt(s.chunk_x, s.chunk_z))).collect::<Vec<_>>().join("|")
    };
    for plains in [true, false] {
        let plain = fingerprint(&scan(4321, None, plains));
        let empty = fingerprint(&scan(4321, Some(Arc::new(CustomStructures::default())), plains));
        // (a set with only standalone structures leaves the villages alone too)
        let mut sd = StructureDef { kind: DefKind::Standalone, ..StructureDef::default() };
        sd.standalone.spacing = 8;
        let (only_standalone, _) = CustomStructures::build([("p:hut", &sd, &hut())]);
        let standalone = fingerprint(&scan(4321, Some(Arc::new(only_standalone)), plains));
        if plains {
            assert!(!plain.is_empty(), "plains everywhere: the scan finds villages");
        }
        assert_eq!(plain, empty);
        assert_eq!(plain, standalone);
    }
}

/// A saved custom piece reads back unbound, binds to its structure again, and places nothing once its structure is gone.
#[test]
fn saved_custom_pieces_bind_again_and_a_removed_structure_places_nothing() {
    let cs = forced(&village_def());
    let src = scan(1234, Some(cs.clone()), true);
    let f = feature(&src, StartKind::Village);
    let start = f.starts.iter().find(|s| s.pieces.iter().any(|p| matches!(p, Piece::Village(v) if v.kind == Kind::Custom))).expect("a village with the hut");
    let nbt = start.to_nbt(start.chunk_x, start.chunk_z);
    let mut back = StructureStart::from_nbt(&nbt);
    let mut n = 0;
    for p in &mut back.pieces {
        if let Piece::Village(v) = p {
            if v.kind == Kind::Custom {
                n += 1;
                let c = v.custom.clone().unwrap();
                assert_eq!(c.key, "p:hut");
                assert!(c.def.is_none(), "not bound until the world binds it");
                v.bind(Some(&cs));
                assert!(v.custom.as_ref().unwrap().def.is_some());
                v.bind(None);
                // no structure any more: it places nothing and stays
                let mut w = world_with(3, None, true);
                load(&mut w, 0, 0, 2);
                let before: Vec<i32> = (0..32).map(|x| w.get_block(x, 70, 5)).collect();
                assert!(v.post_process(&mut w, &JavaRandom::new(1), &StructureBox::columns(0, 0, 31, 31)));
                assert_eq!((0..32).map(|x| w.get_block(x, 70, 5)).collect::<Vec<_>>(), before);
            }
        }
    }
    assert!(n >= 1);
    // the whole start survives the round trip
    assert_eq!(back.pieces.len(), start.pieces.len());
    for (a, b) in back.pieces.iter().zip(&start.pieces) {
        assert_eq!(a.base().bounds, b.base().bounds);
        assert_eq!(a.base().facing, b.base().facing);
    }
}

/// Standalone structures: found on their grid, once per region, in their biome; deterministic; saved and read back.
#[test]
fn a_standalone_structure_is_found_on_its_grid_and_survives_a_save() {
    let mut def = StructureDef { kind: DefKind::Standalone, ..StructureDef::default() };
    def.standalone.spacing = 6;
    def.standalone.separation = 2;
    def.standalone.biomes = vec![1];
    def.air = Air::Keep;
    let (cs, _) = CustomStructures::build([("p:hut", &def, &hut())]);
    let cs = Arc::new(cs);
    let starts = |seed: i64, plains: bool| -> Vec<(i32, i32)> {
        let src = scan(seed, Some(cs.clone()), plains);
        let mut v: Vec<_> = feature(&src, StartKind::Custom).starts.iter().map(|s| (s.chunk_x, s.chunk_z)).collect();
        v.sort();
        v
    };
    let a = starts(42, true);
    assert!(a.len() > 30, "chunks -42 .. 42 hold about 14 x 14 regions of 6: {}", a.len());
    assert_eq!(a, starts(42, true), "the same seed, the same places");
    // the grid: one start per region of 6 x 6 chunks, 2 or more chunks from the region's edge
    let regions: std::collections::HashSet<_> = a.iter().map(|&(x, z)| (x.div_euclid(6), z.div_euclid(6))).collect();
    assert_eq!(regions.len(), a.len(), "one per region");
    assert!(a.iter().all(|&(x, z)| (0..4).contains(&x.rem_euclid(6)) && (0..4).contains(&z.rem_euclid(6))), "inside the region, clear of the far edge");
    // only in plains: the same seed with the vanilla biomes has fewer (the biome list holds just plains)
    assert!(starts(42, false).len() < a.len());
    // a world without the structure has no such feature
    assert!(world_with(42, None, true).source.as_ref().unwrap().structures.iter().flatten().all(|f| f.kind != StartKind::Custom));
    // saved data comes back as starts, bound to their structure
    let src = scan(42, Some(cs.clone()), true);
    let saved = feature(&src, StartKind::Custom).saved_data_nbt();
    let mut fresh = world_with(42, Some(cs.clone()), true);
    fresh.source.as_mut().unwrap().load_structure_data("McsCustom", &saved);
    let f = feature(fresh.source.as_ref().unwrap(), StartKind::Custom);
    assert_eq!(f.starts.len(), a.len());
    match &f.starts[0].pieces[0] {
        Piece::Village(v) => {
            let c = v.custom.as_ref().unwrap();
            assert!(c.def.is_some(), "bound when loaded");
            assert_eq!(c.key, "p:hut");
        }
        _ => panic!("a custom piece"),
    }
}

/// End to end through the server path: a forced village is populated and the hut's blocks are in the world.
#[test]
fn a_populated_village_has_the_huts_blocks() {
    let mut def = village_def();
    def.fit.foundation = true;
    let mut world = world_with(1234, Some(forced(&def)), true);
    load(&mut world, -2, -2, 5);
    // the columns of chunks -2 .. 1 are post-processed: x, z in [-24, 39]
    let src = world.source.as_ref().unwrap();
    let f = feature(src, StartKind::Village);
    let mut checked = 0;
    let boxes: Vec<(StructureBox, u8)> = customs_in(f).iter().filter(|v| v.hpos >= 0).map(|v| (v.base.bounds, v.custom.as_ref().unwrap().rot)).collect();
    for (b, _rot) in boxes {
        let (cx, cz) = ((b.min_x + b.max_x) / 2, (b.min_z + b.max_z) / 2);
        if (-20..=35).contains(&cx) && (-20..=35).contains(&cz) {
            // the middle of the floor is the hut's cobblestone floor
            assert_eq!(world.get_block(cx, b.min_y, cz), 4, "the floor of the hut at {b:?}");
            checked += 1;
        }
    }
    assert!(checked >= 1, "some hut was placed in the populated area");
}
