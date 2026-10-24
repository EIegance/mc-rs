//! Render Scale for low-end hardware (slice LOWEND-2; **not vanilla**, Rust-only, Vulkan renderer, off by default): the options `render_scale`
//! (25 to 100 per cent, 100 is off) and `upscaler` (`nearest`, `bilinear`; `--render-scale`, `MC_RENDER_SCALE`, `MC_UPSCALER`, the Extensions
//! screen and the launcher's Extensions page).
//!
//! With a scale under 100 the 3D world (`Game::render_world`: sky, terrain, entities, particles, weather, the hand) is drawn into an
//! offscreen target of that share of the window's size and stretched over the frame (`render_vk::emu::world_target`); the GUI is drawn on the
//! frame itself afterwards, at the window's size. At 100 nothing is recorded and the frame is the old frame, byte for byte. The OpenGL
//! renderer ignores both options (LOWEND-3 will give it the same).

use std::sync::atomic::{AtomicU8, Ordering};

/// The smallest share.
pub const MIN_PERCENT: u8 = 25;

/// The upscalers, in the order of their file words.
pub const UPSCALERS: [&str; 2] = ["nearest", "bilinear"];

static SCALE: AtomicU8 = AtomicU8::new(100);
static UPSCALER: AtomicU8 = AtomicU8::new(1);

/// The share of the window's size the world is drawn at now, in per cent: 100 is off.
pub fn get() -> u8 {
    SCALE.load(Ordering::Relaxed)
}

/// Sets the share (limited to 25 to 100).
pub fn set(percent: u8) {
    SCALE.store(percent.clamp(MIN_PERCENT, 100), Ordering::Relaxed);
}

/// The upscaler now: 0 nearest, 1 bilinear.
pub fn upscaler() -> u8 {
    UPSCALER.load(Ordering::Relaxed)
}

/// Sets the upscaler (anything above the last is the last).
pub fn set_upscaler(index: u8) {
    UPSCALER.store(index.min(UPSCALERS.len() as u8 - 1), Ordering::Relaxed);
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
        assert_eq!(parse_upscaler("fsr"), None);
        assert_eq!(parse_upscaler_arg(None, None), 1);
        assert_eq!(parse_upscaler_arg(Some("nearest"), Some("bilinear")), 0);
        assert_eq!(parse_upscaler_arg(Some("fsr"), Some("nearest")), 1);
        for i in 0..UPSCALERS.len() as u8 {
            assert_eq!(parse_upscaler(upscaler_text(i)), Some(i));
        }
        assert_eq!(upscaler_text(9), "bilinear");
    }

    #[test]
    fn the_statics_are_limited() {
        let (old, old_up) = (get(), upscaler());
        set(10);
        assert_eq!(get(), 25);
        set(200);
        assert_eq!(get(), 100);
        set(60);
        assert_eq!(get(), 60);
        set_upscaler(7);
        assert_eq!(upscaler(), 1);
        set_upscaler(0);
        assert_eq!(upscaler(), 0);
        set(old);
        set_upscaler(old_up);
    }
}
