//! ST-LAYERS-UI: the plain-language help strips of the Layers panel ("what does this do") and the small greyscale previews of a layer and of
//! its masks.
//!
//! The previews are made by the real generator: the biome's stack up to a layer is compiled and evaluated over a 24 x 24 window of ground
//! (`terrain_graph_preview`, the biome's own height as a deep-inside column), so a layer's picture is what it adds to the ground and a mask's
//! picture is the mask itself (a probe layer that is 1 everywhere, multiplied by the mask). The computing functions are pure (the tests
//! call them); the cache that keeps the textures lives in egui's memory.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use egui::{ColorImage, TextureHandle, TextureOptions};
use mc_worldgen_config::{CurvePoint, CurveSource, GenConfig, LayerBlend, LayerKind, LayerMask, TerrainLayer};

/// The seed of the previews (where the shapes lie in a world depends on its seed).
pub const PREVIEW_SEED: i64 = 20_261_029;
/// Samples along one side of a preview.
pub const SIDE: usize = 24;
/// Blocks between two samples (24 samples cover 384 blocks).
pub const STEP: f64 = 16.0;

// ---------------------------------------------------------------------------------------------------------------------------------
// the help strips

/// What a terrain layer of this kind does, in words for someone who has never seen the Studio.
pub fn kind_help(k: &LayerKind) -> &'static str {
    match k {
        LayerKind::Noise { .. } => "Adds hills and dips. Noise is smooth random bumps: Plain makes both hills and valleys, Ridged makes sharp mountain crests, Billow makes soft round humps. Scale is how wide the bumps are, amplitude how many blocks tall.",
        LayerKind::Curve { input: CurveSource::Noise { .. }, .. } => "Reshapes a noise: the curve says how many blocks of height each noise value (-1 = the lowest spots, +1 = the highest) becomes. Raise the right end for tall peaks, keep the middle flat for plains.",
        LayerKind::Curve { input: CurveSource::Y, .. } => "A height warp. The curve says how far the whole ground is pushed up at each height (y), before the other layers shape it. Use it to flatten or stretch only the high or the low ground. It takes no blend, strength or masks.",
        LayerKind::Curve { input: CurveSource::Interior { .. }, .. } => "Height by distance from the biome's edge. The curve turns the blocks inside the biome (0 = at the shore of the biome) into blocks of height, so a mountain can rise toward the middle.",
        LayerKind::Curve { input: CurveSource::HeightSoFar, .. } => "Reshapes what the layers below already built: the curve takes the height they made and gives back the height to add. Good for flattening only the tallest peaks.",
        LayerKind::Curve { input: CurveSource::OceanDistance { .. }, .. } => "Height by distance from the sea. The curve turns the blocks to the nearest ocean into blocks of height, for coasts that climb into cliffs.",
        LayerKind::Curve { input: CurveSource::Region { .. }, .. } => "Height by position inside a region (its centre, its edge or along its length). Makes the land of a region follow the shape of the region.",
        LayerKind::Terraces(_) => "Cuts the ground into flat steps, like rice terraces or a mesa. Step is the height of one step. Smoothness 0 gives flat treads with sheer risers, 1 gives no terraces at all.",
        LayerKind::Cliffs(_) => "Splits the land into a high and a low level with a cliff between them, along the winding lines of a noise (coast cliffs, plateaus). Height is the drop, sharpness how steep the face is.",
        LayerKind::Rise(_) => "Lifts the ground the deeper you are inside the biome: the edges stay low and the middle grows into a mountain. Start and full are blocks from the edge, height is how far it lifts.",
        LayerKind::Peak { .. } => "Makes sure the highest crests reach this height, stretching the shape below up to it. A quick way to say \"my mountains are 300 blocks tall\".",
        LayerKind::Overhang { .. } => "Lets the ground bulge out over empty space: arches, ledges, floating shelves. 0 is vanilla, 2 is a lot.",
        LayerKind::Stamps { .. } => "Places hand-sculpted shapes from the stamp library (hills, craters, ...) scattered over the ground on a grid.",
        LayerKind::Cone(_) => "A volcano around the centre of a region: the ground rises gradually into a cone (radius and rim height are drawn per region from the ranges), with a crater bowl at the top and grooves down the flanks. Pair it with a Volcano hollow carver (Caves page) to open the inside.",
        LayerKind::Plateau(_) => "A mesa: the ground climbs from the edge of the biome in a few terraces and one tall wall to a flat top, with canyons cut into it. Level is the height of the top over the base ground; the steps are the lower terraces, outside in.",
        LayerKind::LegacyGraph { .. } => "An old node graph, kept exactly as it was. It still makes the same terrain, but it can no longer be edited here. Use Convert to turn it into ordinary layers where possible.",
    }
}

/// What a mask does.
pub fn mask_help(m: &LayerMask) -> &'static str {
    match m {
        LayerMask::Height { .. } => "The layer shows only where the ground is between these two heights (blocks). Fade softens the edges.",
        LayerMask::Slope { .. } => "The layer shows only on slopes between these steepnesses (0 = flat, 1 = 45 degrees). Put snow on flat peaks or rock on steep sides.",
        LayerMask::Noise { .. } => "A random patch pattern: the layer shows only where the noise is above the threshold. Scale is the size of the patches, fade how soft their edges are.",
        LayerMask::Interior { .. } => "The layer fades in with the distance from the edge of the biome: nothing up to start, fully there from full.",
        LayerMask::Biome { .. } => "Not available yet.",
        LayerMask::OceanDistance { .. } => "The layer shows only between these distances (blocks) from the sea. Use it to give coasts their own shape.",
        LayerMask::Region { .. } => "The layer shows only where a region's value (centre, edge, along its length) is in range.",
        LayerMask::Painted { .. } => "Not available yet.",
    }
}

pub fn blend_help(b: LayerBlend) -> &'static str {
    match b {
        LayerBlend::Add => "Adds this layer's height on top of what is below it.",
        LayerBlend::Subtract => "Takes this layer's height away from what is below it.",
        LayerBlend::Multiply => "Scales what is below it by this layer: 0 flattens it, 1 leaves it alone.",
        LayerBlend::Max => "Keeps the higher of this layer and what is below it.",
        LayerBlend::Min => "Keeps the lower of this layer and what is below it.",
        LayerBlend::Replace => "Fades from what is below to this layer's own value, as far as strength and masks allow.",
        LayerBlend::Screen => "Brightens like Photoshop's Screen (a + b - a x b) for values between 0 and 1.",
    }
}

pub const CAVE_HELP: &str = "A cave layer is a 3D noise. Where the combined noise is above the threshold the rock is carved out. The first layer starts the cave; every layer after it is combined with the ones before it (add, both, either or cut away). Masks switch the layer off in some heights or patches.";

pub fn cave_mask_help(height: bool) -> &'static str {
    if height {
        "The layer is there only between these rows of the carver (fade softens the edges)."
    } else {
        "A patch pattern: the layer is there only where this noise is above the threshold."
    }
}

pub fn blend_title(b: LayerBlend) -> &'static str {
    match b {
        LayerBlend::Add => "Add",
        LayerBlend::Subtract => "Subtract",
        LayerBlend::Multiply => "Multiply",
        LayerBlend::Max => "Highest of both",
        LayerBlend::Min => "Lowest of both",
        LayerBlend::Replace => "Replace",
        LayerBlend::Screen => "Screen",
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the pictures

/// The config the previews of `biome` are made under: the biome with exactly `layers` (and nothing else shaping it).
pub fn with_layers(gen: &GenConfig, biome: i32, layers: Vec<TerrainLayer>) -> Option<GenConfig> {
    let mut c = gen.clone();
    let b = c.band_biomes.iter_mut().find(|b| b.id == biome)?;
    b.layers = layers;
    b.graph = None;
    b.shaping = None;
    Some(c)
}

/// The ground the first `j + 1` layers make, for every `j` (`None` = that prefix makes nothing: all hidden, or it does not compile).
pub fn prefix_values(gen: &GenConfig, biome: i32, layers: &[TerrainLayer]) -> Vec<Option<Vec<f64>>> {
    (0..layers.len())
        .map(|j| {
            if !layers[..=j].iter().any(|l| l.visible) {
                return None;
            }
            let c = with_layers(gen, biome, layers[..=j].to_vec())?;
            mc_core::overworld::terrain_graph_preview(&c, PREVIEW_SEED, biome, None, 0.0, 0.0, SIDE, SIDE, STEP)
        })
        .collect()
}

/// What layer `j` adds: its prefix minus the prefix before it.
pub fn contribution(prefix: &[Option<Vec<f64>>], j: usize) -> Option<Vec<f64>> {
    let now = prefix.get(j)?.clone();
    let before = if j == 0 { None } else { prefix[j - 1].clone() };
    match (now, before) {
        (Some(n), Some(b)) => Some(n.iter().zip(&b).map(|(a, b)| a - b).collect()),
        (Some(n), None) => Some(n),
        (None, _) => None,
    }
}

/// The probe layer of a mask: 1 wherever the mask lets it through (a flat curve of a noise is the constant 1; the layer's own blend and strength
/// do not matter). The mask keeps the noise seed it has in the real stack at index `j`, slot `k`.
pub fn mask_probe(mask: &LayerMask, j: usize, k: usize, feather: f32) -> TerrainLayer {
    let mut m = mask.clone();
    if let LayerMask::Noise { salt, .. } = &mut m {
        if salt.is_none() {
            *salt = Some(mc_worldgen_config::layers::AUTO_SALT_BASE + 8 * j as u32 + 1 + k as u32);
        }
    }
    let kind = LayerKind::Curve { input: CurveSource::Noise { scale: 64.0, octaves: 1, warp: 0.0 }, points: vec![CurvePoint { at: -1.0, offset: 1.0 }, CurvePoint { at: 1.0, offset: 1.0 }], smooth: false };
    let mut l = TerrainLayer::new(kind);
    l.masks = vec![m];
    l.feather = feather;
    l
}

/// The values of one mask over the window (0..1).
pub fn mask_values(gen: &GenConfig, biome: i32, mask: &LayerMask, j: usize, k: usize, feather: f32) -> Option<Vec<f64>> {
    let c = with_layers(gen, biome, vec![mask_probe(mask, j, k, feather)])?;
    mc_core::overworld::terrain_graph_preview(&c, PREVIEW_SEED, biome, None, 0.0, 0.0, SIDE, SIDE, STEP)
}

/// Values scaled to a grey picture: the smallest is dark, the largest light; a flat picture is mid grey. `fixed` = a known range (a mask is 0..1).
pub fn grey_image(values: &[f64], fixed: Option<(f64, f64)>) -> ColorImage {
    let (lo, hi) = fixed.unwrap_or_else(|| {
        let (mut lo, mut hi) = (f64::MAX, f64::MIN);
        for &v in values.iter().filter(|v| v.is_finite()) {
            lo = lo.min(v);
            hi = hi.max(v);
        }
        if lo > hi {
            (0.0, 0.0)
        } else {
            (lo, hi)
        }
    });
    let span = (hi - lo).max(1e-9);
    let px: Vec<u8> = values
        .iter()
        .map(|&v| {
            let t = if hi - lo < 1e-9 { 0.5 } else { ((v - lo) / span).clamp(0.0, 1.0) };
            (24.0 + 210.0 * t) as u8
        })
        .collect();
    ColorImage::from_gray([SIDE, SIDE], &px)
}

// ---------------------------------------------------------------------------------------------------------------------------------
// ST-ONBOARD: the low / current / high strip of a numeric knob

/// The three values a knob is previewed at: lower, current, higher (ascending, inside `lo..=hi`; `whole` rounds them). Half and double the current
/// value, so the strip shows what a nudge does; at 0 it uses a quarter of the range's ends; a value that cannot move one way uses the range's end.
pub fn knob_values(cur: f64, lo: f64, hi: f64, whole: bool) -> [f64; 3] {
    let (lo, hi) = (lo.max(-1.0e9), hi.min(1.0e9));
    let cur = cur.clamp(lo, hi);
    let (mut a, mut b) = if cur > 0.0 {
        (cur / 2.0, cur * 2.0)
    } else if cur < 0.0 {
        (cur * 2.0, cur / 2.0)
    } else {
        (if lo < 0.0 { lo * 0.25 } else { 0.0 }, if hi > 0.0 { hi * 0.25 } else { 0.0 })
    };
    a = a.clamp(lo, hi);
    b = b.clamp(lo, hi);
    let r = |v: f64| if whole { v.round() } else { v };
    let (mut a, cur, mut b) = (r(a), r(cur), r(b));
    if a >= cur {
        a = r(lo);
    }
    if b <= cur {
        b = r(hi);
    }
    [a.min(cur), cur, b.max(cur)]
}

/// Which knob of which layer a document path names: `band_biomes[3].layers[2].kind.amplitude` -> `(3, 2, "kind.amplitude")`.
pub fn parse_knob_path(path: &str) -> Option<(usize, usize, &str)> {
    let rest = path.strip_prefix("band_biomes[")?;
    let (i, rest) = rest.split_once(']')?;
    let rest = rest.strip_prefix(".layers[")?;
    let (j, leaf) = rest.split_once("].")?;
    Some((i.parse().ok()?, j.parse().ok()?, leaf))
}

/// What layer `j` adds to the ground when its knob `leaf` (a path inside the layer, `kind.amplitude`) is set to each of `values`: one 24 x 24 window
/// per value (`None` when that variant does not parse or compile), in the real generator. The windows share one grey range, so a bigger value
/// looks brighter / darker, not just re-stretched. The layers above `j` are not part of it.
pub fn knob_images(gen: &GenConfig, biome: i32, layers: &[TerrainLayer], j: usize, leaf: &str, values: [f64; 3], whole: bool) -> Option<[Option<ColorImage>; 3]> {
    let layer = layers.get(j)?;
    let before = &layers[..j];
    let before_values = if before.iter().any(|l| l.visible) { with_layers(gen, biome, before.to_vec()).and_then(|c| mc_core::overworld::terrain_graph_preview(&c, PREVIEW_SEED, biome, None, 0.0, 0.0, SIDE, SIDE, STEP)) } else { None };
    let mut out: [Option<Vec<f64>>; 3] = [None, None, None];
    for (k, v) in values.iter().enumerate() {
        let mut doc = serde_json::to_value(layer).ok()?;
        let num = if whole { serde_json::json!(v.round() as i64) } else { serde_json::json!(v) };
        crate::model::set(&mut doc, leaf, num).ok()?;
        let Ok(variant) = serde_json::from_value::<TerrainLayer>(doc) else { continue };
        let mut ls = before.to_vec();
        ls.push(variant);
        let Some(c) = with_layers(gen, biome, ls) else { continue };
        let Some(now) = mc_core::overworld::terrain_graph_preview(&c, PREVIEW_SEED, biome, None, 0.0, 0.0, SIDE, SIDE, STEP) else { continue };
        out[k] = Some(match &before_values {
            Some(b) => now.iter().zip(b).map(|(a, b)| a - b).collect(),
            None => now,
        });
    }
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for v in out.iter().flatten().flatten().filter(|v| v.is_finite()) {
        lo = lo.min(*v);
        hi = hi.max(*v);
    }
    if lo > hi {
        return Some([None, None, None]);
    }
    let range = Some((lo, hi));
    Some(out.map(|v| v.map(|v| grey_image(&v, range))))
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the texture cache

#[derive(Default)]
struct Inner {
    by_key: HashMap<u64, Vec<Option<TextureHandle>>>,
    /// The key last shown in a slot (used while a slider is dragged and new pictures are not made).
    last: HashMap<String, u64>,
}

/// The pictures of the panel, kept in egui's memory.
#[derive(Clone, Default)]
pub struct Cache(Arc<Mutex<Inner>>);

impl Cache {
    pub fn of(ctx: &egui::Context) -> Cache {
        let id = egui::Id::new("layers-preview-cache");
        if let Some(c) = ctx.data(|d| d.get_temp::<Cache>(id)) {
            return c;
        }
        let c = Cache::default();
        ctx.data_mut(|d| d.insert_temp(id, c.clone()));
        c
    }

    /// The pictures for `key` in `slot`. `make` runs only when they are not there yet and `allow` (false while the pointer drags: the slot keeps
    /// its last pictures then, which may be fewer or none).
    pub fn get_many(&self, ctx: &egui::Context, slot: &str, key: u64, allow: bool, make: impl FnOnce() -> Vec<Option<ColorImage>>) -> Vec<Option<TextureHandle>> {
        let Ok(mut g) = self.0.lock() else { return Vec::new() };
        if let Some(t) = g.by_key.get(&key) {
            let t = t.clone();
            g.last.insert(slot.to_string(), key);
            return t;
        }
        if !allow {
            let last = g.last.get(slot).copied();
            return last.and_then(|k| g.by_key.get(&k).cloned()).unwrap_or_default();
        }
        let tex: Vec<Option<TextureHandle>> = make().into_iter().enumerate().map(|(i, img)| img.map(|img| ctx.load_texture(format!("layer-{slot}-{key:x}-{i}"), img, TextureOptions::NEAREST))).collect();
        if g.by_key.len() > 300 {
            g.by_key.clear();
            g.last.clear();
        }
        g.by_key.insert(key, tex.clone());
        g.last.insert(slot.to_string(), key);
        tex
    }

    /// One picture ([`Cache::get_many`] with a single entry).
    pub fn get(&self, ctx: &egui::Context, slot: &str, key: u64, allow: bool, make: impl FnOnce() -> Option<ColorImage>) -> Option<TextureHandle> {
        self.get_many(ctx, slot, key, allow, || vec![make()]).into_iter().next().flatten()
    }
}

/// A stable hash of anything that serialises (the cache key of a picture).
pub fn key_of(parts: &[&str]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for p in parts {
        p.hash(&mut h);
    }
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_worldgen_config::{BandBiome, LayerKind, NoiseShape};

    fn gen_with(layers: Vec<TerrainLayer>) -> GenConfig {
        let mut g = GenConfig::default();
        let mut b = BandBiome::frozen_peaks();
        b.name = "kp".into();
        b.id = 41;
        b.decorator.biome = 41;
        b.base_height = Some(0.4);
        b.height_variation = Some(0.5);
        b.layers = layers;
        g.band_biomes.push(b);
        g
    }

    fn noise(amp: f32) -> TerrainLayer {
        TerrainLayer::new(LayerKind::Noise { shape: NoiseShape::Plain, scale: 128.0, octaves: 2, amplitude: amp, warp: 0.0 })
    }

    #[test]
    fn every_kind_and_mask_has_help_text() {
        let m = [
            LayerMask::Height { min: 60.0, max: 120.0, fade: 8.0 },
            LayerMask::Slope { min: 0.0, max: 1.0, fade: 0.0 },
            LayerMask::Noise { scale: 128.0, octaves: 2, threshold: 0.0, fade: 0.2, salt: None },
            LayerMask::Interior { start: 0.0, full: 32.0 },
            LayerMask::OceanDistance { min: 0.0, max: 32.0, fade: 8.0 },
            LayerMask::Region { field: "inside".into(), min: 0.5, max: 1.0, fade: 0.2 },
        ];
        for mk in &m {
            assert!(mask_help(mk).len() > 20);
        }
        for b in LayerBlend::ALL {
            assert!(blend_help(b).len() > 10 && !blend_title(b).is_empty());
        }
        assert!(kind_help(&noise(5.0).kind).contains("hills"));
    }

    #[test]
    fn a_layer_picture_is_what_it_adds_and_a_hidden_layer_has_none() {
        let mut hidden = noise(10.0);
        hidden.visible = false;
        let g = gen_with(vec![noise(30.0), hidden, noise(-8.0)]);
        let layers = g.band_biomes[0].layers.clone();
        let p = prefix_values(&g, 41, &layers);
        assert_eq!(p.len(), 3);
        // the hidden middle layer adds nothing: its prefix equals the one before
        assert_eq!(p[1], p[0]);
        let c0 = contribution(&p, 0).expect("the first layer makes ground");
        assert!(c0.iter().any(|v| v.abs() > 0.5));
        let c1 = contribution(&p, 1).expect("same as the prefix");
        assert!(c1.iter().all(|v| v.abs() < 1e-9));
        // the last layer's contribution plus the first's is the whole ground
        let c2 = contribution(&p, 2).unwrap();
        let whole = p[2].as_ref().unwrap();
        for i in 0..whole.len() {
            assert!((c0[i] + c2[i] - whole[i]).abs() < 1e-6);
        }
    }

    #[test]
    fn a_mask_picture_is_the_mask_between_zero_and_one() {
        let g = gen_with(vec![noise(30.0)]);
        let m = LayerMask::Noise { scale: 64.0, octaves: 2, threshold: 0.0, fade: 0.3, salt: None };
        let v = mask_values(&g, 41, &m, 0, 0, 0.0).expect("the probe compiles");
        assert_eq!(v.len(), SIDE * SIDE);
        assert!(v.iter().all(|x| (-1e-9..=1.0 + 1e-9).contains(x)), "{:?}", v.iter().cloned().fold(f64::NAN, f64::max));
        assert!(v.iter().any(|x| *x < 0.3) && v.iter().any(|x| *x > 0.7), "a noise mask has dark and light patches");
        // an interior mask with the synthetic column (half the cap deep inside) is a constant
        let flat = mask_values(&g, 41, &LayerMask::Height { min: -1000.0, max: 1000.0, fade: 0.0 }, 0, 0, 0.0).unwrap();
        assert!(flat.iter().all(|x| (x - 1.0).abs() < 1e-9));
    }

    #[test]
    fn a_knob_strip_has_three_ascending_values_inside_the_range() {
        for (cur, lo, hi, whole) in [(24.0, -512.0, 512.0, false), (3.0, 1.0, 6.0, true), (0.0, 0.0, 1.0, false), (-30.0, -512.0, 512.0, false), (256.0, 16.0, 4096.0, false), (6.0, 1.0, 6.0, true), (1.0, 1.0, 6.0, true)] {
            let v = knob_values(cur, lo, hi, whole);
            assert!(v[0] <= v[1] && v[1] <= v[2], "{v:?}");
            assert!(v.iter().all(|x| *x >= lo && *x <= hi), "{v:?} in {lo}..{hi}");
            assert_eq!(v[1], cur);
            if whole {
                assert!(v.iter().all(|x| x.fract() == 0.0), "{v:?}");
            }
            assert!(v[0] < v[2], "the strip must show a difference: {v:?}");
        }
    }

    #[test]
    fn knob_paths_name_their_layer() {
        assert_eq!(parse_knob_path("band_biomes[3].layers[2].kind.amplitude"), Some((3, 2, "kind.amplitude")));
        assert_eq!(parse_knob_path("band_biomes[0].layers[11].strength"), Some((0, 11, "strength")));
        assert_eq!(parse_knob_path("band_biomes[0].cave_layers[1].x"), None);
        assert_eq!(parse_knob_path("carvers.extra[1].cave_layers[0].strength"), None);
    }

    #[test]
    fn the_amplitude_strip_grows_with_the_value_and_the_middle_one_is_the_layer_itself() {
        let g = gen_with(vec![noise(30.0), noise(10.0)]);
        let layers = g.band_biomes[0].layers.clone();
        let vals = knob_values(10.0, -512.0, 512.0, false);
        let strip = knob_images(&g, 41, &layers, 1, "kind.amplitude", vals, false).expect("a strip");
        assert!(strip.iter().all(Option::is_some));
        // the current value's picture is the layer's own contribution
        let p = prefix_values(&g, 41, &layers);
        let own = contribution(&p, 1).unwrap();
        let (mut lo, mut hi) = (f64::MAX, f64::MIN);
        let spread = |img: &ColorImage| img.pixels.iter().map(|c| c.r() as i32).max().unwrap() - img.pixels.iter().map(|c| c.r() as i32).min().unwrap();
        let widths: Vec<i32> = strip.iter().map(|i| spread(i.as_ref().unwrap())).collect();
        assert!(widths[0] < widths[2], "double the amplitude spreads wider than half: {widths:?}");
        for v in &own {
            lo = lo.min(*v);
            hi = hi.max(*v);
        }
        assert!(hi - lo > 1.0, "the layer adds relief");
        // a knob that is not in the layer gives no strip
        assert!(knob_images(&g, 41, &layers, 1, "kind.nothing_here", vals, false).is_some_and(|s| s.iter().all(Option::is_none)));
        assert!(knob_images(&g, 41, &layers, 9, "kind.amplitude", vals, false).is_none());
    }

    #[test]
    fn grey_images_scale_and_a_flat_picture_is_mid_grey() {
        let ramp: Vec<f64> = (0..SIDE * SIDE).map(|i| i as f64).collect();
        let img = grey_image(&ramp, None);
        assert_eq!(img.size, [SIDE, SIDE]);
        assert!(img.pixels[0].r() < img.pixels[SIDE * SIDE - 1].r());
        let flat = grey_image(&vec![3.0; SIDE * SIDE], None);
        assert_eq!(flat.pixels[0].r(), flat.pixels[100].r());
    }
}
