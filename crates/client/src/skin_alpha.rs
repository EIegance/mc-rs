//! Semi-transparent skin pixels (slice EXT-SKINA; **not vanilla**, Rust-only, off by default): the option `skin_transparency`
//! (`--skin-transparency on|off`, `MC_SKIN_TRANSPARENCY`, the Extensions screen and the launcher's Extensions page).
//!
//! What the client does with skin alpha today (and with the option off, which is vanilla's draw call for call): the entity pass runs with the
//! alpha test `GREATER 0.1`, so a texel of alpha 0 (and 1 to 25) is not drawn and every other texel is drawn fully opaque, with blending off. The
//! port does not run 1.6.4's `SkinImageProcessor` on the skin (the original forces the base layers opaque with `setOpaque` and clears the hat
//! layer when it has no texel under alpha 128): a skin file is used as it is, so a deleted pixel is a hole on the base layers too.
//! That is the behaviour the user wants kept ("it's perfect").
//!
//! With the option on, a player's model is drawn in two passes:
//!
//! 1. the opaque pass, the normal draw with the alpha test at [`OPAQUE_REF`]: only the texels of alpha 255 (they write colour and depth);
//! 2. the blended pass, once every entity of the batch has been drawn (`entity_render::render_translucent_skins`, so that a blended pixel
//!    always comes after the opaque ones and the entity order of P7-12 stays as it is), farthest player first: `GL_BLEND` with
//!    `SRC_ALPHA, ONE_MINUS_SRC_ALPHA`, depth test on and depth writes off, the alpha test `LESS` [`OPAQUE_REF`]: the texels of alpha 0 to 254.
//!    Alpha 0 adds nothing (the blend factor is 0), so those pixels stay invisible exactly as before; 1 to 254 show the body, the other
//!    layers and the world behind them. The hat layer is the last part of the model, so it blends over the head under it.
//!
//! A skin without a semi-transparent texel looks the same with the option on and off (pixel for pixel).

use std::sync::atomic::{AtomicBool, Ordering};

/// The alpha reference that splits the two passes: a texel of alpha 255 is `1.0` and passes `GREATER`, alpha 254 is `0.996` and does not.
pub const OPAQUE_REF: f32 = 0.998;

static ENABLED: AtomicBool = AtomicBool::new(false);

/// Whether the semi-transparent skin pixels are drawn (blended).
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Sets the switch (at start from the options, and live from the Extensions screen).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// `--skin-transparency on|off` (wins) or `MC_SKIN_TRANSPARENCY`: `on`/`1`/`true`/`yes`, `off`/`0`/`false`/`no`. Anything else (missing,
/// garbage) is the default: off (vanilla's draw).
pub fn parse(arg: Option<&str>, env: Option<&str>) -> bool {
    let Some(text) = arg.or(env) else { return false };
    matches!(text.trim().to_ascii_lowercase().as_str(), "on" | "1" | "true" | "yes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flag_wins_over_the_variable_and_anything_else_is_off() {
        assert!(!parse(None, None));
        assert!(parse(Some("on"), None));
        assert!(parse(None, Some("1")));
        assert!(!parse(Some("off"), Some("1")), "the flag wins");
        assert!(parse(Some(" YES "), Some("0")));
        assert!(!parse(Some("maybe"), Some("1")), "a garbage flag is not looked past");
        assert!(!parse(None, Some("")));
    }

    #[test]
    fn the_reference_splits_alpha_255_from_alpha_254() {
        // (the texture's alpha is a byte / 255; the vertex colour's alpha is 1.0)
        let byte = |a: u8| f32::from(std::hint::black_box(a)) / 255.0;
        assert!(byte(255) > OPAQUE_REF);
        assert!(byte(254) < OPAQUE_REF);
    }
}
