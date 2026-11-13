//! Our own biomes (PRESETS-2 section 5, WG-PRESETS-B): eight vanilla-feeling biomes made with the tools of the place presets. Six of them are rare
//! variants of a vanilla biome (decided on the 256-block `BiomeInit` grid) and two are shore variants (a warm and a cold coast). `add_all` adds all eight; the Fjordland region lives in `fjord.rs`.
//!
//! | biome | where | feel |
//! |---|---|---|
//! | Wildflower Meadow | 1 in 6 plains cells (256 blocks) | flat, flowers everywhere, lone big oaks |
//! | Birch Highlands | 1 in 6 forest cells | hilly birch forest with ferns and mossy boulders |
//! | Bayou | 1 in 4 swamp cells | channels and islands round the water line, swamp oaks, reeds |
//! | Karst Spires | 1 in 8 plains / forest cells | rolling grass, limestone needles, sinkholes with a pond |
//! | Old-Growth Taiga | 1 in 3 taiga cells | mega spruce, fallen logs, mossy boulders, dirt patches |
//! | Tidal Shoals | some warm coasts | sandbars and shallows instead of a beach |
//! | Glacier Coast | some snowy coasts | ice cliffs banded with snow, icebergs offshore |
//! | Salt Flats | 1 in 4 desert cells | a dead flat white crust with clay cracks and a terraced rim |

use super::kit::{biome, blend, deco, layer, pts, rule, trees, Ids};
use crate::caves::{ExtraCarver, ExtraKind, Fill};
use crate::custom_trees::{CustomTree, TreeBase};
use crate::decoration::{FeatureKind, TreeKind};
use crate::formations::{Formation, FormationFilter, FormationKind, FormationMaterial, FormationTop, HeightFrom};
use crate::layers::{CurveSource, LayerKind, LayerMask, NoiseShape};
use crate::regions::{ShoreSegment, ShoreVariant};
use crate::shaping::{NoiseTerm, RuleNoise, SurfaceRule};
use crate::surface2::{DistRange, DistanceCond, DistanceTarget, Strata, StrataBand, UnderWater};
use crate::types::{BandBiome, BiomeKind, GenConfig, RareVariant, SpawnEntry};

/// Adds the eight biomes (ids from `ids`) and the rules that place them. Returns the ids in the order of the table above.
pub fn add_all(g: &mut GenConfig, ids: &mut Ids) -> [i32; 8] {
    [meadow(g, ids), birch_highlands(g, ids), bayou(g, ids), karst(g, ids), old_growth(g, ids), tidal_shoals(g, ids), glacier_coast(g, ids), salt_flats(g, ids)]
}

fn with(b: &mut BandBiome, creatures: &[(&str, i32, i32, i32)]) {
    for &(name, weight, min, max) in creatures {
        b.spawns.creatures.push(SpawnEntry::new(name, weight, min, max));
    }
}

fn mossy_boulders(name: &str, spacing: u32, chance: f32, radius: [f32; 2], biome: i32) -> Formation {
    let mut f = Formation::new(FormationKind::Boulder);
    f.name = name.into();
    f.spacing = spacing;
    f.chance = chance;
    f.radius = radius;
    f.material = FormationMaterial::Block { block: 48, meta: 0 };
    f.filter = FormationFilter { biomes: vec![biome], ..FormationFilter::default() };
    f
}

/// Wildflower Meadow: a flat, bright plains patch covered in flowers.
fn meadow(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let mut b = biome(id, "wildflower_meadow", "Wildflower Meadow", BiomeKind::StoneBeach, 0.8, 0.4, 2, 3, 0x86C85B, 0x6FB033);
    b.base_height = Some(0.15);
    b.height_variation = Some(0.05);
    blend(&mut b, 24);
    b.decorator.grass_attempts = 24.0;
    b.decorator.flower_attempts = 14.0;
    b.decorator.tree_attempts = -999.0;
    with(&mut b, &[("EntityHorse", 5, 2, 6)]);
    {
        let d = deco(&mut b);
        d.trees = trees(&[(TreeKind::BigOak, 1)]);
        d.features = vec![rule(FeatureKind::Rose, 5.0), rule(FeatureKind::Flower, 4.0), rule(FeatureKind::Tree, 0.1)];
    }
    g.band_biomes.push(b);
    g.layers.rare_variants.push(RareVariant { biome: id, odds: 6.0, parents: vec![1], neighbours: Vec::new(), min_size: 0, shore: None });
    id
}

/// Birch Highlands: a hilly forest of tall birches with ferns and mossy boulders.
fn birch_highlands(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let mut b = biome(id, "birch_highlands", "Birch Highlands", BiomeKind::Forest, 0.6, 0.6, 2, 3, 0x88BB67, 0x6EA24C);
    b.base_height = Some(0.45);
    b.height_variation = Some(0.35);
    blend(&mut b, 32);
    b.layers = vec![layer(LayerKind::Noise { shape: NoiseShape::Billow, scale: 128.0, octaves: 2, amplitude: 10.0, warp: 0.0 }, "Rolling highlands")];
    b.decorator.tree_attempts = 7.0;
    b.decorator.grass_attempts = 4.0;
    b.decorator.flower_attempts = 2.0;
    with(&mut b, &[("Wolf", 5, 4, 4)]);
    {
        let mut tall = CustomTree::new("tall_birch", TreeBase::Birch);
        tall.weight = 7;
        tall.height = Some([8, 12]);
        let d = deco(&mut b);
        d.trees = trees(&[(TreeKind::Birch, 3)]);
        d.custom_trees = vec![tall];
        d.features = vec![rule(FeatureKind::Fern, 5.0)];
    }
    g.band_biomes.push(b);
    g.formations.push(mossy_boulders("Highland boulders", 16, 0.5, [1.5, 3.0], id));
    g.layers.rare_variants.push(RareVariant { biome: id, odds: 6.0, parents: vec![4], neighbours: Vec::new(), min_size: 0, shore: None });
    id
}

/// Bayou: water-line terrain of channels and islands, swamp oaks hung with vines, reeds and clay.
fn bayou(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let mut b = biome(id, "bayou", "Bayou", BiomeKind::Swamp, 0.8, 0.9, 2, 3, 0x6A7039, 0x5C7A3A);
    b.colors.water = 0x617B64;
    // (a negative base height is squeezed up towards the sea by the terrain blend, so the channels come from a curve on a noise instead)
    b.base_height = Some(-0.08);
    b.height_variation = Some(0.04);
    blend(&mut b, 24);
    b.layers = vec![layer(
        LayerKind::Curve { input: CurveSource::Noise { scale: 56.0, octaves: 2, warp: 0.0 }, points: pts(&[(-1.0, -8.0), (-0.4, -6.0), (0.0, -3.0), (0.35, 0.5), (1.0, 3.0)]), smooth: true },
        "Channels and islands",
    )];
    b.decorator.tree_attempts = 3.0;
    b.decorator.lily_pad_attempts = 6.0;
    b.decorator.sugarcane_attempts = 20.0;
    b.decorator.clay_patch_attempts = 4.0;
    b.decorator.mushroom_attempts = 4.0;
    b.decorator.grass_attempts = 6.0;
    b.decorator.flower_attempts = 1.0;
    b.spawns.monsters.push(SpawnEntry::new("Witch", 1, 1, 1));
    deco(&mut b).trees = trees(&[(TreeKind::Swamp, 1)]);
    g.band_biomes.push(b);
    g.layers.rare_variants.push(RareVariant { biome: id, odds: 4.0, parents: vec![6], neighbours: Vec::new(), min_size: 0, shore: None });
    id
}

/// Karst Spires: rolling grass with limestone needles and sinkholes that hold a pond.
fn karst(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let mut b = biome(id, "karst_spires", "Karst Spires", BiomeKind::StoneBeach, 0.7, 0.5, 2, 3, 0x8FBF5C, 0x70A834);
    b.base_height = Some(0.12);
    b.height_variation = Some(0.12);
    blend(&mut b, 24);
    b.layers = vec![layer(LayerKind::Noise { shape: NoiseShape::Billow, scale: 96.0, octaves: 2, amplitude: 3.0, warp: 0.0 }, "Rolling grass")];
    b.decorator.grass_attempts = 10.0;
    b.decorator.flower_attempts = 2.0;
    b.decorator.tree_attempts = -999.0;
    b.decorator.place_lakes = true;
    {
        let d = deco(&mut b);
        d.trees = trees(&[(TreeKind::Oak, 3), (TreeKind::Birch, 1)]);
        d.features = vec![rule(FeatureKind::Tree, 0.7), rule(FeatureKind::WaterLake, 0.25)];
    }
    g.band_biomes.push(b);
    // the needles: grey limestone, 14 to 30 blocks above the ground, with mossy boulders at their feet
    let mut spires = Formation::new(FormationKind::Spire);
    spires.name = "Limestone spires".into();
    spires.spacing = 40;
    spires.chance = 0.6;
    spires.radius = [2.0, 4.0];
    spires.height = [14.0, 30.0];
    spires.filter = FormationFilter { biomes: vec![id], ..FormationFilter::default() };
    g.formations.extend([spires, mossy_boulders("Mossy blocks", 22, 0.5, [1.0, 2.5], id)]);
    // the sinkholes: a shaft from y 38 up through the surface, a pond in its bottom
    let mut hole = ExtraCarver::new(ExtraKind::Shafts, false);
    hole.frequency = 0.25;
    hole.size = 3.5;
    hole.min_y = 38;
    hole.max_y = 90;
    hole.fill = Fill::Water;
    hole.fill_level = 50;
    hole.biomes = vec![id];
    g.carvers.extra.push(hole);
    g.layers.rare_variants.push(RareVariant { biome: id, odds: 8.0, parents: vec![1, 4], neighbours: Vec::new(), min_size: 0, shore: None });
    id
}

/// Old-Growth Taiga: mega spruces and spruces over ferns, fallen logs, mossy boulders and bare dirt patches.
fn old_growth(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    // (the numbers of the taiga: it snows here exactly where it snows in a taiga)
    let mut b = biome(id, "old_growth_taiga", "Old-Growth Taiga", BiomeKind::Taiga, 0.05, 0.8, 2, 3, 0x86B783, 0x68A464);
    b.snowy = true;
    b.base_height = Some(0.15);
    b.height_variation = Some(0.3);
    blend(&mut b, 24);
    b.decorator.tree_attempts = 6.0;
    b.decorator.grass_attempts = 2.0;
    b.decorator.mushroom_attempts = 2.0;
    with(&mut b, &[("Wolf", 8, 4, 4)]);
    let mut patch = SurfaceRule::new(3, 3);
    patch.noise = Some(RuleNoise { scale: 20.0, octaves: 2, threshold: 0.4, above: true });
    b.surface_rules = vec![patch];
    {
        let mut mega = CustomTree::new("mega_spruce", TreeBase::MegaSpruce);
        mega.weight = 4;
        let mut log = CustomTree::new("fallen_log", TreeBase::FallenLog);
        log.weight = 0;
        let d = deco(&mut b);
        d.trees = trees(&[(TreeKind::Spruce, 4), (TreeKind::Pine, 2)]);
        d.custom_trees = vec![mega, log];
        let mut logs = rule(FeatureKind::Tree, 0.8);
        logs.tree = Some("fallen_log".into());
        d.features = vec![rule(FeatureKind::Fern, 8.0), logs];
    }
    g.band_biomes.push(b);
    g.formations.push(mossy_boulders("Mossy boulders", 16, 0.6, [1.5, 3.5], id));
    g.layers.rare_variants.push(RareVariant { biome: id, odds: 3.0, parents: vec![5], neighbours: Vec::new(), min_size: 0, shore: None });
    id
}

/// Tidal Shoals: on some warm coasts the beach is a shelf of sandbars and shallow water.
fn tidal_shoals(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let mut b = biome(id, "tidal_shoals", "Tidal Shoals", BiomeKind::Beach, 0.9, 0.3, 12, 12, 0xA9BB57, 0x93A62C);
    b.base_height = Some(0.0);
    b.height_variation = Some(0.02);
    blend(&mut b, 24);
    let mut shelf = layer(LayerKind::Curve { input: CurveSource::OceanDistance { cap: 48.0 }, points: pts(&[(0.0, -4.0), (8.0, -2.0), (22.0, -0.5), (48.0, 0.0)]), smooth: true }, "Shelf");
    shelf.salt = Some(61);
    let mut bars = layer(LayerKind::Noise { shape: NoiseShape::Billow, scale: 40.0, octaves: 2, amplitude: 4.0, warp: 0.0 }, "Sandbars");
    bars.masks = vec![LayerMask::OceanDistance { min: 0.0, max: 26.0, fade: 8.0 }];
    b.layers = vec![shelf, bars];
    // the floor: clay in some patches, gravel in others, sand elsewhere
    let mut clay = SurfaceRule::new(12, 12);
    clay.under_water = Some(UnderWater { block: 82, meta: 0 });
    clay.noise = Some(RuleNoise { scale: 28.0, octaves: 2, threshold: 0.45, above: true });
    let mut gravel = SurfaceRule::new(12, 12);
    gravel.under_water = Some(UnderWater { block: 13, meta: 0 });
    gravel.noise = Some(RuleNoise { scale: 28.0, octaves: 2, threshold: -0.45, above: false });
    b.surface_rules = vec![clay, gravel];
    b.decorator.tree_attempts = -999.0;
    b.decorator.sugarcane_attempts = 10.0;
    b.decorator.grass_attempts = 1.0;
    b.spawns = super::kit::spawns(false);
    g.band_biomes.push(b);
    g.layers.shore_variants.push(ShoreVariant {
        replaces: vec![16],
        parents: vec![2, 17, 21, 22],
        segment: ShoreSegment { scale: 480.0, threshold: 0.35, taper: 0.12 },
        only_behind: true,
        ..ShoreVariant::new(id, [22.0, 30.0])
    });
    id
}

/// Glacier Coast: on some snowy coasts the land ends in a wall of ice banded with snow, with icebergs drifting off it.
fn glacier_coast(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let sea = g.terrain.sea_level;
    let mut b = biome(id, "glacier_coast", "Glacier Coast", BiomeKind::Ice, 0.0, 0.3, 80, 80, 0x80B497, 0x60A17B);
    b.snowy = true;
    b.colors.sky = 0xC8D8F0;
    b.base_height = Some(0.1);
    b.height_variation = Some(0.05);
    blend(&mut b, 32);
    let mut cliff = layer(LayerKind::Curve { input: CurveSource::OceanDistance { cap: 48.0 }, points: pts(&[(0.0, 0.0), (4.0, 16.0), (20.0, 22.0), (48.0, 14.0)]), smooth: true }, "Ice cliff");
    cliff.salt = Some(62);
    b.layers = vec![cliff, layer(LayerKind::Noise { shape: NoiseShape::Billow, scale: 80.0, octaves: 2, amplitude: 3.0, warp: 0.0 }, "Ice ridges")];
    // the faces are ice, the plateau is snow
    let mut face = SurfaceRule::new(79, 79);
    face.min_slope = Some(1.0);
    let mut top = SurfaceRule::new(80, 80);
    top.depth = Some(2);
    top.snow_layer = true;
    b.surface_rules = vec![face, top];
    let mut strata = Strata::new(vec![StrataBand::new(79, 0, 5), StrataBand::new(80, 0, 1)]);
    strata.min_y = Some(sea + 1);
    strata.wobble = Some(NoiseTerm::new(96.0, 1.0, 2));
    b.strata = vec![strata];
    b.decorator.tree_attempts = -999.0;
    b.decorator.grass_attempts = 0.0;
    b.spawns = super::kit::spawns(false);
    g.band_biomes.push(b);
    g.layers.shore_variants.push(ShoreVariant {
        replaces: vec![16],
        parents: vec![12, 13, 5, 19],
        segment: ShoreSegment { scale: 560.0, threshold: 0.3, taper: 0.12 },
        only_behind: true,
        ..ShoreVariant::new(id, [20.0, 36.0])
    });
    // icebergs in the water off the ice
    let mut berg = Formation::new(FormationKind::Pillar);
    berg.name = "Icebergs".into();
    berg.spacing = 64;
    berg.chance = 0.35;
    berg.radius = [3.0, 9.0];
    berg.height = [4.0, 12.0];
    berg.height_from = HeightFrom::Sea;
    berg.taper = Some(0.3);
    berg.material = FormationMaterial::Block { block: 79, meta: 0 };
    berg.top = Some(FormationTop { block: 80, meta: 0, filler_block: None, filler_meta: 0, depth: 1 });
    berg.filter = FormationFilter {
        distance: vec![DistanceCond { to: DistanceTarget::Ids(vec![id]), min: None, max: Some(80.0) }],
        depth: Some(DistRange { min: Some(3.0), max: Some(30.0) }),
        ..FormationFilter::default()
    };
    g.formations.push(berg);
    id
}

/// Salt Flats: a dead flat white crust over sand, cracked with clay, ringed by a few terraces of sandstone.
fn salt_flats(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let mut b = biome(id, "salt_flats", "Salt Flats", BiomeKind::Desert, 2.0, 0.0, 12, 12, 0xBFB755, 0xAEA42A);
    b.rainy = false;
    b.base_height = Some(0.02);
    b.height_variation = Some(0.0);
    blend(&mut b, 24);
    // a rim of two steps round the edge (15 blocks wide), flat inside
    b.layers = vec![layer(LayerKind::Curve { input: CurveSource::Interior { cap: 40.0 }, points: pts(&[(0.0, 6.0), (6.0, 6.0), (8.0, 3.0), (13.0, 3.0), (15.0, 0.0)]), smooth: false }, "Terraced rim")];
    let mut cracks = SurfaceRule::new(82, 82);
    cracks.noise = Some(RuleNoise { scale: 14.0, octaves: 2, threshold: 0.62, above: true });
    cracks.max_slope = Some(0.3);
    let mut rim = SurfaceRule::new(24, 24);
    rim.min_slope = Some(0.35);
    let mut crust = SurfaceRule::new(159, 12);
    crust.top_meta = Some(0);
    crust.depth = Some(3);
    b.surface_rules = vec![cracks, rim, crust];
    b.decorator.tree_attempts = -999.0;
    b.decorator.dead_bush_attempts = 1.0;
    b.spawns = super::kit::spawns(false);
    g.band_biomes.push(b);
    g.layers.rare_variants.push(RareVariant { biome: id, odds: 4.0, parents: vec![2], neighbours: Vec::new(), min_size: 0, shore: None });
    id
}
