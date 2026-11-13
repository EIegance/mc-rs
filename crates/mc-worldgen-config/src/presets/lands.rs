//! New Lands (WG-PRESETS-C, `docs/extensions/worldgen/PRESETS-3.md`): three biomes of our own that are cool to find and built from 1.6.4
//! blocks only.
//!
//! | biome | where | feel |
//! |---|---|---|
//! | Sandstone Canyons | 1 in 4 desert cells | a sandstone tableland banded in orange and yellow, cut by deep slot canyons with a river at the bottom |
//! | Atoll | 1 in 7 ocean cells (an island in the open sea) | a ring of sand and shrubs round a shallow turquoise lagoon, a reef drop-off outside |
//! | Highland Lochs | 1 in 5 taiga / extreme hills cells | a cold rolling moor full of lochs with shingle shores, lone spruces and mossy boulders |

use super::kit::{biome, blend, deco, layer, pts, rule, trees, Ids};
use crate::decoration::{FeatureKind, TreeKind};
use crate::formations::{Formation, FormationFilter, FormationKind, FormationMaterial};
use crate::layers::{CurveSource, LayerKind, LayerMask, NoiseShape};
use crate::regions::{BiomeRivers, RiverMode};
use crate::shaping::{Cliffs, NoiseTerm, RuleNoise, SurfaceRule, Terraces};
use crate::surface2::{Strata, StrataBand};
use crate::types::{BiomeKind, GenConfig, RareVariant, SpawnEntry};

/// Adds the three biomes; returns `[canyons, atoll, lochs]`.
pub fn add_all(g: &mut GenConfig, ids: &mut Ids) -> [i32; 3] {
    [canyons(g, ids), atoll(g, ids), lochs(g, ids)]
}

fn variant(g: &mut GenConfig, id: i32, odds: f64, parents: Vec<i32>) {
    g.layers.rare_variants.push(RareVariant { biome: id, odds, parents, neighbours: Vec::new(), min_size: 0, shore: None });
}

/// Sandstone Canyons: a banded sandstone tableland, stepped where it is flat, gullied where it is not, and cut by slot canyons round the rivers.
fn canyons(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let sea = g.terrain.sea_level;
    let mut b = biome(id, "sandstone_canyons", "Sandstone Canyons", BiomeKind::Desert, 2.0, 0.0, 12, 24, 0xBFB755, 0xAEA42A);
    b.rainy = false;
    b.base_height = Some(0.7);
    b.height_variation = Some(0.04);
    blend(&mut b, 40);
    let mut gullies = layer(LayerKind::Noise { shape: NoiseShape::Ridged, scale: 110.0, octaves: 3, amplitude: -13.0, warp: 30.0 }, "Erosion gullies");
    gullies.salt = Some(91);
    let mut ledges = layer(LayerKind::Terraces(Terraces { step: 5.0, smoothness: 0.75 }), "Ledges");
    ledges.masks = vec![LayerMask::Slope { min: 0.0, max: 0.6, fade: 0.2 }];
    b.layers = vec![layer(LayerKind::Cliffs(Cliffs { scale: 200.0, height: 14.0, threshold: 0.45, sharpness: 0.85 }), "Scarps"), gullies, ledges];
    // the bands: sandstone with thin orange and yellow seams, leaning a little
    let mut strata = Strata::new(vec![
        StrataBand::new(24, 0, 5),
        StrataBand::new(159, 1, 1),
        StrataBand::new(24, 0, 4),
        StrataBand::new(159, 4, 1),
        StrataBand::new(24, 0, 6),
        StrataBand::new(159, 1, 2),
        StrataBand::new(24, 0, 3),
        StrataBand::new(159, 12, 1),
    ]);
    strata.min_y = Some(sea - 20);
    strata.tilt = 2.0;
    strata.wobble = Some(NoiseTerm::new(80.0, 2.5, 2));
    b.strata = vec![strata];
    // the faces: bare sandstone where steep, bare stone deep in the gorges, a gravel bed under the river
    let mut face = SurfaceRule::new(24, 24);
    face.min_slope = Some(0.5);
    let mut gorge = SurfaceRule::new(1, 1);
    gorge.min_slope = Some(2.4);
    let mut bed = SurfaceRule::new(13, 13);
    bed.min_depth = Some(1);
    b.surface_rules = vec![gorge, face, bed];
    b.decorator.tree_attempts = -999.0;
    b.decorator.dead_bush_attempts = 3.0;
    b.decorator.cactus_attempts = 1.0;
    b.spawns.creatures = Vec::new();
    g.band_biomes.push(b);
    // the rivers drop into slot canyons
    g.layers.biome_rivers.push(BiomeRivers { biome: id, rivers: RiverMode::Canyon, width: Some(22.0), depth: Some(-7.0) });
    variant(g, id, 4.0, vec![2]);
    id
}

/// Atoll: a ring island in the open sea with a lagoon inside.
fn atoll(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let mut b = biome(id, "atoll", "Atoll", BiomeKind::Beach, 1.2, 0.5, 12, 12, 0x8DB360, 0x71A74D);
    b.colors.water = 0x43D6D6;
    b.base_height = Some(-0.3);
    b.height_variation = Some(0.02);
    blend(&mut b, 40);
    // the ring: a thin sand rim 2 to 3 blocks over the sea 15 to 50 blocks in from the edge of the cell (the cell's own ground is about 7 below
    // the sea), the lagoon floor 6 to 8 below the sea inside, islets only in the lagoon
    let mut ring = layer(
        LayerKind::Curve {
            input: CurveSource::Interior { cap: 160.0 },
            points: pts(&[(0.0, -6.0), (10.0, -1.0), (18.0, 6.0), (28.0, 9.0), (38.0, 8.0), (48.0, 2.0), (60.0, -4.0), (90.0, -7.0), (160.0, -8.0)]),
            smooth: true,
        },
        "Reef ring",
    );
    ring.salt = Some(92);
    let mut bars = layer(LayerKind::Noise { shape: NoiseShape::Billow, scale: 36.0, octaves: 2, amplitude: 3.0, warp: 12.0 }, "Sandbars and islets");
    bars.masks = vec![LayerMask::Interior { start: 50.0, full: 70.0 }];
    bars.salt = Some(93);
    b.layers = vec![ring, bars];
    // the floors: clay patches in the lagoon, gravel down the drop-off, sand elsewhere
    let mut clay = SurfaceRule::new(82, 82);
    clay.min_depth = Some(2);
    clay.noise = Some(RuleNoise { scale: 18.0, octaves: 2, threshold: 0.3, above: true });
    let mut drop = SurfaceRule::new(13, 13);
    drop.min_depth = Some(12);
    b.surface_rules = vec![clay, drop];
    b.decorator.tree_attempts = -999.0;
    b.decorator.sugarcane_attempts = 5.0;
    b.decorator.grass_attempts = 0.0;
    b.spawns.creatures = vec![SpawnEntry::new("Chicken", 6, 2, 4)];
    {
        let d = deco(&mut b);
        d.trees = trees(&[(TreeKind::JungleBush, 3), (TreeKind::Jungle, 1)]);
        let mut shrubs = rule(FeatureKind::Tree, 1.5);
        shrubs.on = vec![12];
        shrubs.min_y = Some(g.terrain.sea_level);
        d.features = vec![shrubs];
    }
    g.band_biomes.push(b);
    // no river strip through the lagoon
    g.layers.biome_rivers.push(BiomeRivers { biome: id, rivers: RiverMode::Avoid, width: None, depth: None });
    variant(g, id, 7.0, vec![0]);
    id
}

/// Highland Lochs: a cold rolling moor of warped hummocks and basins that fill with water, shingle shores, lone spruces, boulders.
fn lochs(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let sea = g.terrain.sea_level;
    let mut b = biome(id, "highland_lochs", "Highland Lochs", BiomeKind::Taiga, 0.25, 0.8, 2, 3, 0x7FAE6B, 0x5E9E4A);
    b.colors.water = 0x2F5F8F;
    b.base_height = Some(0.34);
    b.height_variation = Some(0.12);
    blend(&mut b, 32);
    let mut hummocks = layer(LayerKind::Noise { shape: NoiseShape::Billow, scale: 110.0, octaves: 3, amplitude: 7.0, warp: 26.0 }, "Hummocks");
    hummocks.salt = Some(94);
    let mut basins = layer(
        LayerKind::Curve { input: CurveSource::Noise { scale: 260.0, octaves: 2, warp: 60.0 }, points: pts(&[(-1.0, -28.0), (-0.5, -22.0), (-0.25, -8.0), (-0.1, 0.5), (0.0, 1.0), (1.0, 2.0)]), smooth: true },
        "Loch basins",
    );
    basins.salt = Some(95);
    b.layers = vec![hummocks, basins];
    // shingle round the water, bare dirt patches, rock where steep
    let mut rock = SurfaceRule::new(1, 1);
    rock.min_slope = Some(1.2);
    let mut shingle = SurfaceRule::new(13, 13);
    shingle.min_y = Some(sea - 3);
    shingle.max_y = Some(sea + 1);
    let mut patch = SurfaceRule::new(3, 3);
    patch.noise = Some(RuleNoise { scale: 22.0, octaves: 2, threshold: 0.5, above: true });
    b.surface_rules = vec![rock, shingle, patch];
    b.decorator.tree_attempts = -999.0;
    b.decorator.grass_attempts = 10.0;
    b.decorator.flower_attempts = 1.0;
    b.decorator.place_lakes = true;
    b.spawns.creatures = vec![SpawnEntry::new("Sheep", 14, 4, 4), SpawnEntry::new("Wolf", 5, 4, 4)];
    {
        let d = deco(&mut b);
        d.trees = trees(&[(TreeKind::Spruce, 3), (TreeKind::Pine, 1)]);
        let mut lone = rule(FeatureKind::Tree, 0.7);
        lone.slope_max = Some(3);
        d.features = vec![lone, rule(FeatureKind::Fern, 3.0), rule(FeatureKind::WaterLake, 0.4)];
    }
    g.band_biomes.push(b);
    let mut f = Formation::new(FormationKind::Boulder);
    f.name = "Loch boulders".into();
    f.spacing = 18;
    f.chance = 0.45;
    f.radius = [1.5, 3.0];
    f.material = FormationMaterial::Block { block: 48, meta: 0 };
    f.filter = FormationFilter { biomes: vec![id], ..FormationFilter::default() };
    g.formations.push(f);
    variant(g, id, 5.0, vec![5, 3]);
    id
}
