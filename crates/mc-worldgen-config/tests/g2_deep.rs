//! WG-G2: the Deep biome, its default rule, and the `mobs` block of a biome in the config document.

use mc_worldgen_config::pack::{read_pack, write_pack, PackMeta};
use mc_worldgen_config::{preset, validate, BandBiome, BandRule, BiomeMobs, GenConfig, MobScale, WorldgenConfig};

const VANILLA_HASH: &str = "15e51225ee32624c";

#[test]
fn vanilla_is_unchanged_and_writes_no_mobs() {
    let v = WorldgenConfig::vanilla();
    assert_eq!(v.content_hash(), VANILLA_HASH);
    assert!(!v.canonical_json().contains("mobs"));
    // the presets that have band biomes have none of the block either
    let t = preset("tall-mountains").unwrap();
    assert!(t.gen.band_biomes.iter().all(|b| b.mobs.is_none()));
    assert!(!t.canonical_json().contains("\"mobs\""));
}

#[test]
fn the_default_rule_is_added_only_when_no_rule_covers_y_below_zero() {
    // an empty list: the Deep and its rule
    let mut g = GenConfig::default();
    assert!(g.ensure_deep_biome());
    assert_eq!(g.bands, vec![BandRule::the_deep()]);
    let deep = g.band_biome_named("the_deep").expect("the biome");
    assert_eq!(deep.id, 40);
    assert_eq!(deep.mobs, Some(BiomeMobs::the_deep()));
    assert!(validate(&g).is_empty(), "{:?}", validate(&g));
    // asking again adds nothing
    let before = g.clone();
    assert!(!g.ensure_deep_biome());
    assert_eq!(g, before);

    // a rule that only reaches high up does not count: the Deep is added, with a free id
    let mut g = GenConfig { band_biomes: vec![BandBiome::frozen_peaks()], bands: vec![BandRule::frozen_peaks()], ..GenConfig::default() };
    assert!(g.ensure_deep_biome());
    assert_eq!(g.bands.len(), 2);
    assert_eq!(g.band_biome_named("the_deep").unwrap().id, 40, "40 is free here (frozen peaks is 41)");
    assert!(validate(&g).is_empty(), "{:?}", validate(&g));

    // a rule under y 0 (Deep Caverns, the Tall Mountains preset) keeps the config as it is
    let mut g = preset("tall-mountains").unwrap().gen;
    let before = g.clone();
    assert!(!g.ensure_deep_biome());
    assert_eq!(g, before);
    let rule = BandRule { biome: "deep_caverns".into(), below: Some(-60), above: None, where_surface_above: None, parents: Vec::new() };
    let mut g = GenConfig { band_biomes: vec![BandBiome::deep_caverns()], bands: vec![rule], ..GenConfig::default() };
    assert!(!g.ensure_deep_biome(), "a rule under -60 reaches below 0");
    assert_eq!(g.bands.len(), 1);

    // the deep band off: nothing to name
    let mut g = GenConfig::default();
    g.deep.enabled = false;
    assert!(!g.ensure_deep_biome() && g.bands.is_empty() && g.band_biomes.is_empty());

    // a biome already called the_deep (the user's own) is kept, only the rule is added
    let mut g = GenConfig::default();
    let mut mine = BandBiome::the_deep(77);
    mine.mobs = None;
    g.band_biomes = vec![mine.clone()];
    assert!(g.ensure_deep_biome());
    assert_eq!(g.band_biomes, vec![mine]);
    assert_eq!(g.bands, vec![BandRule::the_deep()]);
}

#[test]
fn the_deep_has_the_defaults_of_the_spec() {
    let d = BandBiome::the_deep(40);
    let m = d.mobs.unwrap();
    assert_eq!((m.health, m.damage, m.speed, m.follow_range, m.knockback_resistance, m.spawn_weight), (1.5, 1.3, 1.1, 1.5, 0.0, 1.0));
    assert_eq!(m.elite_chance, 0.1);
    assert_eq!(m.elite, MobScale { health: 2.5, damage: 1.8, speed: 1.2, follow_range: 1.5, knockback_resistance: 0.0 });
    assert!(d.spawns.creatures.is_empty() && d.spawns.ambient.is_empty() && d.spawns.water.is_empty(), "no passive mobs");
    let names: Vec<&str> = d.spawns.monsters.iter().map(|e| e.name.as_str()).collect();
    for want in ["Zombie", "Skeleton", "Spider", "CaveSpider", "Creeper", "Enderman", "Silverfish"] {
        assert!(names.contains(&want), "{want}");
    }
    // the dangerous ones weigh more than the silverfish
    let w = |n: &str| d.spawns.monsters.iter().find(|e| e.name == n).unwrap().weight;
    assert!(w("Zombie") > w("Silverfish") && w("Enderman") > w("Silverfish"));
    // darker than the example caverns, no decoration
    let c = BandBiome::deep_caverns();
    assert!(d.colors.sky < c.colors.sky, "darker sky");
    assert_eq!(d.decorator.tree_attempts + d.decorator.flower_attempts + d.decorator.grass_attempts + d.decorator.mushroom_attempts, 0.0);
    assert!(d.colors.fog.is_some());
}

#[test]
fn the_mobs_block_round_trips_validates_and_changes_the_hash() {
    let mut c = WorldgenConfig::vanilla();
    c.name = "g2".into();
    assert!(c.gen.ensure_deep_biome());
    let text = c.canonical_json();
    assert!(text.contains("\"mobs\"") && text.contains("\"elite_chance\"") && text.contains("\"elite\""));
    let back = WorldgenConfig::load(&text).unwrap();
    assert_eq!(back.gen.band_biomes[0].mobs, c.gen.band_biomes[0].mobs);
    assert_eq!(back.content_hash(), c.content_hash());
    assert_ne!(c.content_hash(), VANILLA_HASH);
    // a partial block reads with the defaults for the rest
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    v["band_biomes"][0]["mobs"] = serde_json::json!({"health": 2});
    let partial = WorldgenConfig::load(&v.to_string()).unwrap();
    let m = partial.gen.band_biomes[0].mobs.unwrap();
    assert_eq!((m.health, m.damage, m.spawn_weight, m.elite_chance), (2.0, 1.0, 1.0, 0.0));
    // numbers outside their ranges are refused, with the path
    for (edit, path) in [
        (Box::new(|m: &mut BiomeMobs| m.health = 0.0) as Box<dyn Fn(&mut BiomeMobs)>, "mobs.health"),
        (Box::new(|m| m.damage = -1.0), "mobs.damage"),
        (Box::new(|m| m.speed = 9.0), "mobs.speed"),
        (Box::new(|m| m.follow_range = 0.0), "mobs.follow_range"),
        (Box::new(|m| m.knockback_resistance = 1.5), "mobs.knockback_resistance"),
        (Box::new(|m| m.spawn_weight = 99.0), "mobs.spawn_weight"),
        (Box::new(|m| m.elite_chance = 2.0), "mobs.elite_chance"),
        (Box::new(|m| m.elite.health = f64::NAN), "mobs.elite.health"),
    ] {
        let mut g = c.gen.clone();
        edit(g.band_biomes[0].mobs.as_mut().unwrap());
        let issues = validate(&g);
        assert!(issues.iter().any(|i| i.path.ends_with(path)), "{path}: {issues:?}");
    }
}

#[test]
fn a_pack_carries_the_mobs_block_and_the_rule() {
    let mut c = WorldgenConfig::vanilla();
    c.name = "g2".into();
    c.gen.ensure_deep_biome();
    c.gen.band_biomes[0].mobs.as_mut().unwrap().spawn_weight = 1.5;
    let bytes = write_pack(&c, &PackMeta { name: "G2".into(), ..PackMeta::default() }, "test", None).unwrap();
    let pack = read_pack(&bytes).unwrap();
    assert_eq!(pack.config.gen.band_biomes[0].mobs, c.gen.band_biomes[0].mobs);
    assert_eq!(pack.config.gen.bands, c.gen.bands);
    assert_eq!(pack.config.content_hash(), c.content_hash());
}

#[test]
fn silverfish_may_spawn_in_a_band() {
    assert!(mc_worldgen_config::SPAWNABLE.contains(&"Silverfish"));
}
