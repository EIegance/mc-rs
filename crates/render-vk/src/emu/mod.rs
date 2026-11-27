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

pub mod cloud;
pub mod draw;
pub mod dry;
pub mod flat;
pub mod fsr;
pub mod glenum;
pub mod gpass;
pub mod gpu;
pub mod gui;
pub mod lighting;
pub mod lines;
pub mod list;
pub mod marks;
pub mod matrix;
pub mod merge;
pub mod pipeline;
pub mod profile;
pub mod rec;
pub mod ring;
pub mod rt_stats;
pub mod sky;
pub mod state;
pub mod taau;
pub mod texture;
pub mod thread;
pub mod world_target;

mod calls;
#[cfg(feature = "gl-stub")]
mod api;
#[cfg(feature = "gl-stub")]
pub use api::register;

/// HIRES-SHOT: how many device pixels one pixel of the normal frame is while a high-res screenshot frame is drawn (the f32's bits; 1.0 otherwise).
/// Lines (the block outline) are `glLineWidth` pixels wide, so they grow with it and look the same on the picture, only sharper. Set by the
/// client with the worker idle ([`set_pixel_scale`]).
static PIXEL_SCALE_BITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f80_0000);

/// HIRES-SHOT: sets the scale of [`pixel_scale`] (1.0 = the normal frame). Values below 1 or not finite are 1.
pub fn set_pixel_scale(scale: f32) {
    let s = if scale.is_finite() && scale >= 1.0 { scale } else { 1.0 };
    PIXEL_SCALE_BITS.store(s.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

/// HIRES-SHOT: the factor lines' widths are multiplied by (see [`set_pixel_scale`]).
pub fn pixel_scale() -> f32 {
    f32::from_bits(PIXEL_SCALE_BITS.load(std::sync::atomic::Ordering::Relaxed))
}

/// TAAU switched off: its two history images (about 59 MB at 1440p) are freed after this many frames without a TAAU frame.
pub const TAAU_IDLE_FRAMES: u32 = 120;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};


use crate::caps::{Tier, TierRequest};
use crate::error::VkError;
use crate::frame::{FrameClient, FrameCtx, PassTarget, Renderer};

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
    /// Counts the commands that can change what a draw looks like (every one but the colour, normal, texture coordinate, vertex and modelview
    /// commands): a native entity batch whose epoch is still the current one is under the same state.
    pub epoch: u64,
    /// The native entity path (N1).
    pub ent: crate::entities::EntityState,
    /// Merged draws (N2 / N5).
    pub merge: merge::MergeState,
    /// The native matrix regions of a threaded emulator (`emu_thread`): the worker keeps the part matrices the GL thread keeps otherwise.
    pub regions: Box<crate::entities::mstack::WorkerRegions>,
    /// The current normals saved by [`Emu::push_current_normal`] (a threaded emulator's `glGetFloatv(GL_CURRENT_NORMAL)` .. `glNormal3f` pair).
    pub saved_normals: Vec<[f32; 3]>,
    /// The projection and modelview matrices as `glGetFloatv(GL_PROJECTION_MATRIX / GL_MODELVIEW_MATRIX)` gave them at the last
    /// [`Emu::snapshot_camera`]: what the native terrain's queued passes draw with (EMU-RT2; read at the point where the game reads them).
    pub camera: ([f32; 16], [f32; 16]),
    /// The cached fancy clouds' colour stream of the frame (SOD-20).
    pub cloud: cloud::CloudState,
    /// Render Scale (LOWEND-2): the world targets, made on the first frame that needs them (`world_target`).
    pub world: Option<Box<world_target::WorldTargets>>,
    /// The multisampled world targets (F2), made on the first frame that needs them.
    pub msaa: Option<crate::post::MsaaTargets>,
    /// The post-process anti-aliasing passes (F2 FXAA, F3 SMAA), made when the first world needs them.
    pub post: Option<crate::post::Post>,
    /// The TAAU passes and the history (AA-2), made when the first world that needs them ends.
    pub taau: Option<Box<crate::post::taau::Taau>>,
    /// What the client said about the current TAAU frame (`Emu::taau_camera`); taken by the frame's `world_end`.
    pub taau_in: Option<taau::TaauFrame>,
    /// ATM-7: the light shafts the client asked for the current frame (`Emu::shafts_frame`); taken by the frame's `world_end`.
    pub shafts_in: Option<crate::post::shafts::ShaftParams>,
    /// ATM-7: the client sent a shafts request (possibly "no light") this frame, which means the option is on; taken by the frame's `world_end`. Keeps the passes alive while the light merely does not show.
    pub shafts_option: bool,
    /// ATM-7: frames in a row the light shafts did not run (past [`TAAU_IDLE_FRAMES`] their images and pipelines are freed, and a failed build may be tried again).
    pub shafts_idle: u32,
    /// ATM-7: building the light shafts' passes failed: not tried again every frame (the latch opens after [`TAAU_IDLE_FRAMES`] frames without shafts).
    pub shafts_failed: bool,
    /// SESSION-AUDIT 1115: frames in a row the TAAU history was not used (past [`TAAU_IDLE_FRAMES`] it is freed).
    pub taau_idle: u32,
    /// Frames in a row the render-scale targets ([`Inner::world`]) were not wanted (past [`TAAU_IDLE_FRAMES`] they are freed).
    pub world_idle: u32,
    /// Frames in a row the multisampled targets were not wanted (past [`TAAU_IDLE_FRAMES`] they are freed).
    pub msaa_idle: u32,
    /// The mover rectangles of the current TAAU frame (`Emu::taau_dynamic`); taken by its `world_end`.
    pub taau_rects: Vec<crate::post::taau::Mover>,
    /// P-0: the render thread's clock per subsystem (`rt_stats`).
    pub rt: rt_stats::WorkerClock,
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
            epoch: 0,
            ent: crate::entities::EntityState::new(),
            merge: merge::MergeState::default(),
            regions: Box::default(),
            saved_normals: Vec::new(),
            camera: ([0.0; 16], [0.0; 16]),
            cloud: cloud::CloudState::default(),
            world: None,
            msaa: None,
            post: None,
            taau: None,
            taau_in: None,
            shafts_in: None,
            shafts_option: false,
            shafts_idle: 0,
            shafts_failed: false,
            taau_idle: 0,
            world_idle: 0,
            msaa_idle: 0,
            taau_rects: Vec::new(),
            rt: rt_stats::WorkerClock::default(),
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

    /// A frame was skipped and all `serial` frames begun are complete: everything retired so far is due (the next frame's begin would
    /// have collected it).
    fn idle_collect(&mut self, serial: u64, frames_in_flight: usize) {
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.collect(serial + frames_in_flight as u64, frames_in_flight);
        }
    }

    fn begin_frame(&mut self, ctx: FrameCtx) {
        let Some(gpu) = self.gpu.as_mut() else { return };
        gpu.collect(ctx.serial, ctx.frames_in_flight);
        if let Some(s) = gpu.slots.get_mut(ctx.slot) {
            s.vertex.reset();
            s.uniform.reset();
            s.staging.reset();
            s.inst.reset();
            s.indirect.reset();
            s.pose.reset();
        }
        gpu.trim_rings(ctx.slot, ctx.serial);
        self.pose_begin_frame(ctx.slot);
        let Some(gpu) = self.gpu.as_mut() else { return };
        if let Some(b) = gpu.bindless.as_mut() {
            b.begin_frame(ctx.slot);
        }
        self.last_serial = ctx.serial;
        // (IGPU-2: the scope opens with the first command that needs it, so a whole-target glClear can be its clear)
        self.frame = Some(FrameState::new(ctx));
        self.flush_pending();
        self.st.viewport.get_or_insert([0, 0, ctx.extent.width as i32, ctx.extent.height as i32]);
        // (SOD-22: a sky bracket the game left open ends with the frame)
        self.st.depth_flat = false;
    }

    fn end_frame(&mut self) {
        // (a world that was not closed is closed here: the picture must reach the frame's image)
        self.world_close();
        self.flush_batches();
        // (E2: the part matrices of the frame's tagged records, before the frame's command buffers are submitted)
        self.pose_dispatch();
        if let (Some(mut f), Some(gpu)) = (self.frame.take(), self.gpu.as_ref()) {
            f.end_rendering(&gpu.device);
            f.flush_uploads(&gpu.device, &mut self.prof);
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
        if self.prof.enabled && !self.ent.why.is_empty() {
            let mut why: Vec<(&String, &u64)> = self.ent.why.iter().collect();
            why.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
            eprintln!("[emu-profile] why entity batches ended (parts under another state, whole run):");
            for (w, n) in why.iter().take(25) {
                eprintln!("[emu-profile]   {n:6}  {w}");
            }
        }
        if self.prof.enabled {
            let why = dry::why_report();
            if !why.is_empty() {
                eprintln!("[emu-profile] what ended the dry sink's runs (whole run, by call site):");
                for (at, n) in why.iter().take(25) {
                    eprintln!("[emu-profile]   {n:8}  {at}");
                }
            }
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
        self.ent.drop_batch();
        self.frame = None;
        self.world = None;
        self.msaa = None;
        self.post = None;
        self.taau = None;
        self.taau_in = None;
        self.shafts_in = None;
        self.shafts_option = false;
        self.shafts_idle = 0;
        self.shafts_failed = false;
        self.taau_idle = 0;
        self.world_idle = 0;
        self.msaa_idle = 0;
        self.taau_rects.clear();
        self.pending.clear();
        self.comp = None;
        if let Some(mut g) = self.gpu.take() {
            for (_, mut l) in self.lists.drain() {
                if let Some(mut mesh) = l.mesh.take() {
                    mesh.destroy(&g.device);
                }
            }
            self.ent.destroy(&g.device);
            g.destroy();
        }
        self.lists.clear();
    }
}

impl Inner {
    /// [`Emu::native_pass`] on the state at hand: the GL thread's under the lock, or the worker's when the pass was queued
    /// ([`Emu::in_stream`]). None when no frame is in progress.
    pub fn native_pass<R>(&mut self, f: impl FnOnce(&NativeFrame<'_>) -> R) -> Option<R> {
        // (the entity parts drawn so far come first)
        self.flush_batches();
        let Inner { gpu, frame, prof, .. } = self;
        let (Some(gpu), Some(frame)) = (gpu.as_ref(), frame.as_mut()) else { return None };
        if !frame.rendering {
            frame.begin_rendering(&gpu.device, true);
        }
        let ctx = frame.ctx;
        let target = PassTarget { extent: ctx.extent, color_format: ctx.color_format, slot: ctx.slot, samples: crate::post::sample_flags(frame.samples()), a2c: frame.samples() > 1 };
        let scope = ScopeCtl { frame: std::cell::RefCell::new(&mut *frame), device: &gpu.device };
        let nf = NativeFrame { cmd: ctx.cmd, upload_cmd: ctx.upload_cmd, target, serial: ctx.serial, scope: &scope };
        let t0 = prof.enabled.then(std::time::Instant::now);
        let r = f(&nf);
        // (the pass bound its own pipeline, sets and dynamic state)
        let _ = nf;
        let frame = scope.frame.into_inner();
        frame.reset_bound();
        if let Some(t0) = t0 {
            let t = prof.totals_mut();
            t.native_passes += 1;
            t.native_ns += t0.elapsed().as_nanos() as u64;
        }
        Some(r)
    }
}

/// The frame as a native pass sees it (VK7b): the command buffers of the emulator's frame, with the rendering scope open on `cmd`.
#[derive(Clone, Copy, Debug)]
pub struct NativeFrame<'a> {
    /// The draws: inside the rendering scope (colour and depth attachments, reverse-Z depth), with whatever the emulated passes drew before.
    pub cmd: ash::vk::CommandBuffer,
    /// Executed before `cmd`, outside any scope: the pass' uploads. A pass records its transfers here at most once per frame
    /// (it must not rewrite a staging buffer an earlier recording of the frame reads).
    pub upload_cmd: ash::vk::CommandBuffer,
    pub target: PassTarget,
    /// The frame's number (the first is 1).
    pub serial: u64,
    scope: &'a dyn ScopeOps,
}

/// The emulator's rendering scope as a native pass may break it (see [`NativeFrame::end_scope`]).
struct ScopeCtl<'a> {
    frame: std::cell::RefCell<&'a mut FrameState>,
    device: &'a crate::device::Device,
}

impl std::fmt::Debug for ScopeCtl<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ScopeCtl")
    }
}

/// What a native pass may do to the rendering scope (a trait object: the frame it borrows has a lifetime of its own).
trait ScopeOps: std::fmt::Debug {
    fn end(&self);
    fn resume(&self);
    /// GP-0: a timestamp of `pass` on the frame's command buffer.
    fn stamp(&self, pass: gpass::Pass, begin: bool);
}

impl ScopeOps for ScopeCtl<'_> {
    fn end(&self) {
        self.frame.borrow_mut().end_rendering(self.device);
    }

    fn resume(&self) {
        self.frame.borrow_mut().begin_rendering(self.device, true);
    }

    fn stamp(&self, pass: gpass::Pass, begin: bool) {
        let f = self.frame.borrow();
        gpass::stamp(self.device, f.ctx.cmd, f.ctx.upload_cmd, f.ctx.serial, pass, begin);
    }
}

impl NativeFrame<'_> {
    /// Ends the rendering scope on `cmd`, so the pass can record work that may not run inside one (compute, barriers on what the scope wrote). The pass
    /// must call [`NativeFrame::resume_scope`] before it returns or draws again.
    pub fn end_scope(&self) {
        self.scope.end();
    }

    /// Opens the rendering scope again on the same targets, keeping the colour and the depth the scope left. The pass binds its pipeline, sets and
    /// dynamic state again.
    pub fn resume_scope(&self) {
        self.scope.resume();
    }

    /// GP-0: writes the begin (`begin`) or the end timestamp of `pass` here (the flight recorder's `g_*` columns, [`gpass::take`]); nothing while it is off.
    pub fn stamp(&self, pass: gpass::Pass, begin: bool) {
        if gpass::enabled() {
            self.scope.stamp(pass, begin);
        }
    }
}

/// The GL emulator: a `GlApi` (feature `gl-stub`) and the `FrameClient` of the renderer.
pub struct Emu {
    /// Not null with `emu_thread`: the commands are queued and a worker runs them (`thread`). A box made with `Box::into_raw`; LIVE-GFX: the GL thread
    /// ([`Emu::set_thread`]) starts and stops the worker between two frames, so it is a pointer. Nothing but the GL thread may call the emulator while
    /// it changes (the client calls it from no other thread), which is what makes the dereference in [`Emu::thread`] sound.
    thread: std::sync::atomic::AtomicPtr<thread::Threaded>,
    inner: Arc<Mutex<Inner>>,
    /// The profile is on (fixed when the emulator is made): a queued command carries its subsystem tag.
    profiling: bool,
    /// `Some` with `emu_thread`'s render thread (EMU-RT): the worker also begins, submits and presents the frames ([`Emu::queue_end_frame`]).
    pipe: Mutex<Option<Arc<Pipe>>>,
    /// `GL_UNPACK_ALIGNMENT` and `GL_UNPACK_ROW_LENGTH` as the GL thread's `glPixelStorei` calls left them (the worker's state at the same point
    /// of the stream): how many bytes a queued texture upload copies (EMU-RT).
    unpack: [std::sync::atomic::AtomicI32; 2],
    /// Which emulator this is, for the game thread's buffers that belong to one (SOD-18: never reused, unlike an address).
    id: u64,
    /// C10: counts the commands that make or free a texture or a display list; a recorded stretch of the stream names them by number, so it is
    /// only good while this has not moved.
    res_gen: std::sync::atomic::AtomicU64,
}

/// The numbers [`Emu::id`] hands out.
static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// What the GL thread and the render thread share about the frames the worker begins and ends (EMU-RT).
#[derive(Default)]
struct Pipe {
    /// Frame ends queued by the GL thread / run by the worker.
    ends_queued: std::sync::atomic::AtomicU64,
    ends_done: std::sync::atomic::AtomicU64,
    /// The last frame the worker tried to begin could not be drawn (a minimised window).
    skipped: std::sync::atomic::AtomicBool,
    /// The first Vulkan error of a frame's begin or end on the worker (the client reports it and exits, as it does for its own).
    error: Mutex<Option<VkError>>,
}

impl Pipe {
    fn fail(&self, e: VkError) {
        self.error.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(e);
    }
}

/// The emulator `register` made, for [`native_pass`].
static ACTIVE: Mutex<Option<Arc<Emu>>> = Mutex::new(None);

/// Remembers `emu` as the process' emulator (`register`).
pub(crate) fn set_active(emu: Arc<Emu>) {
    *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = Some(emu);
    // (P-0: every change of the game thread's tag to another subsystem queues a mark for the render thread's clock while the recorder is on)
    #[cfg(feature = "gl-stub")]
    render_gl::emu_tag::set_hook(on_tag);
}

/// The hook of `render_gl::emu_tag` (P-0): a change of the game thread's tag.
#[cfg(feature = "gl-stub")]
fn on_tag(tag: render_gl::emu_tag::Tag) {
    if !rt_stats::enabled() {
        return;
    }
    let Some(now) = rt_stats::RtTag::of_profile_tag(tag as usize) else { return };
    if !rt_stats::want_mark(now) {
        return;
    }
    let emu = ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(emu) = emu {
        emu.rt_mark(now);
    }
}

/// The emulator `register` made (None before it, or after the process dropped it): what the native entity path draws through.
pub fn active() -> Option<Arc<Emu>> {
    ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// [`Emu::native_pass`] on the registered emulator; None when there is none, or no frame is in progress.
#[track_caller]
pub fn native_pass<R>(f: impl FnOnce(&NativeFrame<'_>) -> R) -> Option<R> {
    let emu = ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
    emu.native_pass(f)
}

/// [`Emu::in_stream`] on the registered emulator; false (and `f` is not run) when there is none.
pub fn in_stream(f: impl FnOnce(&mut Inner) + Send + 'static) -> bool {
    let Some(emu) = ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return false };
    emu.in_stream(f);
    true
}

/// [`Emu::in_stream_with`] on the registered emulator; false (and `f` is not run) when there is none.
pub fn in_stream_with(payload: &[u8], f: impl FnOnce(&mut Inner, &[u8]) + Send + 'static) -> bool {
    let Some(emu) = ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return false };
    emu.in_stream_with(payload, f);
    true
}

/// [`Emu::snapshot_camera`] on the registered emulator; false when there is none.
pub fn snapshot_camera() -> bool {
    let Some(emu) = ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return false };
    emu.snapshot_camera();
    true
}

/// Whether the registered emulator queues its commands for a worker (`emu_thread`).
pub fn active_threaded() -> bool {
    ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|e| e.threaded())
}

/// What can be chosen when the emulator is made (tests choose; the client reads the environment).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EmuOptions {
    /// Do not use extended dynamic state 3 for blend and colour mask even where the device has it (`MC_EMU_EDS3=0`): one pipeline per blend function.
    pub static_blend: bool,
    /// Frames between `MC_EMU_PROFILE` reports (`None`: off).
    pub profile_every: Option<u32>,
    /// `vk_tier` (`MC_VK_TIER`, else the client's option): the modern tier uses the bindless entity textures where the device can.
    pub tier: TierRequest,
    /// `entity_indirect` (SOD-16; `MC_EMU_ENTITY_INDIRECT=0|1` wins): a bindless entity batch is drawn by one `vkCmdDrawIndexedIndirect` per arena
    /// chunk instead of one `vkCmdDrawIndexed` per run of one mesh. The same commands in the same order, so the same picture; it takes a mob scene
    /// from 1 200-3 200 draw calls to about 100 per frame, which is what a weak graphics card's driver pays for. (N1c / EP measured no CPU win on
    /// the one desktop driver; the client's option defaults to on.) Only a bindless batch (the modern tier) can use it.
    pub entity_indirect: bool,
    /// Merge consecutive draws under the same state into one draw (`gui_path=native`, N2; `MC_EMU_MERGE_DRAWS=0|1` wins): see `merge`.
    pub merge_draws: bool,
    /// Merge consecutive draws of a display list when it is compiled (`sky_path=native`, N5; `MC_EMU_MERGE_LISTS=0|1` wins).
    pub merge_lists: bool,
    /// Run the emulator's work on a worker thread (`emu_thread`; `MC_EMU_THREAD=0|1` wins): see `thread`.
    pub thread: bool,
    /// With `thread`: the worker is a render thread, it also begins, submits and presents the frames (EMU-RT; `MC_EMU_PIPELINE=0` turns it
    /// off, a bench knob): see [`Emu::queue_end_frame`].
    pub pipeline: bool,
}

/// `0` / `1` of an environment variable (anything else: not set).
fn env_flag(name: &str) -> Option<bool> {
    match std::env::var(name).ok()?.trim() {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

/// What the client chose for the merged draws (`gui_path`, `sky_path`), read by [`EmuOptions::from_env`] when the emulator is made.
static MERGE_REQUEST: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Sets the merged draws the next emulator uses (the client's `gui_path` / `sky_path`; the environment variables win).
pub fn set_merge_request(draws: bool, lists: bool) {
    MERGE_REQUEST.store(1 | u8::from(draws) << 1 | u8::from(lists) << 2, std::sync::atomic::Ordering::Relaxed);
}

/// What the client chose for `emu_thread`: 0 not set, 1 off, 2 on.
static THREAD_REQUEST: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Sets whether the next emulator runs its work on a worker thread (the client's `emu_thread`; `MC_EMU_THREAD` wins).
pub fn set_thread_request(on: bool) {
    THREAD_REQUEST.store(1 + u8::from(on), std::sync::atomic::Ordering::Relaxed);
}

/// What the client chose for `entity_indirect`: 0 not set, 1 off, 2 on.
static ENTITY_INDIRECT_REQUEST: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Sets whether the next emulator draws a bindless entity batch by one indirect call (the client's `entity_indirect`; `MC_EMU_ENTITY_INDIRECT` wins).
pub fn set_entity_indirect_request(on: bool) {
    ENTITY_INDIRECT_REQUEST.store(1 + u8::from(on), std::sync::atomic::Ordering::Relaxed);
}

/// (draws, lists): the request of [`set_merge_request`], else off.
fn merge_request() -> (bool, bool) {
    let v = MERGE_REQUEST.load(std::sync::atomic::Ordering::Relaxed);
    (v & 3 == 3, v & 5 == 5)
}

/// The unpack state of a new context ([`Emu`]'s `unpack`).
fn unpack_default() -> [std::sync::atomic::AtomicI32; 2] {
    let st = GlState::default();
    [std::sync::atomic::AtomicI32::new(st.unpack_alignment), std::sync::atomic::AtomicI32::new(st.unpack_row_length)]
}

impl EmuOptions {
    pub fn from_env() -> EmuOptions {
        EmuOptions {
            static_blend: std::env::var("MC_EMU_EDS3").is_ok_and(|v| v.trim() == "0"),
            profile_every: profile::parse_every(std::env::var("MC_EMU_PROFILE").ok().as_deref()),
            tier: crate::caps::tier_request(),
            entity_indirect: env_flag("MC_EMU_ENTITY_INDIRECT").unwrap_or(ENTITY_INDIRECT_REQUEST.load(std::sync::atomic::Ordering::Relaxed) == 2),
            merge_draws: env_flag("MC_EMU_MERGE_DRAWS").unwrap_or(merge_request().0),
            merge_lists: env_flag("MC_EMU_MERGE_LISTS").unwrap_or(merge_request().1),
            thread: env_flag("MC_EMU_THREAD").unwrap_or(THREAD_REQUEST.load(std::sync::atomic::Ordering::Relaxed) == 2),
            pipeline: env_flag("MC_EMU_PIPELINE").unwrap_or(true),
        }
    }
}

/// The queue and worker of a threaded emulator as the raw pointer of [`Emu`]'s `thread` field (null: not threaded).
fn new_thread(on: bool, inner: &Arc<Mutex<Inner>>) -> *mut thread::Threaded {
    if on {
        Box::into_raw(Box::new(thread::Threaded::start(Arc::clone(inner))))
    } else {
        std::ptr::null_mut()
    }
}

impl Drop for Emu {
    fn drop(&mut self) {
        let t = std::mem::replace(self.thread.get_mut(), std::ptr::null_mut());
        if !t.is_null() {
            // SAFETY: the box `new_thread` made, out of the field now
            drop(unsafe { Box::from_raw(t) });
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
        let modern = device.instance().caps().resolve_tier(options.tier) == Tier::Modern;
        let gpu = Gpu::new(device, frames, !options.static_blend, modern)?;
        let active = gpu.bindless.is_some();
        if options.tier == TierRequest::Modern && !active {
            eprintln!("[render-vk] vk_tier=modern: this device lacks the descriptor indexing the modern tier uses, using the baseline tier");
        }
        eprintln!(
            "[render-vk] tier: {} (vk_tier={})",
            if active { "modern, bindless entity textures" } else { "baseline" },
            options.tier.key()
        );
        let mut inner = Inner::new(Some(gpu), Arc::downgrade(renderer), Profile::new(options.profile_every));
        inner.ent.indirect = options.entity_indirect;
        inner.merge.draws = options.merge_draws;
        inner.merge.lists = options.merge_lists;
        if options.merge_draws || options.merge_lists {
            eprintln!("[render-vk] merged draws: {}, merged list draws: {}", if options.merge_draws { "on" } else { "off" }, if options.merge_lists { "on" } else { "off" });
        }
        let inner = Arc::new(Mutex::new(inner));
        let thread = new_thread(options.thread, &inner);
        let pipe = (options.thread && options.pipeline).then(Arc::default);
        if options.thread {
            eprintln!(
                "[render-vk] emu_thread: the emulator's work runs on a worker thread{}",
                if pipe.is_some() { ", which also submits and presents the frames" } else { "" }
            );
        }
        Ok(Emu { thread: thread.into(), inner, profiling: options.profile_every.is_some(), pipe: Mutex::new(pipe), unpack: unpack_default(), id: NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed), res_gen: Default::default() })
    }

    /// The profile report of the window so far (tests and debugging).
    pub fn profile_report(&self) -> String {
        let g = self.lock();
        g.prof.report(&g.counts())
    }

    /// An emulator with no device (tests of the state machine): draws are dropped, texture names are handed out.
    pub fn detached() -> Emu {
        Emu::detached_with(false)
    }

    /// [`Emu::detached`], threaded or not (tests of the queue).
    pub fn detached_with(threaded: bool) -> Emu {
        let inner = Arc::new(Mutex::new(Inner::new(None, Weak::new(), Profile::new(None))));
        let thread = new_thread(threaded, &inner);
        Emu { thread: thread.into(), inner, profiling: false, pipe: Mutex::new(None), unpack: unpack_default(), id: NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed), res_gen: Default::default() }
    }

    /// LIVE-GFX: another `gui_path` (`draws`) / `sky_path` (`lists`) while the game runs. It takes its place in the command stream like any
    /// call, so it holds from the next draw on; display lists compiled before keep their draws as they were made (the same picture:
    /// merging never changes it). `MC_EMU_MERGE_DRAWS` / `MC_EMU_MERGE_LISTS` still win.
    pub fn set_merge(&self, draws: bool, lists: bool) {
        let draws = env_flag("MC_EMU_MERGE_DRAWS").unwrap_or(draws);
        let lists = env_flag("MC_EMU_MERGE_LISTS").unwrap_or(lists);
        self.push_or_run(move |i| {
            i.merge.draws = draws;
            i.merge.lists = lists;
        });
    }

    /// LIVE-GFX: another `entity_indirect` while the game runs. It takes its place in the command stream like any call, so it holds from the
    /// next batch on (both forms draw the same picture). `MC_EMU_ENTITY_INDIRECT` still wins.
    pub fn set_entity_indirect(&self, on: bool) {
        let on = env_flag("MC_EMU_ENTITY_INDIRECT").unwrap_or(on);
        self.push_or_run(move |i| i.ent.indirect = on);
    }

    /// LIVE-GFX: installs `pass` as the renderer's world pass (the native terrain made while the game runs) at this point of the command stream,
    /// so a frame of the render thread never sees it begin half way.
    pub fn set_world_pass(&self, pass: Arc<dyn crate::frame::WorldPass>) {
        self.push_or_run(move |i| {
            if let Some(r) = i.renderer.upgrade() {
                r.lock().unwrap_or_else(|e| e.into_inner()).set_world_pass(pass);
            }
        });
    }

    /// Whether the commands are queued for a worker (`emu_thread`).
    pub fn threaded(&self) -> bool {
        self.thread().is_some()
    }

    /// The queue and its worker, while there are any.
    #[inline]
    fn thread(&self) -> Option<&thread::Threaded> {
        // SAFETY: the pointer is null or a live box ([`Emu::set_thread`] and `Drop` are the only places that free it, and they run on the GL thread
        // while no other thread calls the emulator, see the field)
        unsafe { self.thread.load(std::sync::atomic::Ordering::Acquire).as_ref() }
    }

    /// The frame pipe of the render thread, while there is one.
    fn pipe(&self) -> Option<Arc<Pipe>> {
        self.pipe.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// LIVE-GFX: `emu_thread` switched while the game runs. Called by the GL thread between two frames (no frame begun and not ended). Turning it on
    /// starts the worker (and the render thread of the frames, unless `MC_EMU_PIPELINE=0`); turning it off first lets the worker run everything
    /// queued and present the frames ended so far, then ends it. The state of the emulator is the same either way (the worker runs the very same
    /// command stream), so the picture does not change. `MC_EMU_THREAD` still wins. Returns whether the mode changed.
    pub fn set_thread(&self, on: bool) -> bool {
        use std::sync::atomic::Ordering;
        let on = env_flag("MC_EMU_THREAD").unwrap_or(on);
        if on == self.threaded() {
            return false;
        }
        if on {
            let pipeline = env_flag("MC_EMU_PIPELINE").unwrap_or(true);
            *self.pipe.lock().unwrap_or_else(|e| e.into_inner()) = pipeline.then(Arc::default);
            self.thread.store(new_thread(true, &self.inner), Ordering::Release);
            eprintln!("[render-vk] emu_thread: the emulator's work runs on a worker thread{}", if pipeline { ", which also submits and presents the frames" } else { "" });
        } else {
            let t = self.thread.swap(std::ptr::null_mut(), Ordering::AcqRel);
            if !t.is_null() {
                // SAFETY: the box `new_thread` made; the pointer is out of the field, so nobody else reaches it. Dropping it runs what is queued
                // (the frames ended so far are presented) and ends the worker.
                drop(unsafe { Box::from_raw(t) });
            }
            *self.pipe.lock().unwrap_or_else(|e| e.into_inner()) = None;
            eprintln!("[render-vk] emu_thread off: the emulator's work runs on the game's thread");
        }
        true
    }

    /// This emulator's number (SOD-18).
    #[inline(always)]
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    /// Whether the worker is a render thread (EMU-RT): the client queues the frame's begin and end ([`Emu::queue_begin_frame`],
    /// [`Emu::queue_end_frame`]) instead of calling the renderer's.
    pub fn pipelined(&self) -> bool {
        self.pipe().is_some()
    }

    /// C10 (`hud_cache`): starts recording the commands this thread queues, until [`Emu::stream_end`]. False (nothing recorded) when the worker is
    /// not running, this is not the queue's thread, or a recording is open already. The calls the dry sink or the model walk still hold are
    /// queued first, so the recording starts at a clean point.
    pub fn stream_begin(&self) -> bool {
        self.dry_flush();
        self.thread().is_some_and(|t| t.cap_begin())
    }

    /// C10: ends the recording [`Emu::stream_begin`] opened. None when it cannot be replayed: a sync point, a texture or display list made, freed
    /// or uploaded, a closure that owns memory, or a native pass was in it.
    pub fn stream_end(&self) -> Option<thread::StreamRec> {
        self.dry_flush();
        self.thread()?.cap_end()
    }

    /// C10: spoils the recording in progress (a command that cannot be queued twice). A no-op when there is none.
    pub fn stream_taint(&self) {
        if let Some(t) = self.thread() {
            t.cap_taint();
        }
    }

    /// C10: queues a recorded stretch of the stream again, byte for byte (the worker runs the same commands in the same order). False (nothing
    /// queued) when the worker is not running.
    pub fn stream_replay(&self, r: &thread::StreamRec) -> bool {
        self.dry_flush();
        self.thread().is_some_and(|t| t.replay(r))
    }

    /// GP-3 C8: this thread, which is not the emulator's GL thread, records the commands it makes into `rec` (instead of queueing them or
    /// running them under the lock) until [`Emu::side_end`]; the GL thread queues them later with [`Emu::side_replay`]. A command that needs the
    /// emulator's state ends the recording by an unwind (`std::panic::catch_unwind`, payload [`thread::SideAbort`]; [`thread::SideRec::aborted`]
    /// says where). False (nothing recorded) when the emulator is not threaded, no thread has queued yet, or this is the GL thread.
    pub fn side_begin(&self, rec: &mut thread::SideRec) -> bool {
        let Some(t) = self.thread() else { return false };
        if !t.owner_known() || t.is_owner() {
            return false;
        }
        rec.clear();
        thread::side_set(Some(rec));
        true
    }

    /// GP-3 C8: ends this thread's recording (the ops its model walk still holds go into it first). Also after an abort.
    pub fn side_end(&self) {
        if thread::side_active() {
            if thread::side_aborted() {
                // (it stopped inside a region maybe: what its model walk holds is not a whole region)
                crate::entities::walk::reset_thread();
            } else {
                self.dry_flush();
            }
        }
        thread::side_set(None);
    }

    /// GP-3 C8: a place of the recording where the GL thread must act before the entries that follow: the ops this thread's model walk holds go
    /// into the recording, then the place is noted as `(entries so far, what)`.
    pub fn side_mark(&self, what: u32) {
        self.dry_flush();
        thread::side_mark(what);
    }

    /// GP-3 C8: the GL thread queues the entries `from..to` of a recording, as if it had made the calls (what its own model walk holds comes
    /// first, as before any command). False (nothing queued) when this is not the queue's thread.
    pub fn side_replay(&self, rec: &thread::SideRec, from: usize, to: usize) -> bool {
        self.dry_flush();
        self.stream_taint();
        self.thread().is_some_and(|t| t.replay_side(rec, from, to))
    }

    /// C10: what a recording is valid for: this emulator, and the textures and display lists it has made or freed so far.
    pub fn stream_generation(&self) -> (u64, u64) {
        (self.id, self.res_gen.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// C10: a texture or a display list was made or freed (the GL thread's side of it).
    pub(crate) fn note_resource(&self) {
        self.res_gen.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.stream_taint();
    }

    /// Queues `f` for the worker (on the queue's thread), else runs it now under the lock after what was queued.
    fn push_or_run(&self, f: impl FnOnce(&mut Inner) + Send + 'static) {
        self.stream_taint();
        self.dry_flush();
        if let Some(t) = self.thread().filter(|t| t.is_owner()) {
            t.push(f);
        } else {
            f(&mut self.lock());
        }
    }

    /// The renderer's `begin_frame` at this point of the command stream, run by the render thread (EMU-RT): it waits for the slot's fence,
    /// acquires the image, begins the command buffers and gives the frame to the emulator, while the GL thread goes on. A no-op without the
    /// render thread.
    pub fn queue_begin_frame(&self) {
        let Some(pipe) = self.pipe() else { return };
        rt_stats::reset_posted(rt_stats::RtTag::Other);
        self.push_or_run(move |i| {
            // (P-0: the renderer's own commands are the `frame` share of the render thread's time; the game's tags take over after them)
            i.rt.mark(rt_stats::RtTag::Frame);
            let Some(r) = i.renderer.upgrade() else { return };
            let (begun, idle) = {
                let mut r = r.lock().unwrap_or_else(|e| e.into_inner());
                let begun = r.begin_frame_detached();
                (begun, r.take_idle_release())
            };
            match begun {
                Ok((drawn, ctx)) => {
                    pipe.skipped.store(!drawn, std::sync::atomic::Ordering::Relaxed);
                    if let Some(ctx) = ctx {
                        i.begin_frame(ctx);
                    }
                    if let Some((serial, f)) = idle {
                        i.idle_collect(serial, f);
                    }
                }
                Err(e) => pipe.fail(e),
            }
            i.rt.mark(rt_stats::RtTag::Other);
        });
    }

    /// The renderer's `end_frame` at this point of the command stream, run by the render thread (EMU-RT): the emulator ends its frame, the
    /// renderer submits and presents it. The block is handed over at once, then the GL thread waits until the frame *before* this one has been
    /// presented: the worker is at most one frame behind (the input of a frame is not read more than one frame ahead of its picture). A no-op
    /// without the render thread.
    pub fn queue_end_frame(&self) {
        let (Some(t), Some(pipe)) = (self.thread(), self.pipe()) else { return };
        use std::sync::atomic::Ordering;
        let n = pipe.ends_queued.fetch_add(1, Ordering::Relaxed) + 1;
        let p = Arc::clone(&pipe);
        rt_stats::reset_posted(rt_stats::RtTag::Other);
        self.push_or_run(move |i| {
            i.rt.mark(rt_stats::RtTag::Frame);
            if let Some(r) = i.renderer.upgrade() {
                let mut r = r.lock().unwrap_or_else(|e| e.into_inner());
                // (as `Renderer::end_frame`: the client's frame ends only when a frame is in progress)
                if r.in_frame() {
                    i.end_frame();
                    if let Err(e) = r.end_frame_detached() {
                        p.fail(e);
                    }
                }
            }
            i.rt.mark(rt_stats::RtTag::Other);
            p.ends_done.store(n, Ordering::Release);
        });
        t.flush();
        t.wait_for(|| pipe.ends_done.load(Ordering::Acquire) + 1 >= n);
    }

    /// `glGetFloatv(GL_CURRENT_NORMAL)` whose values only go back to `glNormal3f` later ([`Emu::pop_current_normal`]): the worker keeps them,
    /// so the pair is two queued commands instead of a sync point (EMU-RT; the GUI's 3D items save the normal round their draw). The same
    /// values as the read: the normal is kept as `f32`, which the read gives back exactly.
    pub fn push_current_normal(&self) {
        self.post_pure(|| 0, |i| {
            let n = i.st.normal;
            i.saved_normals.push(n);
        });
    }

    /// `glNormal3f` of the normal the matching [`Emu::push_current_normal`] saved.
    pub fn pop_current_normal(&self) {
        self.post_pure(|| 0, |i| {
            let n = i.saved_normals.pop().expect("a current normal saved before it is restored");
            i.c_normal3f(n[0], n[1], n[2]);
        });
    }

    /// `glPixelStorei` on the GL thread: the unpack state a queued upload measures its pixels with.
    pub(crate) fn note_pixel_store(&self, pname: u32, v: i32) {
        let k = match pname {
            glenum::UNPACK_ALIGNMENT => 0,
            glenum::UNPACK_ROW_LENGTH => 1,
            _ => return,
        };
        self.unpack[k].store(v, std::sync::atomic::Ordering::Relaxed);
    }

    /// The bytes a `glTexSubImage2D` of these arguments reads from `pixels` when it can be queued with a copy of them (threaded, a format the
    /// emulator converts, a non-empty image): the length the emulator's upload computes from the same unpack state.
    pub(crate) fn queued_upload_len(&self, w: i32, h: i32, format: u32, ty: u32, pixels: *const std::ffi::c_void) -> Option<usize> {
        if self.thread().is_none() || pixels.is_null() || w <= 0 || h <= 0 {
            return None;
        }
        let bpp = texture::Source::of(format, ty)?.bytes_per_pixel();
        let (align, row) = (self.unpack[0].load(std::sync::atomic::Ordering::Relaxed), self.unpack[1].load(std::sync::atomic::Ordering::Relaxed));
        let stride = texture::source_row_stride(w as usize, bpp, row, align);
        Some(texture::source_len(w as usize, h as usize, bpp, stride))
    }

    /// The first Vulkan error of a frame the render thread began or ended (EMU-RT), once.
    pub fn take_frame_error(&self) -> Option<VkError> {
        self.pipe()?.error.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    /// The last frame the render thread began could not be drawn (a minimised window).
    pub fn frame_skipped(&self) -> bool {
        self.pipe().is_some_and(|p| p.skipped.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// Waits until the worker has run everything queued (the frames ended so far are presented): before the renderer goes away.
    #[track_caller]
    pub fn finish(&self) {
        self.dry_flush();
        if let Some(t) = self.thread() {
            t.drain(std::panic::Location::caller());
        }
    }

    /// The worker's figures since the last call (`None` when not threaded): the frame log's `#emu_*` columns.
    pub fn take_thread_stats(&self) -> Option<thread::ThreadStats> {
        self.thread().map(thread::Threaded::take_stats)
    }

    /// The state under the lock, after every queued command has run (a sync point when threaded).
    #[track_caller]
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        // (GP-3 C8: a thread that only records its commands cannot ask for the emulator's state)
        if thread::side_active() {
            thread::side_abort(std::panic::Location::caller());
        }
        self.dry_flush();
        if let Some(t) = self.thread() {
            t.drain(std::panic::Location::caller());
        }
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Runs `f` on the state and gives its result (a sync point when threaded). `tag` gives the subsystem tag of the call (only asked for when
    /// the profile is on).
    #[track_caller]
    pub fn run<R>(&self, tag: impl FnOnce() -> usize, f: impl FnOnce(&mut Inner) -> R) -> R {
        let mut g = self.lock();
        if self.profiling {
            profile::note_site(std::panic::Location::caller());
        }
        // (a command that may change what a draw looks like ends the native entity batch's claim on "the same state")
        g.epoch += 1;
        Self::run_locked(&mut g, tag, f)
    }

    /// [`Emu::run`] for a command that changes nothing a native entity batch depends on: the current colour, normal and texture coordinates,
    /// a vertex, the modelview matrix (its stack and its transforms), the queries. The batch goes on across it.
    #[track_caller]
    pub fn run_pure<R>(&self, tag: impl FnOnce() -> usize, f: impl FnOnce(&mut Inner) -> R) -> R {
        let mut g = self.lock();
        if self.profiling {
            profile::note_site(std::panic::Location::caller());
        }
        Self::run_locked(&mut g, tag, f)
    }

    /// [`Emu::run`] of a command with no result: queued for the worker when threaded, run now otherwise.
    #[inline]
    #[track_caller]
    pub fn post(&self, tag: impl FnOnce() -> usize, f: impl FnOnce(&mut Inner) + Send + 'static) {
        self.post_pure(tag, move |i| {
            i.epoch += 1;
            f(i)
        });
    }

    /// [`Emu::run_pure`] of a command with no result: queued for the worker when threaded, run now otherwise.
    #[inline]
    #[track_caller]
    pub fn post_pure(&self, tag: impl FnOnce() -> usize, f: impl FnOnce(&mut Inner) + Send + 'static) {
        // (SOD-17: the calls the dry sink collected come first)
        self.dry_flush();
        if self.profiling {
            profile::note_site(std::panic::Location::caller());
        }
        if let Some(t) = self.thread() {
            // (on a thread that is not the queue's the command runs there, after what was handed over)
            if t.is_owner() {
                // (the tag is only carried while the profile is on; `run_locked` without the profile is the call itself)
                if self.profiling {
                    let tag = tag();
                    t.push(move |i| Self::run_locked(i, || tag, f));
                } else {
                    t.push(f);
                }
                return;
            }
            // (GP-3 C8: a worker thread of the entity pool records it, for the frame's thread to queue in its place)
            if thread::side_active() {
                if self.profiling {
                    let tag = tag();
                    thread::side_push(move |i: &mut Inner| Self::run_locked(i, || tag, f));
                } else {
                    thread::side_push(f);
                }
                return;
            }
        }
        let mut g = self.lock();
        Self::run_locked(&mut g, tag, f)
    }

    /// [`Emu::post_pure`] of a command that reads `payload` (copied into the queue when threaded; the epoch is the command's business).
    #[inline]
    #[track_caller]
    pub fn post_with(&self, tag: impl FnOnce() -> usize, payload: &[u8], f: impl FnOnce(&mut Inner, &[u8]) + Send + 'static) {
        self.dry_flush();
        if self.profiling {
            profile::note_site(std::panic::Location::caller());
        }
        self.post_with_unchecked(tag, payload, f);
    }

    /// [`Emu::post_with`] without the check for a pending dry run (the run's own command).
    #[inline]
    pub(crate) fn post_with_unchecked(&self, tag: impl FnOnce() -> usize, payload: &[u8], f: impl FnOnce(&mut Inner, &[u8]) + Send + 'static) {
        if let Some(t) = self.thread() {
            if t.is_owner() {
                if self.profiling {
                    let tag = tag();
                    t.push_with(payload, move |i, p| Self::run_locked(i, || tag, |i| f(i, p)));
                } else {
                    t.push_with(payload, f);
                }
                return;
            }
            if thread::side_active() {
                if self.profiling {
                    let tag = tag();
                    thread::side_push_with(payload, move |i: &mut Inner, p: &[u8]| Self::run_locked(i, || tag, |i| f(i, p)));
                } else {
                    thread::side_push_with(payload, f);
                }
                return;
            }
        }
        let mut g = self.lock();
        Self::run_locked(&mut g, tag, |i| f(i, payload))
    }

    fn run_locked<R>(g: &mut Inner, tag: impl FnOnce() -> usize, f: impl FnOnce(&mut Inner) -> R) -> R {
        if g.prof.enabled {
            let tag = tag();
            g.tag = tag;
            g.prof.take_carve();
            let t0 = std::time::Instant::now();
            let r = f(g);
            let ns = (t0.elapsed().as_nanos() as u64).saturating_sub(g.prof.take_carve());
            g.prof.call(tag, ns);
            r
        } else {
            f(g)
        }
    }

    /// Runs a native pass (VK7b) at this point of the GL stream: the rendering scope is open (begun with `LOAD` ops if an upload ended it) and
    /// `f` records into the frame's command buffers; afterwards the emulator forgets what it had bound, so its next draw sets every piece of
    /// state again. `f` must not make GL calls. None when no frame is in progress (a minimised window, the emulator is shut down).
    #[track_caller]
    pub fn native_pass<R>(&self, f: impl FnOnce(&NativeFrame<'_>) -> R) -> Option<R> {
        self.lock().native_pass(f)
    }

    /// Runs `f` at this point of the GL command stream without a sync point (EMU-RT2): queued for the worker when threaded (it runs after
    /// every GL command made before it and before every one made after it, as the GL thread would have run it here), else now under the
    /// lock. A native pass is recorded through here (`f` calls [`Inner::native_pass`]), and so is every change of what such a pass reads
    /// (the native terrain's sections, atlas and passes; the particle pass' textures): the worker sees them in the very order the GL thread
    /// made them, so the frames are the same, only later. `f` must not make GL calls.
    pub fn in_stream(&self, f: impl FnOnce(&mut Inner) + Send + 'static) {
        self.push_or_run(f);
    }

    /// HDR (`crate::hdr`): the draws from this point of the GL stream are a light source (`on`: the sun, lightning, the end portal) and go above paper
    /// white, or not (`GlState::hdr_emissive`). The client calls it only while the frame is the RGBA16F HDR frame.
    pub fn hdr_emissive(&self, on: bool) {
        self.in_stream(move |inner| {
            if inner.st.hdr_emissive != on {
                // (what is batched so far was drawn before the switch)
                inner.flush_batches();
                inner.st.hdr_emissive = on;
            }
        });
    }

    /// [`Emu::in_stream`] of a command that reads `payload` (copied into the queue when threaded).
    pub fn in_stream_with(&self, payload: &[u8], f: impl FnOnce(&mut Inner, &[u8]) + Send + 'static) {
        self.stream_taint();
        self.dry_flush();
        if let Some(t) = self.thread().filter(|t| t.is_owner()) {
            t.push_with(payload, f);
        } else {
            f(&mut self.lock(), payload);
        }
    }

    /// P-0: queues the mark that tells the render thread's clock the game thread draws `tag` from here on (`rt_stats`). Nothing is queued when the
    /// accounting is off, the emulator is not threaded, this is not the queue's thread, or a stream is being captured (a replayed stream must be the
    /// stream that was recorded).
    pub fn rt_mark(&self, tag: rt_stats::RtTag) {
        if !rt_stats::enabled() {
            return;
        }
        let Some(t) = self.thread().filter(|t| t.is_owner() && !t.capturing()) else { return };
        // (the calls a dry run or the model walk still holds were made before the tag changed)
        self.dry_flush();
        t.push(move |i: &mut Inner| i.rt.mark(tag));
        rt_stats::reset_posted(tag);
    }

    /// `glGetFloatv(GL_PROJECTION_MATRIX)` and `glGetFloatv(GL_MODELVIEW_MATRIX)` kept on the emulator's side ([`Inner::camera`]) for the
    /// native passes queued after it, instead of two sync points (EMU-RT2): the values are the reads' (the matrices are `f32`, which the reads
    /// give back exactly).
    pub fn snapshot_camera(&self) {
        self.post_pure(|| 0, |i| {
            let get = |i: &Inner, pname| {
                let v = i.c_get(pname).expect("the emulator holds the matrices");
                std::array::from_fn::<f32, 16, _>(|k| v[k] as f32)
            };
            i.camera = (get(i, glenum::PROJECTION_MATRIX), get(i, glenum::MODELVIEW_MATRIX));
        });
    }

    /// Whether the modern tier is in use: the native entity batches take their textures from the bindless tables (N1c).
    pub fn bindless_active(&self) -> bool {
        self.lock().gpu.as_ref().is_some_and(|g| g.bindless.is_some())
    }

    /// Whether the profile is on (the API layer reads the tag only then).
    pub fn profiling(&self) -> bool {
        self.lock().prof.enabled
    }
}

impl FrameClient for Emu {
    fn begin_frame(&self, ctx: &FrameCtx) {
        self.lock().begin_frame(*ctx);
    }

    fn end_frame(&self) {
        // (threaded: the worker has run the whole frame before the renderer submits it)
        self.lock().end_frame();
    }

    fn idle(&self, serial: u64, frames_in_flight: usize) {
        self.lock().idle_collect(serial, frames_in_flight);
    }

    fn shutdown(&self) {
        self.lock().shutdown_now();
        if let Some(t) = self.thread() {
            t.report();
        }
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
