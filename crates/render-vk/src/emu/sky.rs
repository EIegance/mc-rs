//! The sky after the opaque terrain (SOD-22, `docs/research/SODIUM_GAPS.md` row 8): `renderSky` fills the whole screen (the dome is a plane at y 16
//! whose far side reaches past the horizon) and the opaque terrain then overdraws most of it. Drawn after the terrain with the viewport's depth range
//! `[0, 0]` and the depth function `GL_EQUAL`, the sky reaches only the pixels no terrain wrote: the depth buffer holds its cleared value there
//! (`0` under reverse-Z) and nowhere else, since the sky writes no depth (`renderSky` masks it). The pixels it reaches get what they got before,
//! from the same draws in the same order, so the picture is the same; the others are the terrain's, which overdrew the sky there.
//!
//! The client decides when this is allowed (nothing between the sky and the terrain may read the colour: the clouds drawn before the terrain
//! blend over the sky, so they keep the old order) and brackets the sky's GL calls with [`Emu::sky_depth_flat`]. The depth range is not GL state the
//! game sets (the dispatch has no `glDepthRange`): it is a flag of the emulator's state, carried by the draw's dynamic state like the depth function.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::Emu;

/// `vk_sky_after_opaque` (the client sets it at start and live).
static ENABLED: AtomicBool = AtomicBool::new(false);
/// Skies drawn after the terrain since the start (`MC_GFX_DIFF=vk_sky_after_opaque` proves the option did something).
static LATE: AtomicU64 = AtomicU64::new(0);

/// What the client chose for `vk_sky_after_opaque`, at start and live; `MC_EMU_SKY_LATE=0|1` (the bench tools' variable) wins.
pub fn set_request(on: bool) {
    let env = match std::env::var("MC_EMU_SKY_LATE").ok().as_deref().map(str::trim) {
        Some("0") => Some(false),
        Some("1") => Some(true),
        _ => None,
    };
    ENABLED.store(env.unwrap_or(on), Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Skies drawn after the opaque terrain since the start.
pub fn late_count() -> u64 {
    LATE.load(Ordering::Relaxed)
}

impl Emu {
    /// Draws from here on (until the call with `false`) have the viewport's depth range `[0, 0]`; `tag` is the profile tag of the caller.
    pub fn sky_depth_flat(&self, on: bool, tag: usize) {
        self.post(|| tag, move |i| {
            i.st.depth_flat = on;
            if on {
                LATE.fetch_add(1, Ordering::Relaxed);
            }
        });
    }
}
