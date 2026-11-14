//! Differential test: worldgen features placed on the live server world (worldfeatures.golden, FeatureProbe):
//! veins, sand/gravel/clay patches, flowers, mushrooms, tall grass, dead bushes, sugar cane, cactus, pumpkins,
//! lily pads, small trees, big oaks (persistent per-biome instances), giant jungle trees, huge mushrooms, plus
//! direct scheduleTick calls - blocks, light and scheduled ticks after each.

use mc_core::chunk::{Chunk, TickEntry};
use mc_core::feature::*;
use mc_core::tree::*;
use mc_core::nbt;
use mc_core::world::World;
use mc_golden::{load, Record, Token, Value};
use mc_jvm::JavaRandom;

/// Item ids only a chest's loot produces in these operations; the probe counts dropped item entities of exactly these
/// (FeatureProbe.blockEntityDump: same list).
const CHEST_ONLY_LOOT: [i32; 41] = [
    257, 259, 260, 262, 263, 264, 265, 266, 267, 283, 287, 289, 296, 297, 306, 307, 308, 309, 315, 322, 325, 329, 331, 339, 340, 345, 352, 361, 362, 367, 368, 372, 388, 395, 403, 417, 418, 419, 421, 2256, 2257,
];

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

fn ticks_of(r: &Record) -> Vec<TickEntry> {
    let vals: Vec<Value> = r
        .tokens_between("ticks", None)
        .iter()
        .map(|t| match t {
            Token::Val(v) => *v,
            other => panic!("{other:?}"),
        })
        .collect();
    vals.chunks(6)
        .map(|t| TickEntry { block: t[0].i(), x: t[1].i(), y: t[2].i(), z: t[3].i(), time: t[4].l(), priority: t[5].i() })
        .collect()
}

fn area_ticks(world: &World, sx: i32, sz: i32) -> Vec<TickEntry> {
    let (x0, x1, z0, z1) = ((sx - 3) * 16, (sx + 4) * 16, (sz - 3) * 16, (sz + 4) * 16);
    world.scheduled_ticks().filter(|t| t.x >= x0 && t.x < x1 && t.z >= z0 && t.z < z1).copied().collect()
}

/// The probe's (count, hash) over the area's ticks in order.
fn tick_hash(ticks: &[TickEntry]) -> (i32, i32) {
    let mut h = 1i32;
    for t in ticks {
        for v in [t.block, t.x, t.y, t.z, (t.time ^ ((t.time as u64) >> 32) as i64) as i32, t.priority] {
            h = h.wrapping_mul(31).wrapping_add(v);
        }
    }
    (ticks.len() as i32, h)
}

/// Counts of `ids` in the 7x7 chunks around the site.
fn count_ids(world: &World, sx: i32, sz: i32, ids: &[i32]) -> Vec<usize> {
    let mut n = vec![0; ids.len()];
    for dx in -3..=3 {
        for dz in -3..=3 {
            for s in world.chunk(sx + dx, sz + dz).unwrap().sections.iter().flatten() {
                for &b in s.blocks.iter() {
                    if let Some(i) = ids.iter().position(|&id| id == b as i32) {
                        n[i] += 1;
                    }
                }
            }
        }
    }
    n
}

/// The probe's block-entity dump: every block entity in the 7x7 chunks in map order (chunks dx, then dz), each
/// written as uncompressed NBT, concatenated.
fn block_entity_dump(world: &World, sx: i32, sz: i32) -> (usize, Vec<u8>) {
    let mut all = Vec::new();
    for dx in -3..=3 {
        for dz in -3..=3 {
            let c = world.chunk(sx + dx, sz + dz).unwrap();
            for (pos, be) in c.block_entities.iter() {
                let (x, z) = ((c.x << 4) + pos.x, (c.z << 4) + pos.z);
                all.push(((x, pos.y, z), be.clone().write_nbt(x, pos.y, z)));
            }
        }
    }
    let mut bytes = Vec::new();
    for (_, n) in &all {
        bytes.extend(nbt::write_ref(&mc_jvm::JString::from(""), n).unwrap());
    }
    (all.len(), bytes)
}

fn word(r: &Record, n: usize) -> &str {
    match &r.tokens[n] {
        Token::Word(w) => w,
        other => panic!("{other:?}"),
    }
}

#[test]
fn features_match_oracle() {
    let records = load("worldfeatures.golden");
    let mut world = World::new(true);
    let chunks: Vec<(i32, i32)> =
        records.iter().filter(|r| r.op == "featchunk").map(|r| (r.v(0).i(), r.v(1).i())).collect();
    let site = (chunks.iter().map(|c| c.0).min().unwrap() + 3, chunks.iter().map(|c| c.1).min().unwrap() + 3);
    let (mut ops, mut placed, mut sched) = (0, 0, 0);
    let mut per_kind = std::collections::BTreeMap::<String, usize>::new();
    let mut last_hash = 0;
    let mut prepped = false;
    let mut lake_gain = [0usize; 4];
    let mut flow_gain = [0usize; 7];
    let mut block_entities = 0;
    let mut dropped_kinds = 0;
    let mut snow_gain = [0usize; 2];
    let mut pending_second: Option<(i32, i32, i64)> = None;
    let (mut mineshafts, mut overlapping, mut strongholds) = (0, 0, 0);
    let (mut temples, mut witches) = ([0; 3], 0);
    // the probe's three shared big-oak instances (one per biome in vanilla), and the last one used
    let mut bigs = [LargeOakTreeFeature::new(), LargeOakTreeFeature::new(), LargeOakTreeFeature::new()];
    let mut last_big: Option<LargeOakTreeFeature> = None;
    let mut big_heights = std::collections::BTreeSet::new();
    for r in &records {
        match r.op.as_str() {
            "featchunk" => {
                let root = nbt::read(r.bytes(2)).unwrap().compound;
                world.time = root.get_compound("Level").unwrap().get_long("LastUpdate").unwrap();
                let mut stored = Vec::new();
                world.insert_chunk(Chunk::load_nbt(&root, r.v(0).i(), r.v(1).i(), true, &mut stored).unwrap().unwrap());
            }
            "featticks" => {
                for t in ticks_of(r) {
                    world.restore_scheduled_tick(t);
                }
                assert_eq!(area_ticks(&world, site.0, site.1), ticks_of(r), "initial ticks");
                last_hash = hash(&world, site.0, site.1);
            }
            "feattime" => world.time = r.v(0).l(),
            "featop" if word(r, 1) == "mineshaft2" => {
                pending_second = Some((r.v(2).i(), r.v(3).i(), r.v(7).l()));
            }
            "featop" => {
                if prepped {
                    last_hash = hash(&world, site.0, site.1);
                    prepped = false;
                }
                let kind = word(r, 1);
                let (a, b) = (r.v(2).i(), r.v(3).i());
                let (x, y, z, seed) = (r.v(4).i(), r.v(5).i(), r.v(6).i(), r.v(7).l());
                // lakes: ice / mycelium / grass / stone made by the feature (coverage of its later passes)
                const LAKE_IDS: [i32; 4] = [79, 110, 2, 1];
                let before = if kind == "lake" { count_ids(&world, site.0, site.1, &LAKE_IDS) } else { Vec::new() };
                // falls / pockets / lakes: flowing and still liquids, obsidian, cobblestone, stone
                const FLOW_IDS: [i32; 7] = [8, 9, 10, 11, 49, 4, 1];
                let snow_before = if kind == "snowpass" { count_ids(&world, site.0, site.1, &[79, 78]) } else { Vec::new() };
                let liquid_op = matches!(kind, "fall" | "pocket" | "lake");
                let flow_before = if liquid_op { count_ids(&world, site.0, site.1, &FLOW_IDS) } else { Vec::new() };
                let w = &mut world;
                let rnd = &mut JavaRandom::new(seed);
                let ok = match kind {
                    "vein" => VeinFeature::new(a, b).place(w, rnd, x, y, z),
                    "sandpatch" => BlockPatchFeature { block: a, size: b }.place(w, rnd, x, y, z),
                    "clay" => ClayPatchFeature { size: b }.place(w, rnd, x, y, z),
                    "plant" => PlantFeature { block: a }.place(w, rnd, x, y, z),
                    "tallplant" => TallPlantFeature { block: a, variant: b }.place(w, rnd, x, y, z),
                    "deadbush" => DeadBushFeature { block: a }.place(w, rnd, x, y, z),
                    "sugarcane" => SugarcaneFeature.place(w, rnd, x, y, z),
                    "cactus" => CactusFeature.place(w, rnd, x, y, z),
                    "pumpkin" => PumpkinPatchFeature.place(w, rnd, x, y, z),
                    "lilypad" => LilyPadFeature.place(w, rnd, x, y, z),
                    "setblock" => w.set_block_with_metadata(x, y, z, a, b, 2),
                    "oak" => TreeFeature::oak().place(w, rnd, x, y, z),
                    "jungletree" => {
                        TreeFeature { base_height: a, log_variant: 3, leaves_variant: 3, place_vines: true }.place(w, rnd, x, y, z)
                    }
                    "birch" => BirchTreeFeature.place(w, rnd, x, y, z),
                    "spruce" => SpruceTreeFeature.place(w, rnd, x, y, z),
                    "pine" => PineTreeFeature.place(w, rnd, x, y, z),
                    "swamp" => SwampTreeFeature.place(w, rnd, x, y, z),
                    "bush" => BushFeature { log_variant: a, leaves_variant: b }.place(w, rnd, x, y, z),
                    "bigoak" => {
                        let f = &mut bigs[a as usize];
                        f.prepare(1.0, 1.0, 1.0);
                        let ok = f.place(w, rnd, x, y, z);
                        last_big = Some(f.clone());
                        ok
                    }
                    "bigoakfresh" => {
                        let mut f = LargeOakTreeFeature::new();
                        let ok = f.place(w, rnd, x, y, z);
                        last_big = Some(f);
                        ok
                    }
                    "giant" => GiantTreeFeature { size: a, log_variant: 3, leaves_variant: 3 }.place(w, rnd, x, y, z),
                    "hugemushroom" => HugeMushroomFeature.place(w, rnd, x, y, z),
                    "lake" => LakeFeature { liquid: a }.place(w, rnd, x, y, z),
                    "fall" => LiquidFallFeature { liquid: a }.place(w, rnd, x, y, z),
                    "pocket" => LiquidPocketFeature { liquid: a, avoid_air: b != 0 }.place(w, rnd, x, y, z),
                    "dungeon" => DungeonFeature.place(w, rnd, x, y, z),
                    "mineshaft" => {
                        let mut first = mc_core::structure::mineshaft::create_start(rnd, a, b);
                        let mut second = pending_second.take().map(|(cx, cz, s2)| {
                            let r2 = JavaRandom::new(s2);
                            let st = mc_core::structure::mineshaft::create_start(&r2, cx, cz);
                            (st, r2)
                        });
                        for px in site.0 - 1..=site.0 + 1 {
                            for pz in site.1 - 1..=site.1 + 1 {
                                let (x0, z0) = (px * 16 + 8, pz * 16 + 8);
                                let clip = mc_core::structure::StructureBox::columns(x0, z0, x0 + 15, z0 + 15);
                                if first.bounds.intersects_xz(x0, z0, x0 + 15, z0 + 15) {
                                    first.post_process(w, rnd, &clip);
                                }
                                if let Some((st, r2)) = second.as_mut() {
                                    if st.bounds.intersects_xz(x0, z0, x0 + 15, z0 + 15) {
                                        st.post_process(w, r2, &clip);
                                    }
                                }
                            }
                        }
                        if let Some((_, r2)) = &second {
                            assert_eq!(r2.next_long(), r.v(13).l(), "line {}: second mineshaft Random state", r.line);
                            overlapping += 1;
                        }
                        mineshafts += 1;
                        true
                    }
                    "stronghold" => {
                        let mut st = mc_core::structure::stronghold::create_start(rnd, a, b);
                        for px in site.0 - 1..=site.0 + 1 {
                            for pz in site.1 - 1..=site.1 + 1 {
                                let (x0, z0) = (px * 16 + 8, pz * 16 + 8);
                                if st.bounds.intersects_xz(x0, z0, x0 + 15, z0 + 15) {
                                    st.post_process(w, rnd, &mc_core::structure::StructureBox::columns(x0, z0, x0 + 15, z0 + 15));
                                }
                            }
                        }
                        strongholds += 1;
                        true
                    }
                    "desertpyramid" | "jungletemple" | "witchhut" => {
                        use mc_core::structure::temple::{Kind, TemplePiece};
                        let k = match kind {
                            "desertpyramid" => Kind::DesertPyramid,
                            "jungletemple" => Kind::JungleTemple,
                            _ => Kind::WitchHut,
                        };
                        let witches_before = w.spawned_witches.len();
                        let mut piece = TemplePiece::new(k, rnd, a, b);
                        let mut alive = true;
                        for px in site.0 - 1..=site.0 + 1 {
                            for pz in site.1 - 1..=site.1 + 1 {
                                let (x0, z0) = (px * 16 + 8, pz * 16 + 8);
                                let clip = mc_core::structure::StructureBox::columns(x0, z0, x0 + 15, z0 + 15);
                                if alive && piece.base.bounds.intersects(&clip) && !piece.post_process(w, rnd, &clip) {
                                    alive = false;
                                }
                            }
                        }
                        let witch = (w.spawned_witches.len() - witches_before) as i32;
                        assert_eq!(witch, y, "line {}: witch placed", r.line);
                        temples[k as usize] += 1;
                        witches += witch;
                        true
                    }
                    "snowpass" => {
                        mc_core::populate::snow_and_ice(w, a, b);
                        true
                    }
                    "bigoakpreset" => {
                        let mut f = LargeOakTreeFeature::new();
                        f.prepare(1.0, 1.0, 1.0);
                        f.height = a;
                        let ok = f.place(w, rnd, x, y, z);
                        last_big = Some(f);
                        ok
                    }
                    other => panic!("unknown feature {other}"),
                };
                let ctx = format!("line {}: op {} {kind}({a},{b}) at {x},{y},{z}", r.line, r.v(0).i());
                assert_eq!(ok, r.v(8).z(), "{ctx}: returned");
                let h = hash(&world, site.0, site.1);
                assert_eq!(h, r.v(9).i(), "{ctx}: blocks/light");
                assert_eq!(tick_hash(&area_ticks(&world, site.0, site.1)), (r.v(10).i(), r.v(11).i()), "{ctx}: ticks");
                // how many values the feature drew: the next value of its Random (0 for setblock, no Random)
                if kind != "setblock" && kind != "snowpass" {
                    assert_eq!(rnd.next_long(), r.v(12).l(), "{ctx}: Random state after place");
                }
                if kind == "snowpass" {
                    let after = count_ids(&world, site.0, site.1, &[79, 78]);
                    snow_gain[0] += after[0].saturating_sub(snow_before[0]);
                    snow_gain[1] += after[1].saturating_sub(snow_before[1]);
                }
                if liquid_op {
                    let after = count_ids(&world, site.0, site.1, &FLOW_IDS);
                    for i in 0..7 {
                        flow_gain[i] += after[i].saturating_sub(flow_before[i]);
                    }
                }
                if kind == "lake" {
                    let after = count_ids(&world, site.0, site.1, &LAKE_IDS);
                    for i in 0..4 {
                        lake_gain[i] += after[i].saturating_sub(before[i]);
                    }
                }
                if h != last_hash {
                    *per_kind.entry(kind.to_string()).or_default() += 1;
                }
                last_hash = h;
                ops += 1;
                placed += ok as usize;
            }
            "featsched" => {
                let (x, y, z, b, delay, priority) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i());
                world.schedule_tick(x, y, z, b, delay, priority);
                let got = tick_hash(&area_ticks(&world, site.0, site.1));
                assert_eq!(got, (r.v(7).i(), r.v(8).i()), "line {}: scheduleTick({x},{y},{z}, {b}, {delay}, {priority})", r.line);
                sched += 1;
            }
            "featbigh" => {
                let h = last_big.take().expect("featbigh without a big oak").height;
                assert_eq!(h, r.v(1).i(), "line {}: big oak height after op {}", r.line, r.v(0).i());
                big_heights.insert(h);
            }
            "featbiome" => {
                for bx in r.v(0).i()..=r.v(2).i() {
                    for bz in r.v(1).i()..=r.v(3).i() {
                        let c = world.chunk_mut(bx >> 4, bz >> 4).expect("loaded");
                        c.biomes[((bz & 15) << 4 | (bx & 15)) as usize] = r.v(4).i() as u8;
                    }
                }
            }
            "featloaded" => {
                let v: Vec<i32> = (0..r.tokens.len() / 2).map(|k| r.v(2 * k).i()).collect();
                let w: Vec<i32> = (0..r.tokens.len() / 2).map(|k| r.v(2 * k + 1).i()).collect();
                for (cx, cz) in v.into_iter().zip(w) {
                    world.assume_loaded(cx, cz);
                }
            }
            "featbes" => {
                let (n, bytes) = block_entity_dump(&world, site.0, site.1);
                assert_eq!(n as i32, r.v(1).i(), "line {}: block entity count after op {}", r.line, r.v(0).i());
                assert!(bytes == r.bytes(2), "line {}: block entity NBT (in map order) after op {}", r.line, r.v(0).i());
                block_entities = n;
                // dungeon-loot item entities from removed chests: totals per (item, damage) inside the 7x7 area
                let (x0, x1, z0, z1) = ((site.0 - 3) * 16, (site.0 + 4) * 16, (site.1 - 3) * 16, (site.1 + 4) * 16);
                let mut drops = std::collections::BTreeMap::<(i32, i32), i32>::new();
                for (x, _, z, s) in &world.dropped_items {
                    if (x0..x1).contains(x) && (z0..z1).contains(z) && CHEST_ONLY_LOOT.contains(&s.id) {
                        *drops.entry((s.id, s.metadata)).or_default() += s.size;
                    }
                }
                let n = r.v(3).i() as usize;
                let want: Vec<(i32, i32, i32)> = (0..n).map(|k| (r.v(4 + 3 * k).i(), r.v(5 + 3 * k).i(), r.v(6 + 3 * k).i())).collect();
                let got: Vec<(i32, i32, i32)> = drops.iter().map(|(&(i, d), &c)| (i, d, c)).collect();
                assert_eq!(got, want, "line {}: dropped chest loot after op {}", r.line, r.v(0).i());
                dropped_kinds = n;
            }
            "featfallimm" => world.fall_immediately = r.v(0).z(),
            "featprepm" => {
                world.set_block_with_metadata(r.v(0).i(), r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), 2);
                prepped = true;
            }
            "featprep" => {
                world.set_block_with_metadata(r.v(0).i(), r.v(1).i(), r.v(2).i(), r.v(3).i(), 0, 2);
                prepped = true;
            }
            "featendticks" => assert_eq!(area_ticks(&world, site.0, site.1), ticks_of(r), "final ticks"),
            other => panic!("unknown op {other}"),
        }
    }
    assert_eq!((ops, sched), (1465, 270));
    assert!(block_entities > 0 && dropped_kinds > 0, "coverage: {block_entities} block entities, {dropped_kinds} dropped loot kinds");
    eprintln!("features: chest loot dropped by removed chests: {dropped_kinds} item kinds, totals identical");
    assert!(snow_gain[0] > 0 && snow_gain[1] > 0, "snow/ice coverage {snow_gain:?}");
    assert!(mineshafts > 0 && overlapping > 0, "mineshaft coverage {mineshafts} / {overlapping}");
    assert!(strongholds >= 40, "stronghold coverage {strongholds}");
    eprintln!("features: {strongholds} strongholds post-processed");
    assert!(temples.iter().all(|&n| n >= 20) && witches > 0, "temple coverage {temples:?}, {witches} witches");
    eprintln!("features: temples post-processed (pyramid, jungle, witch hut) {temples:?}, {witches} witches placed");
    eprintln!("features: {mineshafts} mineshafts post-processed ({overlapping} with an overlapping second start)");
    eprintln!("features: snow passes made {} ice and {} snow layers", snow_gain[0], snow_gain[1]);
    eprintln!("features: {block_entities} block entities (dungeon chests and spawners) identical, NBT byte for byte");
    // coverage: vines and cocoa from jungle/swamp trees
    let (mut vines, mut cocoa, mut mushroom_blocks, mut side_logs) = (0, 0, 0, 0);
    for dx in -3..=3 {
        for dz in -3..=3 {
            for s in world.chunk(site.0 + dx, site.1 + dz).unwrap().sections.iter().flatten() {
                vines += s.blocks.iter().filter(|&&b| b == 106).count();
                cocoa += s.blocks.iter().filter(|&&b| b == 127).count();
                mushroom_blocks += s.blocks.iter().filter(|&&b| b == 99 || b == 100).count();
                for i in 0..4096 {
                    if s.blocks[i] == 17 && s.get_metadata((i & 15) as i32, (i >> 8) as i32, (i >> 4 & 15) as i32) & 12 != 0 {
                        side_logs += 1;
                    }
                }
            }
        }
    }
    // lakes: ice (freezing pass), mycelium and grass (regrowth on dirt), stone (lava rim)
    assert!(lake_gain.iter().all(|&n| n > 0), "lake coverage (ice, mycelium, grass, stone gained): {lake_gain:?}");
    // liquids: spread water and lava (settled flows become the still block, id + 1, keeping the depth), obsidian
    // and cobblestone from lava hardening, stone from lava flowing onto water
    assert!(flow_gain[1] > 0 && flow_gain[2] > 0 && flow_gain[3] > 0 && flow_gain[4] > 0 && flow_gain[5] > 0 && flow_gain[6] > 0, "liquid coverage {flow_gain:?}");
    eprintln!("features: {} falling-block entities spawned (not ported; blocks unchanged)", world.spawned_falling_blocks.len());
    eprintln!("features: liquid ops gained [flowing water, water, flowing lava, lava, obsidian, cobblestone, stone] = {flow_gain:?}");
    eprintln!("features: lakes made {} ice, {} mycelium, {} grass, {} stone blocks", lake_gain[0], lake_gain[1], lake_gain[2], lake_gain[3]);
    assert!(vines > 0 && cocoa > 0, "coverage: {vines} vines, {cocoa} cocoa");
    // big oaks: sideways branch logs (metadata 4 / 8), several instance heights incl. lowered ones
    assert!(mushroom_blocks > 0 && side_logs > 0 && big_heights.len() >= 5, "coverage: {mushroom_blocks} mushroom blocks, {side_logs} side logs, heights {big_heights:?}");
    eprintln!("features: {vines} vine, {cocoa} cocoa, {mushroom_blocks} huge-mushroom blocks, {side_logs} sideways logs; big-oak heights {big_heights:?}");
    eprintln!("features: {ops} placements ({placed} returned true; changes by kind {per_kind:?}), {sched} scheduleTick calls - identical blocks, light and ticks after each");
}
