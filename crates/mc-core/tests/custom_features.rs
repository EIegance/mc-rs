//! Custom features (the Studio's feature builder): chunk independence (any generation order gives the same chunks, a copy across a chunk border is
//! whole), every placement mode (surface, sea floor, cave floor and ceiling, floating), the slope limit, the water rules, clusters, the replace
//! rules, determinism per seed, and "no custom features = nothing changes".

use mc_core::overworld::{CustomSite, OverworldGenerator, RawChunk};
use mc_worldgen_config::custom_features::*;
use mc_worldgen_config::{GenConfig, WorldgenConfig};
use std::sync::Arc;

const SEED: i64 = 20261116;
/// A block no vanilla terrain makes (diamond block): the marker of a feature.
const MARK: u8 = 57;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

/// A 5-block sphere of marker blocks on the lattice, sunk 0, no foot, no variation that matters for a sphere.
fn marker(place: Where) -> CustomFeature {
    let mut p = Primitive::new(PrimKind::Sphere);
    p.size = [[5.0; 2]; 3];
    p.material = vec![MixEntry::new(MARK as i32, 0, 1.0)];
    let mut f = CustomFeature::new();
    f.name = "marker".into();
    f.variants = vec![FeatureVariant::new(vec![p])];
    f.placement = Placement { spacing: 32, chance: 1.0, place, sink: [0, 0], foot: 0, ..Placement::default() };
    f
}

fn cfg(list: Vec<CustomFeature>) -> GenConfig {
    let c = GenConfig { custom_features: list, ..GenConfig::default() };
    let issues = mc_worldgen_config::validate(&c);
    assert!(issues.is_empty(), "{issues:?}");
    c
}

fn gen_with(seed: i64, c: &GenConfig) -> OverworldGenerator {
    OverworldGenerator::with_config(seed, Arc::new(c.clone()))
}

fn chunks(seed: i64, c: &GenConfig, list: Vec<(i32, i32)>) -> Vec<RawChunk> {
    let c = c.clone();
    big(move || {
        let mut g = gen_with(seed, &c);
        list.iter().map(|&(x, z)| g.generate(x, z)).collect()
    })
}

/// The chunks before the carvers.
fn bases(seed: i64, c: &GenConfig, list: Vec<(i32, i32)>) -> Vec<Vec<u8>> {
    let c = c.clone();
    big(move || {
        let mut g = gen_with(seed, &c);
        list.iter()
            .map(|&(x, z)| {
                let mut blocks = vec![0u8; 256 * g.column_height()];
                g.generate_base(x, z, &mut blocks, &mut |_, _| {});
                blocks
            })
            .collect()
    })
}

fn square(a: i32, b: i32) -> Vec<(i32, i32)> {
    (a..b).flat_map(|x| (a..b).map(move |z| (x, z))).collect()
}

fn count(blocks: &[u8], id: u8) -> usize {
    blocks.iter().filter(|&&b| b == id).count()
}

fn sites_of(seed: i64, c: &GenConfig, win: i32) -> Vec<CustomSite> {
    let c = c.clone();
    big(move || {
        let mut g = gen_with(seed, &c);
        g.custom_feature_sites(-win, -win, win, win, 128)
    })
}

#[test]
fn no_custom_features_changes_nothing() {
    let v = WorldgenConfig::vanilla();
    assert_eq!(v.content_hash(), "15e51225ee32624c");
    assert!(!v.canonical_json().contains("custom_features"));
    let mut hidden = marker(Where::Surface);
    hidden.hidden = true;
    let (a, b) = (chunks(SEED, &GenConfig::default(), square(-3, 3)), chunks(SEED, &cfg(vec![hidden]), square(-3, 3)));
    assert!(a.iter().zip(&b).all(|(p, q)| p.blocks == q.blocks && p.meta.is_none() && q.meta.is_none()));
    // a cave feature that finds no cave (none here: the filter names no biome that exists) changes nothing either
    let mut lost = marker(Where::CaveFloor);
    lost.placement.biomes = vec![14];
    let c = chunks(SEED, &cfg(vec![lost]), square(-3, 3));
    assert!(a.iter().zip(&c).all(|(p, q)| p.blocks == q.blocks));
}

#[test]
fn the_document_round_trips_and_an_old_one_loads() {
    let mut doc = WorldgenConfig::vanilla();
    let json = doc.pretty_json();
    assert!(WorldgenConfig::load(&json).expect("an old document loads").gen.custom_features.is_empty());
    // (the library holds more features than one config may: the first config's worth)
    doc.gen.custom_features = presets().into_iter().map(|p| p.1).take(MAX_CUSTOM_FEATURES).collect();
    assert!(doc.validate().is_empty(), "{:?}", doc.validate());
    assert_ne!(doc.content_hash(), "15e51225ee32624c");
    let back = WorldgenConfig::load(&doc.pretty_json()).expect("loads");
    assert_eq!(back.gen.custom_features, doc.gen.custom_features);
    assert_eq!(back.content_hash(), doc.content_hash());
    let mut bad = doc.clone();
    bad.gen.custom_features[0].placement.spacing = 2;
    assert!(bad.validate().iter().any(|i| i.path == "custom_features[0].placement.spacing"));
}

#[test]
fn surface_copies_stand_on_the_ground_and_chunks_do_not_depend_on_the_order() {
    let c = cfg(vec![marker(Where::Surface)]);
    let list = square(-5, 5);
    let base = bases(SEED, &GenConfig::default(), list.clone());
    let made = bases(SEED, &c, list.clone());
    let forward = chunks(SEED, &c, list.clone());
    let mut rev = list.clone();
    rev.reverse();
    let mut backward = chunks(SEED, &c, rev);
    backward.reverse();
    assert!(forward.iter().zip(&backward).all(|(a, b)| a.blocks == b.blocks && a.meta == b.meta), "the order matters");
    for i in (0..list.len()).step_by(9) {
        let one = chunks(SEED, &c, vec![list[i]]);
        assert!(one[0].blocks == forward[i].blocks, "chunk {:?} alone differs", list[i]);
    }
    let total: usize = made.iter().map(|b| count(b, MARK)).sum();
    assert!(total > 150, "only {total} marker blocks");
    // a copy only fills air, water and plants
    for (a, b) in base.iter().zip(&made) {
        for (x, y) in a.iter().zip(b) {
            assert!(x == y || (matches!(x, 0 | 8 | 9) && *y == MARK), "{x} -> {y}");
        }
    }
    // each copy stands on solid ground, on dry land
    let c2 = c.clone();
    let (sites, ok) = big(move || {
        let mut g = gen_with(SEED, &c2);
        let h = g.column_height();
        let sites = g.custom_feature_sites(-480, -480, 480, 480, h);
        let mut ok = 0;
        for s in sites.iter().step_by(3) {
            let mut blocks = vec![0u8; 256 * h];
            g.generate_base(s.x >> 4, s.z >> 4, &mut blocks, &mut |_, _| {});
            let col = (((s.x & 15) * 16 + (s.z & 15)) as usize) * h;
            let (under, at) = (blocks[col + s.y as usize - 1], blocks[col + s.y as usize]);
            if !matches!(under, 0 | 8 | 9) && under != MARK && at == MARK && s.y >= 63 {
                ok += 1;
            }
        }
        (sites, ok)
    });
    assert!(sites.len() >= 100, "{} sites", sites.len());
    // (the ground comes from the density grid: a column where it rounds a block off the finished surface is rare)
    let tested = sites.len().div_ceil(3);
    assert!(ok * 100 >= tested * 95, "{ok} of {tested} copies stand on the ground");
}

#[test]
fn a_copy_across_a_chunk_border_is_whole_on_both_sides() {
    let c = cfg(vec![marker(Where::Surface)]);
    let (n, whole) = big(move || {
        let mut g = gen_with(SEED, &c);
        let h = g.column_height();
        let sites = g.custom_feature_sites(-480, -480, 480, 480, h);
        let mut chunk = std::collections::HashMap::new();
        let (mut n, mut whole) = (0, 0);
        for s in sites.iter().filter(|s| s.x & 15 == 0).take(24) {
            n += 1;
            let mut at = |bx: i32, bz: i32| -> u8 {
                let b = chunk.entry((bx >> 4, bz >> 4)).or_insert_with(|| g.generate(bx >> 4, bz >> 4).blocks);
                b[(((bx & 15) * 16 + (bz & 15)) as usize) * h + s.y as usize]
            };
            // the sphere's centre row is the row of the site: it reaches 2 blocks to both sides
            if at(s.x, s.z) == MARK && at(s.x - 1, s.z) == MARK && at(s.x - 2, s.z) == MARK && at(s.x + 1, s.z) == MARK {
                whole += 1;
            }
        }
        (n, whole)
    });
    assert!(n >= 3, "{n} copies on a border");
    assert!(whole * 3 >= n, "{whole} of {n} border copies are whole");
}

#[test]
fn determinism_per_seed() {
    let c = cfg(vec![marker(Where::Surface)]);
    let a = sites_of(SEED, &c, 320);
    assert_eq!(a, sites_of(SEED, &c, 320));
    assert_ne!(a, sites_of(SEED + 1, &c, 320));
    // the window does not matter: a smaller window sees the same copies
    let small = sites_of(SEED, &c, 120);
    assert!(small.iter().all(|s| a.contains(s)));
}

#[test]
fn the_slope_limit_keeps_copies_off_steep_ground() {
    let free = marker(Where::Surface);
    let mut flat = free.clone();
    flat.placement.slope_max = Some(0);
    let mut gentle = free.clone();
    gentle.placement.slope_max = Some(2);
    let (a, b, c) = (sites_of(SEED, &cfg(vec![free]), 480), sites_of(SEED, &cfg(vec![gentle]), 480), sites_of(SEED, &cfg(vec![flat]), 480));
    assert!(c.len() < b.len() && b.len() < a.len(), "{} < {} < {}", c.len(), b.len(), a.len());
    assert!(c.iter().all(|s| b.contains(s)) && b.iter().all(|s| a.contains(s)), "a stricter limit only removes copies");
}

#[test]
fn the_water_rules_and_the_sea_floor() {
    let avoid = marker(Where::Surface);
    let mut allow = avoid.clone();
    allow.placement.water = Water::Allow;
    let mut sea = marker(Where::SeaFloor);
    sea.placement.water_depth = [2, 20];
    let (a, w, s) = (sites_of(SEED, &cfg(vec![avoid]), 640), sites_of(SEED, &cfg(vec![allow]), 640), sites_of(SEED, &cfg(vec![sea.clone()]), 640));
    assert!(a.iter().all(|s| s.y >= 63), "dry copies stand above the water");
    assert!(w.len() > a.len() && w.iter().any(|s| s.y < 62), "allowing water adds the wet ones");
    assert!(s.len() >= 4, "{} sea-floor copies", s.len());
    assert!(s.iter().all(|s| s.y <= 61), "on the sea floor, under at least 2 blocks of water");
    // the rocks are written into the water
    let c = cfg(vec![sea]);
    let first = s[0];
    let blocks = bases(SEED, &c, vec![(first.x >> 4, first.z >> 4)]).remove(0);
    let h = blocks.len() / 256;
    assert_eq!(blocks[(((first.x & 15) * 16 + (first.z & 15)) as usize) * h + first.y as usize], MARK);
}

#[test]
fn floating_copies_hang_in_the_air_above_the_ground() {
    let mut f = marker(Where::Floating);
    f.placement.height = [20, 20];
    let c = cfg(vec![f]);
    let c2 = c.clone();
    let (sites, bad) = big(move || {
        let mut plain = gen_with(SEED, &GenConfig::default());
        let mut g = gen_with(SEED, &c2);
        let h = g.column_height();
        let sites = g.custom_feature_sites(-480, -480, 480, 480, h);
        let mut bad = Vec::new();
        for s in sites.iter().step_by(6) {
            let mut a = vec![0u8; 256 * h];
            plain.generate_base(s.x >> 4, s.z >> 4, &mut a, &mut |_, _| {});
            let mut b = vec![0u8; 256 * h];
            g.generate_base(s.x >> 4, s.z >> 4, &mut b, &mut |_, _| {});
            let col = (((s.x & 15) * 16 + (s.z & 15)) as usize) * h;
            let ground = (0..h).rev().find(|&y| !matches!(a[col + y], 0 | 8 | 9)).unwrap() as i32;
            if (s.y - (ground + 20)).abs() > 1 || b[col + s.y as usize] != MARK || b[col + s.y as usize - 4] != 0 {
                bad.push((*s, ground));
            }
        }
        (sites, bad)
    });
    assert!(sites.len() >= 100 && bad.is_empty(), "{} sites, bad: {:?}", sites.len(), &bad[..bad.len().min(3)]);
}

#[test]
fn cave_floor_and_ceiling_copies_stand_in_caves_whichever_chunk_is_made_first() {
    for place in [Where::CaveFloor, Where::CaveCeiling] {
        let mut f = marker(place);
        f.placement.spacing = 12;
        f.placement.y_range = Some([5, 56]);
        let c = cfg(vec![f]);
        let list = square(-3, 3);
        let forward = chunks(SEED, &c, list.clone());
        let mut rev = list.clone();
        rev.reverse();
        let mut backward = chunks(SEED, &c, rev);
        backward.reverse();
        assert!(forward.iter().zip(&backward).all(|(a, b)| a.blocks == b.blocks), "{place:?}: the order matters");
        for i in [0usize, 13, 20, 35] {
            assert!(chunks(SEED, &c, vec![list[i]])[0].blocks == forward[i].blocks, "{place:?}: chunk {:?} alone differs", list[i]);
        }
        let plain = chunks(SEED, &GenConfig::default(), list.clone());
        let total: usize = forward.iter().map(|r| count(&r.blocks, MARK)).sum();
        assert!(total > 40, "{place:?}: only {total} marker blocks");
        // blocks only fill what was air (cave air, water) and never the terrain, and the surface-class pass makes none of them
        for (a, b) in plain.iter().zip(&forward) {
            for (x, y) in a.blocks.iter().zip(&b.blocks) {
                assert!(x == y || (matches!(x, 0 | 8 | 9) && *y == MARK), "{place:?}: {x} -> {y}");
            }
        }
        // the root of a copy touches the floor (or the ceiling) it grows from
        let h = forward[0].blocks.len() / 256;
        let mut rooted = 0;
        for r in &forward {
            for col in r.blocks.chunks_exact(h) {
                let ys: Vec<usize> = (0..h).filter(|&y| col[y] == MARK).collect();
                let (Some(&lo), Some(&hi)) = (ys.first(), ys.last()) else { continue };
                let touch = if place == Where::CaveFloor { col[lo - 1] } else { col[hi + 1] };
                if !matches!(touch, 0 | 8 | 9) && touch != MARK {
                    rooted += 1;
                }
            }
        }
        assert!(rooted >= 5, "{place:?}: {rooted} rooted columns");
    }
    // the surface-class list knows nothing of cave copies
    let c = cfg(vec![marker(Where::CaveFloor)]);
    assert!(sites_of(SEED, &c, 200).is_empty());
}

#[test]
fn the_replace_rule_decides_what_may_be_overwritten() {
    let mut soft = marker(Where::Surface);
    soft.placement.sink = [3, 3];
    let mut ground = soft.clone();
    ground.placement.replace = Replace::Ground;
    let mut any = soft.clone();
    any.placement.replace = Replace::Anything;
    let list = square(-4, 4);
    let n = |f: CustomFeature| -> usize { bases(SEED, &cfg(vec![f]), list.clone()).iter().map(|b| count(b, MARK)).sum() };
    let (a, b, c) = (n(soft), n(ground), n(any));
    assert!(a < b && b <= c, "{a} < {b} <= {c}");
}

#[test]
fn clusters_make_groups_and_per_chunk_counts_follow_the_range() {
    let single = marker(Where::Surface);
    let mut group = single.clone();
    group.placement.cluster = Some(Cluster { count: [4, 4], radius: 6.0 });
    let (a, g) = (sites_of(SEED, &cfg(vec![single]), 320).len(), sites_of(SEED, &cfg(vec![group]), 320).len());
    assert!(g * 10 >= a * 25, "{g} grouped copies vs {a} single ones");
    let mut per = marker(Where::Surface);
    per.placement.spread = Spread::PerChunk;
    per.placement.count = [2, 2];
    let p = sites_of(SEED, &cfg(vec![per]), 128).len();
    // 16 chunks, 2 copies each, some of them in water
    assert!((12..=40).contains(&p), "{p}");
}

#[test]
fn the_biome_filter_and_the_height_range_refuse_copies() {
    let free = marker(Where::Surface);
    let mut nowhere = free.clone();
    nowhere.placement.biomes = vec![14];
    let mut everywhere = free.clone();
    everywhere.placement.biomes = (0..=22).collect();
    let mut high = free.clone();
    high.placement.y_range = Some([200, 210]);
    let a = sites_of(SEED, &cfg(vec![free]), 320);
    assert!(sites_of(SEED, &cfg(vec![nowhere]), 320).is_empty());
    assert_eq!(sites_of(SEED, &cfg(vec![everywhere]), 320), a);
    assert!(sites_of(SEED, &cfg(vec![high]), 320).is_empty());
}

/// Audit 2026-11-17 #3: a cave copy's verdict never reads the live chunk. Surface copies cut deep into the ground (over cave mouths and
/// the caves under them) and cave copies in the same chunks give the same chunks forward, backward and one by one.
#[test]
fn cave_copies_under_surface_copies_do_not_depend_on_the_order() {
    let mut plug = marker(Where::Surface);
    plug.variants[0].primitives[0].material = vec![MixEntry::new(41, 0, 1.0)];
    plug.variants[0].primitives[0].size = [[12.0; 2]; 3];
    plug.placement.spacing = 16;
    plug.placement.sink = [8, 12];
    plug.placement.replace = Replace::Anything;
    let mut arch = stone_arch();
    arch.placement.spacing = 40;
    arch.placement.chance = 1.0;
    for place in [Where::CaveFloor, Where::CaveCeiling] {
        let mut cave = marker(place);
        cave.placement.spacing = 12;
        cave.placement.y_range = Some([5, 70]);
        let c = cfg(vec![plug.clone(), arch.clone(), cave]);
        let list = square(-3, 3);
        let forward = chunks(SEED, &c, list.clone());
        let mut rev = list.clone();
        rev.reverse();
        let mut backward = chunks(SEED, &c, rev);
        backward.reverse();
        assert!(forward.iter().zip(&backward).all(|(a, b)| a.blocks == b.blocks), "{place:?}: the order matters");
        for i in [0usize, 7, 14, 21, 28, 35] {
            assert!(chunks(SEED, &c, vec![list[i]])[0].blocks == forward[i].blocks, "{place:?}: chunk {:?} alone differs", list[i]);
        }
        let marks: usize = forward.iter().map(|r| count(&r.blocks, MARK)).sum();
        assert!(marks > 20, "{place:?}: only {marks} cave marker blocks");
    }
}

/// Audit #4 #5: a dense feature (16 copies per chunk in the largest clusters) generates the same with the caches and is not a cache thrash: the
/// same chunks made by one generator in two passes (the second from the caches) are identical.
#[test]
fn a_dense_feature_is_the_same_from_the_caches() {
    let mut dense = marker(Where::Surface);
    dense.placement.spread = Spread::PerChunk;
    dense.placement.count = [16, 16];
    dense.placement.cluster = Some(Cluster { count: [MAX_CLUSTER_COUNT, MAX_CLUSTER_COUNT], radius: MAX_CLUSTER_RADIUS });
    dense.placement.slope_max = Some(6);
    let mut cave = marker(Where::CaveFloor);
    cave.placement.spacing = 8;
    let c = cfg(vec![dense, cave]);
    let list = square(-2, 2);
    let (once, twice) = {
        let c = c.clone();
        let list = list.clone();
        big(move || {
            let mut g = gen_with(SEED, &c);
            let a: Vec<RawChunk> = list.iter().map(|&(x, z)| g.generate(x, z)).collect();
            let b: Vec<RawChunk> = list.iter().rev().map(|&(x, z)| g.generate(x, z)).collect();
            (a, b)
        })
    };
    for (a, b) in once.iter().zip(twice.iter().rev()) {
        assert!(a.blocks == b.blocks, "a chunk made again from the caches differs");
    }
    let fresh = chunks(SEED, &c, vec![list[5]]);
    assert!(fresh[0].blocks == once[5].blocks, "a fresh generator makes the same chunk");
    assert!(once.iter().map(|r| count(&r.blocks, MARK)).sum::<usize>() > 100);
}

/// Audit #6: sand and gravel that a copy hangs over air are held up as sandstone and stone; resting on something they stay.
#[test]
fn floating_sand_and_gravel_are_held_up() {
    let mut f = marker(Where::Floating);
    f.variants[0].primitives[0].material = vec![MixEntry::new(12, 0, 1.0), MixEntry::new(13, 0, 1.0)];
    f.placement.height = [12, 16];
    let c = cfg(vec![f]);
    // (a floating copy is placed on a few of the lattice cells only: the area holds a dozen of them)
    let list = square(-10, 10);
    // (the chunks before the carvers: a cave cut through a floating copy later may undercut it, as vanilla caves do with any sand)
    let made = bases(SEED, &c, list.clone());
    let plain = bases(SEED, &GenConfig::default(), list);
    let h = made[0].len() / 256;
    let (mut held, mut kept) = (0, 0);
    for (a, b) in plain.iter().zip(&made) {
        for (pc, col) in a.chunks_exact(h).zip(b.chunks_exact(h)) {
            for y in 1..h {
                if pc[y] == col[y] {
                    continue;
                }
                match col[y] {
                    12 | 13 => {
                        kept += 1;
                        assert!(!matches!(col[y - 1], 0 | 8..=11 | 51), "sand or gravel over {} at y {y}", col[y - 1]);
                    }
                    24 | 1 => held += 1,
                    _ => {}
                }
            }
        }
    }
    assert!(held > 5 && kept > 5, "{held} held up, {kept} resting");
}

/// Audit #7: leaf blobs (a bush) carry the no-decay bit.
#[test]
fn feature_leaves_do_not_decay() {
    let mut f = marker(Where::Surface);
    f.variants[0].primitives[0].material = vec![MixEntry::new(18, 1, 1.0)];
    let g = mc_core::custom_feature::build_grid(&f, 0, 77);
    let leaves: Vec<u8> = g.blocks().filter(|c| c.3 == 18).map(|c| c.4).collect();
    assert!(!leaves.is_empty());
    assert!(leaves.iter().all(|&m| m == 5), "meta 1 with the no-decay bit: {leaves:?}");
}

/// Audit #6: a material that would not stay as built is refused on its field: fluids (except in a copy cut into the ground on the surface
/// or the sea floor), fire, portals, tile-entity blocks, attached blocks and the anvil. Sand, gravel, leaves and plants pass.
#[test]
fn unstable_materials_are_refused() {
    let issues = |id: i32, place: Where, replace: Replace| {
        let mut f = marker(place);
        f.variants[0].primitives[0].material = vec![MixEntry::new(id, 0, 1.0)];
        f.placement.replace = replace;
        mc_worldgen_config::validate(&GenConfig { custom_features: vec![f], ..GenConfig::default() })
    };
    for id in [8, 9, 10, 11, 51, 90, 119, 54, 52, 61, 63, 50, 66, 76, 145] {
        let v = issues(id, Where::Floating, Replace::Soft);
        assert!(v.iter().any(|i| i.path.ends_with("primitives[0].material[0].block")), "{id}: {v:?}");
    }
    for id in [9, 11] {
        assert!(issues(id, Where::Surface, Replace::Ground).is_empty(), "{id} cut into the ground");
        assert!(issues(id, Where::SeaFloor, Replace::Ground).is_empty(), "{id} cut into the sea floor");
        assert!(!issues(id, Where::Surface, Replace::Soft).is_empty(), "{id} standing free");
        assert!(!issues(id, Where::CaveCeiling, Replace::Ground).is_empty(), "{id} hanging");
    }
    for id in [1, 4, 12, 13, 18, 31, 38, 48, 98] {
        assert!(issues(id, Where::Floating, Replace::Soft).is_empty(), "{id}: {:?}", issues(id, Where::Floating, Replace::Soft));
    }
    for (name, f) in presets() {
        assert!(mc_worldgen_config::validate(&GenConfig { custom_features: vec![f], ..GenConfig::default() }).is_empty(), "preset {name}");
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// follow the ground (drape) and the library (feature-library, 2026-11-17)

/// A one-layer disc of marker blocks, 9 across, on a 32-block lattice.
fn disc(drape: bool) -> CustomFeature {
    let mut p = Primitive::new(PrimKind::Cylinder);
    p.size = [[9.0; 2], [1.0; 2], [9.0; 2]];
    p.material = vec![MixEntry::new(MARK as i32, 0, 1.0)];
    let mut f = CustomFeature::new();
    f.name = "disc".into();
    f.variants = vec![FeatureVariant::new(vec![p])];
    f.placement = Placement { spacing: 32, chance: 1.0, sink: [0, 0], foot: 0, drape, ..Placement::default() };
    f
}

/// Every block of a draped disc lies on the ground of its own column, in what was air (or a plant), never in water.
#[test]
fn a_draped_copy_follows_the_ground_column_by_column() {
    let list = square(-5, 5);
    let plain = bases(SEED, &GenConfig::default(), list.clone());
    let made = bases(SEED, &cfg(vec![disc(true)]), list.clone());
    let h = plain[0].len() / 256;
    let mut n = 0;
    for (a, b) in plain.iter().zip(&made) {
        for (pc, col) in a.chunks_exact(h).zip(b.chunks_exact(h)) {
            for y in 1..h {
                if col[y] == MARK {
                    n += 1;
                    assert!(matches!(pc[y], 0 | 6 | 31 | 32 | 37..=40 | 83 | 106), "written into {} at y {y}", pc[y]);
                    assert!(!matches!(col[y - 1], 0 | 8..=11), "hangs over {} at y {y}", col[y - 1]);
                } else {
                    assert_eq!(col[y], pc[y], "a draped disc only writes its marker");
                }
            }
        }
    }
    assert!(n > 100, "only {n} marker blocks");
    // `drape_on`: only on the named ground (grass), and nowhere when no column has it
    let mut grass = disc(true);
    grass.placement.drape_on = vec![2];
    let made = bases(SEED, &cfg(vec![grass.clone()]), list.clone());
    let mut n = 0;
    for b in &made {
        for col in b.chunks_exact(h) {
            for y in 1..h {
                if col[y] == MARK {
                    n += 1;
                    assert_eq!(col[y - 1], 2, "on {} at y {y}", col[y - 1]);
                }
            }
        }
    }
    assert!(n > 20, "only {n} marker blocks on grass");
    grass.placement.drape_on = vec![MARK as i32];
    let none: usize = bases(SEED, &cfg(vec![grass]), list).iter().map(|b| count(b, MARK)).sum();
    assert_eq!(none, 0);
}

/// Draped copies read the column they write: dense overlapping ones (a second feature sits on the first) are still the same whichever
/// chunk is made first, and a chunk made alone is the same chunk.
#[test]
fn draped_copies_do_not_depend_on_the_order() {
    let mut a = disc(true);
    a.placement.spacing = 16;
    a.placement.water = Water::Allow;
    let mut b = disc(true);
    b.placement.spacing = 12;
    b.placement.water = Water::Allow;
    b.variants[0].primitives[0].material = vec![MixEntry::new(41, 0, 1.0), MixEntry::new(13, 0, 1.0)];
    let c = cfg(vec![a, b]);
    let list = square(-3, 3);
    let forward = chunks(SEED, &c, list.clone());
    let mut rev = list.clone();
    rev.reverse();
    let mut backward = chunks(SEED, &c, rev);
    backward.reverse();
    assert!(forward.iter().zip(&backward).all(|(x, y)| x.blocks == y.blocks && x.meta == y.meta), "the order matters");
    for i in (0..list.len()).step_by(7) {
        let one = chunks(SEED, &c, vec![list[i]]);
        assert!(one[0].blocks == forward[i].blocks, "chunk {:?} alone differs", list[i]);
    }
    let gold: usize = bases(SEED, &c, list).iter().map(|b| count(b, 41)).sum();
    assert!(gold > 200, "only {gold} blocks of the second feature");
}

/// The whole library in the generator, a config's worth at a time and made dense: the chunks do not depend on the order, are the same
/// twice and alone, and before the carvers a feature has only written its own blocks (or the stand-ins of hanging sand and gravel), never
/// over bedrock.
#[test]
fn the_library_generates_the_same_in_any_order_and_writes_only_its_blocks() {
    let all: Vec<CustomFeature> = library()
        .into_iter()
        .map(|p| {
            let mut f = p.feature;
            f.placement.chance = 1.0;
            f.placement.spacing = f.placement.spacing.min(40);
            f
        })
        .collect();
    let list = square(-2, 2);
    let plain = bases(SEED, &GenConfig::default(), list.clone());
    let mut changed = 0usize;
    for part in all.chunks(11) {
        let c = cfg(part.to_vec());
        let forward = chunks(SEED, &c, list.clone());
        let mut rev = list.clone();
        rev.reverse();
        let mut backward = chunks(SEED, &c, rev);
        backward.reverse();
        assert!(forward.iter().zip(&backward).all(|(a, b)| a.blocks == b.blocks && a.meta == b.meta), "the order matters ({})", part[0].name);
        let again = chunks(SEED, &c, list.clone());
        assert!(forward.iter().zip(&again).all(|(a, b)| a.blocks == b.blocks && a.meta == b.meta), "two runs differ ({})", part[0].name);
        let one = chunks(SEED, &c, vec![list[5]]);
        assert!(one[0].blocks == forward[5].blocks && one[0].meta == forward[5].meta, "a chunk alone differs ({})", part[0].name);
        let own: Vec<u8> = part.iter().flat_map(|f| f.blocks()).map(|b| b as u8).chain([1u8, 24]).collect();
        let made = bases(SEED, &c, list.clone());
        for (a, b) in plain.iter().zip(&made) {
            for (x, y) in a.iter().zip(b) {
                if x != y {
                    changed += 1;
                    assert!(*x != 7 && own.contains(y), "{x} -> {y} ({})", part[0].name);
                }
            }
        }
    }
    assert!(changed > 500, "only {changed} blocks written");
}

/// Removing a feature must not move the points of the ones after it: a feature with a salt keeps its pattern wherever it stands in the list.
#[test]
fn a_salt_keeps_a_features_points_when_another_feature_is_removed() {
    let mut a = marker(Where::Surface);
    a.name = "a".into();
    a.placement.spacing = 24;
    let b = marker(Where::Surface);
    let from = |c: &GenConfig, feature: usize| {
        let mut v: Vec<(i32, i32, i32, usize)> = sites_of(SEED, c, 160).iter().filter(|s| s.feature == feature).map(|s| (s.x, s.z, s.y, s.variant)).collect();
        v.sort_unstable();
        v
    };
    let before = from(&cfg(vec![a, b.clone()]), 1);
    assert!(!before.is_empty(), "the marker stands somewhere");
    let mut pinned = b.clone();
    pinned.salt = Some(1);
    assert_eq!(from(&cfg(vec![pinned]), 0), before, "a salt of 1 keeps the points of the feature that was second");
    // without the salt the feature moves to position 0 and its points change
    assert_ne!(from(&cfg(vec![b]), 0), before);
    // a salt survives the document, and a document without one has no key
    let mut doc = WorldgenConfig::vanilla();
    doc.gen.custom_features = vec![marker(Where::Surface)];
    doc.gen.custom_features[0].salt = Some(7);
    let back = WorldgenConfig::load(&doc.pretty_json()).expect("loads");
    assert_eq!(back.gen.custom_features[0].salt, Some(7));
    assert!(!WorldgenConfig::vanilla().pretty_json().contains("salt"));
}
