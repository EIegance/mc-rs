//! HDR output (not vanilla, off by default; `docs/extensions/hdr/PLAN.md`): the options and the client's hooks. The renderer's side is
//! `render_vk::hdr` (the RGBA16F frame, the encoding pass into an HDR10 / scRGB swapchain).
//!
//! Keys (Graphics > Shine):
//! - `hdr=on|off` (default off; applies on restart): HDR output on a display that offers it (Windows HDR on). Off, or no HDR display: the frames are
//!   those of before.
//! - `hdr_paper_white=80..400` (nits, default 200; live): the brightness of white paper, the GUI and the SDR part of the picture.
//! - `hdr_max_nits=0|400..4000` (nits, default 0 = Auto; live): the brightness the highlights reach (Auto: 1000 until the display's own peak is read).
//!
//! - `hdr_gamma=2.2|srgb` (default 2.2; live): how the SDR picture (everything that is not a highlight) is decoded: the pure power 2.2 an SDR monitor shows
//!   (deep shadows, the look of the SDR game) or the piecewise sRGB curve (lifted shadows, what Windows does with SDR content).
//!
//! What goes above paper white: the terrain's emissive texels (SHINE's mask: lava, glowstone, fire, torch flames ...) and the draws this module marks
//! with [`emissive`] (the sun, lightning, the end portal).

use crate::gfx_options::parse_bool;
use std::sync::atomic::{AtomicBool, Ordering};

/// The keys in the order of the file.
#[cfg_attr(not(test), allow(dead_code))]
pub const KEYS: &[&str] = &["hdr", "hdr_paper_white", "hdr_max_nits", "hdr_gamma"];

pub const DEFAULT_PAPER_WHITE: u16 = 200;
pub const PAPER_WHITE_MIN: u16 = 80;
pub const PAPER_WHITE_MAX: u16 = 400;
pub const MAX_NITS_MIN: u16 = 400;
pub const MAX_NITS_MAX: u16 = 4000;
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
/// `hdr_max_nits` Auto (0) while the display's peak is not known.
pub const AUTO_MAX_NITS: u16 = 1000;
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
/// How far the bright part of an emissive terrain texel goes above paper white, in 1/1000 of the way (in the frame's units: 1.6 x white for a white
/// texel, see `render_vk::hdr::to_nits`: 60 % of the way from paper white to the max brightness).
pub const TERRAIN_GAIN: u16 = 600;

/// The options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HdrOptions {
    pub on: bool,
    pub paper_white: u16,
    /// 0 = Auto.
    pub max_nits: u16,
    /// `hdr_gamma`: the pure 2.2 decode (true, the default) or the piecewise sRGB curve.
    pub gamma22: bool,
}

impl Default for HdrOptions {
    fn default() -> Self {
        Self { on: false, paper_white: DEFAULT_PAPER_WHITE, max_nits: 0, gamma22: true }
    }
}

impl HdrOptions {
    #[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
    /// Paper white and the max brightness in nits as the renderer takes them (Auto resolved).
    pub fn nits(self) -> (f32, f32) {
        let max = if self.max_nits == 0 { AUTO_MAX_NITS } else { self.max_nits };
        (f32::from(self.paper_white), f32::from(max))
    }
}

fn parse_nits(v: &str, lo: u16, hi: u16) -> Option<u16> {
    let n: u16 = v.trim().trim_end_matches("nits").trim().parse().ok()?;
    (lo..=hi).contains(&n).then_some(n)
}

/// The options from the file / environment values: a bad value warns once and keeps the default.
pub fn resolve(value: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>) -> HdrOptions {
    let mut o = HdrOptions::default();
    if let Some(v) = value("hdr") {
        match parse_bool(&v) {
            Some(b) => o.on = b,
            None => warnings.push(format!("hdr '{v}' is not on or off, using off")),
        }
    }
    if let Some(v) = value("hdr_paper_white") {
        match parse_nits(&v, PAPER_WHITE_MIN, PAPER_WHITE_MAX) {
            Some(n) => o.paper_white = n,
            None => warnings.push(format!("hdr_paper_white '{v}' is not {PAPER_WHITE_MIN} to {PAPER_WHITE_MAX}, using {DEFAULT_PAPER_WHITE}")),
        }
    }
    if let Some(v) = value("hdr_max_nits") {
        let t = v.trim();
        if t == "0" || t.eq_ignore_ascii_case("auto") {
            o.max_nits = 0;
        } else {
            match parse_nits(t, MAX_NITS_MIN, MAX_NITS_MAX) {
                Some(n) => o.max_nits = n,
                None => warnings.push(format!("hdr_max_nits '{v}' is not 0 (Auto) or {MAX_NITS_MIN} to {MAX_NITS_MAX}, using Auto")),
            }
        }
    }
    if let Some(v) = value("hdr_gamma") {
        match v.trim().to_ascii_lowercase().as_str() {
            "2.2" => o.gamma22 = true,
            "srgb" => o.gamma22 = false,
            _ => warnings.push(format!("hdr_gamma '{v}' is not 2.2 or srgb, using 2.2")),
        }
    }
    o
}

/// The file's text of every key, in the order of [`KEYS`].
pub fn entries(o: &HdrOptions) -> Vec<(String, String)> {
    vec![
        ("hdr".into(), if o.on { "on" } else { "off" }.to_string()),
        ("hdr_paper_white".into(), o.paper_white.to_string()),
        ("hdr_max_nits".into(), o.max_nits.to_string()),
        ("hdr_gamma".into(), if o.gamma22 { "2.2" } else { "srgb" }.to_string()),
    ]
}

/// The options as the settings store holds them now (the calibration screen edits them live): the file's values, the defaults for the keys it lacks.
pub fn live() -> HdrOptions {
    crate::settings_store::with(|s| resolve(&|k| s.get(k).map(str::to_string), &mut Vec::new()))
}

/// The calibration screen's max-brightness pattern for the next frames: `rect` in window pixels (x0, y0, x1, y1), the disc at `nits`. The Vulkan
/// renderer's HDR pass draws it; nothing without it.
pub fn set_calibration(rect: [f32; 4], nits: f32) {
    #[cfg(feature = "vulkan")]
    render_vk::hdr::set_calibration(Some(render_vk::hdr::Calibration { rect, nits }));
    #[cfg(not(feature = "vulkan"))]
    let _ = (rect, nits);
}

/// The calibration pattern is gone (the screen closed or went to another page).
pub fn clear_calibration() {
    #[cfg(feature = "vulkan")]
    render_vk::hdr::set_calibration(None);
}

// ---- the running renderer

/// The frame is the renderer's RGBA16F HDR frame (set once at start-up by the Vulkan backend).
static ACTIVE: AtomicBool = AtomicBool::new(false);

#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
pub fn set_active(on: bool) {
    ACTIVE.store(on, Ordering::Relaxed);
}

/// Whether the frame is the HDR frame (false with HDR off, with the GL renderer, or without an HDR display at start-up).
pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

/// The draws from here are a light source (`on`) or not: they go above paper white in the HDR frame. Nothing while the frame is not the HDR frame
/// (the frames are then exactly those without HDR). Pairs: `emissive(true)` ... `emissive(false)` round the light's own draws.
pub fn emissive(on: bool) {
    if !active() {
        return;
    }
    #[cfg(feature = "vulkan")]
    if let Some(emu) = render_vk::emu::active() {
        emu.hdr_emissive(on);
    }
    #[cfg(not(feature = "vulkan"))]
    let _ = on;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn resolve_map(m: &[(&str, &str)]) -> (HdrOptions, Vec<String>) {
        let map: HashMap<String, String> = m.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let mut w = Vec::new();
        let o = resolve(&|k| map.get(k).cloned(), &mut w);
        (o, w)
    }

    #[test]
    fn the_defaults_are_off_200_auto() {
        let (o, w) = resolve_map(&[]);
        assert_eq!(o, HdrOptions { on: false, paper_white: 200, max_nits: 0, gamma22: true });
        assert!(w.is_empty());
        assert_eq!(o.nits(), (200.0, 1000.0));
    }

    #[test]
    fn values_parse_and_bad_ones_warn_and_keep_the_default() {
        let (o, w) = resolve_map(&[("hdr", "on"), ("hdr_paper_white", "250"), ("hdr_max_nits", "1400")]);
        assert_eq!(o, HdrOptions { on: true, paper_white: 250, max_nits: 1400, gamma22: true });
        assert!(w.is_empty());
        assert_eq!(o.nits(), (250.0, 1400.0));
        let (o, w) = resolve_map(&[("hdr", "maybe"), ("hdr_paper_white", "20"), ("hdr_max_nits", "9000")]);
        assert_eq!(o, HdrOptions::default());
        assert_eq!(w.len(), 3, "{w:?}");
        let (o, _) = resolve_map(&[("hdr_max_nits", "auto")]);
        assert_eq!(o.max_nits, 0);
        let (o, w) = resolve_map(&[("hdr_gamma", "sRGB")]);
        assert!(!o.gamma22 && w.is_empty());
        let (o, w) = resolve_map(&[("hdr_gamma", "1.8")]);
        assert!(o.gamma22 && w.len() == 1);
    }

    #[test]
    fn the_entries_round_trip_in_key_order() {
        let o = HdrOptions { on: true, paper_white: 120, max_nits: 600, gamma22: false };
        let e = entries(&o);
        assert_eq!(e.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), KEYS);
        let map: Vec<(&str, &str)> = e.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        assert_eq!(resolve_map(&map).0, o);
        assert_eq!(entries(&HdrOptions::default())[2].1, "0");
        assert_eq!(entries(&HdrOptions::default())[3].1, "2.2");
    }

    #[test]
    fn marking_a_light_does_nothing_without_the_hdr_frame() {
        // (no emulator, no HDR frame: the call returns at once)
        assert!(!active());
        emissive(true);
        emissive(false);
    }
}
