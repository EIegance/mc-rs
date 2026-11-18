//! Hollow Lands (WG-PRESETS-E): six biomes of our own whose ground is opened up, each one a preset by itself (one biome, id 40). They use the
//! formation kinds of this slice (the **sinkhole**, the **crater**, the **yardang**) and extra carvers limited to the biome, some of which cut
//! the biome's own surface blocks (`ExtraCarver::carves`), so the caves come out into the open there and nowhere else.
//!
//! | biome | where | surface | under it |
//! |---|---|---|---|
//! | Cenote Jungle | 1 in 4 jungle cells | a flat jungle shelf pocked with round cenotes, turquoise water deep in them | flooded tunnels at the cenotes' water level |
//! | Hollow Hills | 1 in 5 forest cells | green hills whose sides open into grassy chambers | cheese caverns with pillars from the hilltops down, thin passages below |
//! | Geyser Basin | 1 in 5 taiga cells | a pale mineral flat with rimmed hot pools, a few lava vents, bleached snags | lava tubes close under the crust, steam vents up to the air |
//! | Windcut Steppe | 1 in 5 desert cells | a dry grass plain with rows of banded whalebacks all cut by one wind, sand in their lee | wind caves: low dry sheets under the plain |
//! | Crevasse Glacier | 1 in 5 ice plains cells | a snowfield over blue ice, cut by narrow crevasses, wind-packed snow ridges | meltwater tunnels in the ice |
//! | Sunken Groves | 1 in 6 forest cells | an open upland meadow with wide collapse hollows, a grove or a pond in each | the caverns that are still whole, and swallow holes down to them |

use super::kit::{biome, blend, deco, layer, rule, trees, Ids};
use crate::cave_kinds::{CaveFace, CaveRule, RiftShape};
use crate::caves::{ExtraCarver, ExtraKind, Fill};
use crate::custom_trees::{BlockState, CustomTree, TreeBase};
use crate::decoration::{DensityNoise, FeatureKind, TreeKind};
use crate::formations::{Formation, FormationFilter, FormationFluid, FormationKind, FormationMaterial, FormationNoise, FormationTop, HeightFrom};
use crate::layers::{LayerKind, NoiseShape};
use crate::shaping::{NoiseTerm, RuleNoise, SurfaceRule};
use crate::surface2::{Strata, StrataBand};
use crate::types::{BiomeKind, GenConfig, RareVariant, SpawnEntry};

/// The ids of the six single-biome presets, in the order of the table above.
pub const IDS: [&str; 6] = ["cenote-jungle", "hollow-hills", "geyser-basin", "windcut-steppe", "crevasse-glacier", "sunken-groves"];

/// Adds the biome of the preset `preset` (one of [`IDS`]) to `g`; returns its id, or `None` for another name.
pub fn add(g: &mut GenConfig, ids: &mut Ids, preset: &str) -> Option<i32> {
    Some(match preset {
        "cenote-jungle" => cenote_jungle(g, ids),
        "hollow-hills" => hollow_hills(g, ids),
        "geyser-basin" => geyser_basin(g, ids),
        "windcut-steppe" => windcut_steppe(g, ids),
        "crevasse-glacier" => crevasse_glacier(g, ids),
        "sunken-groves" => sunken_groves(g, ids),
        _ => return None,
    })
}

fn variant(g: &mut GenConfig, id: i32, odds: f64, parents: Vec<i32>) {
    g.layers.rare_variants.push(RareVariant { biome: id, odds, parents, neighbours: Vec::new(), min_size: 0, shore: None });
}

/// A formation of `kind` that stands in one biome only.
fn formation(kind: FormationKind, name: &str, biome: i32, spacing: u32, chance: f32) -> Formation {
    let mut f = Formation::new(kind);
    f.name = name.into();
    f.spacing = spacing;
    f.chance = chance;
    f.filter = FormationFilter { biomes: vec![biome], ..FormationFilter::default() };
    f
}

/// An extra carver of `kind` that works in one biome only.
fn carver(kind: ExtraKind, biome: i32, frequency: f64, size: f64, min_y: i32, max_y: i32) -> ExtraCarver {
    let mut e = ExtraCarver::new(kind, false);
    e.frequency = frequency;
    e.size = size;
    e.min_y = min_y;
    e.max_y = max_y;
    e.biomes = vec![biome];
    e
}

fn floor(block: i32, filler: i32, depth: i32) -> FormationTop {
    FormationTop { block, meta: 0, filler_block: Some(filler), filler_meta: 0, depth }
}

/// The row of the water in the cenotes and in the tunnels under them: cells below it are water.
const CENOTE_WATER: i32 = 46;

/// Cenote Jungle: a flat jungle shelf of thin soil on pale rock. Round cenotes drop straight through it and widen into a bell with turquoise
/// water at the bottom; small dry sinks lie between them. Under the shelf run tunnels flooded to the very level of the cenotes' water.
fn cenote_jungle(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let mut b = biome(id, "cenote_jungle", "Cenote Jungle", BiomeKind::Jungle, 1.0, 0.9, 2, 3, 0x6FC24F, 0x48A838);
    b.colors.water = 0x2BB8C4;
    b.base_height = Some(0.2);
    b.height_variation = Some(0.04);
    blend(&mut b, 32);
    let mut swell = layer(LayerKind::Noise { shape: NoiseShape::Billow, scale: 140.0, octaves: 2, amplitude: 3.0, warp: 0.0 }, "Shelf");
    swell.salt = Some(121);
    b.layers = vec![swell];
    // the rock shows through the soil in pavements
    let mut pavement = SurfaceRule::new(1, 1);
    pavement.noise = Some(RuleNoise { scale: 22.0, octaves: 2, threshold: 0.5, above: true });
    b.surface_rules = vec![pavement];
    b.decorator.tree_attempts = 5.0;
    b.decorator.grass_attempts = 10.0;
    b.decorator.flower_attempts = 2.0;
    b.spawns.creatures = vec![SpawnEntry::new("Chicken", 10, 2, 4), SpawnEntry::new("Pig", 6, 2, 4)];
    b.spawns.monsters.push(SpawnEntry::new("Ocelot", 2, 1, 1));
    {
        let mut bush = CustomTree::new("shelf_shrub", TreeBase::JungleBush);
        bush.weight = 0;
        let d = deco(&mut b);
        d.trees = trees(&[(TreeKind::Jungle, 4), (TreeKind::Oak, 1)]);
        d.custom_trees = vec![bush];
        let mut thickets = rule(FeatureKind::Tree, 4.0);
        thickets.tree = Some("shelf_shrub".into());
        thickets.density = Some(DensityNoise { scale: 56.0, octaves: 1, cutoff: -0.2, soft: 0.3 });
        d.features = vec![thickets, rule(FeatureKind::Fern, 4.0), rule(FeatureKind::Melon, 0.2)];
    }
    g.band_biomes.push(b);
    // the cenotes: the floor at one level, so the water stands at one level in all of them (and in the tunnels)
    let mut cenote = formation(FormationKind::Sinkhole, "Cenotes", id, 72, 0.6);
    cenote.radius = [4.5, 8.0];
    cenote.height_from = HeightFrom::Absolute;
    cenote.height = [(CENOTE_WATER - 6) as f32, (CENOTE_WATER - 6) as f32];
    cenote.taper = Some(0.5);
    cenote.pool = 6;
    cenote.top = Some(floor(12, 82, 3));
    cenote.filter.slope_max = Some(4.0);
    let mut sink = formation(FormationKind::Sinkhole, "Dry sinks", id, 40, 0.4);
    sink.radius = [2.5, 4.0];
    sink.height = [4.0, 8.0];
    sink.taper = Some(0.1);
    sink.top = Some(floor(2, 3, 3));
    sink.filter.slope_max = Some(3.0);
    g.formations.extend([cenote, sink]);
    // the flooded tunnels: water to the cenotes' level, air in the few parts above it; sand and clay beds
    let mut tunnels = carver(ExtraKind::Tubes, id, 1.2, 2.6, 34, 52);
    tunnels.fill = Fill::Water;
    tunnels.fill_level = CENOTE_WATER;
    tunnels.rules.push(CaveRule::new(82, CaveFace::Floor, 0.25, 34, CENOTE_WATER - 2));
    tunnels.rules.push(CaveRule::new(12, CaveFace::Floor, 0.6, 34, 52));
    g.carvers.extra.push(tunnels);
    variant(g, id, 4.0, vec![21]);
    id
}

/// Hollow Hills: round green hills that are hollow. Chambers with pillars fill them from the hilltops down, so every slope has openings into
/// halls with grass on the floor; thin passages lead on down to the ordinary caves.
fn hollow_hills(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let mut b = biome(id, "hollow_hills", "Hollow Hills", BiomeKind::Forest, 0.7, 0.8, 2, 3, 0x7FC255, 0x5FA83C);
    b.base_height = Some(0.35);
    b.height_variation = Some(0.1);
    blend(&mut b, 32);
    let mut hills = layer(LayerKind::Noise { shape: NoiseShape::Billow, scale: 110.0, octaves: 2, amplitude: 22.0, warp: 24.0 }, "Hills");
    hills.salt = Some(122);
    b.layers = vec![hills];
    let mut rock = SurfaceRule::new(1, 1);
    rock.min_slope = Some(1.6);
    b.surface_rules = vec![rock];
    b.decorator.tree_attempts = -999.0;
    b.decorator.grass_attempts = 6.0;
    b.decorator.flower_attempts = 3.0;
    {
        let d = deco(&mut b);
        d.trees = trees(&[(TreeKind::Oak, 4), (TreeKind::BigOak, 1), (TreeKind::Birch, 1)]);
        let mut copses = rule(FeatureKind::Tree, 2.0);
        copses.on = vec![2];
        copses.density = Some(DensityNoise { scale: 90.0, octaves: 2, cutoff: 0.1, soft: 0.4 });
        d.features = vec![copses, rule(FeatureKind::Fern, 1.0), rule(FeatureKind::BrownMushroom, 0.5)];
    }
    g.band_biomes.push(b);
    g.formations.push({
        let mut f = formation(FormationKind::Boulder, "Hill stones", id, 32, 0.35);
        f.radius = [1.5, 3.0];
        f
    });
    // the chambers reach above the valley floors, so they cut the hillsides open; grass where the floor is near the light
    let mut chambers = carver(ExtraKind::Cheese, id, 0.2, 9.0, 52, 100);
    chambers.pillars = 0.35;
    chambers.rules.push(CaveRule::new(2, CaveFace::Floor, 0.9, 58, 100));
    chambers.rules.push(CaveRule::new(48, CaveFace::Wall, 0.12, 52, 100));
    let passages = carver(ExtraKind::Noodles, id, 0.9, 1.1, 28, 60);
    g.carvers.extra.extend([chambers, passages]);
    variant(g, id, 5.0, vec![4]);
    id
}

/// Geyser Basin: a flat, pale basin of mineral crust (white, yellow and orange) among bleached snags. Low rimmed mounds hold hot pools, a few
/// taller vents hold lava. The ground is warm for a reason: lava tubes run close under the crust and narrow vents rise from them to the air.
fn geyser_basin(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let mut b = biome(id, "geyser_basin", "Geyser Basin", BiomeKind::Taiga, 0.5, 0.4, 2, 3, 0xA8B25A, 0x8A9A4A);
    b.colors.water = 0x3CC6D8;
    b.base_height = Some(0.15);
    b.height_variation = Some(0.03);
    blend(&mut b, 32);
    // the crust (the first rule that holds wins): orange round the vents' districts, yellow, then white sinter, gravel elsewhere in patches
    let crust = |meta: u8, scale: f32, threshold: f32| {
        let mut r = SurfaceRule::new(159, 1);
        r.top_meta = Some(meta);
        r.depth = Some(1);
        r.noise = Some(RuleNoise { scale, octaves: 2, threshold, above: true });
        r
    };
    let mut gravel = SurfaceRule::new(13, 13);
    gravel.depth = Some(1);
    gravel.noise = Some(RuleNoise { scale: 30.0, octaves: 2, threshold: 0.25, above: false });
    b.surface_rules = vec![crust(1, 34.0, 0.62), crust(4, 40.0, 0.5), crust(0, 60.0, 0.2), gravel];
    b.decorator.tree_attempts = -999.0;
    b.decorator.grass_attempts = 2.0;
    b.decorator.dead_bush_attempts = 1.0;
    b.spawns.creatures = vec![SpawnEntry::new("Wolf", 4, 2, 4)];
    {
        let mut snag = CustomTree::new("bleached_snag", TreeBase::DeadTree);
        snag.weight = 0;
        snag.log = Some(BlockState { id: 17, meta: 2 });
        let mut spruce = CustomTree::new("basin_spruce", TreeBase::Spruce);
        spruce.weight = 1;
        spruce.height = Some([6, 9]);
        let d = deco(&mut b);
        d.custom_trees = vec![spruce, snag];
        let mut snags = rule(FeatureKind::Tree, 0.5);
        snags.tree = Some("bleached_snag".into());
        let mut lone = rule(FeatureKind::Tree, 0.3);
        lone.on = vec![2];
        d.features = vec![snags, lone];
    }
    g.band_biomes.push(b);
    // hot pools: low mounds of white sinter, a shallow pool to the rim
    let mut pools = formation(FormationKind::Crater, "Hot pools", id, 36, 0.55);
    pools.radius = [4.0, 7.5];
    pools.height = [2.0, 3.0];
    pools.neck = 0.7;
    pools.foot = 5;
    pools.pool = 2;
    pools.material = FormationMaterial::Block { block: 159, meta: 0 };
    pools.noise = Some(FormationNoise { scale: 6.0, amount: 0.25 });
    pools.filter.slope_max = Some(2.0);
    // vents: steeper stone cones with lava in the throat
    let mut vents = formation(FormationKind::Crater, "Lava vents", id, 112, 0.45);
    vents.radius = [5.0, 8.0];
    vents.height = [5.0, 9.0];
    vents.neck = 0.4;
    vents.foot = 8;
    vents.pool = 3;
    vents.fluid = FormationFluid::Lava;
    vents.material = FormationMaterial::Block { block: 4, meta: 0 };
    vents.filter.slope_max = Some(3.0);
    g.formations.extend([pools, vents]);
    // the tubes close under the crust (lava in their low parts), and the steam vents: thin shafts from the tubes up into the open
    let mut tubes = carver(ExtraKind::Tubes, id, 1.3, 2.4, 16, 46);
    tubes.fill = Fill::Lava;
    tubes.fill_level = 24;
    tubes.rules.push(CaveRule::new(13, CaveFace::Floor, 0.5, 16, 46));
    let mut steam = carver(ExtraKind::Shafts, id, 0.05, 1.4, 36, 100);
    steam.carves = vec![159, 13];
    g.carvers.extra.extend([tubes, steam]);
    variant(g, id, 5.0, vec![5]);
    id
}

/// The rock of the whalebacks: sandstone with thin clay seams.
fn steppe_rock() -> Strata {
    let mut s = Strata::new(vec![StrataBand::new(24, 0, 3), StrataBand::new(172, 0, 1), StrataBand::new(24, 0, 2), StrataBand::new(159, 4, 1)]);
    s.wobble = Some(NoiseTerm::new(80.0, 1.5, 2));
    s
}

/// Windcut Steppe: a dry, yellow grass plain where one wind has cut the soft rock into rows of long whalebacks (yardangs), all pointing the
/// same way, each with a blunt head, an undercut foot and sand lying in its lee. Low dry wind caves lie in sheets under the plain.
fn windcut_steppe(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let mut b = biome(id, "windcut_steppe", "Windcut Steppe", BiomeKind::Desert, 1.2, 0.1, 2, 3, 0xC2B45A, 0xA9A04A);
    b.rainy = false;
    b.base_height = Some(0.15);
    b.height_variation = Some(0.03);
    blend(&mut b, 32);
    let mut swell = layer(LayerKind::Noise { shape: NoiseShape::Billow, scale: 180.0, octaves: 2, amplitude: 4.0, warp: 0.0 }, "Swell");
    swell.salt = Some(124);
    b.layers = vec![swell];
    // sand drifts and gravel pans in the grass
    let mut sand = SurfaceRule::new(12, 12);
    sand.depth = Some(2);
    sand.noise = Some(RuleNoise { scale: 36.0, octaves: 2, threshold: 0.3, above: true });
    let mut pans = SurfaceRule::new(13, 13);
    pans.depth = Some(1);
    pans.noise = Some(RuleNoise { scale: 28.0, octaves: 2, threshold: 0.3, above: false });
    b.surface_rules = vec![sand, pans];
    b.decorator.tree_attempts = -999.0;
    b.decorator.grass_attempts = 5.0;
    b.decorator.dead_bush_attempts = 2.0;
    b.spawns.creatures = vec![SpawnEntry::new("EntityHorse", 5, 2, 6), SpawnEntry::new("Sheep", 6, 2, 4)];
    g.band_biomes.push(b);
    let mut ridges = formation(FormationKind::Yardang, "Whalebacks", id, 40, 0.65);
    ridges.radius = [2.5, 4.5];
    ridges.span = [18.0, 36.0];
    ridges.height = [5.0, 10.0];
    ridges.taper = Some(0.6);
    ridges.material = FormationMaterial::Strata(steppe_rock());
    let mut stubs = formation(FormationKind::Yardang, "Wind stubs", id, 24, 0.4);
    stubs.radius = [1.5, 2.5];
    stubs.span = [6.0, 12.0];
    stubs.height = [2.0, 4.0];
    stubs.material = FormationMaterial::Block { block: 24, meta: 0 };
    g.formations.extend([ridges, stubs]);
    // wind caves: low sheets not far under the plain, which may cut the sand and gravel where they come out
    let mut sheets = carver(ExtraKind::Sheets, id, 0.3, 1.6, 44, 66);
    sheets.carves = vec![12, 13, 24];
    sheets.rules.push(CaveRule::new(12, CaveFace::Floor, 0.5, 44, 66));
    g.carvers.extra.push(sheets);
    variant(g, id, 5.0, vec![2]);
    id
}

/// Crevasse Glacier: a high snowfield over blue ice. Narrow crevasses cut it from the snow down into the rock, some with side branches; the
/// wind has packed the snow into low ridges that all point one way; meltwater tunnels run through the ice underneath.
fn crevasse_glacier(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let sea = g.terrain.sea_level;
    let mut b = biome(id, "crevasse_glacier", "Crevasse Glacier", BiomeKind::Ice, 0.0, 0.4, 80, 80, 0x80B497, 0x60A17B);
    b.snowy = true;
    b.colors.sky = 0xC8D8F0;
    b.base_height = Some(0.5);
    b.height_variation = Some(0.06);
    blend(&mut b, 40);
    let mut swell = layer(LayerKind::Noise { shape: NoiseShape::Billow, scale: 160.0, octaves: 2, amplitude: 6.0, warp: 0.0 }, "Ice swell");
    swell.salt = Some(125);
    b.layers = vec![swell];
    let mut snow = SurfaceRule::new(80, 80);
    snow.depth = Some(2);
    snow.snow_layer = true;
    b.surface_rules = vec![snow];
    // the body of the glacier: ice with thin snow partings, down to just above the sea level
    let mut ice = Strata::new(vec![StrataBand::new(79, 0, 6), StrataBand::new(80, 0, 1)]);
    ice.min_y = Some(sea + 2);
    ice.wobble = Some(NoiseTerm::new(96.0, 1.0, 2));
    b.strata = vec![ice];
    b.decorator.tree_attempts = -999.0;
    b.decorator.grass_attempts = 0.0;
    b.spawns = super::kit::spawns(false);
    g.band_biomes.push(b);
    // sastrugi: low ridges of packed snow in rows
    let mut drifts = formation(FormationKind::Yardang, "Snow ridges", id, 24, 0.55);
    drifts.radius = [1.5, 2.5];
    drifts.span = [8.0, 16.0];
    drifts.height = [2.0, 3.0];
    drifts.taper = Some(0.2);
    drifts.material = FormationMaterial::Block { block: 80, meta: 0 };
    drifts.noise = None;
    g.formations.push(drifts);
    // the crevasses cut snow and ice as well as rock, so they open at the surface; the tunnels hold meltwater in their low parts
    let glacier = vec![80, 79];
    let mut crevasses = carver(ExtraKind::Rifts, id, 0.1, 1.6, 34, 110);
    crevasses.variant = RiftShape::Narrow;
    crevasses.carves = glacier.clone();
    let mut branches = crevasses.clone();
    branches.variant = RiftShape::Branching;
    branches.frequency = 0.03;
    let mut melt = carver(ExtraKind::Tubes, id, 0.9, 2.0, 48, 70);
    melt.fill = Fill::Water;
    melt.fill_level = 54;
    melt.carves = glacier;
    melt.rules.push(CaveRule::new(79, CaveFace::Floor, 0.8, 48, 70));
    g.carvers.extra.extend([crevasses, branches, melt]);
    variant(g, id, 5.0, vec![12]);
    id
}

/// The floor levels of the hollows of the Sunken Groves, and the highest y a grove tree grows at (just over the floors).
const GROVE_FLOOR: [f32; 2] = [66.0, 69.0];
const GROVE_LINE: i32 = 71;

/// Sunken Groves: an open upland meadow whose caverns have fallen in. Each wide, steep-sided hollow has a grass floor well below the meadow
/// and holds a dense grove (the trees grow only down there) or a pond; the caverns that still stand lie under the meadow, with swallow holes
/// leading down to them.
fn sunken_groves(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let mut b = biome(id, "sunken_groves", "Sunken Groves", BiomeKind::Forest, 0.65, 0.7, 2, 3, 0x8DBB57, 0x4F9A3A);
    b.base_height = Some(0.55);
    b.height_variation = Some(0.06);
    blend(&mut b, 32);
    let mut swell = layer(LayerKind::Noise { shape: NoiseShape::Billow, scale: 150.0, octaves: 2, amplitude: 4.0, warp: 0.0 }, "Upland");
    swell.salt = Some(126);
    b.layers = vec![swell];
    b.decorator.tree_attempts = -999.0;
    b.decorator.grass_attempts = 8.0;
    b.decorator.flower_attempts = 4.0;
    {
        let d = deco(&mut b);
        d.trees = trees(&[(TreeKind::Birch, 3), (TreeKind::Oak, 3), (TreeKind::BigOak, 1)]);
        // the groves: many trees, but only on the low floors
        let mut grove = rule(FeatureKind::Tree, 9.0);
        grove.on = vec![2];
        grove.max_y = Some(GROVE_LINE);
        let mut lone = rule(FeatureKind::Tree, 0.15);
        lone.on = vec![2];
        lone.min_y = Some(GROVE_LINE + 1);
        let mut ferns = rule(FeatureKind::Fern, 5.0);
        ferns.max_y = Some(GROVE_LINE);
        let mut shrooms = rule(FeatureKind::BrownMushroom, 1.0);
        shrooms.max_y = Some(GROVE_LINE);
        d.features = vec![grove, lone, ferns, shrooms];
    }
    g.band_biomes.push(b);
    // the hollows: wide, a little undercut, with soil and grass on the floor
    let mut hollows = formation(FormationKind::Sinkhole, "Grove hollows", id, 64, 0.6);
    hollows.radius = [8.0, 15.0];
    hollows.height_from = HeightFrom::Absolute;
    hollows.height = GROVE_FLOOR;
    hollows.taper = Some(0.12);
    hollows.noise = Some(FormationNoise { scale: 10.0, amount: 0.25 });
    hollows.top = Some(floor(2, 3, 4));
    hollows.filter.slope_max = Some(4.0);
    // a few smaller ones go deeper and hold a pond with a clay bed
    let mut ponds = formation(FormationKind::Sinkhole, "Pond hollows", id, 96, 0.5);
    ponds.radius = [5.0, 9.0];
    ponds.height_from = HeightFrom::Absolute;
    ponds.height = [63.0, 65.0];
    ponds.taper = Some(0.1);
    ponds.pool = 2;
    ponds.top = Some(floor(82, 3, 3));
    ponds.filter.slope_max = Some(4.0);
    g.formations.extend([hollows, ponds]);
    // what has not fallen in yet: caverns under the meadow, and swallow holes from the surface down towards them
    let caverns = carver(ExtraKind::Caverns, id, 0.06, 10.0, 26, 46);
    let holes = carver(ExtraKind::Shafts, id, 0.04, 2.0, 30, 100);
    g.carvers.extra.extend([caverns, holes]);
    variant(g, id, 6.0, vec![4]);
    id
}
