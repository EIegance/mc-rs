//! Rock formations (world gen presets 2, WG-FORM): chunk independence (any generation order gives the same chunks), the placement masks
//! (biome, depth, ground height, distance to land), determinism per seed, the strata material, the top dressing, every kind, and "no
//! formations = nothing changes".

use mc_core::overworld::{meta_get, FormationSite, OverworldGenerator, RawChunk};
use mc_worldgen_config::{
    DistRange, DistanceCond, DistanceTarget, Formation, FormationKind, FormationMaterial, FormationNoise, FormationTop, GenConfig, HeightFrom, Strata, StrataBand, WorldgenConfig,
};
use std::sync::Arc;

const SEED: i64 = 20261101;
/// A block no vanilla terrain makes (diamond block): the marker of a formation.
const MARK: i32 = 57;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

fn marker(kind: FormationKind) -> Formation {
    let mut f = Formation::new(kind);
    f.material = FormationMaterial::Block { block: MARK, meta: 0 };
    f.spacing = 48;
    f.chance = 1.0;
    f
}

fn cfg(forms: Vec<Formation>) -> GenConfig {
    let c = GenConfig { formations: forms, ..GenConfig::default() };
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

/// The chunks before the carvers (caves read the water a formation fills, so the full chunks differ from the base wherever one cut).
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

fn count(raw: &RawChunk, id: u8) -> usize {
    raw.blocks.iter().filter(|&&b| b == id).count()
}

#[test]
fn no_formations_changes_nothing() {
    let v = WorldgenConfig::vanilla();
    assert_eq!(v.content_hash(), "15e51225ee32624c");
    assert!(!v.canonical_json().contains("formations"));
    // a hidden formation stays in the document but generates nothing
    let mut hidden = marker(FormationKind::Butte);
    hidden.hidden = true;
    let (a, b) = (chunks(SEED, &GenConfig::default(), square(-4, 4)), chunks(SEED, &cfg(vec![hidden]), square(-4, 4)));
    assert!(a.iter().zip(&b).all(|(p, q)| p.blocks == q.blocks && p.meta.is_none() && q.meta.is_none()));
}

#[test]
fn the_document_round_trips_and_the_validator_names_bad_numbers() {
    let mut f = marker(FormationKind::Pillar);
    f.filter.biomes = vec![0];
    f.filter.distance = vec![DistanceCond { to: DistanceTarget::Land, min: None, max: Some(40.0) }];
    f.top = Some(FormationTop { block: 1, meta: 0, filler_block: None, filler_meta: 0, depth: 2 });
    let mut doc = WorldgenConfig::vanilla();
    doc.gen.formations = vec![f.clone(), Formation::new(FormationKind::Arch)];
    assert!(doc.validate().is_empty(), "{:?}", doc.validate());
    assert_ne!(doc.content_hash(), "15e51225ee32624c");
    let back = WorldgenConfig::load(&doc.pretty_json()).expect("loads");
    assert_eq!(back.gen.formations, doc.gen.formations);
    assert_eq!(back.content_hash(), doc.content_hash());
    let mut bad = doc.clone();
    bad.gen.formations[0].radius = [9.0, 3.0];
    bad.gen.formations[0].spacing = 4;
    bad.gen.formations[0].filter.biomes = vec![999];
    bad.gen.formations[1].material = FormationMaterial::Block { block: 7777, meta: 0 };
    let paths: Vec<String> = bad.validate().into_iter().map(|i| i.path).collect();
    for want in ["formations[0].radius", "formations[0].spacing", "formations[0].filter.biomes[0]", "formations[1].material.block.block"] {
        assert!(paths.iter().any(|p| p == want), "{want} in {paths:?}");
    }
}

#[test]
fn every_kind_makes_blocks_only_where_it_may_and_chunks_do_not_depend_on_the_order() {
    // (the sinkhole removes ground and places no body: `wg_presets_e.rs` has its rules)
    for kind in FormationKind::ALL.into_iter().filter(|k| !k.carves()) {
        let c = cfg(vec![marker(kind)]);
        let list = square(-5, 5);
        let base = bases(SEED, &GenConfig::default(), list.clone());
        let made = bases(SEED, &c, list.clone());
        let forward = chunks(SEED, &c, list.clone());
        let mut rev_list = list.clone();
        rev_list.reverse();
        let mut backward = chunks(SEED, &c, rev_list);
        backward.reverse();
        assert!(forward.iter().zip(&backward).all(|(a, b)| a.blocks == b.blocks && a.meta == b.meta), "{kind:?}: order matters");
        // fresh generators, one chunk each, for a sample (a formation crossing the border is made again from scratch)
        for i in (0..list.len()).step_by(7) {
            let one = chunks(SEED, &c, vec![list[i]]);
            assert!(one[0].blocks == forward[i].blocks, "{kind:?}: chunk {:?} alone differs", list[i]);
        }
        let total: usize = forward.iter().map(|r| count(r, MARK as u8)).sum();
        assert!(total > 30, "{kind:?}: only {total} marker blocks");
        // formations only fill air and water
        for (a, b) in base.iter().zip(&made) {
            for (x, y) in a.iter().zip(b) {
                assert!(x == y || (matches!(x, 0 | 8 | 9) && *y == MARK as u8), "{kind:?}: {x} -> {y}");
            }
        }
    }
}

#[test]
fn a_formation_across_a_chunk_border_is_whole_on_both_sides() {
    let mut f = marker(FormationKind::Butte);
    f.radius = [14.0, 20.0];
    f.spacing = 96;
    let c = cfg(vec![f]);
    let (sites, ok) = big(move || {
        let mut g = gen_with(SEED, &c);
        let sites = g.formation_sites(-160, -160, 160, 160, 128);
        let sq = square(-10, 10);
        let raws: Vec<RawChunk> = sq.iter().map(|&(x, z)| g.generate(x, z)).collect();
        let h = raws[0].blocks.len() / 256;
        let block_at = |bx: i32, bz: i32, y: i32| -> u8 {
            let i = sq.iter().position(|&p| p == (bx >> 4, bz >> 4)).unwrap();
            raws[i].blocks[((bx & 15) * 16 + (bz & 15)) as usize * h + y as usize]
        };
        // a butte wider than a chunk: its row at the centre, a little over the ground, is solid on both sides of the border
        let mut ok = 0;
        for s in sites.iter().filter(|s| s.x - 14 >= -160 && s.x + 14 < 160 && s.z >= -160 && s.z < 160) {
            let half = s.radius as i32 / 2;
            let full = ((s.x - half)..=(s.x + half)).all(|bx| !matches!(block_at(bx, s.z, s.ground + 3), 0 | 8 | 9));
            let hit: std::collections::BTreeSet<i32> = ((s.x - half)..=(s.x + half)).map(|bx| bx >> 4).collect();
            if full && hit.len() >= 2 {
                ok += 1;
            }
        }
        (sites, ok)
    });
    assert!(sites.len() >= 6, "{} sites", sites.len());
    assert!(ok >= 4, "{ok} buttes cross a border and are whole");
}

fn site_biome(g: &mut OverworldGenerator, s: &FormationSite) -> i32 {
    g.generate(s.x >> 4, s.z >> 4).biomes[((s.x & 15) | (s.z & 15) << 4) as usize] as i32
}

#[test]
fn the_masks_are_respected() {
    let mut open = marker(FormationKind::Pillar);
    open.spacing = 24;
    open.radius = [2.0, 3.0];
    open.height = [4.0, 8.0];
    open.height_from = HeightFrom::Sea;
    let mut ocean = open.clone();
    ocean.filter.biomes = vec![0];
    ocean.filter.depth = Some(DistRange { min: Some(3.0), max: None });
    ocean.filter.distance = vec![DistanceCond { to: DistanceTarget::Land, min: None, max: Some(48.0) }];
    let mut high = open.clone();
    high.height_from = HeightFrom::Ground;
    high.filter.ground_y = Some(DistRange { min: Some(72.0), max: None });
    high.filter.biomes = vec![1, 4, 18, 3, 5, 6];
    let (all, oc, hi, bad) = big(move || {
        let (c_open, c_ocean, c_high) = (cfg(vec![open]), cfg(vec![ocean]), cfg(vec![high]));
        let win = (-640, -640, 640, 640);
        let mut g0 = gen_with(SEED, &c_open);
        let all = g0.formation_sites(win.0, win.1, win.2, win.3, 128);
        let mut g1 = gen_with(SEED, &c_ocean);
        let oc = g1.formation_sites(win.0, win.1, win.2, win.3, 128);
        let mut bad = Vec::new();
        for s in &oc {
            let b = site_biome(&mut g1, s);
            if b != 0 || s.ground > 59 {
                bad.push(format!("ocean site {s:?} biome {b}"));
            }
            let d = g1.distance_cells(&DistanceTarget::Land, 52.0, s.x >> 2, s.z >> 2, 1, 1)[0];
            if d > 48.0 {
                bad.push(format!("ocean site {s:?} is {d} from land"));
            }
        }
        let mut g2 = gen_with(SEED, &c_high);
        let hi = g2.formation_sites(win.0, win.1, win.2, win.3, 128);
        for s in &hi {
            let b = site_biome(&mut g2, s);
            if ![1, 4, 18, 3, 5, 6].contains(&b) || s.ground < 72 {
                bad.push(format!("high site {s:?} biome {b}"));
            }
        }
        (all, oc, hi, bad)
    });
    assert!(bad.is_empty(), "{bad:?}");
    assert!(all.len() > 200, "{} open sites", all.len());
    assert!(!oc.is_empty() && oc.len() < all.len(), "{} ocean sites of {}", oc.len(), all.len());
    assert!(!hi.is_empty() && hi.len() < all.len(), "{} high sites of {}", hi.len(), all.len());
    // a filtered site is also an unfiltered one (the verdict only removes candidates)
    for s in &oc {
        assert!(all.iter().any(|a| a.x == s.x && a.z == s.z && a.ground == s.ground), "{s:?}");
    }
}

#[test]
fn a_seed_decides_the_sites_and_the_same_seed_repeats() {
    let c = cfg(vec![marker(FormationKind::Spire)]);
    let run = |seed: i64| {
        let c = c.clone();
        big(move || gen_with(seed, &c).formation_sites(-200, -200, 200, 200, 128))
    };
    let (a, b, other) = (run(SEED), run(SEED), run(SEED + 1));
    assert!(!a.is_empty());
    assert_eq!(a, b);
    assert_ne!(a, other);
}

#[test]
fn strata_bands_reach_the_meta_plane_and_a_top_dresses_the_highest_block() {
    let mut butte = Formation::new(FormationKind::Butte);
    butte.spacing = 64;
    butte.chance = 1.0;
    butte.radius = [10.0, 14.0];
    butte.height = [24.0, 30.0];
    butte.height_from = HeightFrom::Sea;
    butte.material = FormationMaterial::Strata(Strata::new(vec![StrataBand::new(159, 1, 2), StrataBand::new(159, 8, 3), StrataBand::new(172, 0, 1)]));
    butte.top = Some(FormationTop { block: 12, meta: 0, filler_block: Some(24), filler_meta: 0, depth: 3 });
    butte.noise = Some(FormationNoise { scale: 8.0, amount: 0.1 });
    let c = cfg(vec![butte]);
    let raws = chunks(SEED, &c, square(-8, 8));
    let (mut metas, mut dressed, mut bands) = (std::collections::BTreeSet::new(), 0, 0);
    for raw in &raws {
        let h = raw.blocks.len() / 256;
        for col in 0..256 {
            let base = col * h;
            for y in 1..h - 1 {
                let b = raw.blocks[base + y];
                if b == 159 {
                    bands += 1;
                    metas.insert(raw.meta.as_ref().map_or(0, |m| meta_get(m, base + y)));
                }
                // sand with air above and sandstone under it, where the biome surface has no sand
                if b == 12 && raw.blocks[base + y + 1] == 0 && raw.blocks[base + y - 1] == 24 {
                    dressed += 1;
                }
            }
        }
    }
    assert!(bands > 300, "{bands}");
    assert!(metas.contains(&1) && metas.contains(&8), "{metas:?}");
    assert!(dressed > 20, "{dressed}");
}

#[test]
fn a_tall_or_buried_formation_does_not_crash() {
    // the top far above the chunk, the top below the ground, a radius wider than the spacing allows is refused by the validator
    let mut tall = marker(FormationKind::Spire);
    tall.height_from = HeightFrom::Absolute;
    tall.height = [300.0, 400.0];
    let mut buried = marker(FormationKind::Pillar);
    buried.height_from = HeightFrom::Absolute;
    buried.height = [2.0, 3.0];
    let c = cfg(vec![tall, buried]);
    let raws = chunks(SEED, &c, square(-3, 3));
    assert!(raws.iter().all(|r| r.blocks.len() == 256 * 128));
    let mut loose = marker(FormationKind::Butte);
    loose.radius = [40.0, 48.0];
    loose.spacing = 16;
    loose.noise = Some(FormationNoise { scale: 8.0, amount: 1.0 });
    let c = GenConfig { formations: vec![loose], ..GenConfig::default() };
    assert!(!mc_worldgen_config::validate(&c).is_empty());
}
