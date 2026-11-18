//! WG-B4: how every page of the tweak tool is wired to the previews. Which preview shows a page's edits, which view it asks
//! for (tab, 3D mode), what the edit remakes (the stage-aware regeneration of the map and of the 3D view), and the hint line
//! the page shows about it. The stages are not repeated here: [`crate::map::Change`] and [`crate::gen3d::Change3d`] are what the
//! engines themselves return, and the tests below tweak every value of the config and check the page's wiring against them.

use crate::gen3d::Change3d;
use crate::map::Change;
use crate::mesh::Mode;
use crate::schema::Page;

/// The preview tab a page asks for when "follow the page" is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    Map,
    View3d,
    /// The vertical biomes (WG-E3): the side view.
    Side,
    /// Terrain and sea level show in both: stay where the user is.
    Keep,
}

#[derive(Clone, Copy, Debug)]
pub struct Wiring {
    pub show: Show,
    /// The 3D view's mode while the page is open (caves x-ray for the cave page, the ore view for ores).
    pub mode: Mode,
    /// What the 2D map remakes for an edit of this page, and what the 3D view does (the engines decide this themselves; the
    /// table is what the tests hold them to).
    #[cfg_attr(not(test), allow(dead_code))]
    pub map: Change,
    #[cfg_attr(not(test), allow(dead_code))]
    pub view3d: Change3d,
    /// The "effect" hint under the page's heading.
    pub text: &'static str,
}

impl Page {
    pub fn wiring(self) -> Wiring {
        let w = |show, mode, map, view3d, text| Wiring { show, mode, map, view3d, text };
        match self {
            Page::Biomes => w(
                Show::Map,
                Mode::Surface,
                Change::All,
                Change3d::Everything,
                "Shown in the seed map (biome colours) and the 3D view. A biome setting remakes everything, so the map and the view redo their whole picture.",
            ),
            Page::Terrain => w(
                Show::Keep,
                Mode::Surface,
                Change::Heights,
                Change3d::Everything,
                "Shown in the seed map (heights and shading) and the 3D view. Remakes the terrain, caves and decoration; the map keeps its biomes and redoes the heights (the surface layers are not on the map).",
            ),
            Page::SeaLevel => w(
                Show::Keep,
                Mode::Surface,
                Change::Heights,
                Change3d::Everything,
                "Shown in the seed map (water depth) and the 3D view. Remakes the terrain, caves and decoration; the map keeps its biomes and redoes the heights.",
            ),
            Page::Caves => w(
                Show::View3d,
                Mode::Caves,
                Change::None,
                Change3d::Carvers,
                "Shown in the 3D view, switched to the caves x-ray (air pockets and the walls around them): a preset or an extra carver shows at once. Remakes the caves, ravines, extra carvers and decoration; the terrain is kept. The seed map does not show caves.",
            ),
            Page::Ores => w(
                Show::View3d,
                Mode::Ores,
                Change::None,
                Change3d::Population,
                "Shown in the 3D view's ore view: the ore you edit glows brightest. Remakes the decoration only; terrain and caves are kept. The seed map does not show ores.",
            ),
            Page::Lakes => w(
                Show::View3d,
                Mode::Surface,
                Change::None,
                Change3d::Population,
                "Shown in the 3D view (lower \"Cut above y\" or use the caves x-ray to see lakes, springs and dungeons underground). Remakes the decoration only.",
            ),
            Page::Decoration => w(
                Show::View3d,
                Mode::Surface,
                Change::None,
                Change3d::Population,
                "Shown in the 3D view. Remakes the decoration only; terrain and caves are kept. Pick the biome to edit, or tick \"Apply to all biomes\".",
            ),
            Page::Deep => w(
                Show::View3d,
                Mode::Surface,
                Change::None,
                Change3d::Deep,
                "Shown in the 3D view with \"Deep layer\" ticked: the view then reaches down to y -128; lower \"Cut above y\" below 0 to look into it, or switch to the caves x-ray to see the deep caves, caverns and shafts. Remakes the deep layer only; the seed map does not show it.",
            ),
            Page::Vertical => w(
                Show::Side,
                Mode::Surface,
                Change::None,
                Change3d::Everything,
                "Shown in the side view (a vertical cut coloured by biome, the bands as layers) and, with \"Biome colours\" on, in the 3D view. A rule edit redoes the cut from the kept terrain at once; a change to what the surface reads (top block, temperature) remakes it.",
            ),
            Page::Surface => w(
                Show::Map,
                Mode::Surface,
                Change::All,
                Change3d::Everything,
                "Shown in the seed map (the new biomes in their grass colour, the rarity table counts them) and the 3D view. A placement, a weight or a terrain shape remakes everything, so the map and the view redo their whole picture; colours and titles only repaint.",
            ),
            Page::Structures => w(
                Show::View3d,
                Mode::Surface,
                Change::None,
                Change3d::Population,
                "Shown in the 3D view; structures are rare, so widen the area (32 chunks or more) to find one. Remakes the decoration only.",
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gen3d::{Keys, Request};
    use crate::map::MapEngine;
    use crate::model::{gen_value, set};
    use crate::schema::{instances, locate, Kind, Spec, SPECS};
    use mc_worldgen_config::GenConfig;
    use serde_json::{json, Value};
    use std::sync::Arc;

    /// A different value of the same type, for every kind of control.
    fn tweak(v: &Value, spec: &Spec) -> Value {
        match (spec.kind, v) {
            (Kind::Bool, Value::Bool(b)) => json!(!b),
            (Kind::Choice(opts), Value::String(s)) => json!(opts.iter().map(|o| o.0).find(|o| o != s).unwrap()),
            (Kind::Float { .. } | Kind::Dec { .. }, Value::Number(n)) => json!(n.as_f64().unwrap() + 1.0),
            (_, Value::Number(n)) => json!(n.as_i64().unwrap() + 1),
            _ => v.clone(),
        }
    }

    /// The first instance of every spec, with its tweaked config.
    fn tweaked_configs() -> Vec<(&'static Spec, String, GenConfig)> {
        let doc = gen_value(&GenConfig::default());
        let mut out = Vec::new();
        for spec in SPECS {
            if matches!(spec.kind, Kind::ReadOnly) {
                continue;
            }
            let inst = instances(&doc).into_iter().find(|i| i.pattern == spec.pat).expect("an instance");
            let cur = crate::model::get(&doc, &inst.path).unwrap().clone();
            let mut d = doc.clone();
            set(&mut d, &inst.path, tweak(&cur, spec)).unwrap();
            let cfg: GenConfig = serde_json::from_value(d).unwrap_or_else(|e| panic!("{}: tweaked value does not fit: {e}", spec.pat));
            out.push((spec, inst.path, cfg));
        }
        out
    }

    /// Field reachability and stage mapping: every editable value of the config is on a page, and an edit of it makes the
    /// previews do what its page says (the real keys of the map engine and of the 3D generator decide, not a copy of them).
    #[test]
    fn every_value_reaches_the_preview_its_page_promises() {
        let base = GenConfig::default();
        let mut engine = MapEngine::new(1);
        assert_eq!(engine.set_inputs(7, &base), Change::All);
        let base_keys = Keys::of(7, &base);
        let tweaked = tweaked_configs();
        assert!(tweaked.len() > 140, "{} tweaked values", tweaked.len());
        for (spec, path, cfg) in &tweaked {
            let (page, _) = locate(spec.pat).unwrap_or_else(|| panic!("{} is on no page", spec.pat));
            let w = page.wiring();
            let got3d = Keys::of(7, cfg).change_from(&base_keys);
            assert_eq!(got3d, w.view3d, "{path} ({}): the 3D view remakes {got3d:?}, page {} says {:?}", spec.pat, page.title(), w.view3d);
            let got_map = engine.set_inputs(7, cfg);
            // (the surface layers share the Terrain page but are not on the map: it shows the terrain stage)
            let want_map = if spec.pat.starts_with("surface.") { Change::None } else { w.map };
            assert_eq!(got_map, want_map, "{path}: the map does {got_map:?}, page {} says {:?}", page.title(), w.map);
            // back to the base for the next one
            let back = engine.set_inputs(7, &base);
            assert!(matches!((got_map, back), (Change::None, Change::None) | (Change::Heights, Change::Heights) | (Change::All, Change::All)));
        }
    }

    /// Every page names the preview it shows in, and the claim agrees with its values.
    #[test]
    fn page_hints_agree_with_the_stages() {
        for page in Page::ALL {
            let w = page.wiring();
            assert!(w.text.len() > 40, "{}", page.title());
            // a page that shows on the map remakes something there; one that does not, never does
            assert_eq!(w.map != Change::None, w.text.contains("seed map ("), "{}", page.title());
            // the cave page is the only one that asks for the caves x-ray, the ore page for the ore view
            assert_eq!(w.mode == Mode::Caves, page == Page::Caves);
            assert_eq!(w.mode == Mode::Ores, page == Page::Ores);
            // the tab a page asks for is one where its edit shows
            if w.map == Change::None {
                assert!(matches!(w.show, Show::View3d | Show::Side), "{}", page.title());
                assert_eq!(w.show == Show::Side, page == Page::Vertical);
            }
        }
        assert_eq!(Page::Biomes.wiring().show, Show::Map);
        assert_eq!(Page::Terrain.wiring().show, Show::Keep);
        assert_eq!(Page::SeaLevel.wiring().show, Show::Keep);
    }

    /// WG-E3: what an edit of the vertical biomes remakes in the 3D view: a rule or a surface block everything, decoration counts and
    /// weather flags only the population, colours / titles / spawns nothing.
    #[test]
    fn band_edits_remake_only_what_they_change() {
        let base = GenConfig {
            band_biomes: vec![mc_worldgen_config::BandBiome::deep_caverns(), mc_worldgen_config::BandBiome::frozen_peaks()],
            bands: vec![mc_worldgen_config::BandRule::deep_caverns(), mc_worldgen_config::BandRule::frozen_peaks()],
            ..GenConfig::default()
        };
        let k0 = Keys::of(7, &base);
        let change = |f: &dyn Fn(&mut GenConfig)| {
            let mut g = base.clone();
            f(&mut g);
            Keys::of(7, &g).change_from(&k0)
        };
        assert_eq!(change(&|g| g.band_biomes[1].colors.sky = 0x123456), Change3d::None);
        assert_eq!(change(&|g| g.band_biomes[1].title = "Peaks".into()), Change3d::None);
        assert_eq!(change(&|g| g.band_biomes[1].spawns.monsters.clear()), Change3d::None);
        assert_eq!(change(&|g| g.band_biomes[1].decorator.tree_attempts = 2.0), Change3d::Population);
        assert_eq!(change(&|g| g.band_biomes[1].snowy = false), Change3d::Population);
        assert_eq!(change(&|g| g.band_biomes[1].top_block = 3), Change3d::Everything);
        assert_eq!(change(&|g| g.band_biomes[1].temperature = 0.5), Change3d::Everything);
        assert_eq!(change(&|g| g.bands[1].above = Some(150)), Change3d::Everything);
        assert_eq!(change(&|g| g.bands.swap(0, 1)), Change3d::Everything);
        // (Studio audit C) a biome's cave or ravine amount recarves; its surface ruins switch is population; the side view follows the amounts
        assert_eq!(change(&|g| g.band_biomes[1].decorator.cave_amount = Some(0.0)), Change3d::Carvers);
        assert_eq!(change(&|g| g.decorators[4].ravine_amount = Some(2.0)), Change3d::Carvers);
        assert_eq!(change(&|g| g.decorators[4].surface_ruins = Some(false)), Change3d::Population);
        let mut g = base.clone();
        g.decorators[4].cave_amount = Some(0.5);
        assert_ne!(crate::side::shape_key(7, &g), crate::side::shape_key(7, &base));
    }

    /// Studio audit: the layers, sculpted stamps and rock strata of a biome and the top-level rock formations shape the ground, so an edit of one
    /// remakes the 3D view, the map's heights and the side view (they used to keep the old terrain until another edit happened).
    #[test]
    fn terrain_shaping_edits_of_a_biome_and_the_formations_reach_every_preview() {
        use mc_worldgen_config::{Formation, FormationKind, LayerKind, NoiseShape, StampRef, StampScatter, Strata, StrataBand, TerrainLayer};
        let mut base = GenConfig { band_biomes: vec![mc_worldgen_config::BandBiome::frozen_peaks()], bands: vec![mc_worldgen_config::BandRule::frozen_peaks()], ..GenConfig::default() };
        base.band_biomes[0].base_height = Some(0.1);
        let k0 = Keys::of(7, &base);
        let mut engine = MapEngine::new(1);
        assert_eq!(engine.set_inputs(7, &base), Change::All);
        type Edit = (&'static str, Box<dyn Fn(&mut GenConfig)>);
        let edits: Vec<Edit> = vec![
            ("layers", Box::new(|g| g.band_biomes[0].layers.push(TerrainLayer::new(LayerKind::Noise { shape: NoiseShape::Plain, scale: 64.0, octaves: 2, amplitude: 3.0, warp: 0.0 })))),
            ("stamps", Box::new(|g| g.band_biomes[0].stamps.push(StampScatter::new(StampRef { name: "crater".into(), sha: "0".repeat(64) })))),
            ("strata", Box::new(|g| g.band_biomes[0].strata.push(Strata::new(vec![StrataBand::new(1, 0, 2)])))),
            ("formations", Box::new(|g| g.formations.push(Formation::new(FormationKind::Pillar)))),
        ];
        for (what, edit) in &edits {
            let mut g = base.clone();
            edit(&mut g);
            assert_eq!(Keys::of(7, &g).change_from(&k0), Change3d::Everything, "{what}: the 3D view");
            assert_ne!(crate::side::shape_key(7, &g), crate::side::shape_key(7, &base), "{what}: the side view");
            assert_eq!(engine.set_inputs(7, &g), Change::Heights, "{what}: the map");
            assert_eq!(engine.set_inputs(7, &base), Change::Heights, "{what}: back");
        }
        // an edit that shapes nothing still remakes nothing
        let mut g = base.clone();
        g.band_biomes[0].colors.sky = 0x123456;
        assert_eq!(Keys::of(7, &g).change_from(&k0), Change3d::None);
        assert_eq!(crate::side::shape_key(7, &g), crate::side::shape_key(7, &base));
    }

    /// The population pages rerun stage 2 only: a request after such an edit keeps the cached raw chunks (and for caves the
    /// base chunks). Checked on the generator's own bookkeeping.
    #[test]
    fn population_and_cave_edits_keep_the_caches() {
        use crate::gen3d::Gen3d;
        let base = GenConfig::default();
        let req = |gen: &GenConfig| Request { seed: 3, gen: Arc::new(gen.clone()), cx0: 0, cz0: 0, n: 4, deep: true, custom: None, detail: crate::dock::Detail::FULL, focus: None };
        let mut g = Gen3d::new(1);
        assert_eq!(g.update(&req(&base)), Change3d::Everything);
        // one value per page is enough here: the test above covers every value's key
        let mut seen = std::collections::HashSet::new();
        for (spec, path, cfg) in tweaked_configs() {
            let (page, _) = locate(spec.pat).unwrap();
            let want = page.wiring().view3d;
            if want == Change3d::Everything || !seen.insert(page.title()) {
                continue;
            }
            let before = g.raw_generation();
            assert_eq!(g.update(&req(&cfg)), want, "{path}");
            let after = g.raw_generation();
            match want {
                Change3d::Population => assert_eq!(after, before, "{path}: population edits keep the raw generation"),
                Change3d::Carvers => assert_eq!(after, before + 1, "{path}: cave edits start a new raw generation"),
                Change3d::Deep => assert_eq!(after, before, "{path}: deep edits keep the raw generation"),
                _ => unreachable!(),
            }
            g.update(&req(&base));
        }
        assert!(seen.len() >= 5);
    }
}
