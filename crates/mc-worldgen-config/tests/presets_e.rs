//! WG-PRESETS-E: the six hollow lands, one preset each (`presets/hollows.rs`): every one is listed, validates with no issue, round-trips and
//! holds exactly one biome with its own placement row; the formation kinds and the carver option they use validate and stay out of the hash
//! at their defaults.

use mc_worldgen_config::*;
use std::collections::BTreeSet;

/// (preset, biome name, title)
const HOLLOWS: [(&str, &str, &str); 6] = [
    ("cenote-jungle", "cenote_jungle", "Cenote Jungle"),
    ("hollow-hills", "hollow_hills", "Hollow Hills"),
    ("geyser-basin", "geyser_basin", "Geyser Basin"),
    ("windcut-steppe", "windcut_steppe", "Windcut Steppe"),
    ("crevasse-glacier", "crevasse_glacier", "Crevasse Glacier"),
    ("sunken-groves", "sunken_groves", "Sunken Groves"),
];

#[test]
fn every_hollow_land_preset_is_listed_validates_and_round_trips() {
    let mut hashes = BTreeSet::new();
    for (id, name, title) in HOLLOWS {
        let p = preset(id).unwrap_or_else(|| panic!("preset {id}"));
        let info = PRESETS.iter().find(|i| i.id == id).unwrap_or_else(|| panic!("{id} is listed"));
        assert_eq!(info.title, title, "{id}");
        assert!(PLACE_PRESET_IDS.contains(&id), "{id}");
        assert_eq!(p.name, id);
        assert!(p.validate().is_empty(), "{id}: {:?}", p.validate());
        assert!(validate(&p.gen).is_empty(), "{id}: {:?}", validate(&p.gen));
        assert_eq!(WorldgenConfig::load(&p.canonical_json()).unwrap(), p, "{id}");
        assert_eq!(WorldgenConfig::load(&p.pretty_json()).unwrap().content_hash(), p.content_hash(), "{id}");
        assert_ne!(p.content_hash(), WorldgenConfig::vanilla().content_hash(), "{id} is not vanilla");
        assert!(hashes.insert(p.content_hash_full()), "{id} hashes like another hollow land");
        // one biome (the first custom id), named as the table says, with the vanilla world height, placed as a rare variant
        let c = &p.gen;
        assert_eq!(c.band_biomes.len(), 1, "{id}");
        let b = &c.band_biomes[0];
        assert_eq!((b.id, b.name.as_str(), b.title.as_str()), (40, name, title), "{id}");
        assert_eq!(b.decorator.biome, 40, "{id}");
        assert_eq!(c.terrain.max_height, 128, "{id}");
        assert_eq!(c.layers.rare_variants.iter().filter(|v| v.biome == 40).count(), 1, "{id}");
        // every formation and every extra carver of the preset belongs to the biome; the vanilla carvers are as they were
        assert!(!c.formations.is_empty(), "{id}");
        assert!(c.formations.iter().all(|f| f.filter.biomes == [40]), "{id}");
        assert!(!c.carvers.extra.is_empty(), "{id}");
        assert!(c.carvers.extra.iter().all(|e| e.enabled && e.biomes == [40]), "{id}");
        let vanilla = GenConfig::default().carvers;
        assert!(c.carvers.caves == vanilla.caves && c.carvers.ravines == vanilla.ravines, "{id}");
    }
    assert_eq!(WorldgenConfig::vanilla().content_hash(), "15e51225ee32624c");
}

#[test]
fn each_land_has_its_surface_feature_and_the_caves_that_go_with_it() {
    let gen = |id: &str| preset(id).unwrap().gen;
    let kinds = |c: &GenConfig| c.formations.iter().map(|f| f.kind).collect::<Vec<_>>();
    let carver = |c: &GenConfig, k: ExtraKind| c.carvers.extra.iter().find(|e| e.kind == k).cloned();
    // cenotes: the water of the holes and of the tunnels under them stands at one row
    let c = gen("cenote-jungle");
    let cenote = c.formations.iter().find(|f| f.name == "Cenotes").unwrap();
    assert!(cenote.kind == FormationKind::Sinkhole && cenote.height_from == HeightFrom::Absolute);
    assert_eq!(cenote.height[0], cenote.height[1]);
    let tunnels = carver(&c, ExtraKind::Tubes).unwrap();
    assert!(tunnels.fill == Fill::Water);
    assert_eq!(tunnels.fill_level, cenote.height[0] as i32 + cenote.pool as i32);
    // hollow hills: chambers that reach above the ground
    let c = gen("hollow-hills");
    let sea = c.terrain.sea_level;
    assert!(carver(&c, ExtraKind::Cheese).unwrap().max_y > sea + 20);
    // geyser basin: water pools and lava vents on top, lava tubes and vents that cut the crust under them
    let c = gen("geyser-basin");
    assert_eq!(kinds(&c), [FormationKind::Crater, FormationKind::Crater]);
    assert!(c.formations.iter().any(|f| f.pool > 0 && f.fluid == FormationFluid::Water) && c.formations.iter().any(|f| f.fluid == FormationFluid::Lava));
    assert!(carver(&c, ExtraKind::Tubes).unwrap().fill == Fill::Lava);
    assert!(carver(&c, ExtraKind::Shafts).unwrap().carves.contains(&159));
    // windcut steppe: yardangs
    let c = gen("windcut-steppe");
    assert!(kinds(&c).iter().all(|k| *k == FormationKind::Yardang));
    // crevasse glacier: rifts that cut snow and ice, so they open at the surface
    let c = gen("crevasse-glacier");
    let b = &c.band_biomes[0];
    assert!(b.snowy && b.top_block == 80);
    let rift = carver(&c, ExtraKind::Rifts).unwrap();
    assert!(rift.carves.contains(&80) && rift.carves.contains(&79) && rift.max_y > sea + 20);
    // sunken groves: the trees grow on the floors of the hollows only
    let c = gen("sunken-groves");
    let hollows = c.formations.iter().find(|f| f.name == "Grove hollows").unwrap();
    let d = c.band_biomes[0].decoration.as_ref().unwrap();
    let grove = d.features.iter().find(|r| r.feature == FeatureKind::Tree && r.count > 5.0).unwrap();
    assert!(grove.max_y.unwrap() as f32 > hollows.height[1] && c.band_biomes[0].decorator.tree_attempts < 0.0);
    assert!(c.formations.iter().any(|f| f.kind == FormationKind::Sinkhole && f.pool > 0));
}

fn issues(edit: &dyn Fn(&mut GenConfig)) -> Vec<String> {
    let mut g = GenConfig::default();
    edit(&mut g);
    validate(&g).iter().map(|i| format!("{i:?}")).collect()
}

#[test]
fn the_new_formation_keys_validate_and_stay_out_of_the_file_at_their_defaults() {
    // defaults: no `pool`, no `fluid` in the file (so the documents with formations hash as before)
    let doc = |f: Formation| WorldgenConfig::new("t", BaseKind::VanillaDefault, GenConfig { formations: vec![f], ..GenConfig::default() });
    let plain = doc(Formation::new(FormationKind::Pillar)).canonical_json();
    assert!(!plain.contains("\"pool\"") && !plain.contains("\"fluid\""), "{plain}");
    let mut f = Formation::new(FormationKind::Crater);
    f.pool = 3;
    f.fluid = FormationFluid::Lava;
    let wet = doc(f);
    let text = wet.canonical_json();
    assert!(text.contains("\"pool\":3") && text.contains("\"fluid\":\"lava\"") && text.contains("\"kind\":\"crater\""), "{text}");
    assert_eq!(WorldgenConfig::load(&text).unwrap(), wet);
    // unknown keys are refused
    assert!(WorldgenConfig::load(&text.replace("\"pool\":3", "\"pool\":3,\"puddle\":1")).is_err());
    // a pool belongs to a crater or a sinkhole, and has a limit
    let bad = issues(&|g| {
        let mut p = Formation::new(FormationKind::Pillar);
        p.pool = 2;
        g.formations = vec![p];
    });
    assert!(bad.iter().any(|i| i.contains("formations[0].pool")), "{bad:?}");
    let deep = issues(&|g| {
        let mut s = Formation::new(FormationKind::Sinkhole);
        s.pool = MAX_FORMATION_POOL + 1;
        g.formations = vec![s];
    });
    assert!(deep.iter().any(|i| i.contains("formations[0].pool")), "{deep:?}");
    // a yardang's length is checked like an arch's span
    let long = issues(&|g| {
        let mut y = Formation::new(FormationKind::Yardang);
        y.span = [10.0, 200.0];
        g.formations = vec![y];
    });
    assert!(long.iter().any(|i| i.contains("formations[0].span")), "{long:?}");
    // the reach covers the shapes
    let y = Formation::new(FormationKind::Yardang);
    assert!(y.reach() as f32 >= y.span[1] * 0.5);
    let s = Formation::new(FormationKind::Sinkhole);
    assert!(s.reach() as f32 >= s.radius[1] * (1.0 + 1.5 * s.taper_or_default()));
    assert!(s.blocks().is_empty(), "a sinkhole places no body");
}

#[test]
fn the_carves_list_validates_and_stays_out_of_the_file_while_empty() {
    let with = |carves: Vec<i32>| {
        let mut g = GenConfig::default();
        let mut e = ExtraCarver::new(ExtraKind::Rifts, false);
        e.carves = carves;
        g.carvers.extra.push(e);
        g
    };
    let doc = |g: GenConfig| WorldgenConfig::new("t", BaseKind::VanillaDefault, g);
    assert!(!doc(with(Vec::new())).canonical_json().contains("carves"));
    let cut = doc(with(vec![80, 79]));
    assert!(validate(&cut.gen).is_empty(), "{:?}", validate(&cut.gen));
    assert!(cut.canonical_json().contains("\"carves\":[80,79]"));
    assert_eq!(WorldgenConfig::load(&cut.canonical_json()).unwrap(), cut);
    assert_ne!(cut.content_hash(), doc(with(Vec::new())).content_hash());
    for bad in [vec![7], vec![9], vec![11], vec![0], vec![199], (1..=9).collect::<Vec<i32>>()] {
        let found: Vec<String> = validate(&with(bad.clone())).iter().map(|i| format!("{i:?}")).collect();
        assert!(found.iter().any(|i| i.contains("carvers.extra[0].carves")), "{bad:?}: {found:?}");
    }
}
