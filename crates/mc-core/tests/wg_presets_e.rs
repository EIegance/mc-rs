//! WG-PRESETS-E: the formation kinds of the hollow lands (yardang, crater, sinkhole). Each is deterministic per seed and independent of the
//! chunk order; the two bodies only fill air and water (a crater's pool only air, and its rim holds it); the sinkhole only empties ground in
//! its own columns, never bedrock, a fluid or a column under water; a config without them makes what it made.

use mc_core::overworld::{OverworldGenerator, RawChunk};
use mc_worldgen_config::{Formation, FormationFluid, FormationKind, FormationMaterial, FormationTop, GenConfig, WorldgenConfig};
use std::sync::Arc;

const SEED: i64 = 20261101;
/// A block no vanilla terrain makes (diamond block): the marker of a body or of a sinkhole's floor.
const MARK: u8 = 57;
const WATER: u8 = 9;
const LAVA: u8 = 11;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

fn cfg(forms: Vec<Formation>) -> GenConfig {
    let c = GenConfig { formations: forms, ..GenConfig::default() };
    let issues = mc_worldgen_config::validate(&c);
    assert!(issues.is_empty(), "{issues:?}");
    c
}

fn marker(kind: FormationKind) -> Formation {
    let mut f = Formation::new(kind);
    f.material = FormationMaterial::Block { block: MARK as i32, meta: 0 };
    f.spacing = 48;
    f.chance = 1.0;
    f
}

fn sinkhole(pool: u8) -> Formation {
    let mut f = Formation::new(FormationKind::Sinkhole);
    f.spacing = 48;
    f.chance = 1.0;
    f.pool = pool;
    f.top = Some(FormationTop { block: MARK as i32, meta: 0, filler_block: None, filler_meta: 0, depth: 2 });
    f
}

fn chunks(seed: i64, c: &GenConfig, list: Vec<(i32, i32)>) -> Vec<RawChunk> {
    let c = c.clone();
    big(move || {
        let mut g = OverworldGenerator::with_config(seed, Arc::new(c));
        list.iter().map(|&(x, z)| g.generate(x, z)).collect()
    })
}

/// The chunks before the carvers.
fn bases(seed: i64, c: &GenConfig, list: Vec<(i32, i32)>) -> Vec<Vec<u8>> {
    let c = c.clone();
    big(move || {
        let mut g = OverworldGenerator::with_config(seed, Arc::new(c));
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

/// Any order of generation, and a fresh generator per chunk, give the same chunks; a second run gives them again.
fn assert_order_free(c: &GenConfig, what: &str) {
    let list = square(-5, 5);
    let forward = chunks(SEED, c, list.clone());
    let mut rev = list.clone();
    rev.reverse();
    let mut backward = chunks(SEED, c, rev);
    backward.reverse();
    assert!(forward.iter().zip(&backward).all(|(a, b)| a.blocks == b.blocks && a.meta == b.meta), "{what}: order matters");
    for i in (0..list.len()).step_by(7) {
        let one = chunks(SEED, c, vec![list[i]]);
        assert!(one[0].blocks == forward[i].blocks, "{what}: chunk {:?} alone differs", list[i]);
    }
    let again = chunks(SEED, c, list);
    assert!(forward.iter().zip(&again).all(|(a, b)| a.blocks == b.blocks), "{what}: not deterministic");
}

#[test]
fn the_new_kinds_are_listed_with_studio_defaults_that_validate() {
    for kind in [FormationKind::Yardang, FormationKind::Crater, FormationKind::Sinkhole] {
        assert!(FormationKind::ALL.contains(&kind));
        cfg(vec![Formation::new(kind)]);
    }
    assert!(FormationKind::Sinkhole.carves() && !FormationKind::Crater.carves() && !FormationKind::Yardang.carves());
    // without formations the config is the vanilla one
    assert_eq!(WorldgenConfig::vanilla().content_hash(), "15e51225ee32624c");
}

#[test]
fn a_yardang_only_fills_air_and_water_and_does_not_depend_on_the_order() {
    let c = cfg(vec![marker(FormationKind::Yardang)]);
    assert_order_free(&c, "yardang");
    let list = square(-5, 5);
    let base = bases(SEED, &GenConfig::default(), list.clone());
    let made = bases(SEED, &c, list);
    let mut total = 0usize;
    for (a, b) in base.iter().zip(&made) {
        for (x, y) in a.iter().zip(b) {
            assert!(x == y || (matches!(x, 0 | 8 | 9) && *y == MARK), "{x} -> {y}");
            total += (*y == MARK) as usize;
        }
    }
    assert!(total > 30, "only {total} yardang blocks");
}

#[test]
fn a_crater_fills_air_and_water_and_its_rim_holds_the_pool() {
    for (fluid, id) in [(FormationFluid::Water, WATER), (FormationFluid::Lava, LAVA)] {
        let mut f = marker(FormationKind::Crater);
        f.pool = 2;
        f.fluid = fluid;
        let c = cfg(vec![f]);
        if id == WATER {
            assert_order_free(&c, "crater");
        }
        let list = square(-5, 5);
        let base = bases(SEED, &GenConfig::default(), list.clone());
        let made = bases(SEED, &c, list);
        let (mut body, mut pool) = (0usize, 0usize);
        for (a, b) in base.iter().zip(&made) {
            let h = a.len() / 256;
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                if x == y {
                    continue;
                }
                if *y == MARK {
                    assert!(matches!(x, 0 | 8 | 9), "{x} -> the body");
                    body += 1;
                    continue;
                }
                // the pool: written into air only, with ground or body under it and beside it (inside the chunk)
                assert!(*x == 0 && *y == id, "{x} -> {y}");
                pool += 1;
                let (col, row) = (i / h, i % h);
                let (cx, cz) = (col / 16, col % 16);
                assert!(b[i - 1] != 0, "air under the pool");
                for (dx, dz) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                    let (nx, nz) = (cx as i32 + dx, cz as i32 + dz);
                    if (0..16).contains(&nx) && (0..16).contains(&nz) {
                        assert!(b[(nx as usize * 16 + nz as usize) * h + row] != 0, "air beside the pool");
                    }
                }
            }
        }
        assert!(body > 30, "only {body} crater blocks");
        assert!(pool > 0, "no pool");
    }
}

#[test]
fn a_sinkhole_only_empties_its_own_ground_and_does_not_depend_on_the_order() {
    let c = cfg(vec![sinkhole(3)]);
    assert_order_free(&c, "sinkhole");
    let list = square(-5, 5);
    let base = bases(SEED, &GenConfig::default(), list.clone());
    let made = bases(SEED, &c, list);
    let sea_row = (GenConfig::default().terrain.sea_level - 1) as usize;
    let (mut air, mut pool, mut floor) = (0usize, 0usize, 0usize);
    for (a, b) in base.iter().zip(&made) {
        let h = a.len() / 256;
        for col in 0..256 {
            let (old, new) = (&a[col * h..][..h], &b[col * h..][..h]);
            if matches!(old[sea_row], 8 | 9) {
                assert!(old == new, "a column under water changed");
                continue;
            }
            for (row, (x, y)) in old.iter().zip(new).enumerate() {
                if x == y {
                    continue;
                }
                assert!(!matches!(x, 7..=11), "{x} was changed");
                assert!(row >= 6, "row {row} was changed");
                match *y {
                    0 => air += 1,
                    WATER => pool += 1,
                    MARK => {
                        assert!(*x != 0, "a floor in the air");
                        floor += 1;
                    }
                    other => panic!("{x} -> {other}"),
                }
            }
        }
    }
    assert!(air > 100, "only {air} cells emptied");
    assert!(pool > 0 && floor > 0, "{pool} pool cells, {floor} floor cells");
}

#[test]
fn a_dry_sinkhole_places_no_fluid_and_another_seed_makes_other_holes() {
    let c = cfg(vec![sinkhole(0)]);
    let list = square(-4, 4);
    let base = bases(SEED, &GenConfig::default(), list.clone());
    let made = bases(SEED, &c, list);
    for (a, b) in base.iter().zip(&made) {
        assert!(a.iter().zip(b).all(|(x, y)| x == y || matches!(*y, 0 | MARK)));
    }
    let sea = c.terrain.sea_level;
    let sites = move |seed: i64| {
        let c = c.clone();
        big(move || OverworldGenerator::with_config(seed, Arc::new(c)).formation_sites(-200, -200, 199, 199, 128))
    };
    assert_eq!(sites(SEED), sites(SEED));
    assert_ne!(sites(SEED), sites(SEED + 1));
    // a site is never under water, and its hole starts at the ground
    assert!(sites(SEED).iter().all(|s| s.ground >= sea && s.top > s.ground));
}

/// Audit 2026-11-17 #8: a sinkhole never stands beside water. With the sea raised to 72 the land is cut by bays and channels; in the base
/// chunks no cell a sinkhole emptied lies beside water or under it (the water would pour in), and sinkholes still form on the high ground.
#[test]
fn a_sinkhole_beside_the_sea_or_a_river_is_refused() {
    let mut c = GenConfig { formations: vec![sinkhole(0)], ..GenConfig::default() };
    c.formations[0].spacing = 32;
    c.terrain.sea_level = 72;
    let issues = mc_worldgen_config::validate(&c);
    assert!(issues.is_empty(), "{issues:?}");
    let mut plain = GenConfig::default();
    plain.terrain.sea_level = 72;
    let list = square(-6, 6);
    let base = bases(SEED, &plain, list.clone());
    let made = bases(SEED, &c, list.clone());
    let h = made[0].len() / 256;
    let at: std::collections::HashMap<(i32, i32), usize> = list.iter().enumerate().map(|(i, &k)| (k, i)).collect();
    let get = |x: i32, y: usize, z: i32| -> Option<u8> { at.get(&(x >> 4, z >> 4)).map(|&i| made[i][(((x & 15) * 16 + (z & 15)) as usize) * h + y]) };
    let (mut emptied, mut wet_chunks) = (0usize, 0usize);
    for (i, &(cx, cz)) in list.iter().enumerate() {
        let (a, b) = (&base[i], &made[i]);
        if (0..256).any(|col| matches!(a[col * h + 71], 8 | 9)) {
            wet_chunks += 1;
        }
        for col in 0..256 {
            let (lx, lz) = ((col / 16) as i32, (col % 16) as i32);
            let (x, z) = (cx * 16 + lx, cz * 16 + lz);
            for y in 1..h - 1 {
                let idx = col * h + y;
                if a[idx] == b[idx] || b[idx] != 0 {
                    continue;
                }
                emptied += 1;
                for (nx, ny, nz) in [(x - 1, y, z), (x + 1, y, z), (x, y, z - 1), (x, y, z + 1), (x, y + 1, z)] {
                    let n = get(nx, ny, nz);
                    assert!(!matches!(n, Some(8 | 9)), "an emptied cell at ({x}, {y}, {z}) lies beside water at ({nx}, {ny}, {nz})");
                }
            }
        }
    }
    assert!(wet_chunks >= 10, "only {wet_chunks} chunks hold sea water: the test needs a coast");
    assert!(emptied > 50, "only {emptied} cells emptied: the sinkholes need high ground");
}

#[test]
fn zz_probe_sinkholes() {
    let mut out = String::new();
    for seed in [SEED, SEED + 1, SEED + 2, 7, 99] {
        for sea in [63, 66, 68, 70, 72] {
            let mut c = GenConfig { formations: vec![sinkhole(0)], ..GenConfig::default() };
            c.formations[0].spacing = 32;
            c.terrain.sea_level = sea;
            let list = square(-6, 6);
            let c2 = c.clone();
            let n = big(move || OverworldGenerator::with_config(seed, Arc::new(c2)).formation_sites(-96, -96, 95, 95, 128).len());
            let made = bases(seed, &c, list.clone());
            let plain = { let mut p = GenConfig::default(); p.terrain.sea_level = sea; bases(seed, &p, list.clone()) };
            let h = made[0].len() / 256;
            let emptied: usize = plain.iter().zip(&made).map(|(a, b)| a.iter().zip(b).filter(|(x, y)| x != y && **y == 0).count()).sum();
            let wet = plain.iter().filter(|a| (0..256).any(|col| matches!(a[col * h + 71], 8 | 9))).count();
            out.push_str(&format!("PROBE seed {seed} sea {sea}: sites {n}, emptied {emptied}, wet chunks {wet}
"));
        }
    }
    panic!("{out}");
}
