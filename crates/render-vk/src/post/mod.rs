//! Anti-aliasing of the Vulkan renderer's world image (slice F2; **not vanilla**, an extension; every mode is off by default).
//!
//! The picture of a frame is two parts: the *world* (sky, terrain, entities, particles, the hand: everything `Game::render_world` draws) and the
//! *GUI* (HUD, screens). Only the world is anti-aliased; the GUI is drawn afterwards into the plain single-sample target, pixel for pixel as
//! without anti-aliasing. The client brackets the world with `emu::world_begin()` / `emu::world_done()`; with the mode off both do nothing,
//! so the frames are those of before this slice.
//!
//! - `msaa2` / `msaa4` / `msaa8`: the world is drawn into a multisampled colour and depth target (the sample count is clamped to what the device
//!   can do for both), every world pipeline (terrain, entities, particles, the emulated passes) is made for that count, and the colour is resolved
//!   into the frame's image when the world ends. Cut-out terrain (leaves, grass, flowers, glass panes) uses alpha-to-coverage so its texel edges are
//!   anti-aliased too, not only the polygon edges: see `shaders/terrain.wgsl`.
//! - `fxaa`: the world is drawn single-sampled into an intermediate image and a full-screen FXAA 3.11 pass (`shaders/fxaa.wgsl`) writes it into
//!   the frame's image.
//!
//! The kinds are an open enum on purpose: SMAA (F3) and TAA (F4) need the same intermediate image and the same bracket.

pub mod fxaa;

use ash::vk;

use crate::caps::Caps;
use crate::device::{Device, Target};
use crate::error::VkError;

/// The anti-aliasing the user asked for (`antialiasing` in the options file).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AaMode {
    #[default]
    Off,
    /// Multisampling with this many samples (2, 4 or 8 asked for; the device decides what it gets, see [`clamp_samples`]).
    Msaa(u8),
    Fxaa,
}

impl AaMode {
    /// The options file's text of the mode.
    pub fn key(self) -> String {
        match self {
            AaMode::Off => "off".to_string(),
            AaMode::Msaa(n) => format!("msaa{n}"),
            AaMode::Fxaa => "fxaa".to_string(),
        }
    }

    /// The mode of an options-file value; None for anything else.
    pub fn parse(text: &str) -> Option<AaMode> {
        match text.trim().to_ascii_lowercase().as_str() {
            "off" => Some(AaMode::Off),
            "fxaa" => Some(AaMode::Fxaa),
            "msaa2" => Some(AaMode::Msaa(2)),
            "msaa4" => Some(AaMode::Msaa(4)),
            "msaa8" => Some(AaMode::Msaa(8)),
            _ => None,
        }
    }
}

/// The sample count a device gets for a request: the largest supported count that is at most `requested`; when the device supports none of
/// 2..=`requested` (a request for 2 on a device that has only 4) the smallest supported count above it; 1 (no multisampling) when it has none
/// at all. `supported` is the `VkSampleCountFlags` bits the colour and depth targets both allow.
pub fn clamp_samples(requested: u8, supported: u32) -> u8 {
    let has = |n: u8| supported & u32::from(n) != 0;
    let counts = [2u8, 4, 8, 16, 32, 64];
    if let Some(&n) = counts.iter().rev().find(|&&n| n <= requested && has(n)) {
        return n;
    }
    counts.iter().copied().find(|&n| n > requested && has(n)).unwrap_or(1)
}

/// `n` samples as the Vulkan flag.
pub fn sample_flags(n: u8) -> vk::SampleCountFlags {
    match n {
        2 => vk::SampleCountFlags::TYPE_2,
        4 => vk::SampleCountFlags::TYPE_4,
        8 => vk::SampleCountFlags::TYPE_8,
        16 => vk::SampleCountFlags::TYPE_16,
        32 => vk::SampleCountFlags::TYPE_32,
        64 => vk::SampleCountFlags::TYPE_64,
        _ => vk::SampleCountFlags::TYPE_1,
    }
}

/// The mode a device gets: a request for multisampling that the device cannot do at all is `Off`.
pub fn effective(mode: AaMode, caps: &Caps) -> AaMode {
    match mode {
        AaMode::Msaa(n) => match clamp_samples(n, caps.limits.framebuffer_sample_counts) {
            0 | 1 => AaMode::Off,
            m => AaMode::Msaa(m),
        },
        other => other,
    }
}

/// What kind of world target a frame has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AaKind {
    #[default]
    Off,
    Msaa,
    Fxaa,
}

/// The anti-aliasing targets of a frame as the emulator sees them (valid for the frames of one renderer between two `set_aa` / resize calls).
#[derive(Clone, Copy, Debug, Default)]
pub struct AaCtx {
    pub kind: AaKind,
    /// The sample count of the multisampled targets (1 unless `kind` is `Msaa`).
    pub samples: u8,
    pub msaa_color: (vk::Image, vk::ImageView),
    pub msaa_depth: (vk::Image, vk::ImageView),
    /// The single-sample intermediate colour image of `Fxaa` (it has `SHADER_READ_ONLY_OPTIMAL` after the pass).
    pub scene: (vk::Image, vk::ImageView),
}

impl AaCtx {
    /// The sample count as the Vulkan flag.
    pub fn sample_flags(&self) -> vk::SampleCountFlags {
        sample_flags(self.samples)
    }
}

/// The images behind an [`AaCtx`]. Shared by the frames in flight (they are rewritten at the start of every world; the barriers of
/// `emu::world_begin` order one frame's use after the last).
pub struct AaTargets {
    mode: AaMode,
    msaa_color: Target,
    msaa_depth: Target,
    scene: Target,
}

impl AaTargets {
    pub fn none() -> AaTargets {
        AaTargets { mode: AaMode::Off, msaa_color: Target::null(), msaa_depth: Target::null(), scene: Target::null() }
    }

    /// The targets for `mode` (already clamped by [`effective`]) at `extent`.
    pub fn create(device: &Device, mode: AaMode, extent: vk::Extent2D, color_format: vk::Format) -> Result<AaTargets, VkError> {
        let mut t = AaTargets::none();
        match mode {
            AaMode::Off => {}
            AaMode::Msaa(n) => {
                let samples = sample_flags(n);
                t.mode = mode;
                t.msaa_color = device.create_target_ms(
                    extent,
                    color_format,
                    vk::ImageUsageFlags::COLOR_ATTACHMENT,
                    vk::ImageAspectFlags::COLOR,
                    "msaa color",
                    1,
                    samples,
                )?;
                match device.create_target_ms(
                    extent,
                    crate::frame::DEPTH_FORMAT,
                    vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
                    vk::ImageAspectFlags::DEPTH,
                    "msaa depth",
                    1,
                    samples,
                ) {
                    Ok(d) => t.msaa_depth = d,
                    Err(e) => {
                        t.destroy(device);
                        return Err(e);
                    }
                }
            }
            AaMode::Fxaa => {
                t.mode = mode;
                // (TRANSFER_SRC: a `glCopyTexSubImage2D` in the middle of the world reads the image the world is drawn into)
                t.scene = device.create_target(
                    extent,
                    color_format,
                    vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_SRC,
                    vk::ImageAspectFlags::COLOR,
                    "aa scene",
                )?;
            }
        }
        Ok(t)
    }

    pub fn mode(&self) -> AaMode {
        self.mode
    }

    pub fn ctx(&self) -> AaCtx {
        match self.mode {
            AaMode::Off => AaCtx { samples: 1, ..AaCtx::default() },
            AaMode::Msaa(n) => AaCtx {
                kind: AaKind::Msaa,
                samples: n,
                msaa_color: (self.msaa_color.image, self.msaa_color.view),
                msaa_depth: (self.msaa_depth.image, self.msaa_depth.view),
                scene: Default::default(),
            },
            AaMode::Fxaa => AaCtx {
                kind: AaKind::Fxaa,
                samples: 1,
                msaa_color: Default::default(),
                msaa_depth: Default::default(),
                scene: (self.scene.image, self.scene.view),
            },
        }
    }

    pub fn destroy(&mut self, device: &Device) {
        device.destroy_target(&mut self.msaa_color);
        device.destroy_target(&mut self.msaa_depth);
        device.destroy_target(&mut self.scene);
        self.mode = AaMode::Off;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: u32 = 1 | 2 | 4 | 8 | 16;

    #[test]
    fn the_modes_parse_from_and_print_as_the_options_file_texts() {
        for (text, mode) in [("off", AaMode::Off), ("msaa2", AaMode::Msaa(2)), ("msaa4", AaMode::Msaa(4)), ("msaa8", AaMode::Msaa(8)), ("fxaa", AaMode::Fxaa)] {
            assert_eq!(AaMode::parse(text), Some(mode), "{text}");
            assert_eq!(mode.key(), text);
        }
        assert_eq!(AaMode::parse(" MSAA4 "), Some(AaMode::Msaa(4)));
        for bad in ["", "msaa", "msaa3", "msaa16", "smaa", "taa", "on", "4"] {
            assert_eq!(AaMode::parse(bad), None, "{bad}");
        }
        assert_eq!(AaMode::default(), AaMode::Off);
    }

    #[test]
    fn a_supported_count_is_taken_as_asked() {
        for n in [2u8, 4, 8] {
            assert_eq!(clamp_samples(n, ALL), n);
        }
    }

    #[test]
    fn a_count_above_the_limit_is_clamped_down_to_the_largest_supported() {
        assert_eq!(clamp_samples(8, 1 | 2 | 4), 4);
        assert_eq!(clamp_samples(8, 1 | 2), 2);
        assert_eq!(clamp_samples(4, 1 | 2 | 4 | 8), 4);
        // (a hole in the set: 8 asked for, 8 missing, 4 missing, 2 there)
        assert_eq!(clamp_samples(8, 1 | 2 | 16), 2);
    }

    #[test]
    fn a_missing_small_count_is_replaced_by_the_next_larger_one_and_no_support_is_off() {
        // lavapipe: 1 and 4 only
        assert_eq!(clamp_samples(2, 1 | 4), 4);
        assert_eq!(clamp_samples(8, 1 | 4), 4);
        assert_eq!(clamp_samples(4, 1 | 4), 4);
        assert_eq!(clamp_samples(2, 1), 1);
        assert_eq!(clamp_samples(8, 0), 1);
    }

    #[test]
    fn sample_flags_are_the_vulkan_bits() {
        for n in [1u8, 2, 4, 8, 16, 32, 64] {
            assert_eq!(sample_flags(n).as_raw(), u32::from(n));
        }
        assert_eq!(sample_flags(3), vk::SampleCountFlags::TYPE_1);
    }

    #[test]
    fn a_device_without_multisampling_gets_no_msaa() {
        let mut caps = Caps::default();
        caps.limits.framebuffer_sample_counts = 1;
        assert_eq!(effective(AaMode::Msaa(4), &caps), AaMode::Off);
        assert_eq!(effective(AaMode::Fxaa, &caps), AaMode::Fxaa);
        caps.limits.framebuffer_sample_counts = 1 | 4;
        assert_eq!(effective(AaMode::Msaa(8), &caps), AaMode::Msaa(4));
        assert_eq!(effective(AaMode::Msaa(2), &caps), AaMode::Msaa(4));
        assert_eq!(effective(AaMode::Off, &caps), AaMode::Off);
    }
}
