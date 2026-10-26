//! Render Scale for low-end hardware (slice LOWEND-2; **not vanilla**, Rust-only, Vulkan renderer, off by default): the options `render_scale`
//! (25 to 100 per cent, 100 is off) and `upscaler` (`nearest`, `bilinear`, `sharp`, `fsr`, `taau`; `--render-scale`, `MC_RENDER_SCALE`, `MC_UPSCALER`, the
//! Extensions screen and the launcher's Extensions page).
//!
//! With a scale under 100 the 3D world (`Game::render_world`: sky, terrain, entities, particles, weather, the hand) is drawn into an
//! offscreen target of that share of the window's size and stretched over the frame (`render_vk::emu::world_target`); the GUI is drawn on the
//! frame itself afterwards, at the window's size. At 100 nothing is recorded and the frame is the old frame, byte for byte. The OpenGL
//! renderer ignores both options (LOWEND-3 will give it the same).
//!
//! `taau` (AA-2) is the temporal upscaler: the world is drawn with a jittered projection and rebuilt from the frames before (`taau.rs`,
//! `render_vk::emu::taau`). It works at any scale, at 100 it is plain temporal anti-aliasing (the frame is drawn through the world target even
//! then), it replaces the `antialiasing` option while it is on, and `taau_sharpness` sets its sharpening.
//!
//! `sharp` (Sharp Bilinear) and `fsr` (FSR 1: AMD's EASU + RCAS, LOWEND-4) are spatial: no history, no ghosting. Both sharpen by
//! `upscale_sharpness` (their own row; TAAU keeps `taau_sharpness`).

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

/// The smallest share.
pub const MIN_PERCENT: u8 = 25;

/// The upscalers, in the order of their file words.
pub const UPSCALERS: [&str; 5] = ["nearest", "bilinear", "sharp", "fsr", "taau"];

/// The index of `bilinear` in [`UPSCALERS`].
pub const BILINEAR: u8 = 1;

/// The index of `sharp` (Sharp Bilinear: bilinear taps, RCAS sharpening) in [`UPSCALERS`].
pub const SHARP: u8 = 2;

/// The index of `fsr` (FSR 1: EASU + RCAS) in [`UPSCALERS`].
pub const FSR: u8 = 3;

/// The index of `taau` in [`UPSCALERS`].
pub const TAAU: u8 = 4;

static NON_NATIVE: AtomicBool = AtomicBool::new(false);
static SCALE: AtomicU8 = AtomicU8::new(100);
static UPSCALER: AtomicU8 = AtomicU8::new(1);
static TAAU_SHARPNESS: AtomicU8 = AtomicU8::new(DEFAULT_TAAU_SHARPNESS);
static UPSCALE_SHARPNESS: AtomicU8 = AtomicU8::new(DEFAULT_UPSCALE_SHARPNESS);

/// The default sharpening strength of the temporal upscaler, in per cent.
pub const DEFAULT_TAAU_SHARPNESS: u8 = 70;

/// The default sharpening strength of Sharp Bilinear and FSR 1 (RCAS), in per cent: one stop down from the full strength.
pub const DEFAULT_UPSCALE_SHARPNESS: u8 = 50;

/// Whether Non-Native Rendering is on (PT9-NATIVE, `non_native_rendering`): off by default. While it is off [`get`] says 100 and [`upscaler`] says
/// bilinear whatever the options hold, so no render-scale target, no upscaler, TAAU or sharpening pass is ever recorded.
pub fn non_native() -> bool {
    NON_NATIVE.load(Ordering::Relaxed)
}

/// Sets the switch.
pub fn set_non_native(on: bool) {
    NON_NATIVE.store(on, Ordering::Relaxed);
}

/// The share of the window's size the world is drawn at now, in per cent: 100 is off (and is all it says while Non-Native Rendering is off).
pub fn get() -> u8 {
    if !non_native() {
        return 100;
    }
    SCALE.load(Ordering::Relaxed)
}

/// Sets the share (limited to 25 to 100).
pub fn set(percent: u8) {
    SCALE.store(percent.clamp(MIN_PERCENT, 100), Ordering::Relaxed);
}

/// The upscaler now: 0 nearest, 1 bilinear, 2 sharp, 3 fsr, 4 taau (bilinear, the plain stretch, while Non-Native Rendering is off).
pub fn upscaler() -> u8 {
    if !non_native() {
        return BILINEAR;
    }
    UPSCALER.load(Ordering::Relaxed)
}

/// Sets the upscaler (anything above the last is the last).
pub fn set_upscaler(index: u8) {
    UPSCALER.store(index.min(UPSCALERS.len() as u8 - 1), Ordering::Relaxed);
}

/// The temporal upscaler's sharpening strength now, in per cent (0 is off).
pub fn taau_sharpness() -> u8 {
    TAAU_SHARPNESS.load(Ordering::Relaxed)
}

/// Sets the temporal upscaler's sharpening strength (limited to 0 to 100).
pub fn set_taau_sharpness(percent: u8) {
    TAAU_SHARPNESS.store(percent.min(100), Ordering::Relaxed);
}

/// The sharpening strength of Sharp Bilinear and FSR 1 now, in per cent (0 is off: plain bilinear / plain EASU).
pub fn upscale_sharpness() -> u8 {
    UPSCALE_SHARPNESS.load(Ordering::Relaxed)
}

/// Sets the sharpening strength of Sharp Bilinear and FSR 1 (limited to 0 to 100).
pub fn set_upscale_sharpness(percent: u8) {
    UPSCALE_SHARPNESS.store(percent.min(100), Ordering::Relaxed);
}

/// A share in the file's words: `25` to `100` (a number, optionally with `%`, limited to the range). Anything else is `None`.
pub fn parse_percent(text: &str) -> Option<u8> {
    let n = text.trim().trim_end_matches('%').trim().parse::<u32>().ok()?;
    Some(n.clamp(u32::from(MIN_PERCENT), 100) as u8)
}

/// `--render-scale <value>` (wins) or `MC_RENDER_SCALE`: a share. Anything else (missing, garbage) is 100.
pub fn parse(arg: Option<&str>, env: Option<&str>) -> u8 {
    arg.or(env).and_then(parse_percent).unwrap_or(100)
}

/// An upscaler's index from its word (`nearest`, `bilinear`).
pub fn parse_upscaler(text: &str) -> Option<u8> {
    let t = text.trim().to_ascii_lowercase();
    UPSCALERS.iter().position(|u| *u == t).map(|i| i as u8)
}

/// The file's word of an upscaler index.
pub fn upscaler_text(index: u8) -> &'static str {
    UPSCALERS[usize::from(index).min(UPSCALERS.len() - 1)]
}

/// `--upscaler <value>` (wins) or `MC_UPSCALER`. Anything else is bilinear.
pub fn parse_upscaler_arg(arg: Option<&str>, env: Option<&str>) -> u8 {
    arg.or(env).and_then(parse_upscaler).unwrap_or(1)
}

/// Whether the frame loop draws the world through the render-scale target: a share under 100 on the Vulkan renderer.
pub fn active() -> bool {
    get() < 100 && crate::vk_backend::world_scale_available()
}

/// Whether the temporal upscaler draws the world: the `taau` upscaler on the Vulkan renderer (at any share, 100 included).
pub fn taau_active() -> bool {
    upscaler() == TAAU && crate::vk_backend::world_scale_available()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_share_is_a_number_limited_to_25_to_100() {
        for (text, want) in [("100", 100), ("75", 75), (" 50 % ", 50), ("25", 25), ("10", 25), ("0", 25), ("300", 100)] {
            assert_eq!(parse_percent(text), Some(want), "{text}");
        }
        for bad in ["", "half", "-5", "7.5", "off"] {
            assert_eq!(parse_percent(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_flag_wins_over_the_variable_and_garbage_is_100() {
        assert_eq!(parse(None, None), 100);
        assert_eq!(parse(Some("50"), None), 50);
        assert_eq!(parse(None, Some("75")), 75);
        assert_eq!(parse(Some("100"), Some("50")), 100, "the flag wins");
        assert_eq!(parse(Some("lots"), Some("50")), 100, "a garbage flag is not looked past");
    }

    #[test]
    fn the_upscalers_have_words_and_an_unknown_one_is_bilinear() {
        assert_eq!(parse_upscaler("Nearest"), Some(0));
        assert_eq!(parse_upscaler(" bilinear "), Some(1));
        assert_eq!(parse_upscaler("TAAU"), Some(TAAU));
        assert_eq!((parse_upscaler("sharp"), parse_upscaler("FSR")), (Some(SHARP), Some(FSR)));
        assert_eq!(parse_upscaler("fsr2"), None);
        assert_eq!(parse_upscaler_arg(None, None), 1);
        assert_eq!(parse_upscaler_arg(Some("nearest"), Some("bilinear")), 0);
        assert_eq!(parse_upscaler_arg(Some("fsr"), Some("nearest")), FSR);
        assert_eq!(parse_upscaler_arg(Some("fsr2"), Some("nearest")), 1);
        for i in 0..UPSCALERS.len() as u8 {
            assert_eq!(parse_upscaler(upscaler_text(i)), Some(i));
        }
        assert_eq!(upscaler_text(9), "taau");
    }

    #[test]
    fn the_statics_are_limited_and_the_switch_masks_them() {
        let (old_on, old, old_up) = (non_native(), get(), upscaler());
        // PT9-NATIVE: with the switch off the options hold their values but the world is native: scale 100, the plain stretch, no TAAU, nothing recorded
        set_non_native(false);
        set(50);
        set_upscaler(TAAU);
        assert_eq!((get(), upscaler(), active(), taau_active()), (100, BILINEAR, false, false));
        set_non_native(true);
        assert_eq!((get(), upscaler()), (50, TAAU));
        set_non_native(true);
        set(10);
        assert_eq!(get(), 25);
        set(200);
        assert_eq!(get(), 100);
        set(60);
        assert_eq!(get(), 60);
        set_upscaler(7);
        assert_eq!(upscaler(), TAAU);
        set_upscaler(0);
        assert_eq!(upscaler(), 0);
        set(old);
        set_upscaler(old_up);
        set_non_native(old_on);
    }

    #[test]
    fn the_sharpening_is_limited_to_0_to_100() {
        let old = taau_sharpness();
        assert_eq!(DEFAULT_TAAU_SHARPNESS, 70);
        set_taau_sharpness(250);
        assert_eq!(taau_sharpness(), 100);
        set_taau_sharpness(0);
        assert_eq!(taau_sharpness(), 0);
        set_taau_sharpness(old);
    }

    #[test]
    fn the_spatial_sharpening_is_limited_to_0_to_100() {
        let old = upscale_sharpness();
        assert_eq!(DEFAULT_UPSCALE_SHARPNESS, 50);
        set_upscale_sharpness(250);
        assert_eq!(upscale_sharpness(), 100);
        set_upscale_sharpness(0);
        assert_eq!(upscale_sharpness(), 0);
        set_upscale_sharpness(old);
    }
}
