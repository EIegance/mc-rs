//! Mesa Frontier (PRESETS-2 4.4): a rare region of mesa highlands (hardened clay tops, terraces and walls banded with stained clay), buttes and hoodoos on
//! scrub flats, dry grass valleys with villages, and small pine hills, cut by canyon rivers; like the American frontier.

use super::kit::{biome, blend, deco, layer, rule, trees, Ids};
use crate::custom_trees::{CustomTree, TreeBase};
use crate::decoration::{FeatureKind, TreeKind};
use crate::decoration::BiomeStructures;
use crate::formations::{Formation, FormationFilter, FormationKind, FormationMaterial, FormationTop};
use crate::layers::{LayerKind, NoiseShape};
use crate::plateau::{PlateauSpec, PlateauStep};
use crate::regions::{BiomeRivers, EdgeBiome, RegionAllow, RegionDef, RegionInterior, RiverMode, WeightedBiome};
use crate::shaping::{NoiseTerm, RuleNoise, SurfaceRule};
use crate::surface2::{Strata, StrataBand};
use crate::types::{BiomeKind, Climate, GenConfig};

/// The mesa bands, shuffled per world: hardened clay and stained clay (orange, yellow, white, red, brown, light grey), 1 to 4 blocks thick.
pub fn strata() -> Strata {
    let mut s = Strata::new(vec![
        StrataBand::new(172, 0, 2),
        StrataBand::new(159, 1, 3),
        StrataBand::new(159, 4, 1),
        StrataBand::new(159, 0, 2),
        StrataBand::new(159, 14, 2),
        StrataBand::new(159, 12, 1),
        StrataBand::new(159, 8, 1),
        StrataBand::new(159, 1, 4),
    ]);
    s.min_y = Some(60);
    s.tilt = 0.5;
    s.wobble = Some(NoiseTerm::new(160.0, 2.0, 2));
    s.shuffle = true;
    s
}

pub fn add(g: &mut GenConfig, ids: &mut Ids, not_within: u32) {
    let (highlands, buttes, valley, hills) = (ids.take(), ids.take(), ids.take(), ids.take());
    let tan = |b: &mut crate::types::BandBiome| {
        b.snowy = false;
        b.temperature = 1.0;
        b.rainfall = 0.2;
        b.colors.grass = 0xBFB755;
        b.colors.foliage = 0xAEA42A;
    };

    // the highlands: a plateau with a hardened clay top, grass patches on the flat, banded faces
    let mut m = biome(highlands, "mesa_highlands", "Mesa Highlands", BiomeKind::Desert, 1.0, 0.2, 172, 172, 0xBFB755, 0xAEA42A);
    m.base_height = Some(0.1);
    m.height_variation = Some(0.05);
    blend(&mut m, 24);
    m.layers = vec![layer(LayerKind::Plateau(PlateauSpec { level: [38.0, 58.0], steps: vec![PlateauStep { height: 6.0, width: 10.0 }, PlateauStep { height: 5.0, width: 8.0 }, PlateauStep { height: 8.0, width: 14.0 }], cliff_sharpness: 0.85, scale: 640.0, erosion: Some(NoiseTerm::new(320.0, 18.0, 2)) }), "Mesa")];
    let mut patch = SurfaceRule::new(2, 3);
    patch.max_slope = Some(0.3);
    patch.noise = Some(RuleNoise { scale: 48.0, octaves: 2, threshold: 0.3, above: true });
    m.surface_rules = vec![patch];
    m.strata = vec![strata()];
    m.decorator.tree_attempts = -999.0;
    m.decorator.dead_bush_attempts = 1.0;
    m.decorator.grass_attempts = 1.0;
    {
        let mut shrub = CustomTree::new("mesa_shrub", TreeBase::JungleBush);
        shrub.weight = 0;
        shrub.log = Some(crate::custom_trees::BlockState { id: 17, meta: 0 });
        shrub.leaves = Some(crate::custom_trees::BlockState { id: 18, meta: 0 });
        let d = deco(&mut m);
        d.custom_trees = vec![shrub];
        d.trees = trees(&[(TreeKind::Oak, 1)]);
        let mut r = rule(FeatureKind::Tree, 0.6);
        r.tree = Some("mesa_shrub".into());
        r.on = vec![2];
        d.features = vec![r];
    }

    // the buttes: scrub flat with towers
    let mut bu = biome(buttes, "mesa_buttes", "Mesa Buttes", BiomeKind::Desert, 1.0, 0.2, 12, 12, 0xBFB755, 0xAEA42A);
    bu.base_height = Some(0.15);
    bu.height_variation = Some(0.05);
    blend(&mut bu, 24);
    bu.strata = vec![strata()];
    bu.decorator.tree_attempts = -999.0;
    bu.decorator.dead_bush_attempts = 4.0;
    bu.decorator.cactus_attempts = 2.0;
    bu.decorator.grass_attempts = 1.0;
    let mut sand = SurfaceRule::new(12, 12);
    sand.noise = Some(RuleNoise { scale: 64.0, octaves: 2, threshold: -0.1, above: true });
    sand.max_slope = Some(0.6);
    bu.surface_rules = vec![sand];

    // the valleys: dry grassland with scattered shrubs and oaks, villages
    let mut va = biome(valley, "frontier_valley", "Frontier Valley", BiomeKind::StoneBeach, 1.0, 0.2, 2, 3, 0xBFB755, 0xAEA42A);
    va.base_height = Some(0.1);
    va.height_variation = Some(0.1);
    blend(&mut va, 32);
    tan(&mut va);
    va.rainy = true;
    va.decorator.grass_attempts = 20.0;
    va.decorator.dead_bush_attempts = 2.0;
    va.decorator.tree_attempts = -999.0;
    va.decorator.sand_patch_attempts = 1.0;
    va.decorator.gravel_patch_attempts = 1.0;
    va.structures = BiomeStructures { villages: true, ..BiomeStructures::default() };
    {
        let mut shrub = CustomTree::new("scrub_oak", TreeBase::JungleBush);
        shrub.weight = 0;
        shrub.log = Some(crate::custom_trees::BlockState { id: 17, meta: 0 });
        shrub.leaves = Some(crate::custom_trees::BlockState { id: 18, meta: 0 });
        let d = deco(&mut va);
        d.trees = trees(&[(TreeKind::Oak, 1)]);
        d.custom_trees = vec![shrub];
        let mut scrub = rule(FeatureKind::Tree, 1.5);
        scrub.tree = Some("scrub_oak".into());
        d.features = vec![scrub, rule(FeatureKind::Tree, 0.3)];
    }

    // the hills: small pine mountains, bare rock on the steep ground
    let mut hi = biome(hills, "frontier_hills", "Frontier Hills", BiomeKind::ExtremeHills, 0.8, 0.3, 2, 3, 0xA9B85A, 0x93A62C);
    hi.base_height = Some(0.6);
    hi.height_variation = Some(0.45);
    blend(&mut hi, 32);
    hi.layers = vec![layer(LayerKind::Noise { shape: NoiseShape::Ridged, scale: 160.0, octaves: 3, amplitude: 14.0, warp: 0.0 }, "Ridges")];
    let mut steep = SurfaceRule::new(1, 1);
    steep.min_slope = Some(1.2);
    hi.surface_rules = vec![steep];
    hi.decorator.tree_attempts = 3.0;
    hi.decorator.grass_attempts = 4.0;
    {
        let d = deco(&mut hi);
        d.trees = trees(&[(TreeKind::Spruce, 3), (TreeKind::Pine, 1)]);
        let mut pines = rule(FeatureKind::Tree, 2.0);
        pines.min_y = Some(100);
        d.features = vec![pines];
    }
    g.band_biomes.extend([m, bu, va, hi]);

    // canyon rivers through the mesas
    g.layers.biome_rivers.push(BiomeRivers { biome: highlands, rivers: RiverMode::Canyon, width: None, depth: None });
    g.layers.biome_rivers.push(BiomeRivers { biome: buttes, rivers: RiverMode::Canyon, width: None, depth: None });

    // the buttes and hoodoos stand on the scrub flats, banded like the mesas; boulders lie on the hills
    let mut butte = Formation::new(FormationKind::Butte);
    butte.name = "Buttes".into();
    butte.spacing = 112;
    butte.chance = 0.6;
    butte.radius = [8.0, 20.0];
    butte.height = [26.0, 46.0];
    butte.material = FormationMaterial::Strata(strata());
    butte.top = Some(FormationTop { block: 2, meta: 0, filler_block: Some(3), filler_meta: 0, depth: 2 });
    butte.filter = FormationFilter { biomes: vec![buttes], ..FormationFilter::default() };
    let mut hoodoo = Formation::new(FormationKind::Hoodoo);
    hoodoo.name = "Hoodoos".into();
    hoodoo.spacing = 40;
    hoodoo.chance = 0.4;
    hoodoo.radius = [1.0, 3.0];
    hoodoo.height = [8.0, 18.0];
    hoodoo.material = FormationMaterial::Strata(strata());
    hoodoo.filter = FormationFilter { biomes: vec![buttes], ..FormationFilter::default() };
    let mut boulder = Formation::new(FormationKind::Boulder);
    boulder.name = "Boulders".into();
    boulder.spacing = 26;
    boulder.chance = 0.55;
    boulder.radius = [2.0, 4.0];
    boulder.filter = FormationFilter { biomes: vec![hills], ..FormationFilter::default() };
    g.formations.extend([butte, hoodoo, boulder]);

    // the region: a patchwork of the four, ringed by valley, temperate climates on land only
    let mut r = RegionDef::new(
        "Frontier",
        RegionInterior::Voronoi {
            cells: 9,
            biomes: vec![
                WeightedBiome { biome: highlands, weight: 4.0 },
                WeightedBiome { biome: buttes, weight: 2.0 },
                WeightedBiome { biome: valley, weight: 3.0 },
                WeightedBiome { biome: hills, weight: 2.0 },
            ],
        },
    );
    r.spacing = 2560;
    r.chance = 0.9;
    r.radius = [700.0, 1100.0];
    r.wobble.amount = 0.15;
    r.edge = 96;
    r.allow = RegionAllow { land_fraction_min: 0.45, climate: Climate::Temperate, not_within };
    r.edge_biome = Some(EdgeBiome { biome: valley, width: 128.0 });
    g.layers.regions.push(r);
    g.terrain.max_height = g.terrain.max_height.max(256);
}
