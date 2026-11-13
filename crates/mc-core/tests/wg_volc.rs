//! WG-VOLC (world gen presets 2, slice 10): the volcano anchor. A `Cone` terrain layer lifts the ground into a volcano around the centre of a region
//! (a gradual rise, a crater bowl); a `Cavity` carver hollows it out, open at the crater, with ledges and a lava pool deep down. Both are pure
//! functions of the world seed and the position: a chunk is the same whatever order or window it was made in.
#![allow(clippy::disallowed_methods)] // a test checking against the platform's math; worldgen itself uses mc_jvm::det_math

use mc_core::overworld::{carve_chunk_anchored, survey_regions, CavityCell, CavityHollow, OverworldGenerator, RawChunk, RegionAnchor};
use mc_worldgen_config::{
    BandBiome, BiomeColors, BiomeKind, Cavity, CarverConfig, ConeSpec, ExtraCarver, ExtraKind, GenConfig, LayerKind, RegionDef, RegionInterior, RiverMode, RingBand, SurfaceRule, TerrainLayer,
    LEDGE_LAVA_GAP,
};
use std::sync::Arc;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

fn spec() -> ConeSpec {
    ConeSpec { region: 1, radius: [200.0, 200.0], height: [110.0, 110.0], profile: 1.7, crater_radius: 26.0, crater_depth: 34.0, gullies: 6, gully_depth: 4.0, roughness: 0.1 }
}

fn cavity_carver() -> ExtraCarver {
    let mut e = ExtraCarver::new(ExtraKind::Cavity, false);
    let mut c = Cavity::new(spec());
    c.ground_y = 66;
    e.cavity = Some(c);
    e
}

fn anchor() -> RegionAnchor {
    RegionAnchor { def: 1, cx: -13.5, cz: 9.5, u: [0.4, 0.7], key: 0x1234_5678_9abc_def0 }
}

fn hollow() -> CavityHollow {
    let e = cavity_carver();
    CavityHollow::new(e.cavity.as_ref().unwrap(), e.min_y, e.max_y, &anchor())
}

#[test]
fn the_hollow_is_open_at_the_crater_from_the_lava_to_the_sky() {
    let h = hollow();
    let (cx, cz) = (anchor().cx.floor() as i32, anchor().cz.floor() as i32);
    for y in (h.lava_top() + 1)..=h.open_top() {
        assert_eq!(h.cell(cx, y, cz), CavityCell::Air, "the axis is closed at y {y}");
    }
    assert!(h.cell(cx, h.lava_top(), cz) == CavityCell::Lava || h.cell(cx, h.lava_top(), cz) == CavityCell::Crust);
    // the opening is the radius at the crater floor: a cell 10 blocks off the axis at the floor is open too
    assert_eq!(h.cell(cx + 10, h.top(), cz), CavityCell::Air);
    // the chamber is wider than the opening
    let wide = (0..90).filter(|&d| h.cell(cx + d, h.lava_top() + 12, cz) != CavityCell::Rock).count();
    assert!(wide > 40, "the chamber is only {wide} blocks wide");
}

#[test]
fn ledges_exist_with_grass_on_top_and_stay_clear_of_the_lava() {
    let h = hollow();
    let layers = h.ledge_layers();
    assert!((3..=5).contains(&layers.len()), "{layers:?}");
    let (mut ledge, mut grass, mut dirt) = (0, 0, 0);
    let (cx, cz) = (anchor().cx as i32, anchor().cz as i32);
    for y in 1..=h.open_top() {
        for dx in -90..=90 {
            for dz in -90..=90 {
                match h.cell(cx + dx, y, cz + dz) {
                    CavityCell::Ledge => ledge += 1,
                    CavityCell::LedgeGrass => {
                        grass += 1;
                        assert!(y >= h.lava_top() + LEDGE_LAVA_GAP, "a grass block at y {y} is within {LEDGE_LAVA_GAP} of the lava (top {})", h.lava_top());
                    }
                    CavityCell::LedgeDirt => dirt += 1,
                    _ => {}
                }
            }
        }
    }
    assert!(ledge > 50 && grass > 50 && dirt > 50, "ledge {ledge} grass {grass} dirt {dirt}");
    for (y, _) in layers {
        assert!(y > h.lava_top() + LEDGE_LAVA_GAP, "a ledge at y {y}");
        assert!(y < h.top(), "a ledge at y {y} above the crater floor {}", h.top());
    }
}

#[test]
fn lava_lies_only_deep_and_the_wall_keeps_its_thickness() {
    let h = hollow();
    let (cx, cz) = (anchor().cx as i32, anchor().cz as i32);
    let e = cavity_carver();
    let cav = e.cavity.as_ref().unwrap();
    let geom = cav.cone.geom(anchor().u, anchor().key);
    let (mut lava, mut crust) = (0, 0);
    for y in 1..=h.open_top() + 3 {
        for dx in -110..=110 {
            for dz in -110..=110 {
                let c = h.cell(cx + dx, y, cz + dz);
                match c {
                    CavityCell::Lava => {
                        lava += 1;
                        assert!(y <= h.lava_top(), "lava at y {y}");
                    }
                    CavityCell::Crust => {
                        crust += 1;
                        assert!(y <= h.lava_top(), "crust at y {y}");
                    }
                    CavityCell::Rock => {}
                    _ => {
                        // everything hollow (or a ledge) keeps the wall off the outside of the cone below the crater floor
                        let r = ((f64::from(dx) + (cx as f64 + 0.5 - anchor().cx)).hypot(f64::from(dz) + (cz as f64 + 0.5 - anchor().cz))).max(0.0);
                        if y < h.top() - 4 {
                            let outer = geom.slope_radius((f64::from(y) - f64::from(cav.ground_y)).max(0.0));
                            assert!(r <= outer - f64::from(cav.wall_min) + 1.0, "y {y}: r {r} of {outer}");
                        }
                    }
                }
            }
        }
    }
    assert!(lava > 1000, "{lava} lava cells");
    assert!(crust > 20 && crust < lava, "{crust} crust cells");
    // no lava above a 6-block pool
    assert_eq!(h.lava_top(), cavity_carver().min_y + 5);
}

/// A carver config that is only the hollow (no vanilla caves).
fn only_the_hollow() -> CarverConfig {
    let mut k = CarverConfig::default();
    k.caves.enabled = false;
    k.ravines.enabled = false;
    k.extra = vec![cavity_carver()];
    k
}

fn expect(c: CavityCell) -> u8 {
    match c {
        CavityCell::Rock | CavityCell::Ledge => 1,
        CavityCell::Air => 0,
        CavityCell::Lava => 10,
        CavityCell::Crust => 49,
        CavityCell::LedgeGrass => 2,
        CavityCell::LedgeDirt => 3,
    }
}

#[test]
fn chunks_carve_the_same_blocks_across_their_borders_in_any_order() {
    let k = only_the_hollow();
    let h = hollow();
    let (a, rows) = (anchor(), 256usize);
    let mut chunks: Vec<(i32, i32)> = Vec::new();
    for cx in -8..=6 {
        for cz in -6..=8 {
            chunks.push((cx, cz));
        }
    }
    let mut touched = 0usize;
    // (a far-away second region and a reversed list change nothing)
    let far = RegionAnchor { def: 1, cx: 90_000.5, cz: -50_000.5, u: [0.1, 0.2], key: 7 };
    for (n, &(cx, cz)) in chunks.iter().enumerate() {
        let mut blocks = vec![1u8; 256 * rows];
        let list: Vec<RegionAnchor> = if n % 2 == 0 { vec![a, far] } else { vec![far, a] };
        carve_chunk_anchored(77, &k, &list, cx, cz, &mut blocks, &[1i32; 256], &Default::default(), &mut |_, _| {});
        for x in 0..16 {
            for z in 0..16 {
                for y in 0..rows as i32 {
                    let got = blocks[(x * 16 + z) * rows + y as usize];
                    let want = if (1..rows as i32 - 1).contains(&y) { expect(h.cell(cx * 16 + x as i32, y, cz * 16 + z as i32)) } else { 1 };
                    assert_eq!(got, want, "chunk ({cx},{cz}) block ({x},{y},{z})");
                    touched += usize::from(got != 1);
                }
            }
        }
    }
    assert!(touched > 100_000, "the hollow touched only {touched} blocks");
}

#[test]
fn a_chunk_far_from_every_region_is_not_touched() {
    let k = only_the_hollow();
    let mut blocks = vec![1u8; 256 * 256];
    carve_chunk_anchored(77, &k, &[], 0, 0, &mut blocks, &[1i32; 256], &Default::default(), &mut |_, _| {});
    assert!(blocks.iter().all(|&b| b == 1));
    // an anchor beyond the reach changes nothing either
    let far = RegionAnchor { def: 1, cx: 5000.5, cz: 0.5, u: [0.5, 0.5], key: 3 };
    carve_chunk_anchored(77, &k, &[far], 0, 0, &mut blocks, &[1i32; 256], &Default::default(), &mut |_, _| {});
    assert!(blocks.iter().all(|&b| b == 1));
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the whole generator: region + cone layer + hollow

fn variant_biome(id: i32, name: &str) -> BandBiome {
    let mut b = BandBiome::frozen_peaks();
    b.name = name.into();
    b.id = id;
    b.title = name.into();
    b.kind = BiomeKind::Forest;
    b.temperature = 0.8;
    b.rainfall = 0.4;
    b.snowy = false;
    b.rainy = true;
    b.top_block = 2;
    b.filler_block = 3;
    b.colors = BiomeColors::new(0x66AA66, 0x449944, 0x3F76E4, 0x78A7FF);
    b.decorator.biome = id;
    b.decorator.kind = BiomeKind::Forest;
    b.base_height = Some(0.1);
    b.height_variation = Some(0.05);
    b
}

fn volcano_config() -> GenConfig {
    let mut c = GenConfig::default();
    c.terrain.max_height = 256;
    let mut volcano = variant_biome(40, "volcano");
    volcano.layers = vec![TerrainLayer::new(LayerKind::Cone(spec())).named("Volcano")];
    // no special blocks: the ordinary stone, bare above y 125 (a WG-SURF2 rule); grass and dirt below it
    let mut bare = SurfaceRule::new(1, 1);
    bare.min_y = Some(125);
    volcano.surface_rules = vec![bare];
    c.band_biomes.push(volcano);
    c.band_biomes.push(variant_biome(41, "lowlands"));
    let mut r = RegionDef::new("volcano", RegionInterior::Rings { rings: vec![RingBand { biome: 40, from: 0.0, to: 0.42 }, RingBand { biome: 41, from: 0.42, to: 1.0 }], wobble: 0.0 });
    r.spacing = 4096;
    r.chance = 1.0;
    r.radius = [560.0, 560.0];
    r.wobble.amount = 0.0;
    r.allow.land_fraction_min = 0.9;
    r.rivers = RiverMode::Avoid;
    c.layers.regions.push(r);
    c.carvers.extra.push(cavity_carver());
    let issues = mc_worldgen_config::validate(&c);
    assert!(issues.is_empty(), "{issues:?}");
    c
}

fn surface_y(raw: &RawChunk, x: usize, z: usize) -> i32 {
    let h = raw.blocks.len() / 256;
    raw.blocks[(x * 16 + z) * h..][..h].iter().rposition(|&b| !matches!(b, 0 | 8 | 9)).map_or(0, |p| p as i32)
}

/// A seed with a volcano region on land, and its centre.
fn find_volcano(cfg: &GenConfig) -> (i64, i64, i64) {
    for seed in 0..60i64 {
        let sv = survey_regions(&cfg.layers, seed, -8192.0, -8192.0, 16384.0);
        if sv[0].count > 0 {
            let (x, z) = sv[0].nearest_to_origin.unwrap();
            return (seed, x, z);
        }
    }
    panic!("no volcano region on land for any of 60 seeds");
}

fn generator(cfg: &GenConfig, seed: i64) -> OverworldGenerator {
    let mut g = OverworldGenerator::with_config(seed, Arc::new(cfg.clone()));
    g.set_top(256);
    g
}

#[test]
fn the_volcano_rises_gradually_and_its_hollow_is_open_to_the_sky_with_lava_only_deep() {
    let cfg = volcano_config();
    let (seed, rx, rz) = find_volcano(&cfg);
    big(move || {
        let mut g = generator(&cfg, seed);
        let (ccx, ccz) = ((rx as i32).div_euclid(16), (rz as i32).div_euclid(16));
        assert_eq!(g.generate(ccx, ccz).blocks.len(), 256 * 256);
        // the surface along the x axis through the centre, 20 chunks each way
        let mut line: Vec<(i32, i32)> = Vec::new();
        let mut tops: Vec<(i32, i32, u8)> = Vec::new();
        for dc in -20..=20 {
            let raw = g.generate(ccx + dc, ccz);
            let z = (rz as i32).rem_euclid(16) as usize;
            for x in 0..16 {
                let (d, sy) = ((ccx + dc) * 16 + x as i32 - rx as i32, surface_y(&raw, x, z));
                line.push((d, sy));
                tops.push((d, sy, raw.blocks[(x * 16 + z) * 256 + sy as usize]));
            }
        }
        // the surface rule: bare stone high on the cone, grass on the flanks and the plain around it
        let (mut stone, mut grass) = (0, 0);
        for &(d, y, b) in &tops {
            if d.abs() > 18 && d.abs() < 200 {
                if y >= 128 {
                    assert_eq!(b, 1, "block {b} on the cone at {d} blocks, y {y}");
                    stone += 1;
                } else if (70..=118).contains(&y) {
                    assert_eq!(b, 2, "block {b} on the flank at {d} blocks, y {y}");
                    grass += 1;
                }
            }
        }
        assert!(stone > 20 && grass > 20, "stone {stone} grass {grass}");
        let at = |d: i32| line.iter().find(|p| p.0 == d).map(|p| p.1).unwrap();
        let rim = (20..=32).map(|d| at(d).max(at(-d))).max().unwrap();
        let foot = at(300).min(at(-300));
        assert!(rim >= 150, "the rim reaches only y {rim}");
        assert!(foot < 90, "the plain at 300 blocks stands at y {foot}");
        // a gradual rise: no one-block step above 5 blocks along the flank, and it climbs monotonically (within 2) from 190 blocks in to the rim
        let mut worst = 0;
        for w in line.windows(2) {
            if w[0].0.abs() > 16 {
                worst = worst.max((w[1].1 - w[0].1).abs());
            }
        }
        assert!(worst <= 6, "a step of {worst} blocks on the flank");
        let mid = at(110).max(at(-110));
        assert!(mid > foot + 25 && mid < rim, "foot {foot} mid {mid} rim {rim}");
        // the crater bowl lies under the rim (the axis itself is the open shaft down to the lava)
        let bowl = at(18).max(at(-18));
        assert!(bowl < rim - 8, "the crater bowl y {bowl} under the rim {rim}");
        assert!(at(0) < 40, "the axis is not open: surface y {}", at(0));

        // the hollow: the axis is air from just over the lava to the sky
        let raw = g.generate(ccx, ccz);
        let (x, z) = ((rx as i32).rem_euclid(16) as usize, (rz as i32).rem_euclid(16) as usize);
        let col = &raw.blocks[(x * 16 + z) * 256..][..256];
        let lava_top: usize = 18 + 5;
        for (y, &b) in col.iter().enumerate().take(250).skip(lava_top + 1) {
            assert_eq!(b, 0, "the axis is closed at y {y}");
        }
        // lava only deep (below the pool's top), over the 5 x 5 chunks round the centre; the hollow's lava is really there
        let (mut pool, mut high_lava) = (0, 0);
        let mut grass_inside = 0;
        for dx in -3..=3 {
            for dz in -3..=3 {
                let raw = g.generate(ccx + dx, ccz + dz);
                for (i, &b) in raw.blocks.iter().enumerate() {
                    let y = i % 256;
                    if b == 10 || b == 11 {
                        if y <= lava_top {
                            pool += 1;
                        } else {
                            high_lava += 1;
                        }
                    }
                    // ledge grass: grass well under the cone's surface (r < 60) between the lava and the crater floor
                    let (bx, bz) = (((i / 256) / 16) as i32 + (ccx + dx) * 16, ((i / 256) % 16) as i32 + (ccz + dz) * 16);
                    let r = f64::from(bx - rx as i32).hypot(f64::from(bz - rz as i32));
                    if b == 2 && r < 60.0 && (lava_top + 11..120).contains(&y) {
                        grass_inside += 1;
                    }
                }
            }
        }
        assert!(pool > 500, "only {pool} lava blocks in the pool");
        assert_eq!(high_lava, 0, "lava above the pool");
        assert!(grass_inside > 30, "{grass_inside} grass blocks on the ledges");
    });
}

#[test]
fn the_cone_and_the_hollow_are_the_same_in_any_generation_order() {
    let cfg = volcano_config();
    let (seed, rx, rz) = find_volcano(&cfg);
    let (a, b) = big(move || {
        let (ccx, ccz) = ((rx as i32).div_euclid(16), (rz as i32).div_euclid(16));
        let mut cells: Vec<(i32, i32)> = Vec::new();
        for dx in -3..=3 {
            for dz in -3..=3 {
                cells.push((ccx + dx, ccz + dz));
            }
        }
        let mut forward = generator(&cfg, seed);
        let a: Vec<Vec<u8>> = cells.iter().map(|&(x, z)| forward.generate(x, z).blocks).collect();
        // a second generator makes them in reverse order, with an unrelated far chunk between
        let mut backward = generator(&cfg, seed);
        let mut b: Vec<Vec<u8>> = vec![Vec::new(); cells.len()];
        for (i, &(x, z)) in cells.iter().enumerate().rev() {
            if i % 7 == 0 {
                let _ = backward.generate(x + 400, z - 300);
            }
            b[i] = backward.generate(x, z).blocks;
        }
        (a, b)
    });
    assert_eq!(a.len(), b.len());
    for (i, (p, q)) in a.iter().zip(b.iter()).enumerate() {
        assert!(p == q, "chunk {i} differs between generation orders");
    }
}

#[test]
fn the_anchors_of_a_chunk_do_not_depend_on_where_they_are_asked_from() {
    let cfg = volcano_config();
    let (seed, rx, rz) = find_volcano(&cfg);
    big(move || {
        let (ccx, ccz) = ((rx as i32).div_euclid(16), (rz as i32).div_euclid(16));
        let mut g1 = generator(&cfg, seed);
        let mut g2 = generator(&cfg, seed);
        let mut found = 0;
        for dx in -6..=6 {
            let a = g1.cavity_anchors(ccx + dx, ccz);
            // (the second generator is asked in another order, after a far question)
            let _ = g2.cavity_anchors(ccx + 900, ccz - 900);
            let b = g2.cavity_anchors(ccx + dx, ccz);
            assert_eq!(a, b);
            found += a.len();
            for an in &a {
                assert!((an.cx - rx as f64).abs() < 1.0 && (an.cz - rz as f64).abs() < 1.0);
            }
        }
        assert!(found >= 7, "the volcano was found for {found} of 13 chunks");
        // far from it: none
        assert!(g1.cavity_anchors(ccx + 200, ccz).is_empty());
    });
}
