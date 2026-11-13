//! Volcanoes (PRESETS-2 4.3): a rare region with a fertile ring of lush land round a stone cone. The cone rises gradually out of the ring, its outside is
//! ordinary stone above the tree line with grass and dirt below (no special blocks), and the inside is hollow: open at the crater, with a few
//! ledges of grass, flowers and small trees on the wall and lava deep down.

use super::kit::{biome, blend, deco, layer, rule, trees, Ids};
use crate::cone::{Cavity, CavityLava, ConeSpec, Ledges};
use crate::custom_trees::{CustomTree, TreeBase};
use crate::caves::{ExtraCarver, ExtraKind};
use crate::decoration::{FeatureKind, Placement, TreeKind};
use crate::layers::{LayerKind, NoiseShape};
use crate::regions::{RegionAllow, RegionDef, RegionInterior, RingBand, RiverMode};
use crate::shaping::{NoiseTerm, RuleNoise, SurfaceRule};
use crate::types::{BiomeKind, GenConfig};

/// The cone and hollow numbers: normal world or tall (`terrain.max_height` 512).
pub fn cone(tall: bool, region: u32) -> ConeSpec {
    if tall {
        ConeSpec { region, radius: [300.0, 420.0], height: [200.0, 320.0], profile: 1.8, crater_radius: 40.0, crater_depth: 70.0, gullies: 16, gully_depth: 8.0, roughness: 0.12 }
    } else {
        ConeSpec { region, radius: [190.0, 280.0], height: [105.0, 150.0], profile: 1.7, crater_radius: 26.0, crater_depth: 34.0, gullies: 14, gully_depth: 5.0, roughness: 0.12 }
    }
}

/// The ground the volcano stands on (y): the `cone` height is above it.
pub const GROUND_Y: i32 = 66;

/// Adds the volcano region, its three biomes (the cone, the fertile lowlands and the hollow) and the cavity carver. `def` is the 1-based index the
/// region gets in `layers.regions` (the cone reads its own region).
pub fn add(g: &mut GenConfig, ids: &mut Ids, tall: bool, not_within: u32) {
    let def = g.layers.regions.len() as u32 + 1;
    let spec = cone(tall, def);
    let (volcano, lowlands, hollow) = (ids.take(), ids.take(), ids.take());

    // the cone: stone high up and on steep ground, grass and dirt below; nothing else on the outside
    let mut v = biome(volcano, "volcano", "Volcano", BiomeKind::ExtremeHills, 0.8, 0.4, 2, 3, 0x66AA66, 0x449944);
    v.base_height = Some(0.1);
    v.height_variation = Some(0.05);
    v.layers = vec![
        layer(LayerKind::Cone(spec.clone()), "Volcano cone"),
        layer(LayerKind::Noise { shape: NoiseShape::Billow, scale: 64.0, octaves: 2, amplitude: if tall { 5.0 } else { 3.0 }, warp: 0.0 }, "Rough rock"),
    ];
    let line = if tall { 170 } else { 118 };
    let mut gravel = SurfaceRule::new(13, 13);
    gravel.min_y = Some(line);
    gravel.noise = Some(RuleNoise { scale: 24.0, octaves: 2, threshold: 0.35, above: true });
    let mut stone = SurfaceRule::new(1, 1);
    stone.min_y = Some(line);
    stone.y_jitter = Some(NoiseTerm::new(80.0, 10.0, 2));
    stone.y_blend = Some(12.0);
    let mut steep = SurfaceRule::new(1, 1);
    steep.min_slope = Some(1.1);
    v.surface_rules = vec![gravel, stone, steep];
    v.decorator.tree_attempts = -999.0;
    v.decorator.grass_attempts = 4.0;

    // the fertile lowlands round the foot: volcanic ash soil
    let mut l = biome(lowlands, "volcanic_lowlands", "Volcanic Lowlands", BiomeKind::Forest, 0.8, 0.8, 2, 3, 0x4FBA2E, 0x35A81A);
    l.base_height = Some(0.12);
    l.height_variation = Some(0.2);
    blend(&mut l, 48);
    l.decorator.tree_attempts = 4.0;
    l.decorator.grass_attempts = 22.0;
    l.decorator.flower_attempts = 8.0;
    l.decorator.mushroom_attempts = 2.0;
    l.decorator.sugarcane_attempts = 14.0;
    l.decorator.place_lakes = true;
    {
        let d = deco(&mut l);
        d.trees = trees(&[(TreeKind::BigOak, 30), (TreeKind::Oak, 55), (TreeKind::Birch, 15)]);
        d.features = vec![
            rule(FeatureKind::Fern, 4.0),
            rule(FeatureKind::Pumpkin, 1.0 / 12.0),
            rule(FeatureKind::Melon, 1.0 / 6.0),
            rule(FeatureKind::WaterLake, 0.33),
        ];
    }

    // the life inside the hollow: grass, flowers and small oaks on the ledges (never within 10 blocks of the lava)
    let mut h = biome(hollow, "volcano_hollow", "Volcano Hollow", BiomeKind::Forest, 0.9, 0.5, 2, 3, 0x5DB535, 0x3F9E22);
    h.spawns = super::kit::spawns(false);
    {
        let mut oak = CustomTree::new("ledge_oak", TreeBase::Oak);
        oak.weight = 0;
        oak.height = Some([4, 5]);
        oak.leaf_radius = Some(1);
        let d = deco(&mut h);
        d.custom_trees = vec![oak];
        d.trees = trees(&[(TreeKind::Oak, 1)]);
        let floor = |f: FeatureKind, n: f64| {
            let mut r = rule(f, n);
            r.place = Placement::CaveFloor;
            r.lava_gap = Some(crate::cone::LEDGE_LAVA_GAP);
            r
        };
        let mut oaks = floor(FeatureKind::Tree, 6.0);
        oaks.tree = Some("ledge_oak".into());
        d.features = vec![floor(FeatureKind::Grass, 24.0), floor(FeatureKind::Fern, 8.0), floor(FeatureKind::Flower, 8.0), floor(FeatureKind::Rose, 3.0), floor(FeatureKind::BrownMushroom, 4.0), floor(FeatureKind::RedMushroom, 2.0), oaks];
    }
    g.band_biomes.extend([v, l, h]);

    // the cavity: a bell under the crater, open to the sky, ledges, lava at the bottom
    let mut e = ExtraCarver::new(ExtraKind::Cavity, false);
    e.min_y = 18;
    e.max_y = if tall { 400 } else { 250 };
    e.band_biome = Some(hollow);
    let mut c = Cavity::new(spec);
    c.ground_y = GROUND_Y;
    if tall {
        c.radius_top = 20.0;
        c.radius_max = 110.0;
        c.wall_min = 16.0;
        c.ledges = Ledges { count: [4, 6], depth: [5.0, 12.0], thickness: [2.0, 3.0], gaps: 0.35, soil: true };
        c.lava = CavityLava { level: 8, crust: 0.33 };
    }
    e.cavity = Some(c);
    g.carvers.extra.push(e);

    // the region: the cone in the middle ring, the fertile ring round it; rivers do not cut into it
    let mut r = RegionDef::new(
        "Volcano",
        RegionInterior::Rings { rings: vec![RingBand { biome: volcano, from: 0.0, to: 0.42 }, RingBand { biome: lowlands, from: 0.42, to: 1.0 }], wobble: 0.0 },
    );
    r.spacing = 4096;
    r.chance = 0.9;
    r.radius = if tall { [800.0, 1100.0] } else { [480.0, 700.0] };
    r.wobble.amount = 0.05;
    r.edge = 64;
    r.allow = RegionAllow { land_fraction_min: 0.7, not_within, ..RegionAllow::default() };
    r.rivers = RiverMode::Avoid;
    g.layers.regions.push(r);
    g.terrain.max_height = if tall { 512 } else { 256 };
}
