//! The biome builder's preview tab (WG-F3): the 3D view as a workbench for one biome.
//!
//! Two ways to look at the biome being designed, both made by the real generator under the edited document and both live (the 3D view's
//! debounce, the worker pool and the cancelling of stale jobs are the ones of the plain 3D tab):
//!
//! * **Test bed**: an area (9 to 48 chunks a side, the 3D view's limit) in which the biome is forced into a disc round the middle (`LayerConfig::test_bed`,
//!   the generator's own hook in the layer stack's output) with the seed's normal biomes around it, so the biome's blending into the
//!   neighbours is judged in 3D before the rarity puts it somewhere random.
//! * **Isometric slice**: the same, with the biome everywhere in an area (4 to 48 chunks a side), seen from the fixed isometric camera with the Y cut and
//!   the X / Z planes of the 3D view: a cut-away of what the biome's terrain, caves and decoration make.
//!
//! Both have their own seed and X / Z, so the biome can be seen on other seeds and at other places. Outside the forced disc the picture is
//! exactly the server's (test `a_test_bed_is_the_servers_outside_the_disc` in `gen3d`).

use std::time::Duration;

use mc_worldgen_config::{GenConfig, WorldgenConfig};

use crate::camera::CamMode;
use crate::view3d::{self, Force, View3d};

/// Test bed: the area sides the slider offers and the start value.
pub const BED_MIN: i32 = 9;
pub const BED_MAX: i32 = crate::gen3d::MAX_N;
pub const BED_DEFAULT: i32 = 13;
/// Slice: the same for the isometric cut-away.
pub const SLICE_MIN: i32 = 4;
pub const SLICE_MAX: i32 = crate::gen3d::MAX_N;
pub const SLICE_DEFAULT: i32 = 8;
/// The disc radius of the test bed, in chunks.
pub const RADIUS_DEFAULT: i32 = 3;
/// "The whole area is the biome": a disc nothing leaves.
pub const EVERYWHERE: i32 = 1 << 24;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// The biome in a disc at the middle, the seed's own biomes around it.
    Bed,
    /// The biome everywhere in a small area, cut away.
    Slice,
}

impl Mode {
    pub fn area(self) -> (i32, i32, i32) {
        match self {
            Mode::Bed => (BED_DEFAULT, BED_MIN, BED_MAX),
            Mode::Slice => (SLICE_DEFAULT, SLICE_MIN, SLICE_MAX),
        }
    }
}

/// The forced biome of a mode: the disc of the test bed, or everything.
pub fn force_of(mode: Mode, biome: i32, radius_chunks: i32) -> Force {
    Force { biome, radius: if mode == Mode::Bed { radius_chunks.max(1) * 16 } else { EVERYWHERE } }
}

/// What the app hands the tab every frame.
pub struct BuilderInput<'a> {
    pub gen: &'a GenConfig,
    pub hash: &'a str,
    pub valid: bool,
    pub cfg: &'a WorldgenConfig,
    /// The seed map's seed: the builder follows it until the user types another.
    pub map_seed: i64,
    /// WG-T1: the document the 3D handles edit and whether it is read-only; `None` = no handles.
    pub gizmo_doc: Option<(&'a serde_json::Value, bool)>,
    /// Every biome that can be forced: the document's custom ones first, then the vanilla 23.
    pub biomes: &'a [(i64, String)],
    /// The custom ones' ids (the combo lists them first and starts on the first surface biome).
    pub custom: &'a [(i64, String)],
}

pub struct BuilderView {
    v3: View3d,
    mode: Mode,
    biome: Option<i64>,
    radius_chunks: i32,
    seed: Option<i64>,
    /// MC_STUDIO_BUILDER `biome=<id>`: used once the list is known.
    env_biome: Option<i64>,
    /// The biome the biome editor had open at the last frame: when it changes the builder follows it (a pick of its own holds until then).
    editor_biome: Option<i64>,
}

impl BuilderView {
    pub fn new() -> Self {
        let mut v3 = View3d::new();
        let (n, lo, hi) = Mode::Bed.area();
        v3.set_area(n, lo, hi);
        v3.set_iso_scale(0.95);
        v3.set_camera(CamMode::Iso);
        Self { v3, mode: Mode::Bed, biome: None, radius_chunks: RADIUS_DEFAULT, seed: None, env_biome: None, editor_biome: None }
    }

    /// For the screenshot hook: `MC_STUDIO_BUILDER="mode=slice;biome=40;radius=3;seed=1234;" + the 3D view's keys (n, at, cam, yaw, pitch, dist, ycut, xcut, zcut ...)`.
    pub fn start_from_env(&mut self) {
        let Some(spec) = std::env::var("MC_STUDIO_BUILDER").ok().filter(|v| !v.is_empty()) else { return };
        self.apply_spec(&spec);
    }

    fn apply_spec(&mut self, spec: &str) {
        let mut rest = Vec::new();
        for kv in spec.split(';') {
            let Some((k, v)) = kv.split_once('=') else { continue };
            match k.trim() {
                "mode" => self.set_mode(if v.trim() == "slice" { Mode::Slice } else { Mode::Bed }),
                "biome" => self.env_biome = v.trim().parse().ok(),
                "radius" => self.radius_chunks = v.trim().parse().unwrap_or(RADIUS_DEFAULT).clamp(1, BED_MAX / 2),
                "seed" => self.seed = v.trim().parse().ok(),
                _ => rest.push(kv),
            }
        }
        if !rest.is_empty() {
            self.v3.apply_spec(&rest.join(";"));
        }
    }

    fn set_mode(&mut self, mode: Mode) {
        if self.mode != mode {
            self.mode = mode;
        }
        let (n, lo, hi) = mode.area();
        self.v3.set_area(n, lo, hi);
    }

    pub fn settled(&self) -> bool {
        self.v3.settled()
    }

    /// Draws with the Studio's shared 3D look (the far terrain switch included).
    pub fn sync_look(&mut self, shared: &crate::vk3d::ViewLook) {
        self.v3.set_shared_look(shared);
    }

    #[cfg(test)]
    fn look(&self) -> &crate::vk3d::ViewLook {
        &self.v3.look
    }

    /// The biome open in the biome editor of the page (`None` without biomes): when it is another one than last frame, the builder shows it.
    pub fn follow_editor(&mut self, open: Option<i64>) {
        if open == self.editor_biome {
            return;
        }
        let first = self.editor_biome.is_none();
        self.editor_biome = open;
        // (the first look at the editor keeps a biome the screenshot hook asked for)
        if let Some(b) = open.filter(|_| !(first && self.env_biome.is_some())) {
            self.biome = Some(b);
        }
    }

    /// The edits the 3D handles made (WG-T1).
    pub fn take_ops(&mut self) -> Vec<crate::ui_pages::Op> {
        self.v3.take_ops()
    }

    pub fn progress(&self) -> Option<(String, usize, usize)> {
        self.v3.progress()
    }

    /// The seed the preview (and the profile previews of the shaping rows) uses.
    pub fn seed(&self, map_seed: i64) -> i64 {
        self.seed.unwrap_or(map_seed)
    }

    /// The biome the tab shows: the picked one if the list still has it, else the first surface biome of the document, else any custom one,
    /// else plains.
    pub fn resolve_biome(&self, inp_biomes: &[(i64, String)], custom: &[(i64, String)], surface_first: Option<i64>) -> i64 {
        let has = |id: i64| inp_biomes.iter().any(|(i, _)| *i == id);
        self.biome.filter(|&b| has(b)).or_else(|| self.env_biome.filter(|&b| has(b))).or(surface_first).or_else(|| custom.first().map(|c| c.0)).unwrap_or(1)
    }

    pub fn show(&mut self, ui: &mut egui::Ui, inp: &BuilderInput, surface_first: Option<i64>) {
        let biome = self.resolve_biome(inp.biomes, inp.custom, surface_first);
        self.biome = Some(biome);
        let seed = self.seed(inp.map_seed);
        let name = |id: i64| inp.biomes.iter().find(|(i, _)| *i == id).map_or_else(|| crate::schema::biome_name(id), |(_, n)| n.clone());

        ui.horizontal_wrapped(|ui| {
            ui.label("Biome");
            egui::ComboBox::from_id_salt("builder-biome").width(160.0).selected_text(name(biome)).show_ui(ui, |ui| {
                for (id, n) in inp.biomes {
                    if ui.selectable_label(*id == biome, n).clicked() {
                        self.biome = Some(*id);
                    }
                }
            });
            let mut mode = self.mode;
            ui.selectable_value(&mut mode, Mode::Bed, "Test bed").on_hover_text("The biome in a disc at the middle of the area, the seed's own biomes around it: judge how it blends into its neighbours");
            ui.selectable_value(&mut mode, Mode::Slice, "Isometric slice").on_hover_text("The biome over the whole area, seen from the fixed isometric camera: cut it away with \"Cut above y\" and the slice planes");
            if mode != self.mode {
                self.set_mode(mode);
            }
        });
        // (studio UX audit 4) the bed forces the biome in: its placement edits (weight, Size, odds) never show here
        ui.weak("The biome is forced in here, so edits of its weight, Size or placement rows show on the Seed map (M) and its Rarity simulator, not in this view.");
        ui.horizontal_wrapped(|ui| {
            if self.mode == Mode::Bed {
                ui.label("Radius");
                let mut r = self.radius_chunks;
                let max = (self.v3.n() / 2).max(1);
                if ui.add(egui::Slider::new(&mut r, 1..=max).suffix(" chunks")).on_hover_text("How far the forced biome reaches round the middle of the area").changed() {
                    self.radius_chunks = r;
                }
                self.radius_chunks = self.radius_chunks.min(max);
            }
            ui.label("Seed");
            let mut s = seed;
            if ui.add(egui::DragValue::new(&mut s).speed(1000.0)).on_hover_text("The world seed the biome is built into; any number").changed() {
                self.seed = Some(s);
            }
            if ui.small_button("Another seed").on_hover_text("A random seed").clicked() {
                self.seed = Some(next_seed(seed));
            }
            if self.seed.is_some() && ui.small_button("Map's seed").on_hover_text("Follow the seed map's seed again").clicked() {
                self.seed = None;
            }
        });
        if inp.custom.is_empty() {
            ui.weak("No biome of your own yet: add one on the Surface biomes page (a vanilla biome can be forced too).");
        }

        let f = force_of(self.mode, biome as i32, self.radius_chunks);
        self.v3.set_force(Some(f));
        let (bx, bz) = self.v3.bed_centre();
        let what = match self.mode {
            Mode::Bed => format!("{} is forced within {} blocks of x {bx}, z {bz}; everything outside is the seed's own world.", name(biome), f.radius),
            Mode::Slice => format!("{} everywhere in the area; the camera is isometric.", name(biome)),
        };
        ui.weak(what);
        // (the 3D view keeps its own X / Z / area / cut; the seed is the builder's)
        let gizmo = inp.gizmo_doc.map(|(doc, read_only)| {
            let at = crate::vertical::arr(doc, "band_biomes").iter().position(|b| b.get("id").and_then(serde_json::Value::as_i64) == Some(biome));
            view3d::GizmoIn { doc, focus: at.map_or(crate::gizmo::Focus::None, crate::gizmo::Focus::Biome), read_only }
        });
        let vin = view3d::Input { gen: inp.gen, hash: inp.hash, valid: inp.valid, seed, pick: None, map_centre: (0, 0), ore_focus: None, cfg: inp.cfg, real: None, gizmo };
        self.v3.show(ui, &vin, None);
        if self.v3.progress().is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(30));
        }
    }
}

/// A seed other than `from` (a cheap scramble: the seed only has to differ).
pub fn next_seed(from: i64) -> i64 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i64);
    let s = (from ^ t).wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) >> 8;
    if s == from {
        s + 1
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_modes_force_a_disc_or_everything() {
        let bed = force_of(Mode::Bed, 40, 3);
        assert_eq!((bed.biome, bed.radius), (40, 48));
        assert_eq!(force_of(Mode::Bed, 40, 0).radius, 16, "at least one chunk");
        assert_eq!(force_of(Mode::Slice, 7, 3).radius, EVERYWHERE);
        // the area sides reach the 3D view's own limit; the defaults are the old ones
        let (n, lo, hi) = Mode::Bed.area();
        assert!((lo, hi) == (9, crate::gen3d::MAX_N) && (lo..=hi).contains(&n) && n == 13);
        let (n, lo, hi) = Mode::Slice.area();
        assert!((lo, hi) == (4, crate::gen3d::MAX_N) && (lo..=hi).contains(&n) && n == 8);
    }

    #[test]
    fn the_spec_string_sets_the_builder() {
        let mut b = BuilderView::new();
        b.apply_spec("mode=slice;biome=41;radius=5;seed=99;n=6;cam=iso;ycut=80");
        assert_eq!((b.mode, b.env_biome, b.radius_chunks, b.seed), (Mode::Slice, Some(41), 5, Some(99)));
        assert_eq!(b.v3.n(), 6);
        assert_eq!(b.seed(7), 99);
        let mut b = BuilderView::new();
        assert_eq!((b.mode, b.v3.n()), (Mode::Bed, BED_DEFAULT));
        assert_eq!(b.seed(7), 7, "follows the map's seed until one is typed");
        b.apply_spec("mode=bed;radius=99");
        assert_eq!(b.radius_chunks, BED_MAX / 2, "the radius clamps to half the biggest area");
        // an area and a radius beyond the old maxima (17 chunks, 8 chunks)
        let mut b = BuilderView::new();
        b.apply_spec("mode=bed;radius=20;n=40");
        assert_eq!((b.radius_chunks, b.v3.n()), (20, 40));
        assert_eq!(force_of(b.mode, 1, b.radius_chunks).radius, 320, "the disc scales with the radius");
        b.apply_spec("n=99");
        assert_eq!(b.v3.n(), crate::gen3d::MAX_N, "the view clamps an area past the limit");
        // the slider's ranges
        let mut b = BuilderView::new();
        b.set_mode(Mode::Slice);
        assert_eq!(b.v3.n(), SLICE_DEFAULT);
        b.set_mode(Mode::Bed);
        assert_eq!(b.v3.n(), BED_DEFAULT);
    }

    #[test]
    fn the_builder_follows_the_shared_look() {
        use crate::vk3d::ViewLook;
        let mut b = BuilderView::new();
        assert!(!b.look().far_lod, "no far terrain by default");
        b.sync_look(&ViewLook { far_lod: true, fog: false, ..ViewLook::default() });
        assert!(b.look().far_lod && !b.look().fog);
        b.sync_look(&ViewLook::default());
        assert!(!b.look().far_lod, "the switch reaches the builder both ways");
        // the cave x-ray stays the view's own
        b.v3.look.xray = true;
        b.sync_look(&ViewLook::default());
        assert!(b.look().xray);
    }

    #[test]
    fn the_biome_is_the_pick_else_the_first_surface_biome_else_a_custom_one_else_plains() {
        let list = vec![(40, "a".to_string()), (41, "b".to_string()), (1, "Plains".to_string())];
        let custom = vec![(40, "a".to_string()), (41, "b".to_string())];
        let mut b = BuilderView::new();
        assert_eq!(b.resolve_biome(&list, &custom, Some(41)), 41);
        assert_eq!(b.resolve_biome(&list, &custom, None), 40);
        assert_eq!(b.resolve_biome(&list, &[], None), 1);
        b.biome = Some(40);
        assert_eq!(b.resolve_biome(&list, &custom, Some(41)), 40);
        b.biome = Some(99); // removed from the document
        assert_eq!(b.resolve_biome(&list, &custom, Some(41)), 41);
    }

    #[test]
    fn the_builder_follows_the_biome_open_in_the_editor() {
        let list = vec![(40, "a".to_string()), (41, "b".to_string()), (42, "c".to_string()), (1, "Plains".to_string())];
        let custom = vec![(40, "a".to_string()), (41, "b".to_string()), (42, "c".to_string())];
        let mut b = BuilderView::new();
        b.follow_editor(Some(40));
        assert_eq!(b.resolve_biome(&list, &custom, Some(40)), 40);
        // the editor moves on to the second biome: the builder follows
        b.follow_editor(Some(41));
        assert_eq!(b.resolve_biome(&list, &custom, Some(40)), 41);
        // the same biome open again does not undo a pick of the builder's own ...
        b.biome = Some(42);
        b.follow_editor(Some(41));
        assert_eq!(b.resolve_biome(&list, &custom, Some(40)), 42);
        // ... until the editor changes again
        b.follow_editor(Some(40));
        assert_eq!(b.resolve_biome(&list, &custom, Some(41)), 40);
        // no biome open: the pick stays
        b.follow_editor(None);
        assert_eq!(b.resolve_biome(&list, &custom, None), 40);
        // a biome the screenshot hook named wins the first look
        let mut b = BuilderView::new();
        b.apply_spec("biome=42");
        b.follow_editor(Some(40));
        assert_eq!(b.resolve_biome(&list, &custom, Some(40)), 42);
    }

    #[test]
    fn another_seed_is_another_seed() {
        for from in [0, 1, -5, i64::MAX] {
            assert_ne!(next_seed(from), from);
        }
    }

    /// The tab draws before anything is made (no jar, no GL) with no biome of its own, and without a valid document, without panicking.
    #[test]
    fn the_tab_draws_empty() {
        let ctx = egui::Context::default();
        let cfg = WorldgenConfig::vanilla();
        let biomes = vec![(1i64, "Plains".to_string())];
        let mut b = BuilderView::new();
        for valid in [true, false] {
            crate::ui_pages::test_frame(&ctx, |ui| {
                b.show(ui, &BuilderInput { gen: &cfg.gen, hash: "h", valid, cfg: &cfg, map_seed: 5, biomes: &biomes, custom: &[], gizmo_doc: None }, None);
            });
        }
        assert_eq!(b.biome, Some(1));
        assert!(!b.settled());
    }
}
