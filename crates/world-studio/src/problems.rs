//! ST-ONBOARD: the advice half of the Problems panel. The validator's issues (a value out of range, a name that does not parse) stay as they were;
//! these are the things a config can be *valid* and still wrong about: a region so rare nobody will ever find it, a mask that lets nothing through,
//! a layer that does nothing, a mountain biome with no surface rule. Each has a plain sentence and, where one exists, a one-click fix as ordinary
//! document edits (so Undo takes it back). The detectors are pure functions of the document; `detect` is cheap and the app caches it per hash.

use mc_worldgen_config::{LayerKind, LayerMask, WorldgenConfig};
use serde_json::{json, Value};

use crate::schema::Page;
use crate::ui_pages::Op;

/// A region rarer than this many square kilometres per region is flagged (the plan's "1 per 1000 km^2").
pub const RARE_KM2: f64 = 1000.0;
/// A noise mask's threshold above this can never be reached (the noise stays inside -1..1).
const NOISE_CEILING: f32 = 1.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Fix {
    /// The button: what it does.
    pub label: String,
    pub ops: Vec<Op>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The preview will not show what the author means.
    Warning,
    /// A suggestion; nothing is wrong.
    Hint,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    /// A stable id of the detector (tests, and the panel's "not now" memory).
    pub code: &'static str,
    pub kind: Kind,
    pub message: String,
    /// The page whose "Go to" button shows the thing.
    pub page: Option<Page>,
    pub fix: Option<Fix>,
}

fn name_or(n: &str, fallback: String) -> String {
    if n.trim().is_empty() {
        fallback
    } else {
        n.to_string()
    }
}

/// The chance that makes `spacing` blocks give one region per `RARE_KM2` (rounded up to 4 places, at most 1).
pub fn chance_for(spacing: u32) -> f64 {
    let blocks2 = RARE_KM2 * 1.0e6;
    let c = (spacing as f64 * spacing as f64) / blocks2;
    ((c * 10_000.0).ceil() / 10_000.0).clamp(0.0001, 1.0)
}

/// Whether the mask can never let anything through.
fn mask_hides_all(m: &LayerMask) -> Option<&'static str> {
    match m {
        LayerMask::Height { min, max, .. } if min > max => Some("its lowest height is above its highest"),
        LayerMask::Slope { min, max, .. } if min > max => Some("its gentlest slope is steeper than its steepest"),
        LayerMask::OceanDistance { min, max, .. } if min > max => Some("its nearest distance is farther than its farthest"),
        LayerMask::Region { min, max, .. } if min > max => Some("its lowest value is above its highest"),
        LayerMask::Noise { threshold, .. } if *threshold > NOISE_CEILING => Some("its threshold is higher than the noise ever gets"),
        _ => None,
    }
}

fn mask_title(m: &LayerMask) -> &'static str {
    match m {
        LayerMask::Height { .. } => "height",
        LayerMask::Slope { .. } => "slope",
        LayerMask::Noise { .. } => "patch",
        LayerMask::Interior { .. } => "edge",
        LayerMask::Biome { .. } => "biome",
        LayerMask::OceanDistance { .. } => "coast",
        LayerMask::Region { .. } => "region",
        LayerMask::Painted { .. } => "painted",
    }
}

/// A layer kind that makes steep ground (so a flat-biome surface would look wrong on it).
fn makes_steep_ground(k: &LayerKind) -> bool {
    matches!(k, LayerKind::Cliffs(_) | LayerKind::Peak { .. } | LayerKind::Plateau(_) | LayerKind::Cone(_) | LayerKind::Rise(_) | LayerKind::Terraces(_))
}

/// Every piece of advice for a document (`doc` is the document's JSON, `cfg` the same thing parsed).
pub fn detect(cfg: &WorldgenConfig, doc: &Value) -> Vec<Problem> {
    let _ = doc;
    let mut out = Vec::new();
    // ---- regions rarer than 1 per 1000 km^2
    for (i, d) in cfg.gen.layers.regions.iter().enumerate() {
        let km2 = d.km2_per_region();
        if km2 > RARE_KM2 {
            let name = name_or(&d.name, format!("Region {}", i + 1));
            let how = if km2.is_finite() { format!("about 1 per {:.0} km\u{b2}", km2) } else { "never".to_string() };
            let c = chance_for(d.spacing);
            out.push(Problem {
                code: "region-rare",
                kind: Kind::Warning,
                message: format!("{name} is rarer than 1 per 1000 km\u{b2} ({how}): you may never find one."),
                page: Some(Page::Surface),
                fix: Some(Fix { label: format!("Raise its chance to {c}"), ops: vec![Op::Set(format!("layers.regions[{i}].chance"), json!(c))] }),
            });
        }
    }
    for (i, b) in cfg.gen.band_biomes.iter().enumerate() {
        let who = name_or(&b.title, b.name.clone());
        // ---- masks that hide everything
        for (j, l) in b.layers.iter().enumerate() {
            let lname = name_or(&l.name, l.kind.title().to_string());
            for (k, m) in l.masks.iter().enumerate() {
                if let Some(why) = mask_hides_all(m) {
                    let mut left: Vec<Value> = l.masks.iter().map(|m| serde_json::to_value(m).unwrap_or(Value::Null)).collect();
                    left.remove(k);
                    out.push(Problem {
                        code: "mask-hides-all",
                        kind: Kind::Warning,
                        message: format!("{who}, layer \"{lname}\": the {} mask hides everything ({why}), so the layer does nothing.", mask_title(m)),
                        page: Some(Page::Vertical),
                        fix: Some(Fix { label: "Remove the mask".into(), ops: vec![Op::Set(format!("band_biomes[{i}].layers[{j}].masks"), Value::Array(left))] }),
                    });
                }
            }
            // ---- a layer with strength 0 changes nothing (a modifier or a warp has no strength to speak of)
            if l.visible && l.strength == 0.0 && !l.kind.is_modifier() && !matches!(l.kind, LayerKind::Curve { input: mc_worldgen_config::CurveSource::Y, .. }) {
                out.push(Problem {
                    code: "layer-strength-0",
                    kind: Kind::Hint,
                    message: format!("{who}, layer \"{lname}\" has strength 0, so it changes nothing."),
                    page: Some(Page::Vertical),
                    fix: Some(Fix { label: "Set strength to 1".into(), ops: vec![Op::Set(format!("band_biomes[{i}].layers[{j}].strength"), json!(1.0))] }),
                });
            }
        }
        // ---- every layer hidden
        if !b.layers.is_empty() && b.layers.iter().all(|l| !l.visible) {
            let edits = (0..b.layers.len()).map(|j| (format!("band_biomes[{i}].layers[{j}].visible"), json!(true))).collect();
            out.push(Problem {
                code: "layers-all-hidden",
                kind: Kind::Warning,
                message: format!("{who}: every layer is hidden (the eye is off), so the biome's ground is flat."),
                page: Some(Page::Vertical),
                fix: Some(Fix { label: "Show all layers".into(), ops: vec![Op::Many(edits, format!("show-layers:{i}"))] }),
            });
        }
        // ---- a mountain biome with no surface rule
        if b.base_height.is_some() && b.surface_rules.is_empty() && b.layers.iter().any(|l| l.visible && makes_steep_ground(&l.kind)) {
            out.push(Problem {
                code: "no-surface-rule",
                kind: Kind::Hint,
                message: format!("{who} has steep ground but no surface rule, so grass covers its cliffs."),
                page: Some(Page::Vertical),
                fix: Some(Fix {
                    label: "Add a rule: bare stone on steep slopes".into(),
                    ops: vec![Op::Set(format!("band_biomes[{i}].surface_rules"), json!([{ "top": 1, "filler": 1, "min_slope": 0.9 }]))],
                }),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::gen_value;
    use mc_worldgen_config::{preset, RegionDef, RegionInterior, TerrainLayer, WeightedBiome};

    fn doc(cfg: &WorldgenConfig) -> Value {
        gen_value(&cfg.gen)
    }

    fn region(spacing: u32, chance: f64) -> RegionDef {
        let mut d = RegionDef::new("Test", RegionInterior::Voronoi { cells: 3, biomes: vec![WeightedBiome { biome: 1, weight: 1.0 }] });
        d.spacing = spacing;
        d.chance = chance;
        d
    }

    #[test]
    fn vanilla_and_the_shipped_presets_have_no_warnings() {
        for id in mc_worldgen_config::preset_ids() {
            let cfg = preset(id).unwrap();
            let bad: Vec<_> = detect(&cfg, &doc(&cfg)).into_iter().filter(|p| p.kind == Kind::Warning).collect();
            assert!(bad.is_empty(), "{id}: {bad:?}");
        }
    }

    #[test]
    fn a_rare_region_is_flagged_and_the_fix_makes_it_one_per_1000_km2() {
        let mut cfg = preset("vanilla").unwrap();
        cfg.gen.layers.regions = vec![region(8192, 0.01), region(2048, 0.5)];
        let found = detect(&cfg, &doc(&cfg));
        let rare: Vec<_> = found.iter().filter(|p| p.code == "region-rare").collect();
        assert_eq!(rare.len(), 1, "{found:?}");
        let Some(Fix { ops, .. }) = &rare[0].fix else { panic!("no fix") };
        assert_eq!(ops.len(), 1);
        let Op::Set(path, v) = &ops[0] else { panic!("not a set") };
        assert_eq!(path, "layers.regions[0].chance");
        cfg.gen.layers.regions[0].chance = v.as_f64().unwrap();
        assert!(cfg.gen.layers.regions[0].km2_per_region() <= RARE_KM2 + 1e-9, "{}", cfg.gen.layers.regions[0].km2_per_region());
        assert!(detect(&cfg, &doc(&cfg)).iter().all(|p| p.code != "region-rare"));
        // a region that never appears is rare too
        cfg.gen.layers.regions[1].chance = 0.0;
        assert!(detect(&cfg, &doc(&cfg)).iter().any(|p| p.code == "region-rare" && p.message.contains("never")));
        // the fix stays valid for every spacing
        for s in [1024, 4096, 16384] {
            let c = chance_for(s);
            assert!((0.0..=1.0).contains(&c) && c > 0.0);
            assert!((s as f64 / 1000.0).powi(2) / c <= RARE_KM2 + 1e-6, "{s}");
        }
    }

    fn with_layer(cfg: &mut WorldgenConfig, l: TerrainLayer) -> usize {
        let b = cfg.gen.band_biomes.first_mut().expect("a preset with a band biome");
        b.layers.push(l);
        b.layers.len() - 1
    }

    fn cfg_with_band() -> WorldgenConfig {
        preset("tall-mountains").unwrap()
    }

    #[test]
    fn a_mask_that_hides_everything_is_flagged_and_the_fix_removes_it() {
        let mut cfg = cfg_with_band();
        let mut l = TerrainLayer::new(LayerKind::Peak { y: 200 });
        l.masks = vec![LayerMask::Height { min: 100.0, max: 300.0, fade: 0.0 }, LayerMask::Height { min: 300.0, max: 100.0, fade: 0.0 }];
        let j = with_layer(&mut cfg, l);
        let found = detect(&cfg, &doc(&cfg));
        let p = found.iter().find(|p| p.code == "mask-hides-all").expect("flagged");
        let Some(Fix { ops, .. }) = &p.fix else { panic!() };
        let Op::Set(path, Value::Array(left)) = &ops[0] else { panic!() };
        assert_eq!(path, &format!("band_biomes[0].layers[{j}].masks"));
        assert_eq!(left.len(), 1, "only the empty mask goes");
        // a noise mask above the noise's reach
        let mut l = TerrainLayer::new(LayerKind::Peak { y: 200 });
        l.masks = vec![LayerMask::Noise { scale: 100.0, octaves: 2, threshold: 1.5, fade: 0.0, salt: None }];
        cfg.gen.band_biomes[0].layers = vec![l];
        assert!(detect(&cfg, &doc(&cfg)).iter().any(|p| p.code == "mask-hides-all"));
        // a sane mask is left alone
        let mut l = TerrainLayer::new(LayerKind::Peak { y: 200 });
        l.masks = vec![LayerMask::Noise { scale: 100.0, octaves: 2, threshold: 0.2, fade: 0.1, salt: None }, LayerMask::Height { min: 0.0, max: 300.0, fade: 0.0 }];
        cfg.gen.band_biomes[0].layers = vec![l];
        assert!(detect(&cfg, &doc(&cfg)).iter().all(|p| p.code != "mask-hides-all"));
    }

    #[test]
    fn hidden_layers_and_zero_strength_are_flagged() {
        let mut cfg = cfg_with_band();
        let mut a = TerrainLayer::new(LayerKind::Noise { shape: mc_worldgen_config::NoiseShape::Plain, scale: 100.0, octaves: 2, amplitude: 10.0, warp: 0.0 });
        a.visible = false;
        cfg.gen.band_biomes[0].layers = vec![a.clone()];
        let found = detect(&cfg, &doc(&cfg));
        let p = found.iter().find(|p| p.code == "layers-all-hidden").expect("flagged");
        let Some(Fix { ops, .. }) = &p.fix else { panic!() };
        let Op::Many(edits, _) = &ops[0] else { panic!() };
        assert_eq!(edits, &vec![("band_biomes[0].layers[0].visible".to_string(), json!(true))]);
        a.visible = true;
        a.strength = 0.0;
        cfg.gen.band_biomes[0].layers = vec![a];
        assert!(detect(&cfg, &doc(&cfg)).iter().any(|p| p.code == "layer-strength-0"));
        // no layers at all: nothing to say
        cfg.gen.band_biomes[0].layers.clear();
        assert!(detect(&cfg, &doc(&cfg)).iter().all(|p| p.code != "layers-all-hidden" && p.code != "layer-strength-0"));
    }

    #[test]
    fn a_steep_biome_without_a_surface_rule_gets_the_stone_rule() {
        let mut cfg = cfg_with_band();
        let b = &mut cfg.gen.band_biomes[0];
        b.base_height = Some(0.3);
        b.surface_rules.clear();
        b.layers = vec![TerrainLayer::new(LayerKind::Peak { y: 250 })];
        let found = detect(&cfg, &doc(&cfg));
        let p = found.iter().find(|p| p.code == "no-surface-rule").expect("flagged");
        // the fix is a rule the config accepts
        let Some(Fix { ops, .. }) = &p.fix else { panic!() };
        let Op::Set(path, v) = &ops[0] else { panic!() };
        assert_eq!(path, "band_biomes[0].surface_rules");
        cfg.gen.band_biomes[0].surface_rules = serde_json::from_value(v.clone()).expect("a surface rule list");
        assert!(detect(&cfg, &doc(&cfg)).iter().all(|p| p.code != "no-surface-rule"));
        assert!(cfg.validate().iter().all(|i| !i.path.contains("surface_rules")), "{:?}", cfg.validate());
    }
}
