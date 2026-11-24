//! V2-7: the populated near seed land against worlds of its own that generate the same region (the server's code), and the edge cases.

use super::*;
use crate::lod_seed::Sampler;
use mc_jvm::JavaRandom;
use mc_lod::select::column_y_range;
use std::collections::BTreeSet;

const LOG: u16 = 17;

/// Population recurses (cascades, the light): the server's thread has a big stack, the tests' threads get one too.
fn big_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap();
}

type Node = BTreeMap<i32, Section>;

fn same(a: &Node, b: &Node) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|((ka, sa), (kb, sb))| ka == kb && sa.same_content(sb))
}

fn populated(info: &SeedInfo) -> Sampler {
    let mut s = Sampler::new(info).expect("supported");
    s.populate = true;
    s
}

fn source(info: &SeedInfo) -> Box<ChunkSource> {
    PopWindow::source(info)
}

/// A world of `info` as the server makes it, with `order`'s chunks loaded in that order.
fn reference(info: &SeedInfo, order: impl Iterator<Item = (i32, i32)>) -> World {
    let mut w = PopWindow::world(info, source(info));
    for (cx, cz) in order {
        w.load_chunk(cx, cz);
    }
    w
}

/// The level-0 node over the first forest (forest, taiga, jungle, birch forest) the biome source finds near the origin of `info`.
fn forest_node(info: &SeedInfo) -> (i32, i32) {
    let mut src = source(info);
    let (bx, bz) = src.generator.biome_source.find_biome(0, 0, 1024, &[4, 5, 21, 27], &JavaRandom::new(info.seed)).unwrap_or((0, 0));
    (bx.div_euclid(32), bz.div_euclid(32))
}

/// Per cell of the node's level-0 rows: the seed state against the world's block; returns (differing cells, cells, seed log columns, world log columns).
type Columns = BTreeSet<(i32, i32)>;

fn compare(node: &Node, world: &World, nx: i32, nz: i32) -> (usize, usize, Columns, Columns) {
    let (mut diff, mut cells) = (0usize, 0usize);
    let (mut seed_logs, mut real_logs) = (BTreeSet::new(), BTreeSet::new());
    for sy in column_y_range(0) {
        for vz in 0..32usize {
            for vx in 0..32usize {
                let (bx, bz) = (nx * 32 + vx as i32, nz * 32 + vz as i32);
                let chunk = world.chunk(bx.div_euclid(16), bz.div_euclid(16)).expect("loaded");
                for vy in 0..32usize {
                    let by = sy * 32 + vy as i32;
                    let id = if by < 0 { 0 } else { chunk.get_block(bx & 15, by, bz & 15) as u16 };
                    let real = if id == 0 { 0 } else { id << 4 | chunk.get_metadata(bx & 15, by, bz & 15) as u16 };
                    let seed_state = node.get(&sy).map_or(0, |sec| voxel::state(sec.get(vx, vy, vz)));
                    cells += 1;
                    if seed_state != real {
                        diff += 1;
                    }
                    if real >> 4 == LOG {
                        real_logs.insert((bx, bz));
                    }
                    if seed_state >> 4 == LOG {
                        seed_logs.insert((bx, bz));
                    }
                }
            }
        }
    }
    (diff, cells, seed_logs, real_logs)
}

/// "level-0 seed of a node == voxelized populate result of a world generated in the same order, tolerance 0": on 8 seeds the blocks of a forest node's
/// level-0 sections are exactly the blocks of a world that generated and populated the node's region the server's way, and the trees stand at the same
/// columns. Against a world loaded in another order (a wider square, row by row) most trees still stand where the seed put them (the overlap of populations
/// in another order moves a few: the module comment).
#[test]
fn populated_level0_node_is_the_populated_world() {
    big_stack(|| {
        let mut report = Vec::new();
        let (mut logs, mut kept) = (0usize, 0usize);
        for seed in 1..=8i64 {
            let info = SeedInfo::vanilla(seed * 7919);
            let (nx, nz) = forest_node(&info);
            let node = populated(&info).node(0, nx, nz);
            let (rx, rz) = (nx.div_euclid(NODES), nz.div_euclid(NODES));
            let same_order = reference(&info, PopWindow::load_order(rx, rz));
            let (diff, cells, seed_logs, real_logs) = compare(&node, &same_order, nx, nz);
            report.push(format!("seed {} node ({nx}, {nz}): {} log columns (real {}), {diff} of {cells} cells differ", info.seed, seed_logs.len(), real_logs.len()));
            assert_eq!(diff, 0, "{report:?}");
            assert_eq!(seed_logs, real_logs, "{report:?}");
            // (another order: a 4-chunk wider square, row by row)
            let (x0, z0) = (rx * REGION - 4, rz * REGION - 4);
            let other = reference(&info, (z0..z0 + REGION + 8).flat_map(|cz| (x0..x0 + REGION + 8).map(move |cx| (cx, cz))));
            let (_, _, _, other_logs) = compare(&node, &other, nx, nz);
            logs += seed_logs.len();
            kept += seed_logs.intersection(&other_logs).count();
        }
        assert!(logs >= 8 * 8, "the forest nodes hold trees: {report:?}");
        assert!(kept * 2 >= logs, "{kept} of {logs} log columns where a world loaded in another order has them: {report:?}");
    });
}

/// The switch: levels 2 and up never read the populated land; the populated node is not the raw one; a level-1 node is the mip of the populated level 0
/// (its child is the same node a level-0 ask makes: the regions are deterministic); two samplers make the same node.
#[test]
fn populate_switch_changes_only_the_near_levels() {
    big_stack(|| {
        let info = SeedInfo::vanilla(4242);
        let (nx, nz) = forest_node(&info);
        let mut on = populated(&info);
        let mut off = Sampler::new(&info).unwrap();
        assert!(same(&on.node(2, nx >> 2, nz >> 2), &off.node(2, nx >> 2, nz >> 2)));
        assert!(on.pop_window().is_none(), "a level-2 node made a region");
        let a = on.node(0, nx, nz);
        assert!(!a.is_empty());
        let b = off.node(0, nx, nz);
        assert!(!same(&a, &b), "the populated node is the raw one");
        let (l1, kids) = on.node_with_children(1, nx >> 1, nz >> 1);
        assert!(!l1.is_empty() && kids.len() == 4);
        let mine = kids.iter().find(|(x, z, _)| (*x, *z) == (nx, nz)).expect("the node is a child");
        assert!(same(&mine.2, &a), "the child of the level-1 node is the level-0 node");
        // (a neighbour in another region first, then the node again: the same)
        let mut other = populated(&info);
        let _ = other.node(0, nx + 7, nz - 5);
        assert!(same(&other.node(0, nx, nz), &a), "another sampler, another history: the same node");
    });
}

/// The region cache keeps its cap, least recently used out.
#[test]
fn region_cache_keeps_its_cap() {
    let mut c = Cache::new(2);
    let r: Region = Arc::new(Vec::new());
    c.put((1, 1, 0, 0), r.clone());
    c.put((1, 1, 1, 0), r.clone());
    assert!(c.get(&(1, 1, 0, 0)).is_some());
    c.put((1, 1, 2, 0), r);
    assert_eq!(c.len(), 2);
    assert!(c.get(&(1, 1, 1, 0)).is_none(), "the least recently used went");
    assert!(c.get(&(1, 1, 0, 0)).is_some() && c.get(&(1, 1, 2, 0)).is_some());
}

/// Air never falls below the seed land's shade floor (row 0 aside), and the worlds the sampler serves populate without a panic: tall, Beta 1.7.3, Beta regions,
/// and a node at negative coordinates (the region of a negative node).
#[test]
fn shade_floor_and_other_worlds() {
    big_stack(|| {
        let mut infos = vec![SeedInfo::vanilla(5)];
        for id in ["beta-1.7.3", "beta-lands"] {
            infos.push(SeedInfo::preset(5, id).expect(id));
        }
        let mut tall = (*SeedInfo::vanilla(5).config).clone();
        tall.terrain.max_height = 512;
        tall.terrain.height_scale = 2.0;
        infos.push(SeedInfo::new(5, std::sync::Arc::new(tall), mc_worldgen_config::WorldBounds::TALL));
        for info in infos {
            let node = populated(&info).node(0, -3, 2);
            let mut solid = 0usize;
            for (sy, sec) in &node {
                for (i, v) in sec.to_dense().iter().enumerate() {
                    if !voxel::is_air(*v) {
                        solid += 1;
                    } else if sy * 32 + (i >> 10) as i32 != 0 {
                        assert!(voxel::sky_light(*v) >= SEED_SHADE_SKY, "bounds {:?}", info.bounds);
                    }
                }
            }
            assert!(solid > 1024 * 40, "bounds {:?}: {solid} blocks", info.bounds);
        }
    });
}

/// A sampler that made a region hands its other nodes over once (16 of level 0, 4 of level 1), each the node a later ask makes.
#[test]
fn a_made_region_hands_over_its_nodes_once() {
    big_stack(|| {
        let info = SeedInfo::vanilla(31337);
        let mut s = populated(&info);
        let _ = s.node(0, 41, -23);
        let extras = s.take_extras();
        assert!(s.take_extras().is_empty(), "handed over once");
        let count = |lv: u8| extras.iter().filter(|(l, _)| *l == lv).map(|(_, v)| v.len()).sum::<usize>();
        assert_eq!((count(0), count(1)), (16, 4));
        let mut other = populated(&info);
        for (lv, nodes) in &extras {
            for (x, z, m) in nodes {
                let side = 4 >> lv;
                assert!(x.div_euclid(side) == 41i32.div_euclid(4) && z.div_euclid(side) == (-23i32).div_euclid(4), "L{lv} ({x}, {z}) is of the region");
                assert!(same(m, &other.node(*lv, *x, *z)), "L{lv} ({x}, {z})");
            }
        }
    });
}

/// The setting `lod_seed_populate` off: the near levels are today's statistical land (the seed forests and grass of the raw chunk, voxel for voxel), stamped
/// apart from the populated land so a switch re-makes them; the far levels keep the plain stamp and the same voxels.
#[test]
fn the_setting_off_is_the_statistical_near_land() {
    big_stack(|| {
        let info = SeedInfo::vanilla(4242);
        let (nx, nz) = forest_node(&info);
        let mut off = Sampler::new(&info).unwrap();
        off.forests = true;
        off.near_statistics();
        let mut today = Sampler::new(&info).unwrap();
        today.forests = true;
        today.populate = false;
        let stamp = info.stamp();
        for (lv, x, z) in [(0u8, nx, nz), (1, nx >> 1, nz >> 1), (2, nx >> 2, nz >> 2)] {
            let (a, b) = (off.node(lv, x, z), today.node(lv, x, z));
            assert!(!a.is_empty() && a.len() == b.len(), "L{lv}");
            for ((ra, sa), (rb, sb)) in a.iter().zip(&b) {
                assert_eq!(ra, rb);
                assert_eq!(sa.to_dense(), sb.to_dense(), "L{lv} row {ra}: the statistical land");
                let want = if lv <= 1 { stamp ^ crate::lod_seed::NEAR_STATS_STAMP } else { stamp };
                assert_eq!((sa.stamp, sb.stamp), (want, stamp), "L{lv} row {ra}");
            }
        }
        assert!(off.pop_window().is_none(), "nothing populated");
        // (the trees are the statistics: some near voxel holds a log)
        assert!(off.node(0, nx, nz).values().any(|s| s.to_dense().iter().any(|v| voxel::block_id(*v) == LOG)));
        assert_eq!(crate::lod_seed::level_stamp(7, 0, true), 7);
        assert_eq!(crate::lod_seed::level_stamp(7, 2, false), 7);
        assert_ne!(crate::lod_seed::level_stamp(7, 1, false), 7);
    });
}

/// LOD-POP-FIX (1): a seed with a village whose box crosses a region line (x a multiple of 128): (seed info, the region west of the line, the region east of it).
fn village_on_border() -> (SeedInfo, (i32, i32), (i32, i32)) {
    let side = REGION * 16;
    for seed in 1..=96i64 {
        let info = SeedInfo::vanilla(seed * 104_729);
        let w = reference(&info, PopWindow::load_order(0, 0));
        let src = w.source.as_ref().expect("the source");
        for f in src.structures.iter().flatten().filter(|f| f.kind == crate::structure::StartKind::Village) {
            for s in f.starts.iter().filter(|s| s.valid == Some(true) && s.pieces.len() > 3) {
                let b = &s.bounds;
                let (wx, ex) = (b.min_x.div_euclid(side), b.max_x.div_euclid(side));
                if wx != ex {
                    let rz = ((b.min_z + b.max_z) / 2).div_euclid(side);
                    return (info, (ex - 1, rz), (ex, rz));
                }
            }
        }
    }
    panic!("no village on a region line in 96 seeds");
}

/// LOD-POP-FIX (1): a region's nodes do not depend on what the worker made before. Region B (east half of a village that crosses the line) built by a new
/// maker, by one that built region A (the village's west half) and another region first, and by a maker on another thread that built another region first:
/// identical sections. (The old path, one source whose starts and settled village heights carried over, is reported for the record.)
#[test]
fn a_region_is_the_same_whatever_the_worker_made_before() {
    big_stack(|| {
        let (info, a, b) = village_on_border();
        let alone = PopWindow::new(&info).build(b.0, b.1, 1);
        let mut one = PopWindow::new(&info);
        let _ = one.build(a.0, a.1, 1);
        let _ = one.build(a.0 - 2, a.1 + 1, 1);
        let after = one.build(b.0, b.1, 1);
        let info2 = info.clone();
        let other = std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn(move || {
                let mut w = PopWindow::new(&info2);
                let _ = w.build(b.0, b.1 - 1, 1);
                let _ = w.build(a.0, a.1, 1);
                w.build(b.0, b.1, 1)
            })
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(alone.len(), 16);
        for (i, n) in alone.iter().enumerate() {
            assert!(!n.is_empty());
            assert!(same(n, &after[i]), "seed {} region {b:?} node {i}: built after {a:?} on the same worker", info.seed);
            assert!(same(n, &other[i]), "seed {} region {b:?} node {i}: built on another worker", info.seed);
        }
        // (the old path: region A's world hands its source, starts and all, to region B's)
        let mut wa = reference(&info, PopWindow::load_order(a.0, a.1));
        let src = wa.source.take().expect("the source");
        let mut wb = World::new(true);
        wb.seed_unpinned(info.seed);
        wb.source = Some(src);
        wb.set_bounds(info.bounds);
        for (cx, cz) in PopWindow::load_order(b.0, b.1) {
            wb.load_chunk(cx, cz);
        }
        let old = region_nodes(&wb, b.0, b.1, 1);
        let torn = old.iter().zip(&alone).filter(|(o, n)| !same(o, n)).count();
        eprintln!("LOD-POP-FIX seed {} village region {b:?}: the old shared-source path differs in {torn} of 16 nodes", info.seed);
        report_on_ask(&format!("seed {} village region {b:?}: the old shared-source path differs in {torn} of 16 nodes", info.seed));
    });
}

/// `LOD_POP_FIX_REPORT` set (a VM run with `--env`, whose passing tests print nothing): the measurement fails the test, so its numbers are shown.
fn report_on_ask(text: &str) {
    if std::env::var_os("LOD_POP_FIX_REPORT").is_some() {
        panic!("LOD-POP-FIX report: {text}");
    }
}

/// Blocks (id and meta) of two worlds that differ in a band `half` blocks each side of region `b`'s west line (`west` true, the world of the region west of
/// it) or north line, along the region's side; and the log and leaf blocks of the band in `b`'s world.
fn band_diff(wo: &World, wb: &World, b: (i32, i32), west: bool, half: i32, top: i32) -> (usize, usize) {
    let (x0, z0) = (b.0 * REGION * 16, b.1 * REGION * 16);
    let (mut diff, mut trees) = (0usize, 0usize);
    for along in 0..REGION * 16 {
        for across in -half..half {
            let (bx, bz) = if west { (x0 + across, z0 + along) } else { (x0 + along, z0 + across) };
            let (co, cb) = (wo.chunk(bx.div_euclid(16), bz.div_euclid(16)).expect("loaded"), wb.chunk(bx.div_euclid(16), bz.div_euclid(16)).expect("loaded"));
            for by in 0..top {
                let (io, ib) = (co.get_block(bx & 15, by, bz & 15), cb.get_block(bx & 15, by, bz & 15));
                if ib == LOG as i32 || ib == 18 {
                    trees += 1;
                }
                if io != ib || (ib != 0 && co.get_metadata(bx & 15, by, bz & 15) != cb.get_metadata(bx & 15, by, bz & 15)) {
                    diff += 1;
                }
            }
        }
    }
    (diff, trees)
}

/// LOD-POP-FIX (2): the worlds of two neighbour regions agree on the blocks along their common line (4 blocks each side, where a tree on the line stands
/// in both regions' nodes): measured with the old ring of one chunk and the ring of two, over the forest regions of 8 seeds.
#[test]
fn neighbour_regions_agree_on_their_line() {
    big_stack(|| {
        // (low ring, high ring): the ring before LOD-POP-FIX, the one now
        let variants = [(1, 1), (RING_LOW, RING_HIGH)];
        let mut totals = [(0usize, 0usize); 2];
        let mut ms = [0f64; 2];
        let mut vox_ms = 0f64;
        let mut fixed = 0usize;
        let mut report = Vec::new();
        for seed in 1..=8i64 {
            let info = SeedInfo::vanilla(seed * 7919);
            let (nx, nz) = forest_node(&info);
            let b = (nx.div_euclid(NODES), nz.div_euclid(NODES));
            let mut seed_diff = [0usize; 2];
            for (k, &(low, high)) in variants.iter().enumerate() {
                let world = |r: (i32, i32)| reference(&info, PopWindow::load_order_ring(r.0, r.1, low, high));
                let t0 = std::time::Instant::now();
                let wb = world(b);
                ms[k] += t0.elapsed().as_secs_f64() * 1000.0;
                let (dx, tx) = band_diff(&world((b.0 - 1, b.1)), &wb, b, true, 4, info.bounds.max_y);
                let (dz, tz) = band_diff(&world((b.0, b.1 - 1)), &wb, b, false, 4, info.bounds.max_y);
                totals[k].0 += dx + dz;
                totals[k].1 += tx + tz;
                seed_diff[k] = dx + dz;
                if k == 1 {
                    let t0 = std::time::Instant::now();
                    let _ = region_nodes(&wb, b.0, b.1, 1);
                    vox_ms += t0.elapsed().as_secs_f64() * 1000.0;
                }
                report.push(format!("seed {} region {b:?} ring {low}/{high}: {} blocks on the lines differ, {} tree blocks", info.seed, dx + dz, tx + tz));
            }
            // (a forest whose lines the old ring tore and the new one joins: at most 1 % of the old differences left)
            if seed_diff[0] >= 200 && seed_diff[1] * 100 <= seed_diff[0] {
                fixed += 1;
            }
        }
        for r in &report {
            eprintln!("LOD-POP-FIX {r}");
        }
        // (the cost: a region's world, per level-0 node (16 a region); the voxelizing is the same for every variant)
        let per_node: Vec<String> = ms.iter().map(|m| format!("{:.2}", m / 8.0 / 16.0)).collect();
        let summary = format!(
            "variants {variants:?}: (differing blocks, tree blocks) {totals:?}, world ms/node {per_node:?}, voxelize ms/node {:.2}, seeds joined {fixed}",
            vox_ms / 8.0 / 16.0
        );
        eprintln!("LOD-POP-FIX {summary}");
        report_on_ask(&format!("{report:?} {summary}"));
        assert!(totals[0].1 > 1000, "the lines run through forests: {report:?}");
        // (measured 2026-11-24, 8 seeds: 35554 -> 25374 differing blocks; the forests and taigas join (7919: 920 -> 5, 23757: 476 -> 0), the jungles stay
        // torn: their populations overlap so densely that the order of the whole region's history shows through any ring)
        assert!(totals[1].0 * 4 <= totals[0].0 * 3, "{summary}: {report:?}");
        assert!(fixed >= 2, "{summary}: {report:?}");
    });
}

/// LOD-POP-FIX (4): `map_features` travels with the wire form (a server that sends none: on), changes the stamp only when off, and a world with structures
/// off gets no villages in its populated land: the region over a village is the populated world without structures, not the one with them.
#[test]
fn a_world_without_structures_has_no_near_villages() {
    let v = SeedInfo::vanilla(7);
    assert!(v.map_features);
    let off = SeedInfo::vanilla(7).with_map_features(false);
    assert!(!SeedInfo::from_wire(&off.to_wire()).expect("decodes").map_features);
    assert!(SeedInfo::from_wire(&v.to_wire()).expect("decodes").map_features, "no marker: structures on");
    let both = SeedInfo::from_wire(&off.clone().with_world_id(Some(0x1234)).to_wire()).expect("decodes");
    assert_eq!((both.map_features, both.world_id), (false, Some(0x1234)));
    let (stamped, _) = crate::lod_seed::stamped_world_for_tests(7, 4_401);
    let back = SeedInfo::from_wire(&stamped.clone().with_map_features(false).to_wire()).expect("decodes");
    assert!(!back.map_features && back.missing_stamps().is_empty());
    assert_eq!(back.stamp(), stamped.clone().with_map_features(false).stamp());
    assert_ne!(off.stamp(), v.stamp(), "the land differs: so does the stamp");
    assert_eq!(v.stamp(), SeedInfo::from_wire(&v.to_wire()).unwrap().stamp());
    big_stack(|| {
        let (info, _, b) = village_on_border();
        let off = info.clone().with_map_features(false);
        let made = PopWindow::new(&off).build(b.0, b.1, 1);
        let with = PopWindow::new(&info).build(b.0, b.1, 1);
        // (the real populate of a world without structures, in the same order)
        let mut src = ChunkSource::with_config(info.seed, crate::biome_layer::WorldGeneratorType::Default, false, info.config.clone());
        src.set_top(info.bounds.max_y);
        let mut w = PopWindow::world(&off, Box::new(src));
        for (cx, cz) in PopWindow::load_order(b.0, b.1) {
            w.load_chunk(cx, cz);
        }
        assert!(w.source.as_ref().unwrap().structures.iter().flatten().all(|f| f.starts.is_empty()), "no start made");
        let real = region_nodes(&w, b.0, b.1, 1);
        assert!(made.iter().zip(&real).all(|(m, r)| same(m, r)), "the populated world without structures");
        assert!(made.iter().zip(&with).any(|(m, r)| !same(m, r)), "the village is not there");
    });
}
