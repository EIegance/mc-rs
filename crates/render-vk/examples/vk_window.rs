//! A scripted window run of the frame loop (VK5): opens a window, clears and presents, resizes, switches the present modes (vsync,
//! vsync off, uncapped), simulates a minimise (a zero-sized window), reads a frame back, and exits. Prints `VK_WINDOW OK` and exits 0
//! when every step did what it should, else `VK_WINDOW FAILED: <why>` and exit 1.
//!
//!     cargo run -p render-vk --example vk_window [-- --validation] [--frames-per-step N]
//!
//! `--validation` turns the Khronos layer on and fails on any error or warning it reports (the layer must be installed; on the GCP
//! VM `vulkan-validationlayers`). The window needs a display (Xvfb on the VM).

use std::time::Duration;

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use render_vk::{PresentWant, Renderer, RendererOptions};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

/// What one step of the script does before its frames.
#[derive(Clone, Copy, Debug)]
enum Step {
    Resize(u32, u32),
    Present(PresentWant),
    /// Simulated minimise: the renderer is told the window is 0 x 0; `begin_frame` must say "nothing to draw".
    Minimise,
    /// Back from the minimise to this size.
    Restore(u32, u32),
    Read,
}

const SCRIPT: [Step; 11] = [
    Step::Read,
    Step::Resize(800, 450),
    Step::Present(PresentWant::VsyncOff),
    Step::Present(PresentWant::Uncapped),
    Step::Resize(320, 200),
    Step::Present(PresentWant::Vsync),
    Step::Minimise,
    Step::Restore(640, 360),
    Step::Resize(1024, 576),
    Step::Present(PresentWant::VsyncOff),
    Step::Read,
];

struct App {
    validation: bool,
    per_step: u32,
    window: Option<Window>,
    renderer: Option<Renderer>,
    step: usize,
    frames_in_step: u32,
    total: u64,
    failure: Option<String>,
    skipped_in_minimise: u32,
    expect_size: (u32, u32),
}

impl App {
    fn fail(&mut self, event_loop: &ActiveEventLoop, why: String) {
        self.failure.get_or_insert(why);
        event_loop.exit();
    }

    fn apply(&mut self, event_loop: &ActiveEventLoop, step: Step) {
        let (Some(window), Some(r)) = (self.window.as_ref(), self.renderer.as_mut()) else { return };
        match step {
            Step::Resize(w, h) => {
                let _ = window.request_inner_size(PhysicalSize::new(w, h));
                self.expect_size = (w, h);
                // (the window system's Resized event follows; the renderer is told directly as well so the step does not depend on it)
                r.resize(w, h);
            }
            Step::Present(want) => r.set_present(want),
            Step::Minimise => r.resize(0, 0),
            Step::Restore(w, h) => {
                let _ = window.request_inner_size(PhysicalSize::new(w, h));
                self.expect_size = (w, h);
                r.resize(w, h);
            }
            Step::Read => {
                // a frame is read inside the loop below (it needs a frame in progress)
            }
        }
        let _ = event_loop;
    }

    fn one_frame(&mut self, event_loop: &ActiveEventLoop) {
        let step = SCRIPT[self.step];
        let Some(r) = self.renderer.as_mut() else { return };
        // a new colour every frame so that a frame that is not presented would show
        let t = (self.total % 64) as f32 / 64.0;
        r.clear_color().set([t, 0.5, 1.0 - t, 1.0]);
        let drawn = match r.begin_frame() {
            Ok(d) => d,
            Err(e) => return self.fail(event_loop, format!("begin_frame: {e}")),
        };
        match (step, drawn) {
            (Step::Minimise, true) => return self.fail(event_loop, "a minimised window got a frame".into()),
            (Step::Minimise, false) => self.skipped_in_minimise += 1,
            (_, false) => {
                // the surface may be late after a resize: not a failure unless it lasts
                if self.frames_in_step > 20 {
                    return self.fail(event_loop, format!("no frame for 20 tries at step {step:?}"));
                }
            }
            (Step::Read, true) => {
                match r.read_frame() {
                    Ok(f) => {
                        let want = [(t * 255.0 + 0.5) as u8, 128, ((1.0 - t) * 255.0 + 0.5) as u8, 255];
                        let got = f.pixel(f.width / 2, f.height / 2);
                        let close = got.iter().zip(want).all(|(a, b)| (i32::from(*a) - i32::from(b)).abs() <= 1);
                        if !close {
                            return self.fail(event_loop, format!("read back {got:?}, expected about {want:?}"));
                        }
                        println!("read {}x{} centre {got:?} (expected about {want:?})", f.width, f.height);
                    }
                    Err(e) => return self.fail(event_loop, format!("read_frame: {e}")),
                }
            }
            _ => {}
        }
        if let Err(e) = r.end_frame() {
            return self.fail(event_loop, format!("end_frame: {e}"));
        }
        self.total += 1;
        self.frames_in_step += 1;
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let window = match event_loop.create_window(Window::default_attributes().with_title("vk_window").with_inner_size(PhysicalSize::new(640, 360))) {
            Ok(w) => w,
            Err(e) => return self.fail(event_loop, format!("window: {e}")),
        };
        let (display, handle) = match (window.display_handle(), window.window_handle()) {
            (Ok(d), Ok(h)) => (d.as_raw(), h.as_raw()),
            _ => return self.fail(event_loop, "no raw window handles".into()),
        };
        let size = window.inner_size();
        let options = RendererOptions { validation: self.validation, gpu_timer: true, want: PresentWant::Vsync, hdr: false };
        match Renderer::new_windowed(display, handle, (size.width, size.height), &options) {
            Ok(r) => {
                println!("{:?}", r.info());
                self.renderer = Some(r);
            }
            Err(e) => return self.fail(event_loop, format!("renderer: {e}")),
        }
        self.window = Some(window);
        self.expect_size = (size.width, size.height);
        event_loop.set_control_flow(ControlFlow::Poll);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            // (a minimise step keeps its 0 x 0)
            WindowEvent::Resized(size) if !matches!(SCRIPT.get(self.step), Some(Step::Minimise)) => {
                if let Some(r) = self.renderer.as_mut() {
                    r.resize(size.width, size.height);
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // (the loop may call again after `exit`)
        if self.renderer.is_none() || self.step >= SCRIPT.len() {
            return;
        }
        if self.frames_in_step == 0 {
            let step = SCRIPT[self.step];
            println!("step {}: {step:?}", self.step);
            self.apply(event_loop, step);
        }
        self.one_frame(event_loop);
        // a step ends after its frames (a minimise after a handful, the rest after `per_step`)
        let wanted = match SCRIPT[self.step] {
            Step::Minimise => 5,
            _ => self.per_step,
        };
        if self.frames_in_step >= wanted {
            self.step += 1;
            self.frames_in_step = 0;
            // let the window system settle after a resize
            std::thread::sleep(Duration::from_millis(20));
            if self.step >= SCRIPT.len() {
                event_loop.exit();
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let validation = args.iter().any(|a| a == "--validation");
    let per_step = args.iter().position(|a| a == "--frames-per-step").and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(30);
    let event_loop = match EventLoop::new() {
        Ok(e) => e,
        Err(e) => {
            println!("VK_WINDOW SKIPPED: no event loop: {e}");
            return;
        }
    };
    let mut app = App {
        validation,
        per_step,
        window: None,
        renderer: None,
        step: 0,
        frames_in_step: 0,
        total: 0,
        failure: None,
        skipped_in_minimise: 0,
        expect_size: (0, 0),
    };
    if let Err(e) = event_loop.run_app(&mut app) {
        app.failure.get_or_insert(format!("event loop: {e}"));
    }
    let mut failure = app.failure.take();
    let mut counters = None;
    if let Some(r) = app.renderer.as_mut() {
        let gpu_us = r.take_gpu_us();
        let stats = r.stats();
        println!("stats {stats:?}, gpu {gpu_us} us in the last finished frames, info {:?}", r.info());
        if failure.is_none() && stats.swapchains < 5 {
            failure = Some(format!("only {} swapchains were made", stats.swapchains));
        }
        if failure.is_none() && app.skipped_in_minimise == 0 {
            failure = Some("the minimise step skipped no frame".into());
        }
        counters = Some(r.device().instance().counters());
    }
    // (the layer reports leaks while the instance is destroyed: the totals are read after the renderer is gone)
    drop(app.renderer.take());
    if let (true, Some(c)) = (validation, counters) {
        println!("validation: {} errors, {} warnings", c.errors(), c.warnings());
        for m in c.messages().iter().take(8) {
            println!("  {m}");
        }
        if failure.is_none() && (c.errors() > 0 || c.warnings() > 0) {
            failure = Some("the validation layer reported problems".into());
        }
    }
    match failure {
        None => println!("VK_WINDOW OK ({} frames)", app.total),
        Some(why) => {
            println!("VK_WINDOW FAILED: {why}");
            std::process::exit(1);
        }
    }
}
