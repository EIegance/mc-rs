//! The pure decisions of the frame loop: which present mode, how many swapchain images, which extent and format, whether this machine can
//! run the Vulkan renderer at all (the fallback reason), the GPU timer arithmetic and the pixel conversion for a screenshot. No Vulkan
//! calls here: everything is a function of values, so the unit tests need no device.

use ash::vk;

use crate::caps::Caps;

/// What the player asked for (the client's `vsync` option, `--uncapped-fps`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresentWant {
    /// Vsync on: `FIFO` (always available).
    Vsync,
    /// Vsync off, frames limited by the client's own `Display.sync`: `MAILBOX` (no tearing), else `IMMEDIATE`.
    VsyncOff,
    /// `--uncapped-fps`: `IMMEDIATE`, else `MAILBOX`.
    Uncapped,
}

impl PresentWant {
    /// `uncapped` wins over `vsync` (the client's rule: uncapped means no vsync whatever the option says).
    pub fn from_flags(vsync: bool, uncapped: bool) -> PresentWant {
        if uncapped {
            PresentWant::Uncapped
        } else if vsync {
            PresentWant::Vsync
        } else {
            PresentWant::VsyncOff
        }
    }
}

/// The present mode for a request out of what the surface lists. `FIFO` is the fallback of everything (the spec guarantees it).
pub fn choose_present_mode(want: PresentWant, available: &[vk::PresentModeKHR]) -> vk::PresentModeKHR {
    let order: &[vk::PresentModeKHR] = match want {
        PresentWant::Vsync => &[vk::PresentModeKHR::FIFO],
        PresentWant::VsyncOff => &[vk::PresentModeKHR::MAILBOX, vk::PresentModeKHR::IMMEDIATE],
        PresentWant::Uncapped => &[vk::PresentModeKHR::IMMEDIATE, vk::PresentModeKHR::MAILBOX],
    };
    order.iter().copied().find(|m| available.contains(m)).unwrap_or(vk::PresentModeKHR::FIFO)
}

/// Swapchain image count: one more than the minimum (the driver may hold one), three or more for MAILBOX (it replaces the queued image
/// instead of waiting), capped by the surface's maximum (0 = no maximum).
pub fn choose_image_count(min: u32, max: u32, mode: vk::PresentModeKHR) -> u32 {
    let want = if mode == vk::PresentModeKHR::MAILBOX { (min + 1).max(3) } else { min + 1 };
    if max == 0 {
        want
    } else {
        want.min(max)
    }
}

/// The swapchain extent: 0 x 0 for a window the client reports as empty (minimised: some window systems keep the surface's old size),
/// else the surface's own (`current`) when it has one, else the window's size clamped to the limits.
pub fn choose_extent(current: vk::Extent2D, min: vk::Extent2D, max: vk::Extent2D, window: (u32, u32)) -> vk::Extent2D {
    if window.0 == 0 || window.1 == 0 {
        return vk::Extent2D { width: 0, height: 0 };
    }
    if current.width != u32::MAX && current.height != u32::MAX {
        return current;
    }
    vk::Extent2D {
        width: window.0.clamp(min.width, max.width.max(min.width)),
        height: window.1.clamp(min.height, max.height.max(min.height)),
    }
}

/// The swapchain's format: `B8G8R8A8_UNORM` (the renderer's colour format; the display is not sRGB-encoded by the hardware, as GL's
/// default framebuffer was not), else `R8G8B8A8_UNORM`; the colour space must be sRGB-nonlinear. `None`: nothing usable.
pub fn choose_surface_format(formats: &[vk::SurfaceFormatKHR]) -> Option<vk::SurfaceFormatKHR> {
    [vk::Format::B8G8R8A8_UNORM, vk::Format::R8G8B8A8_UNORM].into_iter().find_map(|f| {
        formats.iter().copied().find(|s| s.format == f && s.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR)
    })
}

/// Opaque when the surface allows it, else the first mode it lists.
pub fn choose_composite_alpha(supported: vk::CompositeAlphaFlagsKHR) -> vk::CompositeAlphaFlagsKHR {
    [
        vk::CompositeAlphaFlagsKHR::OPAQUE,
        vk::CompositeAlphaFlagsKHR::INHERIT,
        vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED,
        vk::CompositeAlphaFlagsKHR::POST_MULTIPLIED,
    ]
    .into_iter()
    .find(|c| supported.contains(*c))
    .unwrap_or(vk::CompositeAlphaFlagsKHR::OPAQUE)
}

/// Frames in flight: two for a window (the CPU records one frame while the GPU draws the other), one offscreen (every frame renders into
/// the same image).
pub fn frames_in_flight(windowed: bool) -> usize {
    if windowed {
        2
    } else {
        1
    }
}

/// Why this device cannot run the Vulkan renderer (`None`: it can). The client logs the reason and starts the GL renderer.
pub fn fallback_reason(caps: &Caps) -> Option<String> {
    let missing = caps.missing();
    if missing.is_empty() {
        None
    } else {
        Some(format!("{} lacks {}", caps.device_name, missing.join(", ")))
    }
}

/// The elapsed GPU time of a timestamp pair in microseconds. `valid_bits` is the queue family's `timestampValidBits`: the counter wraps at
/// that width. 0 valid bits (no timestamps) or a zero period give 0.
pub fn timestamp_us(begin: u64, end: u64, period_ns: f32, valid_bits: u32) -> u64 {
    if valid_bits == 0 || period_ns <= 0.0 {
        return 0;
    }
    let mask = if valid_bits >= 64 { u64::MAX } else { (1u64 << valid_bits) - 1 };
    let ticks = end.wrapping_sub(begin) & mask;
    (ticks as f64 * f64::from(period_ns) / 1000.0) as u64
}

/// `B8G8R8A8` pixels to `R8G8B8A8`, in place.
pub fn bgra_to_rgba(px: &mut [u8]) {
    for p in px.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
}

/// A frame of `R8G8B8A8` pixels (tightly packed, row 0 at the top) as the rows `glReadPixels` returns: row 0 at the bottom, `bpp` bytes
/// a pixel (3: `RGB`, 4: `RGBA`), no row padding. Copies the rectangle `x, y, w, h` (origin bottom left, GL's) out of a `width x height`
/// frame; pixels outside it stay as `out` has them.
pub fn gl_rows(src: &[u8], width: u32, height: u32, rect: (i32, i32, i32, i32), bpp: usize, out: &mut [u8]) {
    let (x0, y0, w, h) = rect;
    for row in 0..h.max(0) {
        let gl_y = y0 + row;
        if gl_y < 0 || gl_y >= height as i32 {
            continue;
        }
        let src_y = height as i32 - 1 - gl_y;
        for col in 0..w.max(0) {
            let sx = x0 + col;
            if sx < 0 || sx >= width as i32 {
                continue;
            }
            let s = ((src_y as u32 * width + sx as u32) * 4) as usize;
            let d = (row as usize * w as usize + col as usize) * bpp;
            if d + bpp > out.len() || s + bpp > src.len() {
                return;
            }
            out[d..d + bpp].copy_from_slice(&src[s..s + bpp]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vk::PresentModeKHR as P;

    #[test]
    fn flags_make_the_request() {
        assert_eq!(PresentWant::from_flags(true, false), PresentWant::Vsync);
        assert_eq!(PresentWant::from_flags(false, false), PresentWant::VsyncOff);
        // uncapped wins over the vsync option
        assert_eq!(PresentWant::from_flags(true, true), PresentWant::Uncapped);
        assert_eq!(PresentWant::from_flags(false, true), PresentWant::Uncapped);
    }

    #[test]
    fn vsync_is_fifo_whatever_else_is_listed() {
        assert_eq!(choose_present_mode(PresentWant::Vsync, &[P::IMMEDIATE, P::MAILBOX, P::FIFO]), P::FIFO);
        assert_eq!(choose_present_mode(PresentWant::Vsync, &[]), P::FIFO);
    }

    #[test]
    fn vsync_off_prefers_mailbox_then_immediate_then_fifo() {
        assert_eq!(choose_present_mode(PresentWant::VsyncOff, &[P::FIFO, P::IMMEDIATE, P::MAILBOX]), P::MAILBOX);
        assert_eq!(choose_present_mode(PresentWant::VsyncOff, &[P::FIFO, P::IMMEDIATE]), P::IMMEDIATE);
        assert_eq!(choose_present_mode(PresentWant::VsyncOff, &[P::FIFO, P::FIFO_RELAXED]), P::FIFO);
    }

    #[test]
    fn uncapped_prefers_immediate_then_mailbox_then_fifo() {
        assert_eq!(choose_present_mode(PresentWant::Uncapped, &[P::FIFO, P::IMMEDIATE, P::MAILBOX]), P::IMMEDIATE);
        assert_eq!(choose_present_mode(PresentWant::Uncapped, &[P::FIFO, P::MAILBOX]), P::MAILBOX);
        assert_eq!(choose_present_mode(PresentWant::Uncapped, &[P::FIFO]), P::FIFO);
    }

    #[test]
    fn image_count_respects_the_surface_limits() {
        assert_eq!(choose_image_count(2, 8, P::FIFO), 3);
        assert_eq!(choose_image_count(2, 8, P::MAILBOX), 3);
        assert_eq!(choose_image_count(3, 8, P::MAILBOX), 4);
        // no maximum (0)
        assert_eq!(choose_image_count(2, 0, P::IMMEDIATE), 3);
        // a maximum below the wish
        assert_eq!(choose_image_count(2, 2, P::FIFO), 2);
        assert_eq!(choose_image_count(1, 2, P::MAILBOX), 2);
    }

    fn ext(w: u32, h: u32) -> vk::Extent2D {
        vk::Extent2D { width: w, height: h }
    }

    #[test]
    fn the_surfaces_own_extent_wins_and_an_undefined_one_takes_the_window() {
        assert_eq!(choose_extent(ext(800, 600), ext(1, 1), ext(4096, 4096), (1024, 768)), ext(800, 600));
        // minimised on Windows: the surface says 0x0, which is kept (the caller skips the frame)
        assert_eq!(choose_extent(ext(0, 0), ext(0, 0), ext(4096, 4096), (1024, 768)), ext(0, 0));
        // the client says the window is empty, the surface still has its old size (X11): empty wins, on either side
        assert_eq!(choose_extent(ext(800, 600), ext(1, 1), ext(4096, 4096), (0, 0)), ext(0, 0));
        assert_eq!(choose_extent(ext(800, 600), ext(1, 1), ext(4096, 4096), (0, 600)), ext(0, 0));
        assert_eq!(choose_extent(ext(800, 600), ext(1, 1), ext(4096, 4096), (800, 0)), ext(0, 0));
        let undefined = ext(u32::MAX, u32::MAX);
        assert_eq!(choose_extent(undefined, ext(1, 1), ext(4096, 4096), (1024, 768)), ext(1024, 768));
        assert_eq!(choose_extent(undefined, ext(16, 16), ext(2048, 2048), (8, 5000)), ext(16, 2048));
        // (only one side undefined is still the surface's business, but the rule is "both defined")
        assert_eq!(choose_extent(ext(u32::MAX, 10), ext(1, 1), ext(100, 100), (50, 60)), ext(50, 60));
    }

    #[test]
    fn the_format_is_bgra_unorm_else_rgba_unorm_in_the_srgb_color_space() {
        let f = |format, color_space| vk::SurfaceFormatKHR { format, color_space };
        let srgb = vk::ColorSpaceKHR::SRGB_NONLINEAR;
        let all = [
            f(vk::Format::R8G8B8A8_SRGB, srgb),
            f(vk::Format::R8G8B8A8_UNORM, srgb),
            f(vk::Format::B8G8R8A8_UNORM, srgb),
        ];
        assert_eq!(choose_surface_format(&all).unwrap().format, vk::Format::B8G8R8A8_UNORM);
        assert_eq!(choose_surface_format(&all[..2]).unwrap().format, vk::Format::R8G8B8A8_UNORM);
        assert!(choose_surface_format(&all[..1]).is_none());
        assert!(choose_surface_format(&[]).is_none());
        // a wide-gamut colour space does not count
        assert!(choose_surface_format(&[f(vk::Format::B8G8R8A8_UNORM, vk::ColorSpaceKHR::EXTENDED_SRGB_LINEAR_EXT)]).is_none());
    }

    #[test]
    fn composite_alpha_is_opaque_when_possible() {
        use vk::CompositeAlphaFlagsKHR as C;
        assert_eq!(choose_composite_alpha(C::OPAQUE | C::INHERIT), C::OPAQUE);
        assert_eq!(choose_composite_alpha(C::INHERIT), C::INHERIT);
        assert_eq!(choose_composite_alpha(C::PRE_MULTIPLIED | C::POST_MULTIPLIED), C::PRE_MULTIPLIED);
        assert_eq!(choose_composite_alpha(C::empty()), C::OPAQUE);
    }

    #[test]
    fn a_window_has_two_frames_in_flight_and_the_offscreen_target_one() {
        assert_eq!(frames_in_flight(true), 2);
        assert_eq!(frames_in_flight(false), 1);
    }

    #[test]
    fn a_device_without_the_baseline_falls_back_with_a_reason() {
        let caps = Caps { device_name: "Old GPU".into(), ..Caps::default() };
        let reason = fallback_reason(&caps).expect("the default Caps meet nothing");
        assert!(reason.starts_with("Old GPU lacks "), "{reason}");
        for what in caps.missing() {
            assert!(reason.contains(what), "{reason} does not name {what}");
        }
    }

    #[test]
    fn a_device_that_meets_the_baseline_does_not_fall_back() {
        let mut caps = Caps::default();
        caps.api_version = crate::caps::ApiVersion { major: 1, minor: 3, patch: 0 };
        caps.features.dynamic_rendering = true;
        caps.features.extended_dynamic_state = true;
        caps.formats.d32_sfloat_depth = true;
        caps.formats.b8g8r8a8_unorm_color = true;
        assert!(caps.minimum_met(), "{:?}", caps.missing());
        assert_eq!(fallback_reason(&caps), None);
    }

    #[test]
    fn timestamps_convert_to_microseconds_and_wrap_at_the_valid_bits() {
        // 1000 ticks of 1000 ns = 1000 us
        assert_eq!(timestamp_us(10, 1010, 1000.0, 64), 1000);
        // a 36-bit counter that wrapped between the two reads
        let top = (1u64 << 36) - 10;
        assert_eq!(timestamp_us(top, 90, 1000.0, 36), 100);
        // no timestamps on the queue, or no period
        assert_eq!(timestamp_us(0, 1000, 1000.0, 0), 0);
        assert_eq!(timestamp_us(0, 1000, 0.0, 64), 0);
        // 52.08 ns ticks
        assert_eq!(timestamp_us(0, 1_000_000, 52.08, 64), 52_080);
    }

    #[test]
    fn bgra_becomes_rgba() {
        let mut px = [1u8, 2, 3, 4, 5, 6, 7, 8];
        bgra_to_rgba(&mut px);
        assert_eq!(px, [3, 2, 1, 4, 7, 6, 5, 8]);
    }

    #[test]
    fn gl_rows_start_at_the_bottom_and_drop_the_alpha() {
        // 2x2, row 0 (top): A B; row 1 (bottom): C D; RGBA
        let px = |r, g, b| [r, g, b, 255];
        let src: Vec<u8> = [px(1, 2, 3), px(4, 5, 6), px(7, 8, 9), px(10, 11, 12)].concat();
        let mut out = [0u8; 12];
        gl_rows(&src, 2, 2, (0, 0, 2, 2), 3, &mut out);
        assert_eq!(out, [7, 8, 9, 10, 11, 12, 1, 2, 3, 4, 5, 6]);
        // a sub-rectangle: the top right pixel (GL y = 1, x = 1)
        let mut one = [0u8; 3];
        gl_rows(&src, 2, 2, (1, 1, 1, 1), 3, &mut one);
        assert_eq!(one, [4, 5, 6]);
        // outside the frame: untouched
        let mut none = [9u8; 3];
        gl_rows(&src, 2, 2, (2, 0, 1, 1), 3, &mut none);
        assert_eq!(none, [9, 9, 9]);
        gl_rows(&src, 2, 2, (0, -1, 1, 1), 3, &mut none);
        assert_eq!(none, [9, 9, 9]);
        // RGBA keeps the alpha
        let mut rgba = [0u8; 8];
        gl_rows(&src, 2, 2, (0, 1, 2, 1), 4, &mut rgba);
        assert_eq!(rgba, [1, 2, 3, 255, 4, 5, 6, 255]);
    }
}
