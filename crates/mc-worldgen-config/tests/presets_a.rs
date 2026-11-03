//! WG-PRESETS-A: the config side of the place presets (Chalk Coasts, Grand Range, Volcanoes, Frontier, Beta Lands, Wonders) and of the plateau layer.

use mc_worldgen_config::*;
use std::collections::BTreeSet;

#[test]
fn every_place_preset_validates_round_trips_and_hashes_apart() {
    let mut hashes = BTreeSet::new();
    for id in PLACE_PRESET_IDS {
        let p = preset(id).unwrap_or_else(|| panic!("preset {id}"));
        assert!(PRESETS.iter().any(|i| i.id == id), "{id} is listed");
        assert_eq!(p.name, id);
        assert!(p.validate().is_empty(), "{id}: {:?}", p.validate());
        assert_eq!(WorldgenConfig::load(&p.canonical_json()).unwrap(), p, "{id}");
        assert_eq!(WorldgenConfig::load(&p.pretty_json()).unwrap().content_hash(), p.content_hash(), "{id}");
        assert!(hashes.insert(p.content_hash_full()), "{id} hashes like another preset");
        // biome ids and names are unique inside a preset
        let g = &p.gen;
        let ids: BTreeSet<i32> = g.band_biomes.iter().map(|b| b.id).collect();
        let names: BTreeSet<&str> = g.band_biomes.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(ids.len(), g.band_biomes.len(), "{id}");
        assert_eq!(names.len(), g.band_biomes.len(), "{id}");
        assert!(g.band_biomes.len() <= 32);
    }
    assert_eq!(WorldgenConfig::vanilla().content_hash(), "15e51225ee32624c");
}

fn region_names(g: &GenConfig) -> Vec<&str> {
    g.layers.regions.iter().map(|r| r.name.as_str()).collect()
}

#[test]
fn the_places_have_what_the_plan_says() {
    let g = |id: &str| preset(id).unwrap().gen;
    // Chalk Coasts: a shore variant, three sea formations, white stained clay strata
    let c = g("chalk-coasts");
    assert_eq!(c.layers.shore_variants.len(), 1);
    assert!(c.layers.shore_variants[0].only_behind && c.layers.regions.is_empty());
    assert_eq!(c.formations.len(), 3);
    assert!(c.band_biomes[0].strata[0].bands.iter().any(|b| b.block == 159 && b.meta == 8), "flint bands");
    // Grand Range: a ridge region with a valley, snow band, ice and snow rules, 256 / 512
    let (r, t) = (g("grand-range"), g("grand-range-tall"));
    assert_eq!(region_names(&r), ["Grand Range"]);
    assert_eq!((r.terrain.max_height, t.terrain.max_height), (256, 512));
    assert_eq!(r.band_biome_named("calm_valley").map(|b| b.id), Some(43));
    assert!(r.band_biome_named("grand_peaks").unwrap().surface_rules.iter().any(|s| s.top == 79));
    assert!(t.band_biome_named("grand_peaks").unwrap().surface_rules.iter().any(|s| s.top == 79 && s.min_y == Some(330)));
    assert_eq!(r.bands.len(), 1);
    // Volcanoes: ring region, cone + cavity agree, lava
    let (v, vt) = (g("volcanoes"), g("volcanoes-tall"));
    for (cfg, rim) in [(&v, 150.0), (&vt, 320.0)] {
        let e = &cfg.carvers.extra[0];
        let cav = e.cavity.as_ref().unwrap();
        let cone = cfg.band_biome_named("volcano").unwrap().layers.iter().find_map(|l| if let LayerKind::Cone(s) = &l.kind { Some(s.clone()) } else { None }).unwrap();
        assert_eq!(cav.cone, cone, "the hollow and the cone are one volcano");
        assert_eq!(cone.height[1], rim);
        assert!(cav.lava.level > 0 && e.band_biome.is_some());
        assert!(cfg.layers.regions[0].allow.land_fraction_min >= 0.7);
    }
    assert_eq!(vt.terrain.max_height, 512);
    // Frontier: hardened clay, stained clay, plateau, canyon rivers, buttes
    let f = g("frontier");
    assert_eq!(region_names(&f), ["Frontier"]);
    assert!(f.band_biome_named("mesa_highlands").unwrap().layers.iter().any(|l| matches!(l.kind, LayerKind::Plateau(_))));
    assert!(f.band_biome_named("mesa_highlands").unwrap().strata[0].bands.iter().any(|b| b.block == 172));
    assert!(f.layers.biome_rivers.iter().all(|b| b.rivers == RiverMode::Canyon));
    assert!(f.formations.iter().any(|x| x.kind == FormationKind::Butte));
    // Beta Lands: the beta region and the 11 beta biomes
    let b = g("beta-lands");
    assert_eq!(region_names(&b), ["Beta Lands"]);
    assert_eq!(b.band_biomes.len(), 11);
    // Wonders: every region, in order, clear of each other
    for (id, tall) in [("wonders", false), ("wonders-tall", true)] {
        let w = g(id);
        assert_eq!(region_names(&w), ["Grand Range", "Volcano", "Frontier", "Beta Lands"], "{id}");
        assert!(w.layers.regions[1..].iter().all(|r| r.allow.not_within >= 256));
        assert_eq!(w.terrain.max_height, if tall { 512 } else { 256 });
        assert_eq!(w.layers.shore_variants.len(), 1);
        assert_eq!(w.band_biomes.len(), 11 + 1 + 4 + 3 + 4);
        // the volcano's cone reads its own region (the second)
        let cone = w.band_biome_named("volcano").unwrap().layers.iter().find_map(|l| if let LayerKind::Cone(s) = &l.kind { Some(s.region) } else { None }).unwrap();
        assert_eq!(cone, 2);
    }
}

#[test]
fn the_rates_are_the_tuned_ones() {
    // (spacing, chance, land share) before the land and climate tests; `mc-core/tests/wg_presets_a.rs` measures what really appears per 100 km2
    let g = preset("wonders").unwrap().gen;
    let r = |name: &str| g.layers.regions.iter().find(|r| r.name == name).map(|r| (r.spacing, r.chance, r.allow.land_fraction_min)).unwrap();
    assert_eq!(r("Grand Range"), (4096, 0.7, 0.5));
    assert_eq!(r("Volcano"), (4096, 0.9, 0.7));
    assert_eq!(r("Frontier"), (2560, 0.9, 0.45));
    // Beta Lands is the plan's own: one per 84 km2, any ground
    assert_eq!(r("Beta Lands"), (4096, 0.2, 0.0));
    // every footprint fits its cell (the validator checks it; this names the numbers)
    for d in &g.layers.regions {
        assert!(d.max_extent() * 2.0 <= d.spacing as f32, "{}", d.name);
    }
}

#[test]
fn the_plateau_compiles_and_is_checked() {
    let l = TerrainLayer::new(LayerKind::Plateau(PlateauSpec::default())).named("Mesa");
    assert!(compile_terrain(std::slice::from_ref(&l)).is_ok());
    let mut bad = l.clone();
    if let LayerKind::Plateau(p) = &mut bad.kind {
        p.level = [20.0, 30.0];
    }
    let mut c = preset("frontier").unwrap().gen;
    let i = c.band_biomes.iter().position(|b| b.name == "mesa_highlands").unwrap();
    c.band_biomes[i].layers = vec![bad];
    assert!(validate(&c).iter().any(|i| i.path.contains("level")), "{:?}", validate(&c));
    // a plateau document round-trips
    let j = serde_json::to_string(&l).unwrap();
    assert!(j.contains("\"plateau\""));
    assert_eq!(serde_json::from_str::<TerrainLayer>(&j).unwrap(), l);
}

#[test]
fn only_behind_needs_parents_and_is_off_by_default() {
    let mut c = GenConfig::default();
    let mut v = ShoreVariant::new(1, [8.0, 40.0]);
    v.only_behind = true;
    c.layers.shore_variants.push(v);
    assert!(validate(&c).iter().any(|i| i.path.ends_with("only_behind")), "{:?}", validate(&c));
    assert!(!serde_json::to_string(&ShoreVariant::new(1, [8.0, 40.0])).unwrap().contains("only_behind"));
}
