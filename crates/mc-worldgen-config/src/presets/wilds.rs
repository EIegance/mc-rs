//! Wild Biomes (WG-PRESETS-D): eight more biomes of our own, each one a preset by itself (one biome, id 40) so a pack can take the ones it wants.
//! All are built from 1.6.4 blocks; the colour comes from the grass / foliage / water colours and from stained and hardened clay.
//!
//! | biome | where | feel |
//! |---|---|---|
//! | Alpine Tarns | a rare region, one bowl of 760-1040 blocks | one or two big turquoise lakes in a mountain bowl, rocky cliffs and crags round them, scree, boulders, sparse thin conifers |
//! | Maple Ridges | 1 in 6 forest cells | long winding ridges under a red and amber canopy, dark-trunked maples, pumpkins, fallen logs |
//! | Terraced Hills | 1 in 5 jungle cells | bright green hills cut into 4-block steps, shrub thickets on the treads, melons, lone jungle trees |
//! | Red Arches | 1 in 5 desert cells | red slickrock with thin winding rock fins, stone arches, balanced rocks, a canyon river |
//! | Basalt Shore | some cool coasts | black columns stepping down into a dark sea, more columns standing in the water |
//! | Fungal Hollow | 1 in 7 forest / swamp cells | damp hollows of mycelium under big oaks, giant mushrooms taller than the trees |
//! | Dune Sea | 1 in 4 desert cells | tall winding dunes, sandstone outcrops, palm oases round a pool |
//! | Ice Needles | 1 in 5 ice plains cells | a snowfield of ice spikes: a few towers and a crowd of small ones |

use super::kit::{biome, blend, deco, height_mask, layer, pts, region_mask, rule, trees, Ids};
use crate::custom_trees::{BlockState, CustomTree, MushroomVariant, TreeBase};
use crate::decoration::{DensityNoise, FeatureKind, TreeKind};
use crate::formations::{Formation, FormationFilter, FormationKind, FormationMaterial, HeightFrom};
use crate::layers::{CurveSource, LayerKind, LayerMask, NoiseShape};
use crate::regions::{BiomeRivers, RegionAllow, RegionDef, RegionInterior, RiverMode, RingBand, ShoreSegment, ShoreVariant, Wobble};
use crate::shaping::{NoiseTerm, RuleNoise, SurfaceRule, Terraces};
use crate::surface2::{DistRange, DistanceCond, DistanceTarget, Strata, StrataBand, UnderWater};
use crate::types::{BiomeKind, GenConfig, RareVariant, SpawnEntry};

/// The ids of the eight single-biome presets, in the order of the table above.
pub const IDS: [&str; 8] = ["alpine-tarns", "maple-ridges", "terraced-hills", "red-arches", "basalt-shore", "fungal-hollow", "dune-sea", "ice-needles"];

/// Adds the biome of the preset `preset` (one of [`IDS`]) to `g`; returns its id, or `None` for another name.
pub fn add(g: &mut GenConfig, ids: &mut Ids, preset: &str) -> Option<i32> {
    Some(match preset {
        "alpine-tarns" => alpine_tarns(g, ids),
        "maple-ridges" => maple_ridges(g, ids),
        "terraced-hills" => terraced_hills(g, ids),
        "red-arches" => red_arches(g, ids),
        "basalt-shore" => basalt_shore(g, ids),
        "fungal-hollow" => fungal_hollow(g, ids),
        "dune-sea" => dune_sea(g, ids),
        "ice-needles" => ice_needles(g, ids),
        _ => return None,
    })
}

fn variant(g: &mut GenConfig, id: i32, odds: f64, parents: Vec<i32>) {
    g.layers.rare_variants.push(RareVariant { biome: id, odds, parents, neighbours: Vec::new(), min_size: 0, shore: None });
}

fn only_in(id: i32) -> FormationFilter {
    FormationFilter { biomes: vec![id], ..FormationFilter::default() }
}

/// Boulders of one block in one biome.
fn boulders(name: &str, spacing: u32, chance: f32, radius: [f32; 2], block: i32, biome: i32) -> Formation {
    let mut f = Formation::new(FormationKind::Boulder);
    f.name = name.into();
    f.spacing = spacing;
    f.chance = chance;
    f.radius = radius;
    f.material = FormationMaterial::Block { block, meta: 0 };
    f.filter = only_in(biome);
    f
}

/// Alpine Tarns: a rare grand region (a mountain bowl 800 to 1000 blocks across) whose floor is one or two big lakes: the terrain itself is the
/// basin (a curve on the distance from the region's centre), ringed by cliffs, a rocky rim, crags, scree, boulders and thin conifers on the shelves.
/// A low ridge along the zero line of a noise sometimes crosses the basin and splits the lake in two.
fn alpine_tarns(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let sea = g.terrain.sea_level;
    let mut b = biome(id, "alpine_tarns", "Alpine Tarns", BiomeKind::Taiga, 0.25, 0.7, 2, 3, 0x7DA871, 0x5C8F55);
    b.colors.water = 0x2FA7B5;
    b.base_height = Some(0.8);
    b.height_variation = Some(0.15);
    blend(&mut b, 40);
    // the bowl, by the distance from the centre (0 centre .. 1 edge): a deep floor, steep rocky walls up through the water line at about 0.47, a
    // shelf, then the rim climbing to the crest and falling away to the foothills at the edge
    let mut bowl = layer(
        LayerKind::Curve {
            input: CurveSource::Region { field: "radial".into() },
            points: pts(&[(0.0, -36.0), (0.2, -36.0), (0.34, -31.0), (0.42, -24.0), (0.47, -12.0), (0.52, 8.0), (0.6, 15.0), (0.72, 18.0), (0.86, 22.0), (1.0, 4.0)]),
            smooth: true,
        },
        "Tarn bowl",
    );
    bowl.salt = Some(101);
    // the divide: a low ridge along the zero line of a warped noise; where it crosses the lake the lake is two, where it ends it is a peninsula
    let mut divide = layer(
        LayerKind::Curve {
            input: CurveSource::Noise { scale: 700.0, octaves: 1, warp: 90.0 },
            points: pts(&[(-1.0, 0.0), (-0.16, 0.0), (-0.07, 46.0), (0.07, 46.0), (0.16, 0.0), (1.0, 0.0)]),
            smooth: true,
        },
        "Lake divide",
    );
    divide.masks = vec![region_mask("radial", 0.0, 0.46, 0.05)];
    divide.salt = Some(103);
    // a small roughness everywhere: ragged shores, a lumpy lake floor, bumpy slopes
    let mut ripples = layer(LayerKind::Noise { shape: NoiseShape::Plain, scale: 48.0, octaves: 3, amplitude: 4.0, warp: 0.0 }, "Shore ripples");
    ripples.salt = Some(104);
    // the crags: warped ridges, only on the high rim well above the lakes
    let mut crags = layer(LayerKind::Noise { shape: NoiseShape::Ridged, scale: 120.0, octaves: 3, amplitude: 12.0, warp: 28.0 }, "Crags");
    crags.masks = vec![height_mask(sea as f32 + 34.0, 10_000.0, 12.0)];
    crags.salt = Some(102);
    b.layers = vec![bowl, divide, ripples, crags];
    // the surface (the first rule that holds wins): shingle round the water, a stone lake bed, snow on the heights, bare rock where steep, scree
    // on the slopes under it, rock slabs showing through the grass
    let mut shingle = SurfaceRule::new(13, 13);
    shingle.min_y = Some(sea - 2);
    shingle.max_y = Some(sea + 1);
    let mut bed = SurfaceRule::new(1, 1);
    bed.min_depth = Some(3);
    let mut snow = SurfaceRule::new(1, 1);
    snow.min_y = Some(sea + 52);
    snow.y_jitter = Some(NoiseTerm::new(64.0, 6.0, 2));
    snow.y_blend = Some(10.0);
    snow.snow_layer = true;
    let mut rock = SurfaceRule::new(1, 1);
    rock.min_slope = Some(1.1);
    let mut scree = SurfaceRule::new(13, 1);
    scree.min_slope = Some(0.6);
    scree.max_slope = Some(1.1);
    scree.depth = Some(2);
    let mut slabs = SurfaceRule::new(1, 1);
    slabs.noise = Some(RuleNoise { scale: 26.0, octaves: 2, threshold: 0.35, above: true });
    b.surface_rules = vec![shingle, bed, snow, rock, scree, slabs];
    b.decorator.tree_attempts = -999.0;
    b.decorator.grass_attempts = 5.0;
    b.decorator.flower_attempts = 1.0;
    b.spawns.creatures = vec![SpawnEntry::new("Sheep", 10, 2, 4), SpawnEntry::new("Wolf", 4, 2, 4)];
    {
        // sparse conifers: a narrow spruce with a bare foot, a tall pine with a short crown, a dead snag now and then
        let mut spruce = CustomTree::new("tarn_spruce", TreeBase::Spruce);
        spruce.weight = 3;
        spruce.height = Some([7, 11]);
        spruce.radius = Some([1, 2]);
        spruce.bare = Some([2, 3]);
        let mut pine = CustomTree::new("wind_pine", TreeBase::Pine);
        pine.weight = 2;
        pine.height = Some([9, 14]);
        pine.crown = Some([2, 3]);
        let mut snag = CustomTree::new("snag", TreeBase::DeadTree);
        snag.weight = 0;
        snag.log = Some(BlockState { id: 17, meta: 1 });
        let d = deco(&mut b);
        d.custom_trees = vec![spruce, pine, snag];
        let mut lone = rule(FeatureKind::Tree, 1.0);
        lone.on = vec![2];
        lone.slope_max = Some(2);
        lone.max_y = Some(sea + 40);
        lone.y_blend = 12.0;
        lone.density = Some(DensityNoise { scale: 140.0, octaves: 2, cutoff: -0.2, soft: 0.6 });
        let mut snags = rule(FeatureKind::Tree, 0.15);
        snags.tree = Some("snag".into());
        d.features = vec![lone, snags, rule(FeatureKind::Fern, 2.0)];
    }
    g.band_biomes.push(b);
    // the rocks, on the rims and shores and never in the water: big stone erratics and cobble scree blocks on the high ground, mossy boulders on the
    // shore line
    let dry = |f: &mut Formation, lo: f32, hi: Option<f32>| f.filter.ground_y = Some(DistRange { min: Some(sea as f32 + lo), max: hi.map(|h| sea as f32 + h) });
    let mut mossy = boulders("Shore boulders", 24, 0.4, [1.5, 3.0], 48, id);
    dry(&mut mossy, 1.0, Some(8.0));
    let mut erratics = boulders("Erratics", 28, 0.5, [2.0, 4.5], 1, id);
    dry(&mut erratics, 4.0, None);
    let mut scree = boulders("Scree blocks", 16, 0.55, [1.0, 2.2], 4, id);
    dry(&mut scree, 3.0, None);
    g.formations.extend([erratics, scree, mossy]);
    // the region: one bowl of 760 to 1040 blocks across with the lake in its floor; the rivers keep out of it
    let mut r = RegionDef::new("Alpine Tarns", RegionInterior::Rings { rings: vec![RingBand { biome: id, from: 0.0, to: 1.0 }], wobble: 0.0 });
    r.spacing = 3072;
    r.chance = 0.7;
    r.radius = [380.0, 520.0];
    r.wobble = Wobble { scale: 448.0, amount: 0.2 };
    r.edge = 96;
    r.allow = RegionAllow { land_fraction_min: 0.8, ..RegionAllow::default() };
    r.rivers = RiverMode::Avoid;
    g.layers.regions.push(r);
    id
}

/// Maple Ridges: long winding ridges under an autumn canopy (the foliage colour turns every oak leaf red-orange), dark-trunked maples, amber
/// birches, pumpkins, mushrooms and fallen logs.
fn maple_ridges(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let mut b = biome(id, "maple_ridges", "Maple Ridges", BiomeKind::Forest, 0.6, 0.7, 2, 3, 0xB9A54A, 0xD4622B);
    b.base_height = Some(0.35);
    b.height_variation = Some(0.2);
    blend(&mut b, 32);
    let mut ridges = layer(LayerKind::Noise { shape: NoiseShape::Ridged, scale: 170.0, octaves: 2, amplitude: 20.0, warp: 45.0 }, "Ridges");
    ridges.salt = Some(103);
    b.layers = vec![ridges, layer(LayerKind::Noise { shape: NoiseShape::Billow, scale: 60.0, octaves: 2, amplitude: 4.0, warp: 0.0 }, "Knolls")];
    let mut rock = SurfaceRule::new(1, 1);
    rock.min_slope = Some(1.4);
    let mut litter = SurfaceRule::new(3, 3);
    litter.noise = Some(RuleNoise { scale: 18.0, octaves: 2, threshold: 0.45, above: true });
    b.surface_rules = vec![rock, litter];
    b.decorator.tree_attempts = 9.0;
    b.decorator.grass_attempts = 3.0;
    b.decorator.flower_attempts = 1.0;
    b.decorator.mushroom_attempts = 2.0;
    b.spawns.creatures.push(SpawnEntry::new("Wolf", 4, 2, 4));
    {
        // (oak leaves take the biome's foliage colour; birch leaves have a fixed green, so the amber birch wears oak leaves)
        let mut maple = CustomTree::new("maple", TreeBase::Oak);
        maple.weight = 4;
        maple.height = Some([5, 8]);
        maple.log = Some(BlockState { id: 17, meta: 1 });
        maple.leaf_radius = Some(3);
        let mut birch = CustomTree::new("amber_birch", TreeBase::Birch);
        birch.weight = 3;
        birch.height = Some([6, 9]);
        birch.leaves = Some(BlockState { id: 18, meta: 0 });
        let mut log = CustomTree::new("fallen_maple", TreeBase::FallenLog);
        log.weight = 0;
        log.log = Some(BlockState { id: 17, meta: 1 });
        let d = deco(&mut b);
        d.trees = trees(&[(TreeKind::Oak, 3), (TreeKind::BigOak, 1)]);
        d.custom_trees = vec![maple, birch, log];
        let mut logs = rule(FeatureKind::Tree, 0.6);
        logs.tree = Some("fallen_maple".into());
        d.features = vec![rule(FeatureKind::Fern, 3.0), rule(FeatureKind::BrownMushroom, 1.0), rule(FeatureKind::Pumpkin, 0.25), logs];
    }
    g.band_biomes.push(b);
    g.formations.push(boulders("Ridge boulders", 24, 0.4, [1.5, 3.0], 48, id));
    variant(g, id, 6.0, vec![4]);
    id
}

/// Terraced Hills: bright green hills snapped into 4-block steps with bare earth risers; shrub thickets, tall grass and melons on the treads, a
/// lone jungle tree here and there.
fn terraced_hills(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let mut b = biome(id, "terraced_hills", "Terraced Hills", BiomeKind::Jungle, 1.0, 0.9, 2, 3, 0x62C24A, 0x3FA62E);
    b.base_height = Some(0.4);
    b.height_variation = Some(0.15);
    blend(&mut b, 32);
    let mut hills = layer(LayerKind::Noise { shape: NoiseShape::Billow, scale: 150.0, octaves: 2, amplitude: 24.0, warp: 30.0 }, "Hills");
    hills.salt = Some(104);
    b.layers = vec![hills, layer(LayerKind::Terraces(Terraces { step: 4.0, smoothness: 0.2 }), "Terraces")];
    // the risers: bare earth, rock where a step is a wall
    let mut wall = SurfaceRule::new(1, 1);
    wall.min_slope = Some(2.5);
    let mut riser = SurfaceRule::new(3, 3);
    riser.min_slope = Some(0.9);
    b.surface_rules = vec![wall, riser];
    b.decorator.tree_attempts = -999.0;
    b.decorator.grass_attempts = 12.0;
    b.decorator.flower_attempts = 2.0;
    b.decorator.sugarcane_attempts = 4.0;
    b.decorator.place_lakes = true;
    b.spawns.creatures = vec![SpawnEntry::new("Chicken", 10, 2, 4), SpawnEntry::new("Pig", 6, 2, 4)];
    b.spawns.monsters.push(SpawnEntry::new("Ocelot", 2, 1, 1));
    {
        let mut bush = CustomTree::new("hill_shrub", TreeBase::JungleBush);
        bush.weight = 0;
        let d = deco(&mut b);
        d.trees = trees(&[(TreeKind::Jungle, 3), (TreeKind::Oak, 1)]);
        d.custom_trees = vec![bush];
        // thickets on the flat treads only, in patches
        let mut thickets = rule(FeatureKind::Tree, 7.0);
        thickets.tree = Some("hill_shrub".into());
        thickets.slope_max = Some(1);
        thickets.density = Some(DensityNoise { scale: 48.0, octaves: 1, cutoff: -0.3, soft: 0.3 });
        let mut shade = rule(FeatureKind::Tree, 0.5);
        shade.slope_max = Some(1);
        d.features = vec![thickets, shade, rule(FeatureKind::Fern, 4.0), rule(FeatureKind::Melon, 0.3), rule(FeatureKind::WaterLake, 0.3)];
    }
    g.band_biomes.push(b);
    variant(g, id, 5.0, vec![21]);
    id
}

/// The rock of the Red Arches: hardened clay with orange and red seams and a thin white one.
fn red_rock(sea: i32) -> Strata {
    let mut s = Strata::new(vec![
        StrataBand::new(172, 0, 4),
        StrataBand::new(159, 1, 2),
        StrataBand::new(172, 0, 3),
        StrataBand::new(159, 14, 1),
        StrataBand::new(159, 1, 3),
        StrataBand::new(159, 0, 1),
    ]);
    s.min_y = Some(sea - 10);
    s.wobble = Some(NoiseTerm::new(96.0, 2.0, 2));
    s
}

/// Red Arches: red slickrock with districts of thin winding rock fins, free-standing arches, balanced rocks and rock domes; sand in the flats, a
/// river in a small canyon.
fn red_arches(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let sea = g.terrain.sea_level;
    let mut b = biome(id, "red_arches", "Red Arches", BiomeKind::Desert, 1.6, 0.0, 172, 172, 0xBFB755, 0xAEA42A);
    b.rainy = false;
    b.base_height = Some(0.3);
    b.height_variation = Some(0.05);
    blend(&mut b, 32);
    // the fins: a wall wherever a warped noise crosses zero, in some districts only
    let mut fins = layer(
        LayerKind::Curve {
            input: CurveSource::Noise { scale: 70.0, octaves: 2, warp: 40.0 },
            points: pts(&[(-1.0, 0.0), (-0.08, 0.0), (-0.03, 18.0), (0.03, 18.0), (0.08, 0.0), (1.0, 0.0)]),
            smooth: false,
        },
        "Rock fins",
    );
    fins.masks = vec![LayerMask::Noise { scale: 400.0, octaves: 2, threshold: 0.0, fade: 0.3, salt: Some(108) }];
    fins.salt = Some(107);
    b.layers = vec![layer(LayerKind::Noise { shape: NoiseShape::Billow, scale: 200.0, octaves: 2, amplitude: 5.0, warp: 0.0 }, "Slickrock"), fins];
    b.strata = vec![red_rock(sea)];
    // sand lies in the flats, a gravel bed under the river
    let mut bed = SurfaceRule::new(13, 13);
    bed.min_depth = Some(1);
    let mut sand = SurfaceRule::new(12, 12);
    sand.noise = Some(RuleNoise { scale: 48.0, octaves: 2, threshold: 0.0, above: true });
    sand.max_slope = Some(0.5);
    sand.depth = Some(2);
    b.surface_rules = vec![bed, sand];
    b.decorator.tree_attempts = -999.0;
    b.decorator.dead_bush_attempts = 3.0;
    b.decorator.cactus_attempts = 0.5;
    b.spawns.creatures = Vec::new();
    {
        let mut snag = CustomTree::new("desert_snag", TreeBase::DeadTree);
        snag.soil = vec![172, 12];
        let d = deco(&mut b);
        d.custom_trees = vec![snag];
        let mut snags = rule(FeatureKind::Tree, 0.2);
        snags.tree = Some("desert_snag".into());
        d.features = vec![snags];
    }
    g.band_biomes.push(b);
    let rock = || FormationMaterial::Strata(red_rock(sea));
    let mut arch = Formation::new(FormationKind::Arch);
    arch.name = "Arches".into();
    arch.spacing = 96;
    arch.chance = 0.5;
    arch.radius = [2.0, 3.5];
    arch.span = [10.0, 22.0];
    arch.height = [12.0, 24.0];
    arch.material = rock();
    arch.filter = only_in(id);
    let mut balanced = Formation::new(FormationKind::Hoodoo);
    balanced.name = "Balanced rocks".into();
    balanced.spacing = 72;
    balanced.chance = 0.35;
    balanced.radius = [2.0, 3.5];
    balanced.height = [6.0, 12.0];
    balanced.neck = 0.4;
    balanced.material = rock();
    balanced.filter = only_in(id);
    let mut domes = boulders("Rock domes", 40, 0.4, [3.0, 6.0], 172, id);
    domes.height = [3.0, 7.0];
    g.formations.extend([arch, balanced, domes]);
    g.layers.biome_rivers.push(BiomeRivers { biome: id, rivers: RiverMode::Canyon, width: Some(18.0), depth: Some(-5.0) });
    variant(g, id, 5.0, vec![2]);
    id
}

/// Basalt Shore: on some cool coasts the beach is a field of black columns stepping down into the sea, with more columns standing in the water.
/// Basalt is black stained clay (159:15) flecked with grey (159:7).
fn basalt_shore(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let sea = g.terrain.sea_level;
    let mut b = biome(id, "basalt_shore", "Basalt Shore", BiomeKind::StoneBeach, 0.5, 0.6, 1, 1, 0x7FA86B, 0x5F9550);
    b.colors.water = 0x2B5C7A;
    b.base_height = Some(0.1);
    b.height_variation = Some(0.05);
    blend(&mut b, 24);
    // the ground climbs from the water in a few rises; a small-celled noise snapped to 2-block steps makes the column tops
    let mut rise = layer(LayerKind::Curve { input: CurveSource::OceanDistance { cap: 40.0 }, points: pts(&[(0.0, -3.0), (4.0, 1.0), (10.0, 4.0), (20.0, 8.0), (40.0, 9.0)]), smooth: false }, "Rise from the sea");
    rise.salt = Some(105);
    let mut cells = layer(LayerKind::Noise { shape: NoiseShape::Plain, scale: 16.0, octaves: 1, amplitude: 3.0, warp: 0.0 }, "Column cells");
    cells.salt = Some(106);
    b.layers = vec![rise, cells, layer(LayerKind::Terraces(Terraces { step: 2.0, smoothness: 0.0 }), "Column steps")];
    // gravel on the sea floor, grey flecks on some column tops, black everywhere else
    let mut floor = SurfaceRule::new(13, 13);
    floor.min_depth = Some(2);
    let mut grey = SurfaceRule::new(159, 159);
    grey.top_meta = Some(7);
    grey.filler_meta = Some(15);
    grey.depth = Some(6);
    grey.noise = Some(RuleNoise { scale: 6.0, octaves: 1, threshold: 0.2, above: true });
    let mut black = SurfaceRule::new(159, 159);
    black.top_meta = Some(15);
    black.filler_meta = Some(15);
    black.depth = Some(6);
    b.surface_rules = vec![floor, grey, black];
    let mut strata = Strata::new(vec![StrataBand::new(159, 15, 7), StrataBand::new(159, 7, 1)]);
    strata.min_y = Some(sea - 12);
    b.strata = vec![strata];
    b.decorator.tree_attempts = -999.0;
    b.spawns = super::kit::spawns(false);
    g.band_biomes.push(b);
    g.layers.shore_variants.push(ShoreVariant {
        replaces: vec![16],
        parents: vec![3, 4, 5, 19],
        segment: ShoreSegment { scale: 520.0, threshold: 0.4, taper: 0.12 },
        only_behind: true,
        ..ShoreVariant::new(id, [18.0, 28.0])
    });
    // columns in the water off the shore
    let mut columns = Formation::new(FormationKind::Pillar);
    columns.name = "Sea columns".into();
    columns.spacing = 24;
    columns.chance = 0.5;
    columns.radius = [1.5, 3.0];
    columns.height = [2.0, 7.0];
    columns.height_from = HeightFrom::Sea;
    columns.taper = Some(0.0);
    columns.noise = None;
    columns.material = FormationMaterial::Block { block: 159, meta: 15 };
    columns.filter = FormationFilter {
        distance: vec![DistanceCond { to: DistanceTarget::Ids(vec![id]), min: None, max: Some(40.0) }],
        depth: Some(DistRange { min: Some(1.0), max: Some(10.0) }),
        ..FormationFilter::default()
    };
    g.formations.push(columns);
    id
}

/// Fungal Hollow: damp hollows and hummocks under big oaks, mycelium in patches, mushrooms everywhere and giant ones taller than the trees.
fn fungal_hollow(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let mut b = biome(id, "fungal_hollow", "Fungal Hollow", BiomeKind::Forest, 0.7, 0.9, 2, 3, 0x4F7A3C, 0x3E6B33);
    b.colors.water = 0x3D5A66;
    b.base_height = Some(0.08);
    b.height_variation = Some(0.1);
    blend(&mut b, 24);
    let mut hollows =
        layer(LayerKind::Curve { input: CurveSource::Noise { scale: 90.0, octaves: 2, warp: 20.0 }, points: pts(&[(-1.0, -5.0), (-0.3, -2.0), (0.2, 2.0), (1.0, 7.0)]), smooth: true }, "Hollows and hummocks");
    hollows.salt = Some(109);
    b.layers = vec![hollows];
    let mut mycelium = SurfaceRule::new(110, 3);
    mycelium.noise = Some(RuleNoise { scale: 24.0, octaves: 2, threshold: 0.25, above: true });
    mycelium.max_slope = Some(0.8);
    b.surface_rules = vec![mycelium];
    b.decorator.tree_attempts = 5.0;
    b.decorator.grass_attempts = 3.0;
    b.decorator.mushroom_attempts = 8.0;
    b.decorator.huge_mushroom_attempts = 1.0;
    b.decorator.lily_pad_attempts = 1.0;
    b.spawns.creatures.push(SpawnEntry::new("MushroomCow", 3, 2, 4));
    b.spawns.monsters.push(SpawnEntry::new("Witch", 1, 1, 1));
    {
        let mut red = CustomTree::new("giant_red", TreeBase::HugeMushroom);
        red.weight = 2;
        red.height = Some([7, 11]);
        red.variant = Some(MushroomVariant::Red);
        let mut brown = CustomTree::new("giant_brown", TreeBase::HugeMushroom);
        brown.weight = 2;
        brown.height = Some([6, 10]);
        brown.variant = Some(MushroomVariant::Brown);
        let mut log = CustomTree::new("rotting_log", TreeBase::FallenLog);
        log.weight = 0;
        let d = deco(&mut b);
        d.trees = trees(&[(TreeKind::BigOak, 2), (TreeKind::Swamp, 2)]);
        d.custom_trees = vec![red, brown, log];
        let mut logs = rule(FeatureKind::Tree, 0.8);
        logs.tree = Some("rotting_log".into());
        d.features = vec![rule(FeatureKind::BrownMushroom, 4.0), rule(FeatureKind::RedMushroom, 3.0), rule(FeatureKind::HugeMushroom, 1.5), rule(FeatureKind::Fern, 4.0), logs];
    }
    g.band_biomes.push(b);
    g.formations.push(boulders("Mossy stones", 28, 0.4, [1.0, 2.5], 48, id));
    variant(g, id, 7.0, vec![4, 6]);
    id
}

/// Dune Sea: tall winding dunes with sandstone outcrops; here and there a hollow reaches the water and holds an oasis of grass, reeds and palms.
fn dune_sea(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let sea = g.terrain.sea_level;
    let mut b = biome(id, "dune_sea", "Dune Sea", BiomeKind::Desert, 2.0, 0.0, 12, 12, 0x9DBF4F, 0x7DB03A);
    b.colors.water = 0x3FB6C8;
    b.rainy = false;
    b.base_height = Some(0.3);
    b.height_variation = Some(0.03);
    blend(&mut b, 32);
    // the oases first (a hollow to below the sea level where the noise is lowest), then the dunes, which stay out of the hollows
    let mut oases = layer(
        LayerKind::Curve { input: CurveSource::Noise { scale: 300.0, octaves: 1, warp: 40.0 }, points: pts(&[(-1.0, -15.0), (-0.75, -12.0), (-0.58, -4.0), (-0.48, 0.0), (1.0, 0.0)]), smooth: true },
        "Oasis hollows",
    );
    oases.salt = Some(110);
    let mut dunes = layer(LayerKind::Noise { shape: NoiseShape::Ridged, scale: 96.0, octaves: 2, amplitude: 14.0, warp: 36.0 }, "Dunes");
    dunes.masks = vec![height_mask(sea as f32 + 3.0, 10_000.0, 4.0)];
    dunes.salt = Some(111);
    b.layers = vec![oases, dunes, layer(LayerKind::Noise { shape: NoiseShape::Billow, scale: 32.0, octaves: 2, amplitude: 2.0, warp: 0.0 }, "Ripples")];
    // a clay pool floor, grass round the water, sandstone where a dune face is steep
    let mut pool = SurfaceRule::new(12, 12);
    pool.min_depth = Some(1);
    pool.under_water = Some(UnderWater { block: 82, meta: 0 });
    let mut green = SurfaceRule::new(2, 3);
    green.min_y = Some(sea);
    green.max_y = Some(sea + 2);
    let mut outcrop = SurfaceRule::new(24, 24);
    outcrop.min_slope = Some(1.3);
    b.surface_rules = vec![pool, green, outcrop];
    b.decorator.tree_attempts = -999.0;
    b.decorator.dead_bush_attempts = 1.0;
    b.decorator.cactus_attempts = 1.0;
    b.decorator.sugarcane_attempts = 6.0;
    b.spawns = super::kit::spawns(false);
    {
        // the palm: a thin jungle tree without vines or cocoa
        let mut palm = CustomTree::new("palm", TreeBase::Jungle);
        palm.height = Some([7, 11]);
        palm.vines = Some(false);
        let d = deco(&mut b);
        d.custom_trees = vec![palm];
        let mut palms = rule(FeatureKind::Tree, 4.0);
        palms.tree = Some("palm".into());
        palms.on = vec![2];
        palms.max_y = Some(sea + 4);
        let mut tufts = rule(FeatureKind::Grass, 6.0);
        tufts.on = vec![2];
        d.features = vec![palms, tufts];
    }
    g.band_biomes.push(b);
    let mut rocks = boulders("Sandstone outcrops", 40, 0.35, [2.0, 5.0], 24, id);
    rocks.filter.ground_y = Some(DistRange { min: Some(sea as f32 + 4.0), max: None });
    g.formations.push(rocks);
    // no river strip through the dunes: the water is in the oases
    g.layers.biome_rivers.push(BiomeRivers { biome: id, rivers: RiverMode::Avoid, width: None, depth: None });
    variant(g, id, 4.0, vec![2]);
    id
}

/// Ice Needles: a snowfield of drifts and bare ice, a few ice towers and a crowd of small spikes round them, a frosted spruce now and then.
fn ice_needles(g: &mut GenConfig, ids: &mut Ids) -> i32 {
    let id = ids.take();
    let mut b = biome(id, "ice_needles", "Ice Needles", BiomeKind::Ice, 0.0, 0.5, 80, 3, 0x80B497, 0x60A17B);
    b.snowy = true;
    b.colors.sky = 0xC8D8F0;
    b.base_height = Some(0.12);
    b.height_variation = Some(0.08);
    blend(&mut b, 24);
    b.layers = vec![layer(LayerKind::Noise { shape: NoiseShape::Billow, scale: 110.0, octaves: 2, amplitude: 4.0, warp: 20.0 }, "Snow drifts")];
    let mut sheet = SurfaceRule::new(79, 79);
    sheet.noise = Some(RuleNoise { scale: 30.0, octaves: 2, threshold: 0.5, above: true });
    sheet.max_slope = Some(0.3);
    sheet.depth = Some(2);
    b.surface_rules = vec![sheet];
    b.decorator.tree_attempts = -999.0;
    b.spawns = super::kit::spawns(false);
    {
        let mut spruce = CustomTree::new("frost_spruce", TreeBase::Spruce);
        spruce.soil = vec![80, 2, 3];
        let d = deco(&mut b);
        d.custom_trees = vec![spruce];
        let mut lone = rule(FeatureKind::Tree, 0.2);
        lone.tree = Some("frost_spruce".into());
        d.features = vec![lone];
    }
    g.band_biomes.push(b);
    let ice = FormationMaterial::Block { block: 79, meta: 0 };
    let mut towers = Formation::new(FormationKind::Spire);
    towers.name = "Ice towers".into();
    towers.spacing = 48;
    towers.chance = 0.45;
    towers.radius = [2.5, 5.0];
    towers.height = [22.0, 48.0];
    towers.material = ice.clone();
    towers.filter = only_in(id);
    let mut spikes = Formation::new(FormationKind::Spire);
    spikes.name = "Ice spikes".into();
    spikes.spacing = 16;
    spikes.chance = 0.6;
    spikes.radius = [1.0, 2.0];
    spikes.height = [5.0, 12.0];
    spikes.material = ice;
    spikes.filter = only_in(id);
    g.formations.extend([towers, spikes, boulders("Snow mounds", 24, 0.4, [2.0, 4.0], 80, id)]);
    variant(g, id, 5.0, vec![12]);
    id
}
