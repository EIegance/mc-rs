//! Anti-aliasing of the Vulkan renderer's world image (slice F2; **not vanilla**, an extension; every mode is off by default).
//!
//! The picture of a frame is two parts: the *world* (sky, terrain, entities, particles, the hand: everything `Game::render_world` draws) and the
//! *GUI* (HUD, screens). Only the world is anti-aliased; the GUI is drawn afterwards into the plain single-sample target, pixel for pixel as
//! without anti-aliasing. The client brackets the world with `emu::world_target::world_begin(percent, mode)` / `world_end` (the bracket of the
//! render scale); with the mode off and the scale at 100 both do nothing, so the frames are those of before this slice.
//!
//! - `msaa2` / `msaa4` / `msaa8`: the world is drawn into a multisampled colour and depth target (the sample count is clamped to what the device
//!   can do for both), every world pipeline (terrain, entities, particles, the emulated passes) is made for that count, and the colour is resolved
//!   into the frame's image when the world ends. Cut-out terrain (leaves, grass, flowers, glass panes) uses alpha-to-coverage so its texel edges are
//!   anti-aliased too, not only the polygon edges: see `shaders/terrain.wgsl`.
//! - `fxaa`: the world is drawn single-sampled into the world target and a full-screen FXAA 3.11 pass (`shaders/fxaa.wgsl`) writes it into
//!   the frame's image (below 100 % render scale: into an intermediate image of the world's size that the upscale reads).
//!
//! The modes are an open enum on purpose: SMAA (F3) and TAA (F4) need the same world target and the same bracket.

pub mod fxaa;
pub mod shafts;
pub mod smaa;
pub mod taau;

use std::sync::atomic::{AtomicU64, Ordering};

/// Bumped whenever the world target's images (and so their views) are destroyed and re-created. The post passes cache "this descriptor set
/// names this view handle"; a driver may reuse the handle value of a destroyed view for its successor, so the cache is keyed on the view AND
/// this generation (process wide: a bump only costs one extra descriptor rewrite for every device).
static WORLD_GENERATION: AtomicU64 = AtomicU64::new(1);

pub(crate) fn world_generation() -> u64 {
    WORLD_GENERATION.load(Ordering::Acquire)
}

pub(crate) fn bump_world_generation() {
    WORLD_GENERATION.fetch_add(1, Ordering::AcqRel);
}

use std::sync::Arc;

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
    /// Subpixel morphological anti-aliasing (SMAA 1x, three passes).
    Smaa,
    /// Temporal anti-aliasing and upscaling (AA-2, [`taau`]): the world is drawn with a jittered projection and reconstructed from the frames
    /// before. It is not a value of the `antialiasing` option (it has no word in [`AaMode::parse`]): the client asks for it with the `taau`
    /// upscaler, and it replaces every other mode.
    Taau,
}

impl AaMode {
    /// The options file's text of the mode.
    pub fn key(self) -> String {
        match self {
            AaMode::Off => "off".to_string(),
            AaMode::Msaa(n) => format!("msaa{n}"),
            AaMode::Fxaa => "fxaa".to_string(),
            AaMode::Smaa => "smaa".to_string(),
            AaMode::Taau => "taau".to_string(),
        }
    }

    /// The mode filters the finished world image (it needs the world as a texture).
    pub fn is_post(self) -> bool {
        matches!(self, AaMode::Fxaa | AaMode::Smaa)
    }

    /// The mode needs the world's depth and a history (it draws with a jittered projection).
    pub fn is_temporal(self) -> bool {
        self == AaMode::Taau
    }

    /// The mode of an options-file value; None for anything else.
    pub fn parse(text: &str) -> Option<AaMode> {
        match text.trim().to_ascii_lowercase().as_str() {
            "off" => Some(AaMode::Off),
            "fxaa" => Some(AaMode::Fxaa),
            "smaa" => Some(AaMode::Smaa),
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

/// The multisampled colour and depth targets of the world (MSAA), made on the first world that needs them and again when the size or the
/// count changes. One set serves all the frames in flight: `Inner::world_begin`'s barriers order one frame's use after the last.
pub struct MsaaTargets {
    device: Arc<Device>,
    pub extent: vk::Extent2D,
    pub samples: u8,
    pub format: vk::Format,
    pub color: Target,
    pub depth: Target,
}

impl MsaaTargets {
    pub fn new(device: &Arc<Device>, extent: vk::Extent2D, samples: u8, color_format: vk::Format) -> Result<MsaaTargets, VkError> {
        let flags = sample_flags(samples);
        let color = device.create_target_ms(extent, color_format, vk::ImageUsageFlags::COLOR_ATTACHMENT, vk::ImageAspectFlags::COLOR, "msaa color", 1, flags)?;
        let mut me = MsaaTargets { device: device.clone(), extent, samples, format: color_format, color, depth: Target::null() };
        // (on an error `Drop` destroys the colour image)
        me.depth = device.create_target_ms(
            extent,
            crate::frame::DEPTH_FORMAT,
            vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
            vk::ImageAspectFlags::DEPTH,
            "msaa depth",
            1,
            flags,
        )?;
        Ok(me)
    }

    /// Bytes the targets hold (colour 4 and depth 4 bytes per sample).
    pub fn bytes(&self) -> u64 {
        u64::from(self.extent.width) * u64::from(self.extent.height) * 8 * u64::from(self.samples)
    }
}

impl Drop for MsaaTargets {
    fn drop(&mut self) {
        // SAFETY: the device is alive (this holds a reference); the frames that used the images are done after the wait
        unsafe {
            let _ = self.device.raw().device_wait_idle();
        }
        self.device.destroy_target(&mut self.color);
        self.device.destroy_target(&mut self.depth);
    }
}

/// The post-process passes (FXAA; SMAA), made when the first world that needs one ends.
#[derive(Default)]
pub struct Post {
    pub fxaa: Option<fxaa::Fxaa>,
    pub smaa: Option<smaa::Smaa>,
    /// ATM-7: the light shafts' passes, made when the first frame that draws them ends.
    pub shafts: Option<shafts::Shafts>,
}

impl Post {
    /// Records the pass of `mode` on `cmd` (outside any rendering scope): `src` (an image in `SHADER_READ_ONLY_OPTIMAL`, the world just drawn)
    /// is filtered into `dst_view` (an image in `COLOR_ATTACHMENT_OPTIMAL`, which it is left in).
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &mut self,
        device: &Arc<Device>,
        mode: AaMode,
        cmd: vk::CommandBuffer,
        slot: usize,
        color_format: vk::Format,
        src: (vk::Image, vk::ImageView),
        dst_view: vk::ImageView,
        extent: vk::Extent2D,
    ) -> Result<(), VkError> {
        let _ = src.0;
        match mode {
            AaMode::Fxaa => {
                if self.fxaa.is_none() {
                    self.fxaa = Some(fxaa::Fxaa::new(device)?);
                }
                match self.fxaa.as_mut() {
                    Some(f) => f.record(cmd, slot, color_format, src.1, dst_view, extent),
                    None => Ok(()),
                }
            }
            AaMode::Smaa => {
                if self.smaa.is_none() {
                    self.smaa = Some(smaa::Smaa::new(device)?);
                }
                match self.smaa.as_mut() {
                    Some(s) => s.record(cmd, slot, color_format, src.1, dst_view, extent),
                    None => Ok(()),
                }
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: u32 = 1 | 2 | 4 | 8 | 16;

    #[test]
    fn a_world_target_rebuild_changes_the_descriptor_cache_key() {
        // the post passes compare (view handle, generation): the same handle value after a rebuild must not match
        let view = ash::vk::Handle::from_raw(0x1234u64);
        let view: ash::vk::ImageView = view;
        let before = (view, world_generation());
        bump_world_generation();
        assert_ne!(before, (view, world_generation()));
    }

    #[test]
    fn the_modes_parse_from_and_print_as_the_options_file_texts() {
        for (text, mode) in [("off", AaMode::Off), ("msaa2", AaMode::Msaa(2)), ("msaa4", AaMode::Msaa(4)), ("msaa8", AaMode::Msaa(8)), ("fxaa", AaMode::Fxaa), ("smaa", AaMode::Smaa)] {
            assert_eq!(AaMode::parse(text), Some(mode), "{text}");
            assert_eq!(mode.key(), text);
        }
        assert_eq!(AaMode::parse(" MSAA4 "), Some(AaMode::Msaa(4)));
        for bad in ["", "msaa", "msaa3", "msaa16", "taa", "on", "4"] {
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
