//! Taller mountains with natural valleys (WG-PRESETS-C, `docs/extensions/worldgen/PRESETS-3.md`): two rare massif regions, each a ring of
//! three altitude belts round a core of peaks, shaped so the noise is not uniform.
//!
//! * **Jagged Peaks** (cold): a dome read off the region's radial distance, warped ridged crags on top of it that grow with height, glacial
//!   troughs (a U-curve on a warped noise, flat floors, fading out towards the rim), snowy slopes with spruce groves, an alpine meadow belt with
//!   benches, river valleys cut gradually through every belt. Snow and ice by height and slope, scree where it is steep, bare rock where steeper.
//! * **Stony Peaks** (temperate): the same bones, warmer: bare rock summits with gravel and light-grey bands in the faces, rock steps on the
//!   mid slopes only, a moor of hummocks, shrubs and boulders round it, a highland meadow at the foot. Snow only on the very top of the tall one.
//!
//! Every belt reads the same dome curve and the same trough noise (same salt), so the ground is continuous across the belts; the height blend
//! does the rest. Tall worlds get taller, wider massifs (`k` scales the heights, `w` the widths).

use super::kit::{biome, blend, deco, height_mask, layer, pts, region_mask, rule, trees, Ids};
use crate::custom_trees::{BlockState, CustomTree, TreeBase};
use crate::decoration::{DensityNoise, FeatureKind, TreeKind};
use crate::formations::{Formation, FormationFilter, FormationKind, FormationMaterial};
use crate::layers::{CurveSource, LayerBlend, LayerKind, NoiseShape, TerrainLayer};
use crate::regions::{BiomeRivers, RegionAllow, RegionDef, RegionInterior, RingBand, RiverMode, Wobble};
use crate::shaping::{NoiseTerm, RuleNoise, SurfaceRule, Terraces};
use crate::surface2::{Strata, StrataBand};
use crate::types::{BandRule, BiomeKind, Climate, GenConfig, SpawnEntry};

/// The numbers of a massif: `(crest above the biome ground, radius [min, max], snow line y, ice line y, tree line y)`.
#[derive(Clone, Copy)]
pub struct Massif {
    pub crest: f32,
    pub radius: [f32; 2],
    pub snow_y: i32,
    pub ice_y: i32,
    pub tree_y: i32,
}

pub fn jagged_numbers(tall: bool) -> Massif {
    if tall {
        Massif { crest: 290.0, radius: [950.0, 1200.0], snow_y: 245, ice_y: 335, tree_y: 185 }
    } else {
        Massif { crest: 118.0, radius: [720.0, 900.0], snow_y: 158, ice_y: 212, tree_y: 128 }
    }
}

pub fn stony_numbers(tall: bool) -> Massif {
    if tall {
        Massif { crest: 255.0, radius: [900.0, 1100.0], snow_y: 370, ice_y: 999, tree_y: 190 }
    } else {
        Massif { crest: 105.0, radius: [680.0, 860.0], snow_y: 999, ice_y: 999, tree_y: 122 }
    }
}

/// The dome of a massif: the crest at the centre, easing out to nothing at the rim (fractions of the crest by the radial distance 0..1).
fn dome(crest: f32) -> TerrainLayer {
    let shape = [(0.0, 1.0), (0.14, 0.97), (0.28, 0.86), (0.4, 0.68), (0.52, 0.47), (0.66, 0.26), (0.82, 0.09), (1.0, 0.0)];
    let p: Vec<(f32, f32)> = shape.iter().map(|&(r, f): &(f32, f32)| (r, f * crest)).collect();
    let mut l = layer(LayerKind::Curve { input: CurveSource::Region { field: "radial".into() }, points: pts(&p), smooth: true }, "Massif dome");
    l.salt = Some(81);
    l
}

/// The glacial troughs: U-shaped valleys (flat floor, steep sides) along the zero lines of a warped noise, `depth` blocks deep, fading out
/// towards the rim where the river valleys take over. The same salt in every belt: one valley runs on through all of them.
fn troughs(depth: f32, scale: f32, rim: f32) -> TerrainLayer {
    let d = -depth;
    let curve = [(-1.0, 0.0), (-0.34, 0.0), (-0.2, 0.55 * d), (-0.09, d), (0.09, d), (0.2, 0.55 * d), (0.34, 0.0), (1.0, 0.0)];
    let mut l = layer(LayerKind::Curve { input: CurveSource::Noise { scale, octaves: 2, warp: (0.3 * scale).min(120.0) }, points: pts(&curve), smooth: true }, "Glacial troughs");
    l.salt = Some(82);
    l.masks = vec![region_mask("radial", 0.0, rim, 0.22)];
    l
}

/// Crags: ridged, warped noise that only works high up (the lower slopes stay smooth), so every ridge bends and no two look alike.
fn crags(scale: f32, amplitude: f32, warp: f32, from_y: f32, fade: f32, salt: u32) -> TerrainLayer {
    let mut l = layer(LayerKind::Noise { shape: NoiseShape::Ridged, scale, octaves: 4, amplitude, warp }, "Crags");
    l.masks = vec![height_mask(from_y, 10_000.0, fade)];
    l.salt = Some(salt);
    l
}

fn mountain_rules(sea: f32, m: &Massif, k: f32, with_ice: bool) -> Vec<SurfaceRule> {
    let mut out = Vec::new();
    if with_ice && m.ice_y < 900 {
        let mut ice = SurfaceRule::new(79, 80);
        ice.min_y = Some(m.ice_y);
        ice.max_slope = Some(1.3);
        ice.y_jitter = Some(NoiseTerm::new(128.0, 10.0, 2));
        ice.y_blend = Some(16.0);
        out.push(ice);
    }
    if m.snow_y < 900 {
        let mut snowy = SurfaceRule::new(80, 80);
        snowy.min_y = Some(m.snow_y);
        snowy.max_slope = Some(1.7);
        snowy.y_jitter = Some(NoiseTerm::new(128.0, 14.0, 2));
        snowy.y_blend = Some(24.0);
        snowy.snow_layer = true;
        out.push(snowy);
    }
    // bare rock on the faces, scree below them, bare rock above the grass line too
    let mut rock = SurfaceRule::new(1, 1);
    rock.min_slope = Some(1.25);
    let mut scree = SurfaceRule::new(13, 13);
    scree.min_slope = Some(0.65);
    scree.max_slope = Some(1.25);
    scree.min_y = Some((sea + 34.0 * k) as i32);
    let mut bare = SurfaceRule::new(1, 1);
    bare.min_y = Some((sea + 0.62 * m.crest) as i32);
    bare.y_jitter = Some(NoiseTerm::new(96.0, 12.0, 2));
    bare.y_blend = Some(20.0);
    let mut bare_gravel = SurfaceRule::new(13, 13);
    bare_gravel.min_y = Some((sea + 0.62 * m.crest) as i32);
    bare_gravel.y_jitter = Some(NoiseTerm::new(96.0, 12.0, 2));
    bare_gravel.noise = Some(RuleNoise { scale: 20.0, octaves: 2, threshold: 0.45, above: true });
    out.extend([rock, scree, bare_gravel, bare]);
    out
}

/// A spruce / pine tree line that thins out towards `tree_y`.
fn tree_line(count: f64, tree_y: i32, blend: f32) -> crate::decoration::FeatureRule {
    let mut line = rule(FeatureKind::Tree, count);
    line.max_y = Some(tree_y);
    line.y_blend = blend;
    line.y_jitter = Some(NoiseTerm::new(96.0, 12.0, 2));
    line.slope_max = Some(4);
    line
}

fn boulders(name: &str, block: i32, spacing: u32, chance: f32, biome: i32) -> Formation {
    let mut f = Formation::new(FormationKind::Boulder);
    f.name = name.into();
    f.spacing = spacing;
    f.chance = chance;
    f.radius = [1.5, 3.0];
    f.material = FormationMaterial::Block { block, meta: 0 };
    f.filter = FormationFilter { biomes: vec![biome], ..FormationFilter::default() };
    f
}

/// The meadow belt at the foot of a massif: flat benches, flowers, lone big oaks, spruce clumps, lakes.
#[allow(clippy::too_many_arguments)]
fn meadow(g: &mut GenConfig, id: i32, name: &str, title: &str, temperature: f32, grass: u32, foliage: u32, crest: f32, trough_scale: f32, k: f32) {
    let sea = g.terrain.sea_level as f32;
    let mut b = biome(id, name, title, BiomeKind::StoneBeach, temperature, 0.7, 2, 3, grass, foliage);
    b.base_height = Some(0.24);
    b.height_variation = Some(0.06);
    blend(&mut b, 48);
    let mut knolls = layer(LayerKind::Noise { shape: NoiseShape::Billow, scale: 90.0, octaves: 2, amplitude: 5.0 * k.min(1.4), warp: 20.0 }, "Knolls");
    knolls.salt = Some(83);
    // benches only on the low, gentle ground of the belt: steps on a steep slope look cut, on gentle ground like moraines
    let mut benches = layer(LayerKind::Terraces(Terraces { step: 5.0, smoothness: 0.55 }), "Benches");
    benches.masks = vec![height_mask(0.0, sea + 0.16 * crest, 0.08 * crest)];
    b.layers = vec![dome(crest), troughs(0.07 * crest, trough_scale, 0.8), knolls, benches];
    let mut rock = SurfaceRule::new(1, 1);
    rock.min_slope = Some(1.3);
    let mut scree = SurfaceRule::new(13, 13);
    scree.min_slope = Some(0.9);
    b.surface_rules = vec![rock, scree];
    b.decorator.grass_attempts = 16.0;
    b.decorator.flower_attempts = 4.0;
    b.decorator.tree_attempts = -999.0;
    b.decorator.place_lakes = true;
    b.spawns.creatures.push(SpawnEntry::new("EntityHorse", 4, 2, 6));
    {
        let d = deco(&mut b);
        d.trees = trees(&[(TreeKind::Spruce, 3), (TreeKind::Pine, 1)]);
        let mut lone = rule(FeatureKind::Tree, 0.2);
        lone.tree = Some("meadow_oak".into());
        let mut clumps = rule(FeatureKind::Tree, 1.5);
        clumps.density = Some(DensityNoise { scale: 110.0, octaves: 2, cutoff: 0.42, soft: 0.2 });
        let mut oak = CustomTree::new("meadow_oak", TreeBase::BigOak);
        oak.weight = 0;
        d.custom_trees = vec![oak];
        d.features = vec![rule(FeatureKind::Rose, 4.0), rule(FeatureKind::Flower, 5.0), lone, clumps, rule(FeatureKind::WaterLake, 0.3)];
    }
    g.band_biomes.push(b);
    g.formations.push(boulders("Meadow boulders", 1, 24, 0.4, id));
}

/// The snow band above the snow line of a massif's peaks and slopes: snow falls there and the mobs are alpine.
fn snowfield(g: &mut GenConfig, id: i32, name: &str, title: &str, snow_y: i32, parents: Vec<i32>) {
    let mut s = biome(id, name, title, BiomeKind::Ice, 0.0, 0.3, 80, 80, 0x80B497, 0x60A17B);
    s.snowy = true;
    s.colors.sky = 0xC8D8F0;
    s.spawns = super::kit::spawns(false);
    g.band_biomes.push(s);
    g.bands.push(BandRule { biome: name.into(), below: None, above: Some(snow_y), where_surface_above: None, parents });
}

fn region(name: &str, rings: Vec<RingBand>, m: &Massif, spacing: u32, chance: f64, climate: Climate, not_within: u32) -> RegionDef {
    let mut r = RegionDef::new(name, RegionInterior::Rings { rings, wobble: 0.18 });
    r.spacing = spacing;
    r.chance = chance;
    r.radius = m.radius;
    r.wobble = Wobble { scale: 448.0, amount: 0.22 };
    r.edge = 128;
    r.allow = RegionAllow { land_fraction_min: 0.6, climate, not_within };
    r
}

/// The rivers of a massif: the vanilla river web is dense (a river every 100-200 blocks), and a valley round each would flatten the whole
/// massif (seen in the Studio: the dome vanished under the valleys). So the peaks and the belt round them keep the rivers out (the glacial
/// troughs are their valleys) and only the meadow belt has rivers, in wide gradual valleys that lead to the foot of the mountains.
fn rivers(g: &mut GenConfig, peaks: i32, belt: i32, meadow: i32) {
    g.layers.biome_rivers.push(BiomeRivers { biome: peaks, rivers: RiverMode::Avoid, width: None, depth: None });
    g.layers.biome_rivers.push(BiomeRivers { biome: belt, rivers: RiverMode::Avoid, width: None, depth: None });
    g.layers.biome_rivers.push(BiomeRivers { biome: meadow, rivers: RiverMode::Valley, width: Some(160.0), depth: Some(4.0) });
}

/// Jagged Peaks: the cold massif. Adds the region and its four biomes; returns `[peaks, slopes, meadow, snowfield]`.
pub fn add_jagged(g: &mut GenConfig, ids: &mut Ids, tall: bool, not_within: u32) -> [i32; 4] {
    let m = jagged_numbers(tall);
    let sea = g.terrain.sea_level as f32;
    let k = m.crest / 118.0;
    let trough_scale = if tall { 560.0 } else { 420.0 };
    let (peaks, slopes, meadow_id, snow) = (ids.take(), ids.take(), ids.take(), ids.take());

    // the peaks: the dome, warped crags high up, the troughs
    let mut p = biome(peaks, "jagged_peaks", "Jagged Peaks", BiomeKind::ExtremeHills, 0.05, 0.4, 2, 3, 0x86B783, 0x68A464);
    p.base_height = Some(0.3);
    p.height_variation = Some(0.1);
    blend(&mut p, 64);
    p.layers = vec![
        dome(m.crest),
        crags(if tall { 200.0 } else { 150.0 }, 0.48 * m.crest, if tall { 56.0 } else { 40.0 }, sea + 0.32 * m.crest, 0.2 * m.crest, 84),
        troughs(0.3 * m.crest, trough_scale, 0.72),
    ];
    p.surface_rules = mountain_rules(sea, &m, k, true);
    p.decorator.tree_attempts = -999.0;
    p.decorator.grass_attempts = 1.0;
    p.spawns = super::kit::spawns(false);
    {
        let d = deco(&mut p);
        d.trees = trees(&[(TreeKind::Spruce, 3), (TreeKind::Pine, 2)]);
        d.features = vec![tree_line(1.5, m.tree_y, 25.0 * k.min(1.4))];
    }

    // the snowy slopes: smooth warped slopes, snow above the line, spruce groves below it, river valleys
    let mut s = biome(slopes, "snowy_slopes", "Snowy Slopes", BiomeKind::Taiga, 0.2, 0.7, 2, 3, 0x80B497, 0x60A17B);
    s.base_height = Some(0.25);
    s.height_variation = Some(0.15);
    blend(&mut s, 64);
    let mut rolling = layer(LayerKind::Noise { shape: NoiseShape::Billow, scale: 180.0, octaves: 3, amplitude: 0.22 * m.crest, warp: 36.0 }, "Rolling slopes");
    rolling.salt = Some(85);
    let mut shoulders = crags(170.0, 0.14 * m.crest, 30.0, sea + 0.45 * m.crest, 0.15 * m.crest, 86);
    shoulders.name = "Shoulders".into();
    shoulders.blend = LayerBlend::Max;
    s.layers = vec![dome(m.crest), rolling, shoulders, troughs(0.22 * m.crest, trough_scale, 0.82)];
    let slope_lines = Massif { snow_y: m.snow_y - 12, ice_y: 999, ..m };
    s.surface_rules = mountain_rules(sea, &slope_lines, k, false);
    s.decorator.tree_attempts = -999.0;
    s.decorator.grass_attempts = 2.0;
    s.spawns.creatures = vec![SpawnEntry::new("Sheep", 8, 4, 4), SpawnEntry::new("Wolf", 6, 4, 4)];
    {
        let mut mega = CustomTree::new("mega_spruce", TreeBase::MegaSpruce);
        mega.weight = 2;
        let d = deco(&mut s);
        d.trees = trees(&[(TreeKind::Spruce, 6), (TreeKind::Pine, 2)]);
        d.custom_trees = vec![mega];
        let mut groves = tree_line(6.0, m.tree_y, 22.0 * k.min(1.4));
        groves.density = Some(DensityNoise { scale: 150.0, octaves: 2, cutoff: 0.12, soft: 0.35 });
        d.features = vec![groves, rule(FeatureKind::Fern, 3.0)];
    }

    g.band_biomes.extend([p, s]);
    meadow(g, meadow_id, "alpine_meadow", "Alpine Meadow", 0.5, 0x8FBF5C, 0x70A834, m.crest, trough_scale, k);
    snowfield(g, snow, "jagged_snowfield", "Jagged Snowfield", m.snow_y, vec![peaks, slopes]);

    let rings = vec![RingBand { biome: peaks, from: 0.0, to: 0.4 }, RingBand { biome: slopes, from: 0.4, to: 0.72 }, RingBand { biome: meadow_id, from: 0.72, to: 1.0 }];
    g.layers.regions.push(region("Jagged Peaks", rings, &m, 3072, 0.6, Climate::Any, not_within));
    rivers(g, peaks, slopes, meadow_id);
    g.terrain.max_height = if tall { 512 } else { g.terrain.max_height.max(256) };
    [peaks, slopes, meadow_id, snow]
}

/// Stony Peaks: the temperate massif. Returns `[peaks, moor, meadow]` (and the snowfield id of the tall one as a fourth, else -1).
pub fn add_stony(g: &mut GenConfig, ids: &mut Ids, tall: bool, not_within: u32) -> [i32; 4] {
    let m = stony_numbers(tall);
    let sea = g.terrain.sea_level as f32;
    let k = m.crest / 105.0;
    let trough_scale = if tall { 520.0 } else { 400.0 };
    let (peaks, moor, meadow_id) = (ids.take(), ids.take(), ids.take());

    // the stony peaks: bare rock summits with bands in the faces, rock steps on the mid slopes, warped crags
    let mut p = biome(peaks, "stony_peaks", "Stony Peaks", BiomeKind::ExtremeHills, 0.55, 0.4, 2, 3, 0x8AB86B, 0x6DA74C);
    p.base_height = Some(0.3);
    p.height_variation = Some(0.1);
    blend(&mut p, 64);
    let mut steps = layer(LayerKind::Terraces(Terraces { step: 8.0, smoothness: 0.4 }), "Rock steps");
    steps.masks = vec![height_mask(sea + 0.3 * m.crest, sea + 0.8 * m.crest, 0.15 * m.crest)];
    p.layers = vec![
        dome(m.crest),
        crags(if tall { 220.0 } else { 170.0 }, 0.5 * m.crest, if tall { 60.0 } else { 44.0 }, sea + 0.28 * m.crest, 0.2 * m.crest, 87),
        troughs(0.28 * m.crest, trough_scale, 0.72),
        steps,
    ];
    p.surface_rules = mountain_rules(sea, &m, k, false);
    // the faces: gravel and light-grey bands in the stone (no new blocks: stone, gravel, light grey stained clay)
    let mut strata = Strata::new(vec![
        StrataBand::new(1, 0, 7),
        StrataBand::new(13, 0, 1),
        StrataBand::new(1, 0, 5),
        StrataBand::new(159, 8, 1),
        StrataBand::new(1, 0, 9),
        StrataBand::new(13, 0, 1),
        StrataBand::new(1, 0, 4),
        StrataBand::new(159, 8, 2),
    ]);
    strata.min_y = Some((sea + 0.25 * m.crest) as i32);
    strata.tilt = 4.0;
    strata.tilt_z = -2.0;
    strata.wobble = Some(NoiseTerm::new(96.0, 3.0, 2));
    p.strata = vec![strata];
    p.decorator.tree_attempts = -999.0;
    p.decorator.grass_attempts = 2.0;
    p.spawns = super::kit::spawns(false);
    {
        let d = deco(&mut p);
        d.trees = trees(&[(TreeKind::Oak, 3), (TreeKind::Birch, 2), (TreeKind::Pine, 3)]);
        d.features = vec![tree_line(2.0, m.tree_y, 20.0 * k.min(1.4))];
    }

    // the moor: hummocks, shrubs, lone pines, boulders, bare dirt patches
    let mut h = biome(moor, "highland_moor", "Highland Moor", BiomeKind::Taiga, 0.45, 0.8, 2, 3, 0x9AB96A, 0x7FA64B);
    h.base_height = Some(0.32);
    h.height_variation = Some(0.22);
    blend(&mut h, 64);
    let mut hummocks = layer(LayerKind::Noise { shape: NoiseShape::Billow, scale: 120.0, octaves: 3, amplitude: 0.14 * m.crest, warp: 28.0 }, "Hummocks");
    hummocks.salt = Some(88);
    h.layers = vec![dome(m.crest), hummocks, troughs(0.2 * m.crest, trough_scale, 0.82)];
    let mut rock = SurfaceRule::new(1, 1);
    rock.min_slope = Some(1.3);
    let mut scree = SurfaceRule::new(13, 13);
    scree.min_slope = Some(0.8);
    let mut patch = SurfaceRule::new(3, 3);
    patch.noise = Some(RuleNoise { scale: 24.0, octaves: 2, threshold: 0.48, above: true });
    h.surface_rules = vec![rock, scree, patch];
    h.decorator.tree_attempts = -999.0;
    h.decorator.grass_attempts = 12.0;
    h.decorator.flower_attempts = 2.0;
    h.spawns.creatures = vec![SpawnEntry::new("Sheep", 12, 4, 4), SpawnEntry::new("Cow", 6, 4, 4), SpawnEntry::new("Wolf", 4, 4, 4)];
    {
        let mut shrub = CustomTree::new("oak_shrub", TreeBase::JungleBush);
        shrub.weight = 0;
        shrub.log = Some(BlockState { id: 17, meta: 0 });
        shrub.leaves = Some(BlockState { id: 18, meta: 0 });
        let d = deco(&mut h);
        d.trees = trees(&[(TreeKind::Pine, 2), (TreeKind::Spruce, 1)]);
        d.custom_trees = vec![shrub];
        let mut shrubs = rule(FeatureKind::Tree, 2.0);
        shrubs.tree = Some("oak_shrub".into());
        d.features = vec![tree_line(0.6, m.tree_y, 20.0), shrubs, rule(FeatureKind::Fern, 4.0)];
    }

    g.band_biomes.extend([p, h]);
    g.formations.push(boulders("Moor boulders", 48, 20, 0.5, moor));
    meadow(g, meadow_id, "highland_meadow", "Highland Meadow", 0.6, 0x91BD59, 0x77AB2F, m.crest, trough_scale, k);
    let snow = if tall {
        let id = ids.take();
        snowfield(g, id, "stony_snowcap", "Stony Snowcap", m.snow_y, vec![peaks]);
        id
    } else {
        -1
    };

    let rings = vec![RingBand { biome: peaks, from: 0.0, to: 0.4 }, RingBand { biome: moor, from: 0.4, to: 0.72 }, RingBand { biome: meadow_id, from: 0.72, to: 1.0 }];
    g.layers.regions.push(region("Stony Peaks", rings, &m, 3072, 0.6, Climate::Temperate, not_within));
    rivers(g, peaks, moor, meadow_id);
    g.terrain.max_height = if tall { 512 } else { g.terrain.max_height.max(256) };
    [peaks, moor, meadow_id, snow]
}
