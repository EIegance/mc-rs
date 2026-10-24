//! The zoom key (EXT-ZOOM; **not vanilla**, OptiFine's zoom): while the zoom key is held and no screen is open, the world's field of view
//! is divided by 4 and the mouse turns a quarter as fast, so the view zooms in and the turns stay as precise. Let go, or with `zoom_key=off`
//! in the Rust graphics file, the picture and the mouse are vanilla's. The key is the last of the controls (`key.zoom` in options.txt,
//! `key_key.zoom:46`, C by default): vanilla's own options loader ignores a key it does not know.
//!
//! The held item (the hand's projection) is not zoomed; the fishing line follows the zoomed world FOV through `rod_fix.rs`. Smooth camera is
//! not part of this (the mouse is not smoothed while zoomed).

use crate::Ctx;

/// The index of the zoom key in `GameOptions::keys` (the fifteenth binding, after `key.command`).
pub const KEY_INDEX: usize = 14;
/// The FOV divisor, and the mouse factor, while zoomed (OptiFine's zoom factor).
pub const FACTOR: f32 = 4.0;

/// Whether the zoom is asked for now: the option is on and the zoom key is down. The caller checks that no screen is open.
pub fn held(ctx: &Ctx) -> bool {
    crate::gfx_options::zoom_key() && ctx.keys_down.contains(&ctx.options.keys[KEY_INDEX].code)
}

/// `fov` while zoomed: `fov / 4`; `fov` itself (the same bits) otherwise.
pub fn fov(fov: f32, zoomed: bool) -> f32 {
    if zoomed {
        fov / FACTOR
    } else {
        fov
    }
}

/// The factor on the mouse look while zoomed: `1 / 4`; exactly `1` otherwise.
pub fn mouse_factor(zoomed: bool) -> f32 {
    if zoomed {
        1.0 / FACTOR
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fov_is_a_quarter_while_zoomed_and_untouched_otherwise() {
        for fov_in in [30.0f32, 70.0, 110.0, 60.0 * 70.0 / 70.0] {
            assert_eq!(fov(fov_in, false).to_bits(), fov_in.to_bits());
            assert_eq!(fov(fov_in, true), fov_in / 4.0);
        }
        assert_eq!(fov(70.0, true), 17.5);
    }

    #[test]
    fn the_mouse_turns_a_quarter_as_fast_while_zoomed() {
        assert_eq!(mouse_factor(false).to_bits(), 1.0f32.to_bits());
        assert_eq!(mouse_factor(true), 0.25);
        // the look as the game multiplies it: unzoomed, the product is the vanilla one bit for bit
        let f = 0.7f32;
        assert_eq!((f * mouse_factor(false)).to_bits(), f.to_bits());
        assert_eq!(f * mouse_factor(true), 0.175);
    }

    #[test]
    fn the_zoom_key_is_the_last_binding_and_c_by_default() {
        let dir = std::env::temp_dir().join(format!("mcr-zoom-key-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let o = crate::options::GameOptions::new(&dir);
        assert_eq!(o.keys.len(), crate::light_overlay::KEY_INDEX + 1);
        assert_eq!((o.keys[KEY_INDEX].name, o.keys[KEY_INDEX].code), ("key.zoom", 46));
    }
}
