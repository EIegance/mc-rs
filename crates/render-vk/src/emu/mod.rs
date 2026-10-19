//! The fixed-function emulator (VK6): the GL commands the game makes, kept as GL state on the CPU and turned into Vulkan draws.
//! `docs/CLIENT_PERF_VULKAN.md` D1 / D2: the client calls `gl::X(..)`, the dispatch layer hands the call to the registered backend, and this
//! is that backend while Vulkan runs. It is a *bootstrap*: subsystem by subsystem a native path replaces it (6.1a), and
//! `MC_EMU_PROFILE=1` says which share is largest.
//!
//! What it draws (VK6): immediate mode and `glDrawArrays` of the tesselator's interleaved vertices (quads become indexed triangles), textures
//! (RGBA / BGRA / RGB uploads, `GL_CLAMP` as clamp-to-edge), blending, alpha test, depth test with reverse-Z, culling, fog (linear, exp,
//! exp2, radial), the two texture units (the second is the lightmap), colour mask, viewport, mid-frame clears and `glReadPixels`.
//! And (VK7) display lists (recorded, replayed, their vertices a static device mesh), lighting with colour material, `GL_NORMALIZE` /
//! `GL_RESCALE_NORMAL`, texture matrices and texture-coordinate generation, polygon offset, lines (as quads), `GL_FLAT` shading, the
//! `GL_OR_REVERSE` logic op, `glCopyTexSubImage2D`, and the `glGet*` state the game reads. What it still counts and ignores
//! (`unsupported`; logged once each): framebuffer objects, queries, stencil, mipmap levels, lights 2 to 7, spot lights, sphere-map texgen.
//!
//! Layout: `state` (the GL state, pure), `lighting` (lights, material, texgen: pure), `matrix`, `pipeline` (state -> pipeline key / dynamic
//! state, pure), `draw` (vertex bytes, uniform block, push constants: pure), `flat` and `lines` (CPU work for flat shading and lines: pure),
//! `list` (display lists: pure), `texture` (sampler keys, pixel conversion: pure), `ring` (host-visible per-frame buffers), `gpu` (the
//! Vulkan objects), `rec` (recording into the frame), `calls` (each GL command's meaning), `api` (the `GlApi` impl, feature `gl-stub`),
//! `profile` (`MC_EMU_PROFILE`).

// (without the `gl-stub` feature nothing calls the GL commands, which are the users of most of the recording code)
#![cfg_attr(not(feature = "gl-stub"), allow(dead_code))]

pub mod draw;
pub mod flat;
pub mod glenum;
pub mod gpu;
pub mod lighting;
pub mod lines;
pub mod list;
pub mod matrix;
pub mod pipeline;
pub mod profile;
pub mod rec;
pub mod ring;
pub mod state;
pub mod texture;

mod calls;
#[cfg(feature = "gl-stub")]
mod api;
#[cfg(feature = "gl-stub")]
pub use api::register;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use crate::error::VkError;
use crate::frame::{FrameClient, FrameCtx, Renderer};

use self::draw::Immediate;
use self::gpu::Gpu;
use self::list::{Compiling, DisplayList};
use self::pipeline::FxMap;
use self::profile::Profile;
use self::rec::FrameState;
use self::state::GlState;

/// What the profile report quotes besides the per-tag counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub pipelines: usize,
    pub ring_bytes: u64,
}

/// A texture write made between frames, applied when the next frame begins.
pub struct PendingUpload {
    pub name: u32,
    pub generation: u64,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

impl PendingUpload {
    /// This (older) write lies inside the rectangle `(x, y, w, h)` that is written now.
    pub fn covered_by(&self, x: u32, y: u32, w: u32, h: u32) -> bool {
        self.x >= x && self.y >= y && self.x + self.w <= x + w && self.y + self.h <= y + h
    }
}

/// The calls the emulator does not draw, and the errors it met: counted, each kind logged once.
#[derive(Default)]
pub struct Unsupported {
    counts: HashMap<&'static str, u64>,
    warned: Vec<String>,
    /// Draws and clears made while no frame was in progress (a minimised window).
    pub dropped_without_frame: u64,
    /// Commands inside `glNewList .. glEndList` that a list cannot hold here (texture uploads) and were dropped.
    pub swallowed_in_lists: u64,
    pub errors: u64,
}

impl Unsupported {
    /// Counts one call of `what`; true the first time (the caller logs it).
    pub fn note(&mut self, what: &'static str) -> bool {
        let c = self.counts.entry(what).or_insert(0);
        *c += 1;
        *c == 1
    }

    pub fn total(&self) -> u64 {
        self.counts.values().sum()
    }

    pub fn count(&self, what: &str) -> u64 {
        self.counts.get(what).copied().unwrap_or(0)
    }

    /// The kinds with their counts, most frequent first.
    pub fn summary(&self) -> Vec<(&'static str, u64)> {
        let mut v: Vec<_> = self.counts.iter().map(|(k, c)| (*k, *c)).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        v
    }

    /// Logs `text` once (the same text is not repeated).
    pub fn warn_once(&mut self, text: &str) {
        if !self.warned.iter().any(|w| w == text) {
            eprintln!("[render-vk] emulator: {text}");
            self.warned.push(text.to_string());
        }
    }

    /// A Vulkan error inside the emulator: the operation is dropped, the first of each kind is logged.
    pub fn error(&mut self, what: &str, e: &VkError) {
        self.errors += 1;
        self.warn_once(&format!("{what} failed ({e}); it is dropped"));
    }
}

/// The emulator's state behind the lock.
pub struct Inner {
    pub st: GlState,
    pub imm: Immediate,
    /// `None` after `shutdown` (and in tests with no device).
    pub gpu: Option<Gpu>,
    /// `Some` between the renderer's `begin_frame` and `end_frame`.
    pub frame: Option<FrameState>,
    pub pending: Vec<PendingUpload>,
    pub unsup: Unsupported,
    pub prof: Profile,
    pub renderer: Weak<Mutex<Renderer>>,
    /// The tag of the call being made (`render_gl::emu_tag`), read by the API layer when the profile is on.
    pub tag: usize,
    /// The serial of the last frame that began (what a retired object waits for).
    pub last_serial: u64,
    pub next_name: u32,
    pub next_list: u32,
    /// The compiled display lists, by GL name.
    pub lists: FxMap<u32, DisplayList>,
    /// The list being compiled between `glNewList` and `glEndList`.
    pub comp: Option<Compiling>,
}

impl Inner {
    pub fn new(gpu: Option<Gpu>, renderer: Weak<Mutex<Renderer>>, prof: Profile) -> Inner {
        Inner {
            st: GlState::default(),
            imm: Immediate::default(),
            gpu,
            frame: None,
            pending: Vec::new(),
            unsup: Unsupported::default(),
            prof,
            renderer,
            tag: 0,
            last_serial: 0,
            next_name: 1,
            next_list: 1,
            lists: FxMap::default(),
            comp: None,
        }
    }

    /// Counts a call the emulator does not draw (logged the first time).
    pub fn unsupported(&mut self, what: &'static str) {
        self.prof.totals_mut().unsupported_calls += 1;
        if self.unsup.note(what) {
            eprintln!("[render-vk] emulator: {what} is not supported; it is ignored");
        }
    }

    pub fn counts(&self) -> Counts {
        match &self.gpu {
            Some(g) => Counts {
                pipelines: g.pipelines.len(),
                ring_bytes: g.slots.iter().map(|s| s.vertex.total_bytes() + s.uniform.total_bytes() + s.staging.total_bytes()).sum(),
            },
            None => Counts::default(),
        }
    }

    fn begin_frame(&mut self, ctx: FrameCtx) {
        let Some(gpu) = self.gpu.as_mut() else { return };
        gpu.collect(ctx.serial, ctx.frames_in_flight);
        if let Some(s) = gpu.slots.get_mut(ctx.slot) {
            s.vertex.reset();
            s.uniform.reset();
            s.staging.reset();
        }
        self.last_serial = ctx.serial;
        let mut frame = FrameState::new(ctx);
        let dev = Arc::clone(&gpu.device);
        frame.begin_rendering(&dev, false);
        self.frame = Some(frame);
        self.flush_pending();
        self.st.viewport.get_or_insert([0, 0, ctx.extent.width as i32, ctx.extent.height as i32]);
    }

    fn end_frame(&mut self) {
        if let (Some(mut f), Some(gpu)) = (self.frame.take(), self.gpu.as_ref()) {
            f.end_rendering(&gpu.device);
        }
        let counts = self.counts();
        if let Some(report) = self.prof.end_frame(&counts) {
            eprint!("{report}");
        }
    }

    /// Releases every Vulkan object (the renderer is going away) and prints the profile and unsupported-call summaries.
    pub fn shutdown_now(&mut self) {
        if self.prof.enabled {
            let counts = self.counts();
            eprint!("{}", self.prof.report(&counts));
        }
        let summary = self.unsup.summary();
        if !summary.is_empty() || self.unsup.dropped_without_frame > 0 || self.unsup.swallowed_in_lists > 0 || self.unsup.errors > 0 {
            let list: Vec<String> = summary.iter().map(|(k, c)| format!("{k} x{c}")).collect();
            eprintln!(
                "[render-vk] emulator: {} unsupported calls ({}), {} commands a display list could not hold, {} draws without a frame, {} errors",
                self.unsup.total(),
                list.join(", "),
                self.unsup.swallowed_in_lists,
                self.unsup.dropped_without_frame,
                self.unsup.errors
            );
        }
        self.frame = None;
        self.pending.clear();
        self.comp = None;
        if let Some(mut g) = self.gpu.take() {
            for (_, mut l) in self.lists.drain() {
                if let Some(mut mesh) = l.mesh.take() {
                    mesh.destroy(&g.device);
                }
            }
            g.destroy();
        }
        self.lists.clear();
    }
}

/// The GL emulator: a `GlApi` (feature `gl-stub`) and the `FrameClient` of the renderer.
pub struct Emu {
    inner: Mutex<Inner>,
}

/// What can be chosen when the emulator is made (tests choose; the client reads the environment).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EmuOptions {
    /// Do not use extended dynamic state 3 for blend and colour mask even where the device has it (`MC_EMU_EDS3=0`): one pipeline per blend function.
    pub static_blend: bool,
    /// Frames between `MC_EMU_PROFILE` reports (`None`: off).
    pub profile_every: Option<u32>,
}

impl EmuOptions {
    pub fn from_env() -> EmuOptions {
        EmuOptions {
            static_blend: std::env::var("MC_EMU_EDS3").is_ok_and(|v| v.trim() == "0"),
            profile_every: profile::parse_every(std::env::var("MC_EMU_PROFILE").ok().as_deref()),
        }
    }
}

impl Emu {
    /// An emulator for `renderer`'s device, with the options of the environment. `Err` when its Vulkan objects cannot be made.
    pub fn new(renderer: &Arc<Mutex<Renderer>>) -> Result<Emu, VkError> {
        Emu::with_options(renderer, EmuOptions::from_env())
    }

    pub fn with_options(renderer: &Arc<Mutex<Renderer>>, options: EmuOptions) -> Result<Emu, VkError> {
        let (device, frames) = match renderer.lock() {
            Ok(r) => (Arc::clone(r.device()), r.frames_in_flight()),
            Err(_) => return Err(VkError::Missing("the renderer lock")),
        };
        let gpu = Gpu::new(device, frames, !options.static_blend)?;
        Ok(Emu { inner: Mutex::new(Inner::new(Some(gpu), Arc::downgrade(renderer), Profile::new(options.profile_every))) })
    }

    /// The profile report of the window so far (tests and debugging).
    pub fn profile_report(&self) -> String {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.prof.report(&g.counts())
    }

    /// An emulator with no device (tests of the state machine): draws are dropped, texture names are handed out.
    pub fn detached() -> Emu {
        Emu { inner: Mutex::new(Inner::new(None, Weak::new(), Profile::new(None))) }
    }

    /// Runs `f` on the state. `tag` gives the subsystem tag of the call (only asked for when the profile is on).
    pub fn run<R>(&self, tag: impl FnOnce() -> usize, f: impl FnOnce(&mut Inner) -> R) -> R {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if g.prof.enabled {
            let tag = tag();
            g.tag = tag;
            let t0 = std::time::Instant::now();
            let r = f(&mut g);
            let ns = t0.elapsed().as_nanos() as u64;
            g.prof.call(tag, ns);
            r
        } else {
            f(&mut g)
        }
    }

    /// Whether the profile is on (the API layer reads the tag only then).
    pub fn profiling(&self) -> bool {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).prof.enabled
    }
}

impl FrameClient for Emu {
    fn begin_frame(&self, ctx: &FrameCtx) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).begin_frame(*ctx);
    }

    fn end_frame(&self) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).end_frame();
    }

    fn shutdown(&self) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).shutdown_now();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pending_write_is_covered_by_a_rectangle_that_contains_it() {
        let p = PendingUpload { name: 1, generation: 1, x: 4, y: 4, w: 8, h: 8, rgba: Vec::new() };
        assert!(p.covered_by(4, 4, 8, 8));
        assert!(p.covered_by(0, 0, 16, 16));
        assert!(!p.covered_by(5, 4, 8, 8));
        assert!(!p.covered_by(0, 0, 11, 16));
        assert!(!p.covered_by(0, 0, 16, 11));
        assert!(!p.covered_by(4, 5, 8, 8));
    }

    #[test]
    fn unsupported_calls_are_counted_and_the_first_is_reported() {
        let mut u = Unsupported::default();
        assert!(u.note("glLightfv"));
        assert!(!u.note("glLightfv"));
        assert!(u.note("glLineWidth"));
        assert!(!u.note("glLightfv"));
        assert_eq!(u.count("glLightfv"), 3);
        assert_eq!(u.count("glLineWidth"), 1);
        assert_eq!(u.count("never"), 0);
        assert_eq!(u.total(), 4);
        // most frequent first, ties by name
        assert_eq!(u.summary(), vec![("glLightfv", 3), ("glLineWidth", 1)]);
    }

    #[test]
    fn a_warning_is_logged_once() {
        let mut u = Unsupported::default();
        u.warn_once("x");
        u.warn_once("x");
        u.warn_once("y");
        assert_eq!(u.warned.len(), 2);
        u.error("a draw", &VkError::Missing("something"));
        u.error("a draw", &VkError::Missing("something"));
        assert_eq!(u.errors, 2);
        assert_eq!(u.warned.len(), 3);
    }
}
