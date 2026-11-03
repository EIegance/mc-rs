//! WG-PRESETS-B: the config side of our own biomes, Fjordland, the three cave presets and Wonders+.

use mc_worldgen_config::*;
use std::collections::BTreeSet;

const NEW: [&str; 7] = ["more-biomes", "fjordland", "lush-grottos", "lava-tubes", "echoing-chasms", "wonders-plus", "wonders-plus-tall"];

fn g(id: &str) -> GenConfig {
    preset(id).unwrap_or_else(|| panic!("preset {id}")).gen
}

#[test]
fn every_new_preset_validates_round_trips_and_hashes_apart() {
    let mut hashes = BTreeSet::new();
    for id in PLACE_PRESET_IDS {
        hashes.insert(preset(id).unwrap().content_hash_full());
    }
    assert_eq!(hashes.len(), PLACE_PRESET_IDS.len(), "every place preset hashes differently");
    for id in NEW {
        let p = preset(id).unwrap_or_else(|| panic!("preset {id}"));
        assert!(PRESETS.iter().any(|i| i.id == id) && PLACE_PRESET_IDS.contains(&id), "{id} is listed");
        assert_eq!(p.name, id);
        assert!(p.validate().is_empty(), "{id}: {:?}", p.validate());
        assert_eq!(WorldgenConfig::load(&p.canonical_json()).unwrap(), p, "{id}");
        assert_eq!(WorldgenConfig::load(&p.pretty_json()).unwrap().content_hash(), p.content_hash(), "{id}");
        assert_ne!(p.content_hash(), WorldgenConfig::vanilla().content_hash(), "{id} is not vanilla");
        let c = &p.gen;
        let ids: BTreeSet<i32> = c.band_biomes.iter().map(|b| b.id).collect();
        let names: BTreeSet<&str> = c.band_biomes.iter().map(|b| b.name.as_str()).collect();
        assert_eq!((ids.len(), names.len()), (c.band_biomes.len(), c.band_biomes.len()), "{id}");
        assert!(c.band_biomes.len() <= 32, "{id}");
    }
    // the older presets are still what they were (Wonders is frozen: the bigger one is a new preset)
    assert_eq!(WorldgenConfig::vanilla().content_hash(), "15e51225ee32624c");
    assert_eq!(g("wonders").band_biomes.len(), 23);
}

#[test]
fn the_eight_biomes_are_placed_the_way_the_plan_says() {
    let c = g("more-biomes");
    let names: Vec<&str> = c.band_biomes.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["wildflower_meadow", "birch_highlands", "bayou", "karst_spires", "old_growth_taiga", "tidal_shoals", "glacier_coast", "salt_flats"]);
    let id = |n: &str| c.band_biome_named(n).unwrap().id;
    let variant = |n: &str| c.layers.rare_variants.iter().find(|v| v.biome == id(n)).unwrap_or_else(|| panic!("{n}")).parents.clone();
    // six rare variants (plains / forest / swamp / plains + forest / taiga / desert), two shore variants
    assert!(c.layers.sub_biomes.is_empty());
    assert_eq!(c.layers.rare_variants.len(), 6);
    assert_eq!(variant("wildflower_meadow"), [1]);
    assert_eq!(variant("birch_highlands"), [4]);
    assert_eq!(variant("bayou"), [6]);
    assert_eq!(variant("karst_spires"), [1, 4]);
    assert_eq!(variant("old_growth_taiga"), [5]);
    assert_eq!(variant("salt_flats"), [2]);
    assert_eq!(c.layers.shore_variants.len(), 2);
    for v in &c.layers.shore_variants {
        assert!(v.only_behind && v.replaced() == [16] && !v.parents.is_empty());
    }
    let tidal = c.layers.shore_variants.iter().find(|v| v.biome == id("tidal_shoals")).unwrap();
    let glacier = c.layers.shore_variants.iter().find(|v| v.biome == id("glacier_coast")).unwrap();
    // warm coasts (desert, jungle) and snowy ones (ice plains, ice mountains, taiga) never overlap, and neither takes a temperate chalk coast
    assert!(tidal.parents.iter().all(|p| !glacier.parents.contains(p) && ![1, 4, 18, 3].contains(p)));
    // the formations: needles and mossy blocks (karst), boulders (two forests), icebergs; the sinkholes are a shaft carver of the karst biome
    let kinds = |k: FormationKind| c.formations.iter().filter(|f| f.kind == k).count();
    assert_eq!((kinds(FormationKind::Spire), kinds(FormationKind::Boulder), kinds(FormationKind::Pillar)), (1, 3, 1));
    assert!(c.formations.iter().all(|f| !f.filter.is_default()), "every formation is limited to its biome");
    let hole = c.carvers.extra.iter().find(|e| e.kind == ExtraKind::Shafts).unwrap();
    assert_eq!(hole.biomes, [id("karst_spires")]);
    assert_eq!(hole.fill, Fill::Water);
    // the old-growth taiga keeps the taiga's temperature (it snows where it snows in a taiga); the mix is 40 / 40 / 20
    let og = c.band_biome_named("old_growth_taiga").unwrap();
    assert!(og.snowy && og.temperature <= 0.15);
    let d = og.decoration.as_ref().unwrap();
    let mega = d.custom_trees.iter().find(|t| t.name == "mega_spruce").unwrap().weight;
    let weights: u32 = d.trees.iter().map(|t| t.weight).sum::<u32>() + mega;
    assert_eq!((mega, weights), (4, 10));
    // the salt flats are flat, the highlands are not
    assert_eq!(c.band_biome_named("salt_flats").unwrap().height_variation, Some(0.0));
    assert!(c.band_biome_named("birch_highlands").unwrap().base_height.unwrap() > 0.3);
}

#[test]
fn fjordland_is_a_cold_coastal_region_with_inlets() {
    let c = g("fjordland");
    assert_eq!(c.layers.regions.len(), 1);
    let r = &c.layers.regions[0];
    assert_eq!((r.name.as_str(), r.allow.climate, r.rivers), ("Fjordland", Climate::Cold, RiverMode::Avoid));
    assert!(r.allow.land_fraction_min >= 0.5 && r.max_extent() * 2.0 <= r.spacing as f32);
    let b = c.band_biome_named("fjordland").unwrap();
    let inlets = b.layers.iter().find(|l| l.name == "Inlets").unwrap();
    assert!(matches!(inlets.kind, LayerKind::Noise { amplitude, .. } if amplitude < 0.0), "the inlets cut down");
    assert!(inlets.masks.iter().any(|m| matches!(m, LayerMask::OceanDistance { .. })), "and only near the sea");
    assert!(b.snowy && b.surface_rules.iter().any(|s| s.top == 1 && s.min_slope.is_some()));
}

#[test]
fn the_cave_presets_apply_validate_on_both_pages_and_differ() {
    let base = CarverConfig::default();
    let deep_base = DeepConfig::default().carvers;
    let mut seen = Vec::new();
    for id in ["lush-grottos", "lava-tubes", "echoing-chasms"] {
        let p = CAVE_PRESETS.iter().find(|p| p.id == id).unwrap();
        assert!(!p.deep_only);
        for (deep, b) in [(false, &base), (true, &deep_base)] {
            let k = apply_cave_preset(b, id, deep).unwrap();
            assert!(!k.extra.is_empty() && k != *b, "{id}");
            assert_eq!(matching_cave_preset(&k, deep), Some(id));
            assert_eq!(apply_cave_preset(&k, id, deep).unwrap(), k, "applying twice changes nothing");
            let mut cfg = GenConfig::default();
            if deep {
                cfg.deep.carvers = k.clone();
            } else {
                cfg.carvers = k.clone();
            }
            assert!(validate(&cfg).is_empty(), "{id} (deep {deep}): {:?}", validate(&cfg));
            if !deep {
                seen.push(k);
            }
        }
    }
    assert!(seen.iter().enumerate().all(|(i, a)| seen.iter().skip(i + 1).all(|b| a != b)));
    // and vanilla is still the default
    assert_eq!(apply_cave_preset(&base, "vanilla", false).unwrap(), base);
    let kinds = |id: &str| apply_cave_preset(&base, id, false).unwrap().extra.iter().map(|e| e.kind).collect::<Vec<_>>();
    assert_eq!(kinds("lush-grottos"), [ExtraKind::Cheese, ExtraKind::FluidZone]);
    assert_eq!(kinds("lava-tubes"), [ExtraKind::Tubes, ExtraKind::FluidZone]);
    assert_eq!(kinds("echoing-chasms"), [ExtraKind::Rifts, ExtraKind::Rifts]);
    assert!(!apply_cave_preset(&base, "echoing-chasms", false).unwrap().ravines.enabled);
    assert!(apply_cave_preset(&base, "lava-tubes", false).unwrap().extra[1].fill == Fill::Lava);
    // the world presets are the cave presets on vanilla terrain
    for id in ["lush-grottos", "lava-tubes", "echoing-chasms"] {
        let w = g(id);
        assert_eq!(w.carvers, apply_cave_preset(&base, id, false).unwrap());
        assert!(w.band_biomes.is_empty());
    }
}

#[test]
fn wonders_plus_is_wonders_with_the_new_things_added() {
    let w = g("wonders");
    for (id, tall) in [("wonders-plus", false), ("wonders-plus-tall", true)] {
        let p = g(id);
        // Wonders' biomes keep their ids, the new ones follow, and it is exactly the biome budget
        assert_eq!(&p.band_biomes[..w.band_biomes.len()].iter().map(|b| (b.id, b.name.clone())).collect::<Vec<_>>(), &w.band_biomes.iter().map(|b| (b.id, b.name.clone())).collect::<Vec<_>>(), "{id}");
        assert_eq!(p.band_biomes.len(), 32, "{id}");
        assert_eq!(p.band_biomes[w.band_biomes.len()].id, 63);
        let names: Vec<&str> = p.layers.regions.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["Grand Range", "Volcano", "Frontier", "Beta Lands", "Fjordland"], "{id}");
        assert_eq!(p.terrain.max_height, if tall { 512 } else { 256 });
        // the volcano hollow is still there, and the lava tubes come after it
        let kinds: Vec<ExtraKind> = p.carvers.extra.iter().map(|e| e.kind).collect();
        assert_eq!(kinds[0], ExtraKind::Cavity, "{id}");
        assert!(kinds.contains(&ExtraKind::Tubes) && kinds.contains(&ExtraKind::Shafts), "{id}");
        // the chalk coast and the two new coasts
        assert_eq!(p.layers.shore_variants.len(), 3, "{id}");
        assert_eq!(p.layers.shore_variants[0], w.layers.shore_variants[0], "the chalk coast is the one Wonders has");
        // the volcano's cone still reads its own region (the second)
        let cone = p.band_biome_named("volcano").unwrap().layers.iter().find_map(|l| if let LayerKind::Cone(s) = &l.kind { Some(s.region) } else { None }).unwrap();
        assert_eq!(cone, 2, "{id}");
    }
}
