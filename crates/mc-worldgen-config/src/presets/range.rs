//! Grand Range (PRESETS-2 4.2): a rare, long mountain range in the style of the Grand Tetons next to a calm grassy valley. The mountains climb out of
//! foothills over about 900 blocks on the back side and stand steeply over the valley on the front; bare rock on the steep faces, snow high up, glacier
//! ice on the tallest summits; spruce and pine thin out at the tree line.

use super::kit::{biome, blend, deco, layer, pts, region_mask, rule, trees, height_mask, Ids};
use crate::custom_trees::{CustomTree, TreeBase};
use crate::decoration::{DensityNoise, FeatureKind, TreeKind};
use crate::layers::{CurveSource, LayerBlend, LayerKind, NoiseShape};
use crate::regions::{AxisBand, BiomeRivers, EdgeBiome, RegionAllow, RegionDef, RegionInterior, RiverMode, Wobble};
use crate::shaping::{NoiseTerm, SurfaceRule, Terraces};
use crate::types::{BandRule, BiomeKind, GenConfig};

/// The crest of the range above the biome's own ground (blocks) and the line heights: `(crest, snow line, ice line, tree line)`.
pub fn numbers(tall: bool) -> (f32, f32, f32, f32) {
    if tall {
        (290.0, 250.0, 330.0, 190.0)
    } else {
        (125.0, 175.0, 225.0, 140.0)
    }
}

/// Adds the range region, its four biomes and the snow band biome. `def` is the 1-based index the region gets in `layers.regions` (the layers read
/// their region fields without an index, so any is fine); `not_within` keeps it clear of earlier regions.
pub fn add(g: &mut GenConfig, ids: &mut Ids, tall: bool, not_within: u32) {
    let (crest, snow_y, ice_y, tree_y) = numbers(tall);
    let sea = g.terrain.sea_level as f32;
    let k = crest / 150.0;
    // the tall range is wider as well as higher: the axis distances (blocks) scale with it, so the faces stay as steep as the small range's
    let w = if tall { 1.5 } else { 1.0 };
    let (peaks, snow, foot, valley) = (ids.take(), ids.take(), ids.take(), ids.take());

    // the peaks: a steep front over the valley, a long gentle back, shoulders at both ends
    let mut p = biome(peaks, "grand_peaks", "Grand Peaks", BiomeKind::ExtremeHills, 0.2, 0.3, 2, 3, 0x86B783, 0x68A464);
    p.base_height = Some(0.1);
    p.height_variation = Some(0.05);
    blend(&mut p, 64);
    let frac = [(-240.0, 0.24), (-140.0, 0.75), (-60.0, 0.95), (0.0, 1.0), (50.0, 0.9), (100.0, 0.7), (150.0, 0.45), (200.0, 0.18), (235.0, 0.04), (260.0, 0.0)];
    let profile: Vec<(f32, f32)> = frac.iter().map(|&(at, f): &(f32, f32)| (at * w, f * crest)).collect();
    let mut ridge = layer(LayerKind::Curve { input: CurveSource::Region { field: "axis".into() }, points: pts(&profile), smooth: true }, "Range profile");
    ridge.salt = Some(51);
    let mut ends = layer(LayerKind::Curve { input: CurveSource::Region { field: "along".into() }, points: pts(&[(0.0, 0.2), (0.15, 1.0), (0.85, 1.0), (1.0, 0.2)]), smooth: true }, "Shoulders");
    ends.blend = LayerBlend::Multiply;
    // a range that reaches the sea comes down to it gradually (a fjord coast), never as a wall
    let reach = if tall { 300.0 } else { 200.0 };
    let mut coast = layer(
        LayerKind::Curve { input: CurveSource::OceanDistance { cap: reach }, points: pts(&[(0.0, 0.1), (0.25 * reach, 0.4), (0.55 * reach, 0.75), (reach, 1.0)]), smooth: true },
        "Coast fade",
    );
    coast.blend = LayerBlend::Multiply;
    let mut crags = layer(LayerKind::Noise { shape: NoiseShape::Ridged, scale: 192.0, octaves: 4, amplitude: if tall { 85.0 } else { 58.0 }, warp: 0.0 }, "Crags");
    crags.masks = vec![height_mask(sea + 80.0 * k.min(1.4), 1000.0, 30.0)];
    let mut cirques = layer(LayerKind::Noise { shape: NoiseShape::Billow, scale: 150.0, octaves: 2, amplitude: -24.0 * k.min(1.4), warp: 0.0 }, "Cirque bowls");
    cirques.masks = vec![region_mask("axis", -200.0 * w, -20.0 * w, 40.0), height_mask(sea + 60.0 * k.min(1.4), 1000.0, 30.0)];
    let mut benches = layer(LayerKind::Terraces(Terraces { step: 6.0, smoothness: 0.6 }), "Benches and moraines");
    benches.masks = vec![height_mask(0.0, sea + 70.0 * k.min(1.4), 20.0)];
    p.layers = vec![ridge, ends, coast, crags, cirques, benches];
    // the surface, top wins: glacier ice, snow, bare rock, scree, grass
    let mut ice = SurfaceRule::new(79, 80);
    ice.min_y = Some(ice_y as i32);
    ice.max_slope = Some(1.4);
    ice.y_jitter = Some(NoiseTerm::new(128.0, 10.0, 2));
    ice.y_blend = Some(16.0);
    let mut snowy = SurfaceRule::new(80, 80);
    snowy.min_y = Some(snow_y as i32);
    snowy.max_slope = Some(1.6);
    snowy.y_jitter = Some(NoiseTerm::new(128.0, 14.0, 2));
    snowy.y_blend = Some(24.0);
    snowy.snow_layer = true;
    let mut rock = SurfaceRule::new(1, 1);
    rock.min_slope = Some(1.3);
    let mut scree = SurfaceRule::new(13, 13);
    scree.min_slope = Some(0.7);
    scree.max_slope = Some(1.3);
    scree.min_y = Some((sea + 47.0 * k.min(1.4)) as i32);
    p.surface_rules = vec![ice, snowy, rock, scree];
    // the tree line: spruce and pine thinning out towards it
    p.decorator.tree_attempts = -999.0;
    p.decorator.grass_attempts = 1.0;
    {
        let d = deco(&mut p);
        d.trees = trees(&[(TreeKind::Spruce, 2), (TreeKind::Pine, 1)]);
        let mut line = rule(FeatureKind::Tree, 3.0);
        line.max_y = Some(tree_y as i32);
        line.y_blend = 25.0 * k.min(1.4);
        line.y_jitter = Some(NoiseTerm::new(96.0, 12.0, 2));
        d.features = vec![line];
    }

    // the snow band: snow falls and the mobs are alpine above the snow line
    let mut s = biome(snow, "alpine_snowfield", "Alpine Snowfield", BiomeKind::Ice, 0.0, 0.3, 80, 80, 0x80B497, 0x60A17B);
    s.snowy = true;
    s.colors.sky = 0xC8D8F0;
    s.spawns = super::kit::spawns(false);

    // the foothills: rise over the back side into the peaks (their curve meets the range profile at its edge)
    let mut f = biome(foot, "alpine_foothills", "Alpine Foothills", BiomeKind::Taiga, 0.25, 0.7, 2, 3, 0x86B783, 0x68A464);
    f.base_height = Some(0.4);
    f.height_variation = Some(0.5);
    blend(&mut f, 48);
    let (edge, span) = (-240.0 * w, 900.0 - 240.0 * w);
    let rise: Vec<(f32, f32)> = [(-1000.0, 0.0), (edge - span, 0.0), (edge - span * 0.69, 0.05 * crest), (edge - span * 0.31, 0.13 * crest), (edge, 0.24 * crest)].to_vec();
    f.layers = vec![layer(LayerKind::Curve { input: CurveSource::Region { field: "axis".into() }, points: pts(&rise), smooth: true }, "Rise into the range")];
    let mut steep = SurfaceRule::new(1, 1);
    steep.min_slope = Some(1.3);
    f.surface_rules = vec![steep];
    f.decorator.tree_attempts = 6.0;
    f.decorator.grass_attempts = 2.0;
    {
        let mut birch = CustomTree::new("tall_birch", TreeBase::Birch);
        birch.weight = 1;
        birch.height = Some([8, 12]);
        let d = deco(&mut f);
        d.trees = trees(&[(TreeKind::Spruce, 6), (TreeKind::Pine, 3)]);
        d.custom_trees = vec![birch];
        d.features = vec![rule(FeatureKind::Fern, 3.0)];
    }

    // the calm valley: flat grass with lakes, lone oaks and birch groves
    let mut v = biome(valley, "calm_valley", "Calm Valley", BiomeKind::StoneBeach, 0.6, 0.7, 2, 3, 0x8EBF5A, 0x6FB033);
    v.base_height = Some(0.05);
    v.height_variation = Some(0.03);
    blend(&mut v, 32);
    v.decorator.grass_attempts = 18.0;
    v.decorator.flower_attempts = 6.0;
    v.decorator.sugarcane_attempts = 12.0;
    v.decorator.tree_attempts = -999.0;
    {
        let d = deco(&mut v);
        d.trees = trees(&[(TreeKind::BigOak, 1), (TreeKind::Birch, 3)]);
        let mut groves = rule(FeatureKind::Tree, 2.0);
        groves.density = Some(DensityNoise { scale: 160.0, octaves: 2, cutoff: 0.35, soft: 0.3 });
        let lakes = rule(FeatureKind::WaterLake, 0.33);
        d.features = vec![groves, lakes];
    }
    v.decorator.place_lakes = true;

    g.band_biomes.extend([p, s, f, v]);
    g.bands.push(BandRule { biome: "alpine_snowfield".into(), below: None, above: Some(snow_y as i32), where_surface_above: None, parents: vec![peaks] });

    // rivers: the peaks are not sliced; the foothills lower into a wide valley round a river; the calm valley keeps its river
    g.layers.biome_rivers.push(BiomeRivers { biome: peaks, rivers: RiverMode::Avoid, width: None, depth: None });
    g.layers.biome_rivers.push(BiomeRivers { biome: foot, rivers: RiverMode::Valley, width: Some(160.0), depth: None });

    let mut r = RegionDef::new(
        "Grand Range",
        RegionInterior::Ridge {
            length: [1600.0, 2600.0],
            bands: vec![
                AxisBand { biome: valley, from: 260.0 * w, to: 1200.0 },
                AxisBand { biome: peaks, from: -240.0 * w, to: 260.0 * w },
                AxisBand { biome: foot, from: -1200.0, to: -240.0 * w },
            ],
            taper: 0.2,
        },
    );
    r.spacing = 4096;
    r.chance = 0.7;
    r.radius = [800.0, 900.0];
    r.wobble = Wobble { scale: 512.0, amount: 0.15 };
    r.edge = 96;
    r.allow = RegionAllow { land_fraction_min: 0.5, not_within, ..RegionAllow::default() };
    r.edge_biome = Some(EdgeBiome { biome: foot, width: 96.0 });
    g.layers.regions.push(r);
    if tall {
        g.terrain.max_height = 512;
    } else {
        g.terrain.max_height = 256;
    }
}
