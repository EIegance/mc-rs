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
    RendererOptions { validation, gpu_timer: true, want: PresentWant::Vsync, hdr: false }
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
    let opts = RendererOptions { validation: true, gpu_timer: false, want: PresentWant::Vsync, hdr: false };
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

#[test]
fn a_retired_free_waits_for_the_frames_in_flight_and_a_skipped_frame_releases_it() {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;
    let Some(mut r) = renderer(16, 16, true) else { return };
    let counters = r.device().instance().counters();
    let d = r.device().clone();
    let freed = Arc::new(AtomicU32::new(0));
    let (f1, f2) = (freed.clone(), freed.clone());
    assert!(d.driven());
    // retired while a frame is being recorded: the frame (and the one before it) may still use the thing
    assert!(r.begin_frame().unwrap());
    d.retire(move |_| {
        f1.fetch_add(1, Ordering::SeqCst);
    });
    assert_eq!((freed.load(Ordering::SeqCst), d.retired_pending()), (0, 1), "not freed at once");
    r.end_frame().unwrap();
    assert_eq!(freed.load(Ordering::SeqCst), 0, "not at the end of the frame either");
    // (one frame in flight: the next begin has waited for the frame that could use it)
    assert!(r.begin_frame().unwrap());
    assert_eq!((freed.load(Ordering::SeqCst), d.retired_pending()), (1, 0));
    r.end_frame().unwrap();
    // a minimised window begins no frame: the release of a skipped frame frees it all the same
    d.retire(move |_| {
        f2.fetch_add(10, Ordering::SeqCst);
    });
    assert_eq!(d.retired_pending(), 1);
    r.release_idle(true);
    assert_eq!((freed.load(Ordering::SeqCst), d.retired_pending()), (11, 0));
    // what is still pending when the renderer goes is freed with it (no leak for the validation layer to find)
    let f3 = freed.clone();
    assert!(r.begin_frame().unwrap());
    d.retire(move |_| {
        f3.fetch_add(100, Ordering::SeqCst);
    });
    r.end_frame().unwrap();
    drop(r);
    assert_eq!(freed.load(Ordering::SeqCst), 111);
    assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{:?}", counters.messages());
}

#[test]
fn a_lost_device_stops_the_frames_with_a_clear_error_and_ends_cleanly() {
    let Some(mut r) = renderer(16, 16, true) else { return };
    let counters = r.device().instance().counters();
    assert!(r.begin_frame().unwrap());
    r.simulate_device_lost();
    assert!(r.device_lost());
    // the frame in progress ends without touching the device; the next begin says why nothing is drawn, every time
    r.end_frame().expect("a frame of a lost device just ends");
    for _ in 0..2 {
        let e = r.begin_frame().expect_err("no frame on a lost device");
        assert!(e.is_device_lost(), "{e}");
        assert!(e.to_string().contains("graphics device was lost"), "{e}");
    }
    assert_eq!(r.stats().frames, 0);
    drop(r);
    assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{:?}", counters.messages());
}
