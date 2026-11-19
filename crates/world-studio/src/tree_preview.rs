//! The live tree preview of the custom tree editor: a few sample trees of the tree being edited, grown by the real generator on the grass plate
//! of a [`Stage`] and drawn by the Studio's block preview (`block_preview.rs`: the debounce, "Another sample", the orbit camera, the rasteriser).
//! Every base works, the vanilla ones included: the samples go through `place_custom` like the decorator's trees (decorations included).

use std::sync::{Arc, Mutex};

use mc_core::tree_custom::place_custom_in;
use mc_jvm::JavaRandom;
use mc_worldgen_config::CustomTree;

use crate::block_preview::{Ground, Preview, Scene, Stage, Z0};

/// Sample trees in a row (3 to 5).
pub const SAMPLES: usize = 4;
/// Blocks between two sample trunks.
pub const SPACING: i32 = 20;
/// Half the side of a sample's grass plate.
const PLATE: i32 = SPACING / 2 + 3;

/// Grows `samples` trees of `tree` in a row on a grass plate, each from its own seed of `seed`, and meshes them.
pub fn grow_scene(tree: &CustomTree, seed: i64, samples: usize) -> Scene {
    let n = samples.clamp(1, 5) as i32;
    let xs: Vec<i32> = (0..n).map(|i| Z0 + SPACING * i - SPACING * (n - 1) / 2).collect();
    let mut st = Stage::new(Ground::Grass, [xs[0] - PLATE, xs[xs.len() - 1] + PLATE], [Z0 - PLATE, Z0 + PLATE]);
    let ty = st.floor;
    // a tree with its own soil list (sand, mycelium) stands on that soil, as the world would only grow it there
    if let Some(&soil) = tree.soil.first() {
        for bx in st.x[0]..=st.x[1] {
            for bz in st.z[0]..=st.z[1] {
                st.set(bx, ty - 1, bz, soil, 0);
            }
        }
    }
    let mut grew = 0;
    for (i, &x) in xs.iter().enumerate() {
        let rnd = JavaRandom::new(seed.wrapping_mul(7919).wrapping_add(i as i64 * 104_729 + 13));
        // (the preview has no biome: a snow cap that waits for a cold one is shown)
        if place_custom_in(&mut st.world, &rnd, tree, x, ty, Z0, true) {
            grew += 1;
        }
    }
    st.into_scene(n as usize, grew)
}

/// The tree panel: the block preview of one tree.
#[derive(Default)]
pub struct TreePreview {
    pub view: Preview,
}

impl TreePreview {
    /// Brings the samples up to date with `tree` at time `now` (seconds); true while a change still waits for the debounce.
    #[cfg(test)]
    pub fn sync(&mut self, tree: &CustomTree, now: f64) -> bool {
        let key = serde_json::to_string(tree).unwrap_or_default();
        self.view.sync(&key, now, &mut |seed| grow_scene(tree, seed, SAMPLES))
    }

    /// New seeds for the samples (grown at the next `sync`, without waiting).
    #[cfg(test)]
    pub fn reseed(&mut self) {
        self.view.reseed();
    }

    /// Draws the panel for `tree` (`Err`: why it cannot be shown).
    pub fn show(&mut self, ui: &mut egui::Ui, tree: Result<&CustomTree, String>) {
        match tree {
            Ok(t) => {
                let key = serde_json::to_string(t).unwrap_or_default();
                self.view.show(ui, "tree-preview", Ok(key), "found no room or ground to grow on", &mut |seed| grow_scene(t, seed, SAMPLES));
            }
            Err(e) => self.view.show(ui, "tree-preview", Err(e), "", &mut |_| Scene::default()),
        }
    }
}

/// The panel of the tree with this id, kept in egui's memory between frames.
pub fn panel(ui: &mut egui::Ui, id: egui::Id, tree: &serde_json::Value) {
    let state: Arc<Mutex<TreePreview>> = ui.data_mut(|d| d.get_temp_mut_or_insert_with(id, || Arc::new(Mutex::new(TreePreview::default()))).clone());
    // a tree the world refuses gets no preview (the world would not grow it): the first problem says why
    let parsed: Result<CustomTree, String> = serde_json::from_value::<CustomTree>(tree.clone()).map_err(|e| e.to_string()).and_then(|t| match t.problems().first() {
        Some((f, m)) => Err(format!("{f}: {m}")),
        None => Ok(t),
    });
    let guard = state.lock();
    if let Ok(mut p) = guard {
        p.show(ui, parsed.as_ref().map_err(String::clone));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block_preview::rasterize;
    use crate::model3d::BACKGROUND;
    use mc_worldgen_config::TreeBase;

    #[test]
    fn every_base_grows_samples_with_logs_and_leaves() {
        for b in mc_worldgen_config::TreeBase::ALL {
            let sc = grow_scene(&CustomTree::new("t", b), 5, 3);
            assert!(sc.grew >= 1, "{b:?}: nothing grew");
            assert!(sc.logs + sc.leaves > 0 || b == TreeBase::HugeMushroom, "{b:?}");
            assert!(!sc.quads.is_empty(), "{b:?}");
        }
    }

    #[test]
    fn a_tree_with_its_own_soil_grows_on_it_in_the_preview() {
        for soil in [12, 110] {
            let mut t = CustomTree::new("t", TreeBase::Oak);
            t.soil = vec![soil];
            let sc = grow_scene(&t, 5, 3);
            assert!(sc.grew >= 1, "soil {soil}: nothing grew");
        }
    }

    #[test]
    fn the_decorations_show_in_the_preview() {
        use mc_worldgen_config::{FallenLeaves, SnowDecor, SnowMode, TreeDecor, VineDecor};
        let plain = CustomTree::new("t", TreeBase::Spruce);
        let mut dec = plain.clone();
        dec.decor = Some(TreeDecor {
            snow: Some(SnowDecor { mode: SnowMode::Cold, chance: 1.0 }),
            fallen_leaves: Some(FallenLeaves::default()),
            vines: Some(VineDecor::default()),
            ..TreeDecor::default()
        });
        let (a, b) = (grow_scene(&plain, 5, 3), grow_scene(&dec, 5, 3));
        assert!(b.quads.len() > a.quads.len(), "{} against {}", b.quads.len(), a.quads.len());
        let white = |s: &Scene| s.quads.iter().filter(|q| q.rgb.iter().all(|c| *c > 0.85)).count();
        assert_eq!(white(&a), 0);
        assert!(white(&b) > 20, "the snow cap shows (a cold-only cap is drawn as if cold)");
    }

    #[test]
    fn the_same_seed_is_the_same_scene_and_another_seed_is_not() {
        let t = CustomTree::new("t", TreeBase::Shape);
        let (a, b, c) = (grow_scene(&t, 3, 3), grow_scene(&t, 3, 3), grow_scene(&t, 4, 3));
        assert_eq!(a.quads, b.quads);
        assert_ne!(a.quads, c.quads);
    }

    #[test]
    fn the_preview_regrows_after_the_debounce_and_not_before() {
        let mut p = TreePreview::default();
        let mut t = CustomTree::new("t", TreeBase::Shape);
        assert!(!p.sync(&t, 0.0));
        assert_eq!(p.view.grown, 1, "the first call grows at once");
        // unchanged: nothing
        assert!(!p.sync(&t, 1.0));
        assert_eq!(p.view.grown, 1);
        // a change waits for the debounce, and a further change restarts it
        t.height = Some([10, 12]);
        assert!(p.sync(&t, 2.0));
        assert!(p.sync(&t, 2.10));
        assert_eq!(p.view.grown, 1);
        t.height = Some([11, 13]);
        assert!(p.sync(&t, 2.20));
        assert!(p.sync(&t, 2.30), "the clock restarted with the new value");
        assert_eq!(p.view.grown, 1);
        assert!(!p.sync(&t, 2.40));
        assert_eq!(p.view.grown, 2);
        let tall = p.view.scene.hi[1];
        assert!(tall > 14.0, "{tall}");
        // another sample: the same tree, new seeds, grown without waiting
        let before = p.view.scene.quads.clone();
        p.reseed();
        assert!(!p.sync(&t, 3.0));
        assert_eq!(p.view.grown, 3);
        assert_ne!(p.view.scene.quads, before);
    }

    #[test]
    fn the_rasteriser_draws_the_trees_over_the_background() {
        let t = CustomTree::new("t", TreeBase::Shape);
        let sc = grow_scene(&t, 1, SAMPLES);
        let (w, h) = (160, 100);
        let px = rasterize(&sc, 0.35, 0.3, 1.0, w, h);
        assert_eq!(px.len(), w * h * 4);
        let bg = [BACKGROUND[0], BACKGROUND[1], BACKGROUND[2]];
        let at = |x: usize, y: usize| [px[(y * w + x) * 4], px[(y * w + x) * 4 + 1], px[(y * w + x) * 4 + 2]];
        assert_eq!(at(1, 1), bg, "the sky corner");
        let painted = (0..w * h).filter(|i| [px[i * 4], px[i * 4 + 1], px[i * 4 + 2]] != bg).count();
        assert!(painted > w * h / 6, "{painted} pixels of {}", w * h);
        // a green leaf pixel exists
        assert!((0..w * h).any(|i| px[i * 4 + 1] > px[i * 4] + 30 && px[i * 4 + 1] > px[i * 4 + 2] + 30));
    }

    #[test]
    fn the_panel_draws_headless_takes_the_wheel_and_declines_a_broken_tree() {
        let ctx = egui::Context::default();
        let mut p = TreePreview::default();
        let t = CustomTree::new("t", TreeBase::Oak);
        crate::ui_pages::test_frame(&ctx, |ui| p.show(ui, Ok(&t)));
        assert_eq!(p.view.grown, 1);
        assert!(p.view.texture.is_some() && p.view.scene.grew >= 1);
        let mut q = TreePreview::default();
        crate::ui_pages::test_frame(&ctx, |ui| q.show(ui, Err("bad".into())));
        assert_eq!(q.view.grown, 0);
        // a tree document that does not parse is declined by `panel` without growing anything
        let bad = serde_json::json!({"name": "x", "base": "nope"});
        crate::ui_pages::test_frame(&ctx, |ui| panel(ui, egui::Id::new("t"), &bad));
    }
}
