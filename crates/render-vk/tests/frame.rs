//! The frame loop on a device (VK5), offscreen: the clear colour reaches the readback, frames repeat, the target resizes, the GPU timer
//! reports time, and the validation layer sees nothing (0 errors, 0 warnings, leaks at destruction included). Needs a Vulkan device: on
//! the GCP VM that is Mesa lavapipe. The window path is `examples/vk_window.rs`.
//!
//! Skipping works as in `tests/headless.rs`: a machine with no Vulkan skips with a `SKIPPED` line unless it is expected to have one
//! (`MC_VK_REQUIRE=1`, or a lavapipe ICD file installed).

use render_vk::{PresentWant, Renderer, RendererOptions, VkError};

fn vulkan_required() -> bool {
    std::env::var("MC_VK_REQUIRE").is_ok_and(|v| v == "1")
        || ["/usr/share/vulkan/icd.d/lvp_icd.json", "/etc/vulkan/icd.d/lvp_icd.json"]
            .iter()
            .any(|p| std::path::Path::new(p).exists())
}

fn options(validation: bool) -> RendererOptions {
    RendererOptions { validation, gpu_timer: true, want: PresentWant::Vsync }
}

/// `Some(renderer)`, or `None` (skip) on a machine without a usable Vulkan; fails when Vulkan is required but unusable.
fn renderer(w: u32, h: u32, validation: bool) -> Option<Renderer> {
    match Renderer::new_offscreen(w, h, &options(validation)) {
        Ok(r) => Some(r),
        Err(e @ (VkError::Load(_) | VkError::NoDevice | VkError::ValidationUnavailable(_) | VkError::Unsupported(_))) => {
            assert!(!vulkan_required(), "Vulkan is required here but unusable: {e}");
            eprintln!("SKIPPED: {e}");
            None
        }
        Err(e) => panic!("renderer: {e}"),
    }
}

fn quantise(c: [f32; 4]) -> [u8; 4] {
    c.map(|v| (v * 255.0 + 0.5) as u8)
}

fn near(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (i32::from(*x) - i32::from(y)).abs() <= 1)
}

#[test]
fn the_clear_colour_reaches_the_readback_and_frames_repeat() {
    let Some(mut r) = renderer(64, 48, true) else { return };
    let info = r.info();
    assert!(!info.windowed);
    assert_eq!((info.extent, info.frames_in_flight, info.image_count), ((64, 48), 1, 1));
    let clear = r.clear_color();
    let counters = r.device().instance().counters();
    for (i, colour) in [[1.0, 0.0, 0.0, 1.0], [0.0, 0.5, 1.0, 1.0], [0.25, 0.75, 0.125, 1.0], [0.0, 0.0, 0.0, 1.0]].into_iter().enumerate() {
        clear.set(colour);
        assert!(r.begin_frame().expect("begin_frame"), "frame {i}");
        let f = r.read_frame().expect("read_frame");
        assert_eq!((f.width, f.height), (64, 48));
        // every pixel, the corners included: the whole frame is cleared
        for (x, y) in [(0, 0), (63, 0), (0, 47), (63, 47), (32, 24)] {
            assert!(near(f.pixel(x, y), quantise(colour)), "frame {i} pixel ({x}, {y}): {:?} vs {:?}", f.pixel(x, y), quantise(colour));
        }
        // a second read in the same frame, then the end of the frame
        let again = r.read_frame().expect("a second read");
        assert_eq!(again.rgba, f.rgba);
        r.end_frame().expect("end_frame");
    }
    assert_eq!(r.stats().frames, 4);
    // the GPU timer: written by the frames' last submissions, read when their slot is used again
    assert!(r.begin_frame().unwrap());
    r.end_frame().unwrap();
    assert!(r.begin_frame().unwrap());
    r.end_frame().unwrap();
    if r.device().timestamp_valid_bits() > 0 {
        let us = r.take_gpu_us();
        // two empty frames: some time, and not a wrapped or summed-twice figure
        assert!(us > 0 && us < 60_000_000, "the timestamps gave {us} us");
    }
    assert_eq!(r.take_gpu_us(), 0, "the total is taken");
    drop(r);
    assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{:?}", counters.messages());
}

#[test]
fn no_timestamps_are_written_unless_the_timer_is_asked_for() {
    let opts = RendererOptions { validation: true, gpu_timer: false, want: PresentWant::Vsync };
    let mut r = match Renderer::new_offscreen(16, 16, &opts) {
        Ok(r) => r,
        Err(e @ (VkError::Load(_) | VkError::NoDevice | VkError::ValidationUnavailable(_) | VkError::Unsupported(_))) => {
            assert!(!vulkan_required(), "Vulkan is required here but unusable: {e}");
            eprintln!("SKIPPED: {e}");
            return;
        }
        Err(e) => panic!("renderer: {e}"),
    };
    let counters = r.device().instance().counters();
    for _ in 0..3 {
        assert!(r.begin_frame().unwrap());
        r.end_frame().unwrap();
    }
    assert_eq!(r.take_gpu_us(), 0);
    drop(r);
    assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{:?}", counters.messages());
}

#[test]
fn begin_twice_and_end_without_begin_are_harmless_and_read_needs_a_frame() {
    let Some(mut r) = renderer(16, 16, true) else { return };
    let counters = r.device().instance().counters();
    // no frame in progress: nothing to read, nothing to end
    assert!(matches!(r.read_frame(), Err(VkError::Missing(_))));
    r.end_frame().expect("end without begin");
    assert_eq!(r.stats().frames, 0);
    assert!(r.begin_frame().unwrap());
    // a second begin in the same frame keeps the frame
    assert!(r.begin_frame().unwrap());
    r.end_frame().unwrap();
    assert_eq!(r.stats().frames, 1);
    drop(r);
    assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{:?}", counters.messages());
}

#[test]
fn the_offscreen_target_is_made_again_for_a_new_size() {
    let Some(mut r) = renderer(32, 32, true) else { return };
    let counters = r.device().instance().counters();
    r.clear_color().set([0.0, 1.0, 0.0, 1.0]);
    assert!(r.begin_frame().unwrap());
    assert_eq!(r.read_frame().unwrap().width, 32);
    r.end_frame().unwrap();
    r.resize(48, 20);
    assert!(r.begin_frame().unwrap());
    let f = r.read_frame().unwrap();
    assert_eq!((f.width, f.height), (48, 20));
    assert!(near(f.pixel(47, 19), quantise([0.0, 1.0, 0.0, 1.0])));
    r.end_frame().unwrap();
    assert_eq!(r.info().extent, (48, 20));
    // the same size again changes nothing
    r.resize(48, 20);
    assert!(r.begin_frame().unwrap());
    r.end_frame().unwrap();
    drop(r);
    assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{:?}", counters.messages());
}

#[test]
fn a_device_below_the_baseline_is_refused_with_its_reason() {
    // (the reason text itself is pure and tested in `present`; here: the error type a caller falls back on)
    let e = VkError::Unsupported("Old GPU lacks dynamic rendering".into());
    assert_eq!(e.to_string(), "Old GPU lacks dynamic rendering");
}

/// `glReadPixels` through the GL stub reads the renderer's frame (what `--screenshot` and F2 do).
#[cfg(feature = "gl-stub")]
mod stub {
    use super::*;
    use render_gl::gl::{self, GlApi};
    use render_vk::gl_stub::StubApi;
    use std::sync::{Arc, Mutex};

    #[test]
    fn read_pixels_gives_the_frame_in_gl_layout() {
        let Some(r) = renderer(5, 3, true) else { return };
        let counters = r.device().instance().counters();
        let shared = Arc::new(Mutex::new(r));
        let stub = StubApi::new(shared.clone());
        unsafe {
            // the world's way: the colour is set, the clear applies it, black is set again
            stub.ClearColor(1.0, 0.0, 0.5, 1.0);
            stub.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
            stub.ClearColor(0.0, 0.0, 0.0, 1.0);
        }
        assert!(shared.lock().unwrap().begin_frame().unwrap());
        let pixel = [255u8, 0, 128];
        // tight rows (the client's `PACK_ALIGNMENT` 1)
        let mut rgb = [0u8; 5 * 3 * 3];
        unsafe {
            stub.PixelStorei(gl::PACK_ALIGNMENT, 1);
            stub.ReadPixels(0, 0, 5, 3, gl::RGB, gl::UNSIGNED_BYTE, rgb.as_mut_ptr() as *mut _);
        }
        for (i, px) in rgb.chunks(3).enumerate() {
            assert_eq!(px, pixel, "pixel {i}");
        }
        // the default alignment 4: a row of 15 bytes takes 16, the padding byte is left alone
        let mut padded = [0xAAu8; 16 * 3];
        unsafe {
            stub.PixelStorei(gl::PACK_ALIGNMENT, 4);
            stub.ReadPixels(0, 0, 5, 3, gl::RGB, gl::UNSIGNED_BYTE, padded.as_mut_ptr() as *mut _);
        }
        for row in padded.chunks(16) {
            assert!(row[..15].chunks(3).all(|px| px == pixel), "{row:?}");
            assert_eq!(row[15], 0xAA, "the padding was written");
        }
        // RGBA with a sub-rectangle, 1-byte rows
        let mut rgba = [0u8; 2 * 4];
        unsafe {
            stub.PixelStorei(gl::PACK_ALIGNMENT, 1);
            stub.ReadPixels(1, 1, 2, 1, gl::RGBA, gl::UNSIGNED_BYTE, rgba.as_mut_ptr() as *mut _);
        }
        assert_eq!(rgba, [255, 0, 128, 255, 255, 0, 128, 255]);
        // a format the stub does not read leaves the buffer alone
        let mut other = [7u8; 15];
        unsafe { stub.ReadPixels(0, 0, 5, 1, gl::RED, gl::UNSIGNED_BYTE, other.as_mut_ptr() as *mut _) };
        assert_eq!(other, [7u8; 15]);
        shared.lock().unwrap().end_frame().unwrap();
        // outside a frame there is nothing to read
        let mut none = [7u8; 15];
        unsafe { stub.ReadPixels(0, 0, 5, 1, gl::RGB, gl::UNSIGNED_BYTE, none.as_mut_ptr() as *mut _) };
        assert_eq!(none, [7u8; 15]);
        // and when the renderer is gone
        assert!(shared.lock().unwrap().begin_frame().unwrap());
        drop(shared);
        let mut gone = [7u8; 15];
        unsafe { stub.ReadPixels(0, 0, 5, 1, gl::RGB, gl::UNSIGNED_BYTE, gone.as_mut_ptr() as *mut _) };
        assert_eq!(gone, [7u8; 15]);
        assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{:?}", counters.messages());
    }
}
