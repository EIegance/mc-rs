//! Chalk Coasts (PRESETS-2 4.1, the "Cliffs of Dover"): along stretches of temperate coast the beach is a white chalk cliff with a shingle strip at
//! its foot, grassy downs behind it, and sea stacks, needles and an arch standing in the water. Chalk is white stained clay (159:0) with light grey
//! (159:8) flint bands (1.6.4 has no chalk block).

use super::kit::{biome, blend, deco, layer, pts, rule, trees, Ids};
use crate::custom_trees::{BlockState, CustomTree, TreeBase};
use crate::decoration::{DensityNoise, FeatureKind, TreeKind};
use crate::formations::{Formation, FormationFilter, FormationKind, FormationMaterial, FormationTop, HeightFrom};
use crate::layers::{CurveSource, LayerKind, NoiseShape};
use crate::regions::{ShoreSegment, ShoreVariant};
use crate::shaping::{Cliffs, NoiseTerm, SurfaceRule};
use crate::surface2::{DistRange, DistanceCond, DistanceTarget, Strata, StrataBand};
use crate::types::{BiomeKind, GenConfig, YRange};

/// The chalk bands: 6 blocks white, 1 block light grey flint.
fn bands() -> Strata {
    let mut s = Strata::new(vec![StrataBand::new(159, 0, 6), StrataBand::new(159, 8, 1)]);
    s.wobble = Some(NoiseTerm::new(128.0, 1.5, 2));
    s
}

/// Adds the chalk cliffs biome, the shore variant and the sea formations to `g`. Returns the biome id.
pub fn add(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let mut b = biome(id, "chalk_cliffs", "Chalk Cliffs", BiomeKind::StoneBeach, 0.7, 0.6, 2, 3, 0xA2C86C, 0x86B845);
    b.base_height = Some(0.1);
    b.height_variation = Some(0.1);
    blend(&mut b, 32);
    // the ground: the cliff rises from the water over a few blocks, rolling downs behind it, a few small steps inland
    let mut cliff = layer(LayerKind::Curve { input: CurveSource::OceanDistance { cap: 48.0 }, points: pts(&[(0.0, -4.0), (3.0, 10.0), (6.0, 17.0), (14.0, 21.0), (44.0, 10.0)]), smooth: true }, "Cliff profile");
    cliff.salt = Some(41);
    b.layers = vec![
        cliff,
        layer(LayerKind::Noise { shape: NoiseShape::Billow, scale: 96.0, octaves: 2, amplitude: 4.0, warp: 0.0 }, "Rolling downs"),
        layer(LayerKind::Cliffs(Cliffs { scale: 256.0, height: 3.0, threshold: 0.5, sharpness: 0.6 }), "Small steps"),
    ];
    // the surface (first rule that holds wins): wave-cut platform, shingle at the foot, bare chalk on the faces, grass on top
    let mut platform = SurfaceRule::new(1, 159);
    platform.filler_meta = Some(0);
    platform.min_depth = Some(1);
    platform.max_depth = Some(6);
    platform.ocean_distance = Some(DistRange { min: None, max: Some(18.0) });
    platform.depth = Some(3);
    let mut shingle = SurfaceRule::new(13, 13);
    shingle.max_y = Some(65);
    shingle.ocean_distance = Some(DistRange { min: None, max: Some(2.5) });
    shingle.depth = Some(2);
    let mut face = SurfaceRule::new(159, 159);
    face.top_meta = Some(0);
    face.filler_meta = Some(0);
    face.min_slope = Some(1.6);
    let mut grass = SurfaceRule::new(2, 3);
    grass.depth = Some(2);
    b.surface_rules = vec![platform, shingle, face, grass];
    let mut strata = bands();
    strata.min_y = Some(58);
    b.strata = vec![strata];
    // decoration: grass and flowers, bushes, a lone tree now and then
    b.decorator.grass_attempts = 14.0;
    b.decorator.flower_attempts = 3.0;
    b.decorator.tree_attempts = -999.0;
    let mut shrub = CustomTree::new("chalk_shrub", TreeBase::JungleBush);
    shrub.weight = 0;
    shrub.log = Some(BlockState { id: 17, meta: 0 });
    shrub.leaves = Some(BlockState { id: 18, meta: 0 });
    let d = deco(&mut b);
    d.custom_trees = vec![shrub];
    d.trees = trees(&[(TreeKind::Oak, 3), (TreeKind::BigOak, 1)]);
    let mut bushes = rule(FeatureKind::Tree, 1.5);
    bushes.tree = Some("chalk_shrub".into());
    bushes.density = Some(DensityNoise { scale: 160.0, octaves: 2, cutoff: -0.1, soft: 0.5 });
    let mut lone = rule(FeatureKind::Tree, 0.25);
    lone.y = Some(YRange::new(60, 120));
    d.features = vec![bushes, lone];
    g.band_biomes.push(b);

    // the chalk coast: beach cells with temperate land behind them, and that land within the strip, over some stretches of coast
    g.layers.shore_variants.push(ShoreVariant {
        replaces: vec![16],
        parents: vec![1, 4, 18, 3],
        segment: ShoreSegment { scale: 640.0, threshold: 0.42, taper: 0.12 },
        only_behind: true,
        ..ShoreVariant::new(id, [28.0, 44.0])
    });

    // sea stacks, the needles and the arch, standing in the water near the chalk
    let near = || FormationFilter {
        distance: vec![DistanceCond { to: DistanceTarget::Ids(vec![id]), min: None, max: Some(48.0) }],
        depth: Some(DistRange { min: Some(1.0), max: Some(12.0) }),
        ..FormationFilter::default()
    };
    let top = Some(FormationTop { block: 2, meta: 0, filler_block: Some(3), filler_meta: 0, depth: 3 });
    let mut stacks = Formation::new(FormationKind::Pillar);
    stacks.name = "Chalk stacks".into();
    stacks.spacing = 56;
    stacks.chance = 0.35;
    stacks.radius = [2.0, 5.0];
    stacks.height = [70.0, 84.0];
    stacks.height_from = HeightFrom::Absolute;
    stacks.taper = Some(0.15);
    stacks.material = FormationMaterial::Strata(Strata { wobble: Some(NoiseTerm::new(64.0, 1.0, 2)), ..bands() });
    stacks.top = top;
    stacks.filter = near();
    let mut needles = Formation::new(FormationKind::Spire);
    needles.name = "The Needles".into();
    needles.spacing = 72;
    needles.chance = 0.25;
    needles.radius = [1.0, 2.0];
    needles.height = [78.0, 96.0];
    needles.height_from = HeightFrom::Absolute;
    needles.material = stacks.material.clone();
    needles.filter = near();
    let mut arch = Formation::new(FormationKind::Arch);
    arch.name = "Durdle Door".into();
    arch.spacing = 112;
    arch.chance = 0.4;
    arch.radius = [3.0, 4.0];
    arch.span = [10.0, 16.0];
    arch.height = [74.0, 82.0];
    arch.height_from = HeightFrom::Absolute;
    arch.material = stacks.material.clone();
    arch.top = top;
    arch.filter = near();
    g.formations.extend([stacks, needles, arch]);
    id
}
