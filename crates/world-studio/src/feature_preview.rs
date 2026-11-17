//! The live 3D preview of the feature builder (`features_ui.rs`): a few sample copies of the feature being edited, built by the real shape engine
//! (`mc_core::custom_feature::sample`, the copies of the `grow_samples` hook) and written into the block preview's small world
//! (`block_preview.rs`) the way the generator paints them: the anchor from the sink (or the floating height), a cave ceiling copy upside down,
//! the replace rule against the ground, the foot rooting. The ground matches the placement: a grass plate, a sand floor under water (the sea
//! floor, or `water: only`), a stone cave floor, or a stone ceiling the copies hang from.
//!
//! Not shown: clusters (one copy per sample), biomes, slope and y range tests (a sample always stands), and a floating copy hangs at most
//! `MAX_LIFT` blocks up (so the framing stays on the copy).

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use mc_core::custom_feature::{sample, writable, FeatureGrid, Sample};
use mc_worldgen_config::custom_features::{CustomFeature, Placement, Replace, Water, Where};

use crate::block_preview::{Ground, Preview, Scene, Stage, Z0};

/// Sample copies in a row.
pub const SAMPLES: usize = 4;
/// Blocks of grass between two copies.
const GAP: i32 = 3;
/// The plate round the copies.
const MARGIN: i32 = 4;
/// The highest a floating copy hangs in the preview.
pub const MAX_LIFT: i32 = 24;

/// The ground of the preview for a placement.
pub fn ground_of(pl: &Placement) -> Ground {
    match pl.place {
        Where::CaveFloor => Ground::CaveFloor,
        Where::CaveCeiling => Ground::CaveCeiling,
        _ if pl.effective_water() == Water::Only => {
            // the middle of the allowed depths, 1 to 12 layers
            Ground::Water(((pl.water_depth[0] + pl.water_depth[1]) / 2).clamp(1, 12))
        }
        _ => Ground::Grass,
    }
}

/// The x and z extent of a copy's blocks round its anchor (`None`: an empty copy).
fn extent(g: &FeatureGrid) -> Option<([i32; 2], [i32; 2])> {
    g.blocks().fold(None, |acc, (x, _, z, _, _)| {
        let ([x0, x1], [z0, z1]) = acc.unwrap_or(([x, x], [z, z]));
        Some(([x0.min(x), x1.max(x)], [z0.min(z), z1.max(z)]))
    })
}

/// Writes a copy at the anchor `(wx, ay, wz)` like the generator's paint: cells the replace rule refuses are skipped, the lowest cell of each
/// column is extended `foot` blocks down (up for a hanging copy) over air and water. Returns the blocks written.
fn paint_copy(st: &mut Stage, f: &CustomFeature, grid: &FeatureGrid, wx: i32, ay: i32, wz: i32, flip: bool) -> usize {
    let rule = f.placement.replace;
    let foot = if f.placement.place == Where::Floating { 0 } else { f.placement.foot };
    let mut seen = HashSet::new();
    let mut n = 0;
    // the cells run from the lowest layer up: the first cell of a column is its lowest
    for (lx, ly, lz, b, m) in grid.blocks() {
        let (x, z) = (wx + lx, wz + lz);
        let y = if flip { ay - ly } else { ay + ly };
        let first = seen.insert((lx, lz));
        if !(0..256).contains(&y) || !writable(st.get(x, y, z).0 as u8, rule) {
            continue;
        }
        if st.set(x, y, z, b as i32, m as i32) {
            n += 1;
        }
        if first && foot > 0 {
            let dir = if flip { 1 } else { -1 };
            for k in 1..=foot {
                let yy = y + dir * k;
                if !(0..256).contains(&yy) || !writable(st.get(x, yy, z).0 as u8, Replace::Soft) {
                    break;
                }
                st.set(x, yy, z, b as i32, m as i32);
            }
        }
    }
    n
}

/// The stage with `samples` copies of `f` in a row (from the preview seed `seed`) and how many built a block.
pub fn build_stage(f: &CustomFeature, seed: i64, samples: usize) -> (Stage, usize) {
    let n = samples.clamp(1, 5);
    let ground = ground_of(&f.placement);
    let copies: Vec<Sample> = (0..n).map(|k| sample(f, seed as u64, k)).collect();
    let ext: Vec<([i32; 2], [i32; 2])> = copies.iter().map(|s| extent(&s.grid).unwrap_or(([0, 0], [0, 0]))).collect();
    let total: i32 = ext.iter().map(|(x, _)| x[1] - x[0] + 1).sum::<i32>() + GAP * (n as i32 - 1);
    // the anchors in a row along x, round x = Z0
    let mut cursor = Z0 - total / 2;
    let mut anchors = Vec::with_capacity(n);
    for (x, _) in &ext {
        anchors.push(cursor - x[0]);
        cursor += x[1] - x[0] + 1 + GAP;
    }
    let (z_lo, z_hi) = ext.iter().fold((-MARGIN, MARGIN), |(a, b), (_, z)| (a.min(z[0] - MARGIN), b.max(z[1] + MARGIN)));
    let mut st = Stage::new(ground, [Z0 - total / 2 - MARGIN, cursor - GAP + MARGIN - 1], [Z0 + z_lo, Z0 + z_hi]);
    let floor = st.floor;
    let mut grew = 0;
    for (s, &wx) in copies.iter().zip(&anchors) {
        // the generator's anchors: a floor copy's layer 0 is `ground + 1 - sink` (here the floor), a hanging copy's is `top air + sink`
        let (ay, flip) = match (f.placement.place, ground) {
            (Where::Floating, Ground::Water(d)) => (floor + d - 1 + s.lift.min(MAX_LIFT), false),
            (Where::Floating, _) => (floor - 1 + s.lift.min(MAX_LIFT), false),
            (_, Ground::CaveCeiling) => (st.ceiling() - 1 + s.sink, true),
            _ => (floor - s.sink, false),
        };
        if !flip {
            st.top = st.top.max(ay + mc_worldgen_config::custom_features::FEATURE_Y_CELLS + 2);
        }
        if paint_copy(&mut st, f, &s.grid, wx, ay, Z0, flip) > 0 {
            grew += 1;
        }
    }
    (st, grew)
}

/// Grows `samples` copies of `f` on the ground of its placement and meshes them.
pub fn grow_scene(f: &CustomFeature, seed: i64, samples: usize) -> Scene {
    let n = samples.clamp(1, 5);
    let (st, grew) = build_stage(f, seed, n);
    st.into_scene(n, grew)
}

/// The feature panel: the block preview of one feature.
#[derive(Default)]
pub struct FeaturePreview {
    pub view: Preview,
}

impl FeaturePreview {
    /// Draws the panel for `f`.
    pub fn show(&mut self, ui: &mut egui::Ui, f: &CustomFeature) {
        let key = serde_json::to_string(f).map_err(|e| e.to_string());
        self.view.show(ui, "feature-preview", key, "built no block", &mut |seed| grow_scene(f, seed, SAMPLES));
    }
}

/// The panel of the feature with this id, kept in egui's memory between frames.
pub fn panel(ui: &mut egui::Ui, id: egui::Id, f: &CustomFeature) {
    let state: Arc<Mutex<FeaturePreview>> = ui.data_mut(|d| d.get_temp_mut_or_insert_with(id, || Arc::new(Mutex::new(FeaturePreview::default()))).clone());
    let guard = state.lock();
    if let Ok(mut p) = guard {
        p.show(ui, f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_worldgen_config::custom_features::{presets, MixEntry, PrimKind, Primitive, FeatureVariant, Variation};

    /// A feature of one cobblestone box `w x h x w`, no variation.
    fn cube(w: f32, h: f32) -> CustomFeature {
        let mut p = Primitive::new(PrimKind::Cuboid);
        p.size = [[w; 2], [h; 2], [w; 2]];
        // (cells are centred on whole numbers and a size is a strict full extent: centre (h - 1) / 2 fills the layers 0..h)
        p.offset = [[0.0; 2], [(h - 1.0) / 2.0; 2], [0.0; 2]];
        p.noise = 0.0;
        p.material = vec![MixEntry::new(4, 0, 1.0)];
        let mut f = CustomFeature::new();
        f.variants = vec![FeatureVariant::new(vec![p])];
        f.variation = Variation { rotate: false, mirror: false, scale: [1.0, 1.0], erosion: 0.0 };
        f.placement.sink = [0, 0];
        f
    }

    /// The cells of block `id` in the stage's box.
    fn cells(st: &mut Stage, id: i32) -> Vec<(i32, i32, i32)> {
        let mut out = Vec::new();
        for x in st.x[0]..=st.x[1] {
            for z in st.z[0]..=st.z[1] {
                for y in 0..128 {
                    if st.get(x, y, z).0 == id {
                        out.push((x, y, z));
                    }
                }
            }
        }
        out
    }

    #[test]
    fn the_ground_follows_the_placement() {
        let mut pl = Placement::default();
        assert_eq!(ground_of(&pl), Ground::Grass);
        pl.place = Where::SeaFloor;
        assert!(matches!(ground_of(&pl), Ground::Water(d) if (1..=12).contains(&d)));
        pl.place = Where::Surface;
        pl.water = Water::Only;
        pl.water_depth = [2, 4];
        assert_eq!(ground_of(&pl), Ground::Water(3));
        pl.place = Where::CaveFloor;
        assert_eq!(ground_of(&pl), Ground::CaveFloor);
        pl.place = Where::CaveCeiling;
        assert_eq!(ground_of(&pl), Ground::CaveCeiling);
        pl.place = Where::Floating;
        pl.water = Water::Avoid;
        assert_eq!(ground_of(&pl), Ground::Grass);
    }

    #[test]
    fn every_preset_grows_its_samples_on_its_ground() {
        for (id, f) in presets() {
            let sc = grow_scene(&f, 3, SAMPLES);
            assert_eq!(sc.samples, SAMPLES, "{id}");
            assert!(sc.grew >= 1, "{id}: nothing built");
            assert!(!sc.quads.is_empty(), "{id}");
            assert_eq!(sc.ground, ground_of(&f.placement), "{id}");
            if matches!(sc.ground, Ground::Water(_)) {
                assert!(!sc.glass.is_empty(), "{id}: the water is drawn");
            }
        }
    }

    #[test]
    fn the_same_seed_is_the_same_scene_and_another_seed_is_not() {
        let (_, f) = presets().into_iter().next().unwrap();
        let (a, b, c) = (grow_scene(&f, 3, 3), grow_scene(&f, 3, 3), grow_scene(&f, 4, 3));
        assert_eq!(a.quads, b.quads);
        assert_ne!(a.quads, c.quads);
    }

    #[test]
    fn copies_stand_on_the_plate_in_a_row_apart() {
        let f = cube(3.0, 2.0);
        let (mut st, grew) = build_stage(&f, 1, 4);
        assert_eq!(grew, 4);
        let floor = st.floor;
        let cobble = cells(&mut st, 4);
        assert_eq!(cobble.len(), 4 * 3 * 3 * 2, "four 3 x 2 x 3 boxes");
        assert!(cobble.iter().all(|&(_, y, _)| y == floor || y == floor + 1), "sink 0: layer 0 is the first air layer");
        let mut xs: Vec<i32> = cobble.iter().map(|c| c.0).collect();
        xs.sort();
        xs.dedup();
        assert_eq!(xs.len(), 12, "the copies do not overlap");
        assert!(xs.windows(2).filter(|w| w[1] - w[0] > 1).all(|w| w[1] - w[0] == GAP + 1), "{xs:?}");
        // the plate reaches past the copies
        assert!(st.x[0] < xs[0] && st.x[1] > xs[11]);
    }

    #[test]
    fn a_sunk_copy_keeps_the_ground_unless_it_may_replace_it() {
        let mut f = cube(3.0, 2.0);
        f.placement.sink = [1, 1];
        let (mut st, _) = build_stage(&f, 1, 1);
        let floor = st.floor;
        assert!(cells(&mut st, 4).iter().all(|&(_, y, _)| y == floor), "the lower layer stays grass");
        f.placement.replace = Replace::Ground;
        let (mut st, _) = build_stage(&f, 1, 1);
        assert_eq!(cells(&mut st, 4).iter().filter(|c| c.1 == floor - 1).count(), 9);
    }

    #[test]
    fn a_ceiling_copy_hangs_upside_down_and_a_sea_floor_copy_stands_in_water() {
        let mut f = cube(3.0, 4.0);
        f.placement.place = Where::CaveCeiling;
        let (mut st, grew) = build_stage(&f, 1, 2);
        assert_eq!(grew, 2);
        let c = st.ceiling();
        let cobble = cells(&mut st, 4);
        assert!(!cobble.is_empty());
        assert!(cobble.iter().all(|&(_, y, _)| y < c && y >= c - 4), "hangs from the ceiling: {cobble:?}");
        let sc = st.into_scene(2, grew);
        assert_eq!(sc.ground, Ground::CaveCeiling);
        assert!(sc.lo[1] >= (c - 4) as f32, "no floor in the ceiling scene");

        f.placement.place = Where::SeaFloor;
        f.placement.water_depth = [6, 6];
        let (mut st, grew) = build_stage(&f, 1, 2);
        assert_eq!(grew, 2);
        let floor = st.floor;
        assert_eq!(cells(&mut st, 4).len(), 2 * 3 * 4 * 3, "the copy replaces the water");
        assert!(cells(&mut st, 9).iter().any(|&(_, y, _)| y == floor + 5), "water over the copies");
        assert!(cells(&mut st, 12).iter().all(|&(_, y, _)| y == floor - 1), "a sand floor");
        assert!(!cells(&mut st, 12).is_empty());
    }

    #[test]
    fn a_floating_copy_hangs_above_the_plate() {
        let mut f = cube(3.0, 2.0);
        f.placement.place = Where::Floating;
        f.placement.height = [6, 6];
        let (mut st, _) = build_stage(&f, 1, 1);
        let floor = st.floor;
        let cobble = cells(&mut st, 4);
        assert_eq!(cobble.len(), 18);
        assert!(cobble.iter().all(|&(_, y, _)| y == floor + 5 || y == floor + 6), "{cobble:?}");
    }

    #[test]
    fn the_panel_draws_headless() {
        let ctx = egui::Context::default();
        let (_, f) = presets().into_iter().next().unwrap();
        crate::ui_pages::test_frame(&ctx, |ui| panel(ui, egui::Id::new("fp"), &f));
        let state: Option<Arc<Mutex<FeaturePreview>>> = ctx.data_mut(|d| d.get_temp(egui::Id::new("fp")));
        let p = state.expect("the panel keeps its state");
        let p = p.lock().unwrap();
        assert_eq!(p.view.grown, 1);
        assert!(p.view.texture.is_some() && p.view.scene.grew >= 1);
    }
}
