//! Fjordland (PRESETS-2 section 5, WG-PRESETS-B): a rare cold, coastal region of snowy taiga mountains cut by long inlets. The inlets are a ridged noise
//! with a negative amplitude that works only within a few hundred blocks of the ocean, so deep cuts fill with sea where the land meets it and stay dry
//! valleys inland; steep ground is bare rock, the highest ground is snow, spruce and pine thin out towards the tree line.

use super::kit::{biome, blend, deco, layer, rule, trees, Ids};
use crate::decoration::{FeatureKind, TreeKind};
use crate::layers::{LayerKind, LayerMask, NoiseShape};
use crate::regions::{RegionAllow, RegionDef, RegionInterior, RingBand, RiverMode};
use crate::shaping::{NoiseTerm, SurfaceRule};
use crate::types::{BiomeKind, Climate, GenConfig, SpawnEntry};

pub fn add(g: &mut GenConfig, ids: &mut Ids, not_within: u32) -> i32 {
    let id = ids.take();
    let mut b = biome(id, "fjordland", "Fjordland", BiomeKind::Taiga, 0.05, 0.8, 2, 3, 0x86B783, 0x68A464);
    b.snowy = true;
    b.base_height = Some(0.75);
    b.height_variation = Some(0.6);
    blend(&mut b, 64);
    let mut crags = layer(LayerKind::Noise { shape: NoiseShape::Ridged, scale: 320.0, octaves: 3, amplitude: 34.0, warp: 0.0 }, "Mountain ridges");
    crags.salt = Some(71);
    // the inlets: thin winding cuts, 40 to 50 blocks deep, only near the sea
    let mut inlets = layer(LayerKind::Noise { shape: NoiseShape::Ridged, scale: 220.0, octaves: 2, amplitude: -52.0, warp: 0.0 }, "Inlets");
    inlets.masks = vec![LayerMask::OceanDistance { min: 0.0, max: 360.0, fade: 140.0 }];
    inlets.salt = Some(72);
    b.layers = vec![crags, inlets];
    // surface: bare rock on the steep faces, snow high up, grass and dirt below
    let mut rock = SurfaceRule::new(1, 1);
    rock.min_slope = Some(1.4);
    let mut snow = SurfaceRule::new(80, 80);
    snow.min_y = Some(112);
    snow.y_jitter = Some(NoiseTerm::new(128.0, 10.0, 2));
    snow.y_blend = Some(16.0);
    snow.max_slope = Some(1.6);
    snow.snow_layer = true;
    b.surface_rules = vec![rock, snow];
    b.decorator.tree_attempts = -999.0;
    b.decorator.grass_attempts = 2.0;
    b.spawns.creatures.push(SpawnEntry::new("Wolf", 8, 4, 4));
    {
        let d = deco(&mut b);
        d.trees = trees(&[(TreeKind::Spruce, 3), (TreeKind::Pine, 1)]);
        let mut line = rule(FeatureKind::Tree, 4.0);
        line.max_y = Some(100);
        line.y_blend = 20.0;
        line.slope_max = Some(3);
        d.features = vec![line, rule(FeatureKind::Fern, 2.0)];
    }
    g.band_biomes.push(b);
    let mut r = RegionDef::new("Fjordland", RegionInterior::Rings { rings: vec![RingBand { biome: id, from: 0.0, to: 1.0 }], wobble: 0.0 });
    r.spacing = 2048;
    r.chance = 0.9;
    r.radius = [600.0, 800.0];
    r.wobble.amount = 0.2;
    r.edge = 128;
    r.allow = RegionAllow { land_fraction_min: 0.5, climate: Climate::Cold, not_within };
    r.rivers = RiverMode::Avoid;
    g.layers.regions.push(r);
    g.terrain.max_height = g.terrain.max_height.max(256);
    id
}
