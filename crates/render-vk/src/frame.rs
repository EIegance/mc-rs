//! The frame loop of the Vulkan renderer (VK5): a window surface and swapchain (or one offscreen target for screenshot runs), frames in
//! flight, present modes, resize / minimise, readback and GPU timestamps. The frame is cleared to the colour the GL stub last saw in
//! `glClearColor` (the fog colour); the GL emulator of VK6 draws between `begin_frame` and `end_frame`.
//!
//! A frame: `begin_frame` waits for the slot's previous use, acquires a swapchain image (`Ok(false)`: nothing to draw, minimised or the
//! surface is not ready: skip the frame), then `end_frame` records the clear, the layout transitions and the optional timestamps, submits
//! and presents. `read_frame` (a screenshot) submits what the frame has so far, waits and copies it out.
//!
//! With a [`FrameClient`] (VK6: the GL emulator) the renderer only brackets the frame: it begins the frame's two command buffers (`upload_cmd`,
//! executed first, for texture uploads; `cmd`, the draws) and moves the targets to their attachment layouts, then hands them to the client,
//! which begins and ends the rendering scope itself (it must end it before `end_frame` / `read_frame` and may begin another with `LOAD`
//! ops). Without a client the frame is one clear pass (the VK5 behaviour; tests and examples).

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use ash::vk;
use gpu_allocator::vulkan::Allocation;
use gpu_allocator::MemoryLocation;
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};

use crate::device::{Device, Target};
use crate::error::{VkCtx, VkError};
use crate::headless::Frame;
use crate::instance::Instance;
use crate::present::{self, PresentWant};

/// The depth format of every pass (reverse-Z, cleared to 0: `docs/CLIENT_PERF_VULKAN.md` D3).
pub const DEPTH_FORMAT: vk::Format = vk::Format::D32_SFLOAT;
/// The colour format of the offscreen target (the swapchain prefers it too).
pub const OFFSCREEN_FORMAT: vk::Format = vk::Format::B8G8R8A8_UNORM;
/// How long `begin_frame` waits for a swapchain image before the frame is skipped.
const ACQUIRE_TIMEOUT_NS: u64 = 500_000_000;
/// How long a wait for a frame's fence may take: a frame that has not finished by then is a GPU hang (the driver's own reset
/// normally gives `ERROR_DEVICE_LOST` after 2 s), reported as an error instead of freezing the client.
pub(crate) const FENCE_TIMEOUT_NS: u64 = 10_000_000_000;
/// How long a skipped frame waits for the other slots' fences while it frees what is retired (a busy GPU gives up the attempt).
const IDLE_WAIT_NS: u64 = 200_000_000;
/// A lost window surface (or a failing swapchain rebuild) is tried again after [`SURFACE_RETRY`], the wait doubling up to
/// [`SURFACE_RETRY_MAX`], and never given up while frames are asked for (a display that is switched off, an RDP session that is away or a
/// KVM on another input comes back by itself; a destroyed window ends the event loop, so it cannot get here).
const SURFACE_RETRY: std::time::Duration = std::time::Duration::from_millis(250);
const SURFACE_RETRY_MAX: std::time::Duration = std::time::Duration::from_secs(2);
/// One log line per this long while a loss lasts.
const SURFACE_LOG_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

/// The window system handles the surface is made from, kept to make it again after `ERROR_SURFACE_LOST_KHR`.
#[derive(Clone, Copy)]
struct WindowHandles(RawDisplayHandle, RawWindowHandle);

// SAFETY: the handles are plain ids / pointers of a window that outlives the renderer; they are only passed to `vkCreateSurfaceKHR`.
unsafe impl Send for WindowHandles {}
unsafe impl Sync for WindowHandles {}

/// When a lost surface is made again (pure: the renderer asks it with the time): backoff 250 ms doubling to 2 s, never given up.
#[derive(Default, Debug)]
struct SurfaceLoss {
    since: Option<std::time::Instant>,
    last_try: Option<std::time::Instant>,
    last_log: Option<std::time::Instant>,
    tries: u32,
}

impl SurfaceLoss {
    fn lose(&mut self, now: std::time::Instant) {
        self.since.get_or_insert(now);
        self.last_try = None;
    }

    /// The wait after the last try: [`SURFACE_RETRY`] doubled per earlier failed try, at most [`SURFACE_RETRY_MAX`].
    fn backoff(&self) -> std::time::Duration {
        let doublings = self.tries.saturating_sub(1).min(6);
        (SURFACE_RETRY * (1u32 << doublings)).min(SURFACE_RETRY_MAX)
    }

    fn due(&self, now: std::time::Instant) -> bool {
        self.last_try.is_none_or(|t| now.saturating_duration_since(t) >= self.backoff())
    }

    fn tried(&mut self, now: std::time::Instant) {
        self.last_try = Some(now);
        self.tries = self.tries.saturating_add(1);
    }

    fn recovered(&mut self) {
        *self = SurfaceLoss::default();
    }

    /// Whether this loss may print its line now (the first one, then one per [`SURFACE_LOG_EVERY`]).
    fn should_log(&mut self, now: std::time::Instant) -> bool {
        if self.last_log.is_none_or(|t| now.saturating_duration_since(t) >= SURFACE_LOG_EVERY) {
            self.last_log = Some(now);
            return true;
        }
        false
    }
}

/// What happens to the old swapchain when `vkCreateSwapchainKHR` failed with it as `oldSwapchain`: the spec retires it even on failure
/// and forbids passing a retired one again (VUID-VkSwapchainCreateInfoKHR-oldSwapchain-01933), so it is destroyed with its images and the
/// retry starts from a null handle.
#[derive(Debug, PartialEq, Eq)]
enum OldAction {
    Keep,
    DestroyAndReset,
}

fn old_after_create_failure(old_non_null: bool) -> OldAction {
    if old_non_null {
        OldAction::DestroyAndReset
    } else {
        OldAction::Keep
    }
}

/// A driver that reports SUBOPTIMAL at every acquire would rebuild the swapchain (device idle) every frame. After
/// [`SUBOPTIMAL_REBUILDS`] suboptimal-driven rebuilds with the same surface caps (extent, transform) it is ignored until a resize, an
/// out-of-date result or a present-mode change.
const SUBOPTIMAL_REBUILDS: u8 = 3;

#[derive(Default, Debug)]
struct SuboptimalGate {
    same_caps_rebuilds: u8,
    caps: Option<(u32, u32, u32)>,
    pending: bool,
}

impl SuboptimalGate {
    /// A suboptimal acquire / present: whether it should make the swapchain dirty.
    fn suboptimal(&mut self) -> bool {
        if self.same_caps_rebuilds >= SUBOPTIMAL_REBUILDS {
            return false;
        }
        self.pending = true;
        true
    }

    /// A swapchain was made against these surface caps.
    fn rebuilt(&mut self, caps: (u32, u32, u32)) {
        if self.caps != Some(caps) {
            self.same_caps_rebuilds = 0;
        } else if self.pending {
            self.same_caps_rebuilds = self.same_caps_rebuilds.saturating_add(1);
        }
        self.pending = false;
        self.caps = Some(caps);
    }

    /// A real change (resize, out of date, present mode): suboptimal counts again.
    fn reset(&mut self) {
        self.same_caps_rebuilds = 0;
        self.pending = false;
    }
}

/// What a swapchain rebuild's result means for the frame: `Ok(true)` it worked; `Ok(false)` it failed for a reason that may pass (skip the
/// frame, retry after the backoff in `loss`, never given up); `Err` the surface was lost (the caller drops it) or the device is gone.
fn rebuild_outcome(loss: &mut SurfaceLoss, result: Result<(), VkError>, now: std::time::Instant) -> Result<bool, VkError> {
    match result {
        Ok(()) => {
            loss.recovered();
            Ok(true)
        }
        Err(e) if e.is_surface_lost() || e.is_fatal_for_device() => Err(e),
        Err(e) => {
            loss.lose(now);
            loss.tried(now);
            if loss.should_log(now) {
                eprintln!("[render-vk] the swapchain could not be rebuilt ({e}): skipping the frames, trying again");
            }
            Ok(false)
        }
    }
}

/// The clear colour, shared between the GL stub (`glClearColor`) and the renderer. Lock-free: the stub is called from the game thread
/// only, but the type must be `Sync`.
pub struct ClearColor {
    bits: [AtomicU32; 4],
}

impl ClearColor {
    pub fn new(c: [f32; 4]) -> ClearColor {
        ClearColor { bits: c.map(|v| AtomicU32::new(v.to_bits())) }
    }

    pub fn set(&self, c: [f32; 4]) {
        for (b, v) in self.bits.iter().zip(c) {
            b.store(v.to_bits(), Ordering::Relaxed);
        }
    }

    pub fn get(&self) -> [f32; 4] {
        [0, 1, 2, 3].map(|i| f32::from_bits(self.bits[i].load(Ordering::Relaxed)))
    }
}

/// What a [`WorldPass`] draws into.
#[derive(Debug, Clone, Copy)]
pub struct PassTarget {
    pub extent: vk::Extent2D,
    pub color_format: vk::Format,
    /// The frame slot (0..frames in flight): per-frame resources are kept per slot.
    pub slot: usize,
    /// The sample count of the attachments this pass draws into (F2; `TYPE_1` outside a multisampled world). The pass' pipelines are made for it.
    pub samples: vk::SampleCountFlags,
    /// The pass draws the world into multisampled targets: its cut-out fragments test the alpha per sample (F2).
    pub a2c: bool,
}

impl PassTarget {
    /// A single-sample target (the frame loop without anti-aliasing).
    pub fn plain(extent: vk::Extent2D, color_format: vk::Format, slot: usize) -> PassTarget {
        PassTarget { extent, color_format, slot, samples: vk::SampleCountFlags::TYPE_1, a2c: false }
    }
}

/// Native drawing in the frame's rendering scope (VK9: the terrain), before the GL emulator exists. The renderer calls it from the thread
/// that drives it: `begin_frame` once the slot's earlier frame is known to be done, `record_transfers` outside any rendering scope (uploads),
/// `record_draws` inside the scope (colour cleared, reverse-Z depth cleared to 0, nothing else drawn yet), `end_frame` after the submission.
/// A frame that is read back mid-frame (`read_frame`) records both again; the pass keeps what it was asked to draw until `end_frame`.
///
/// VK6's emulator brackets the frame itself (`FrameClient`) and draws a native pass at the position of its call in the GL stream; it
/// takes this trait's two `record_*` calls as the hook.
pub trait WorldPass: Send + Sync {
    /// A frame starts. `submitted` frames have been submitted so far, and all but the last `frames_in_flight - 1` of them are complete.
    fn begin_frame(&self, submitted: u64, frames_in_flight: usize);
    fn record_transfers(&self, cmd: vk::CommandBuffer, slot: usize);
    fn record_draws(&self, cmd: vk::CommandBuffer, target: &PassTarget);
    /// The frame was submitted (and presented).
    fn end_frame(&self);
    /// A frame was skipped (minimised window, no image) and every submitted frame is complete (`submitted` of them): the pass frees what
    /// it holds back for the frames in flight, as there is no next frame that would.
    fn idle(&self, _submitted: u64) {}
}

#[derive(Debug, Clone)]
pub struct RendererOptions {
    /// Enable `VK_LAYER_KHRONOS_validation` and count its messages (`Renderer::validation_errors`).
    pub validation: bool,
    /// Write GPU timestamps round each frame (`MC_GPU_TIMER`; `take_gpu_us`).
    pub gpu_timer: bool,
    /// The present mode request (windowed only).
    pub want: PresentWant,
    /// HDR (`crate::hdr`, the `hdr` option; windowed only): when the window surface lists an HDR colour space at start-up, the frame is drawn into an
    /// RGBA16F image per slot and encoded into an HDR swapchain. False: the frames are those of before (the swapchain image is the frame).
    pub hdr: bool,
}

/// What a [`FrameClient`] records into: the frame's command buffers and targets. Valid from `begin_frame` until the client's `end_frame`.
#[derive(Clone, Copy, Debug)]
pub struct FrameCtx {
    /// The draws (and any transfer the client breaks the pass for). Rendering is not begun: the client begins it.
    pub cmd: vk::CommandBuffer,
    /// Executed before `cmd` in the same submission: texture uploads, outside any rendering scope.
    pub upload_cmd: vk::CommandBuffer,
    /// The frame slot (0..frames in flight): the client keeps one set of per-frame buffers per slot.
    pub slot: usize,
    pub frames_in_flight: usize,
    /// Counts the frames begun for the client (the first is 1).
    pub serial: u64,
    pub extent: vk::Extent2D,
    pub color_format: vk::Format,
    pub color_view: vk::ImageView,
    pub depth_view: vk::ImageView,
    /// The slot's colour / depth images (`COLOR_ATTACHMENT_OPTIMAL` / `DEPTH_ATTACHMENT_OPTIMAL` while the client records).
    pub color_image: vk::Image,
    pub depth_image: vk::Image,
}

/// Records into the frame of a [`Renderer`] (the GL emulator). All three calls come from the thread that drives the renderer.
pub trait FrameClient: Send + Sync {
    /// The frame starts: `ctx`'s command buffers are recording and the targets are in their attachment layouts (contents undefined).
    fn begin_frame(&self, ctx: &FrameCtx);
    /// The frame ends: the client must have ended its rendering scope when this returns.
    fn end_frame(&self);
    /// A frame was skipped and every frame begun so far (`serial` of them) is complete: free what is retired for the frames in flight.
    fn idle(&self, _serial: u64, _frames_in_flight: usize) {}
    /// The renderer is being destroyed (the device is idle): release every Vulkan object and the device reference.
    fn shutdown(&self);
}

/// What the renderer is running on, for the log line and the tests.
#[derive(Debug, Clone, PartialEq)]
pub struct RendererInfo {
    pub device_name: String,
    pub windowed: bool,
    pub extent: (u32, u32),
    pub format: vk::Format,
    pub present_mode: Option<vk::PresentModeKHR>,
    pub image_count: usize,
    pub frames_in_flight: usize,
}

/// Counters of the loop (tests and the exit log line).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    /// Frames that were submitted.
    pub frames: u64,
    /// Frames `begin_frame` skipped (minimised, surface not ready).
    pub skipped: u64,
    /// Swapchains created (the first one included).
    pub swapchains: u32,
}

struct Slot {
    pool: vk::CommandPool,
    cmd: vk::CommandBuffer,
    /// Texture uploads of a client's frame, submitted before `cmd`.
    upload_cmd: vk::CommandBuffer,
    fence: vk::Fence,
    acquire: vk::Semaphore,
    depth: Target,
    /// HDR: the slot's RGBA16F frame (null unless `Renderer::hdr_frame`).
    hdr_color: Target,
    /// Timestamps were written by the last submission of this slot and not read yet.
    query_pending: bool,
}

struct Swapchain {
    handle: vk::SwapchainKHR,
    images: Vec<vk::Image>,
    views: Vec<vk::ImageView>,
    /// One per image: signalled by the frame's submission, waited by the present.
    finished: Vec<vk::Semaphore>,
    mode: vk::PresentModeKHR,
    transfer_src: bool,
    /// The images' format and what they take (`Output::Sdr` for every swapchain of a renderer without HDR).
    format: vk::Format,
    output: crate::hdr::Output,
}

struct Readback {
    buffer: vk::Buffer,
    alloc: Option<Allocation>,
    size: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Idle,
    /// An image is acquired (`waited`: a submission has consumed the acquire semaphore already).
    Acquired { image: usize, waited: bool },
}

pub struct Renderer {
    device: Arc<Device>,
    surface_fn: Option<ash::khr::surface::Instance>,
    surface: vk::SurfaceKHR,
    swapchain: Option<Swapchain>,
    /// The offscreen colour target (no window).
    offscreen: Target,
    slots: Vec<Slot>,
    cur: usize,
    state: State,
    want: PresentWant,
    window_size: (u32, u32),
    /// The swapchain (or the offscreen target) must be made again before the next frame.
    dirty: bool,
    extent: vk::Extent2D,
    format: vk::Format,
    clear: Arc<ClearColor>,
    readback: Readback,
    readback_fence: vk::Fence,
    query_pool: vk::QueryPool,
    /// GPU microseconds of the frames that finished (shared: the client reads it without the renderer's lock, see [`Renderer::gpu_us_counter`]).
    gpu_acc_us: Arc<std::sync::atomic::AtomicU64>,
    coherent_atom: u64,
    stats: Stats,
    client: Option<Arc<dyn FrameClient>>,
    /// Frames begun for the client.
    serial: u64,
    world_pass: Option<Arc<dyn WorldPass>>,
    /// Clears to this colour whatever the GL stub's `glClearColor` says (`MC_VK_CLEAR`: tests that tell the drawn pixels from the clear).
    clear_override: Option<[f32; 4]>,
    /// The window handles (windowed): the surface is made again from them.
    handles: Option<WindowHandles>,
    surface_loss: SurfaceLoss,
    /// Failed swapchain rebuilds that are not a lost surface or device: retried with [`SURFACE_RETRY`] backoff, never given up.
    rebuild_fail: SurfaceLoss,
    suboptimal_gate: SuboptimalGate,
    /// The device was lost (or a fence wait timed out): nothing is submitted any more, every `begin_frame` says so.
    lost: bool,
    /// `(serial, frames in flight)` of a skipped frame's idle release the detached caller must hand to the client ([`Renderer::take_idle_release`]).
    idle_pending: Option<(u64, usize)>,
    /// `MC_VK_FAKE_SURFACE_LOST=N`: the present of frame N reports a lost surface (a test of the recovery on a real window).
    fake_surface_lost_at: Option<u64>,
    /// HIRES-SHOT: the size of the one-off offscreen frame in progress ([`Renderer::begin_hires`]): the frame draws into `offscreen` instead of the
    /// swapchain and is not presented.
    hires: Option<(u32, u32)>,
    /// HDR was asked for ([`RendererOptions::hdr`], windowed only).
    hdr_want: bool,
    /// HDR: the frame is the slot's RGBA16F image and [`crate::hdr::HdrPass`] writes the swapchain image (decided by the first swapchain, kept for
    /// the renderer's life: the client's pipelines are made for the frame's format).
    hdr_frame: bool,
    hdr_params: crate::hdr::HdrParams,
    hdr_pass: Option<crate::hdr::HdrPass>,
    /// Bumped whenever the slots' HDR frames are made again (the pass' descriptor sets name their views).
    hdr_generation: u64,
}

impl Renderer {
    /// A renderer for a window: creates the instance with the window system's surface extensions, the surface, the device and the
    /// swapchain. `size` is the window's inner size in pixels. A machine that cannot run the renderer gives `Err` (the caller logs it
    /// and starts GL): no loader, no device, a device below the baseline (`Unsupported` names what lacks), no presentable queue.
    pub fn new_windowed(
        display: RawDisplayHandle,
        window: RawWindowHandle,
        size: (u32, u32),
        options: &RendererOptions,
    ) -> Result<Renderer, VkError> {
        let extensions = ash_window::enumerate_required_extensions(display).ctx("the window system's surface extensions")?;
        let instance = Arc::new(Instance::new_with_extensions(options.validation, extensions)?);
        if let Some(why) = present::fallback_reason(instance.caps()) {
            return Err(VkError::Unsupported(why));
        }
        let surface = unsafe { ash_window::create_surface(instance.entry(), instance.raw(), display, window, None) }
            .ctx("vkCreateSurfaceKHR")?;
        let surface_fn = ash::khr::surface::Instance::new(instance.entry(), instance.raw());
        let device = match Device::new(instance, Some((&surface_fn, surface))) {
            Ok(d) => d,
            Err(e) => {
                unsafe { surface_fn.destroy_surface(surface, None) };
                return Err(e);
            }
        };
        // (on an error from here `Renderer::drop` destroys the surface and what exists)
        let mut me = Renderer::empty(device, Some(surface_fn), surface, size, options);
        me.handles = Some(WindowHandles(display, window));
        me.init(options)?;
        Ok(me)
    }

    /// A renderer without a window: one offscreen colour target of `width x height` (a screenshot run). Same errors as the windowed one.
    pub fn new_offscreen(width: u32, height: u32, options: &RendererOptions) -> Result<Renderer, VkError> {
        let instance = Arc::new(Instance::new(options.validation)?);
        if let Some(why) = present::fallback_reason(instance.caps()) {
            return Err(VkError::Unsupported(why));
        }
        let device = Device::new(instance, None)?;
        let mut me = Renderer::empty(device, None, vk::SurfaceKHR::null(), (width, height), options);
        me.init(options)?;
        Ok(me)
    }

    fn empty(
        device: Arc<Device>,
        surface_fn: Option<ash::khr::surface::Instance>,
        surface: vk::SurfaceKHR,
        size: (u32, u32),
        options: &RendererOptions,
    ) -> Renderer {
        let coherent_atom = device.instance().caps().limits.non_coherent_atom_size.max(1);
        Renderer {
            device,
            surface_fn,
            surface,
            swapchain: None,
            offscreen: Target::null(),
            slots: Vec::new(),
            cur: 0,
            state: State::Idle,
            want: options.want,
            window_size: size,
            dirty: true,
            extent: vk::Extent2D { width: 0, height: 0 },
            format: OFFSCREEN_FORMAT,
            clear: Arc::new(ClearColor::new([0.0, 0.0, 0.0, 1.0])),
            readback: Readback { buffer: vk::Buffer::null(), alloc: None, size: 0 },
            readback_fence: vk::Fence::null(),
            query_pool: vk::QueryPool::null(),
            gpu_acc_us: Arc::default(),
            coherent_atom,
            stats: Stats::default(),
            client: None,
            serial: 0,
            world_pass: None,
            clear_override: None,
            handles: None,
            surface_loss: SurfaceLoss::default(),
            rebuild_fail: SurfaceLoss::default(),
            suboptimal_gate: SuboptimalGate::default(),
            lost: false,
            idle_pending: None,
            fake_surface_lost_at: std::env::var("MC_VK_FAKE_SURFACE_LOST").ok().and_then(|v| v.parse().ok()),
            hires: None,
            hdr_want: options.hdr && surface != vk::SurfaceKHR::null(),
            hdr_frame: false,
            hdr_params: crate::hdr::HdrParams::default(),
            hdr_pass: None,
            hdr_generation: 0,
        }
    }

    fn windowed(&self) -> bool {
        self.surface_fn.is_some()
    }

    /// Frames go to the window's swapchain (a windowed renderer, outside a high-res frame).
    fn presenting(&self) -> bool {
        self.windowed() && self.hires.is_none()
    }

    /// HIRES-SHOT: the largest image the device makes, per side.
    pub fn max_image_dimension(&self) -> u32 {
        self.device.instance().caps().limits.max_image_dimension_2d
    }

    /// HIRES-SHOT: the size of the largest device-local memory heap, bytes (what a high-res frame's targets must fit in).
    pub fn device_local_bytes(&self) -> u64 {
        self.device.instance().caps().memory.heaps.iter().filter(|h| h.device_local).map(|h| h.size_bytes).max().unwrap_or(0)
    }

    /// HIRES-SHOT: whether a high-res frame is set up ([`Renderer::begin_hires`]).
    pub fn hires_active(&self) -> bool {
        self.hires.is_some()
    }

    /// HIRES-SHOT: the next frame is drawn offscreen at `width x height` (colour in the swapchain's format, depth per frame slot at that size) and
    /// not presented; [`Renderer::read_frame`] reads it back, [`Renderer::end_hires`] frees the targets. The caller has no frame in progress and the
    /// client's worker is idle. `Err` leaves the renderer as it was (the size is beyond the device's limit, or the targets did not fit).
    pub fn begin_hires(&mut self, width: u32, height: u32) -> Result<(), VkError> {
        if self.hires.is_some() || self.state != State::Idle {
            return Err(VkError::Missing("an idle renderer without a high-res frame"));
        }
        if self.lost {
            return Err(VkError::Vk("the graphics device was lost earlier", vk::Result::ERROR_DEVICE_LOST));
        }
        let limit = self.max_image_dimension();
        if width == 0 || height == 0 || width > limit || height > limit {
            return Err(VkError::Unsupported(format!("a {width}x{height} image (the device's limit is {limit})")));
        }
        let d = self.device.clone();
        unsafe { d.raw().device_wait_idle() }.ctx("vkDeviceWaitIdle")?;
        let extent = vk::Extent2D { width, height };
        let target = d.create_target(
            extent,
            self.format,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC,
            vk::ImageAspectFlags::COLOR,
            "hires color",
        )?;
        // (a renderer without a window keeps its own offscreen target in the same field: the next frame makes it again, `dirty`)
        let mut old = std::mem::replace(&mut self.offscreen, target);
        d.destroy_target(&mut old);
        self.hires = Some((width, height));
        self.extent = extent;
        self.dirty = true;
        if let Err(e) = self.rebuild_depth() {
            self.end_hires();
            return Err(e);
        }
        Ok(())
    }

    /// HIRES-SHOT: frees the high-res frame's targets and the readback buffer; the next frame is the window's again (the swapchain or the
    /// offscreen target is made again at its size). A no-op without a high-res frame.
    pub fn end_hires(&mut self) {
        if self.hires.take().is_none() {
            return;
        }
        let d = self.device.clone();
        unsafe {
            let _ = d.raw().device_wait_idle();
        }
        // (a frame that was begun is dropped)
        self.state = State::Idle;
        d.destroy_target(&mut self.offscreen);
        self.destroy_readback();
        for slot in &mut self.slots {
            d.destroy_target(&mut slot.depth);
        }
        self.dirty = true;
    }

    fn init(&mut self, options: &RendererOptions) -> Result<(), VkError> {
        let d = self.device.clone();
        let n = present::frames_in_flight(self.windowed());
        for _ in 0..n {
            let pool = unsafe {
                d.raw().create_command_pool(
                    &vk::CommandPoolCreateInfo::default()
                        .queue_family_index(d.family())
                        .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                    None,
                )
            }
            .ctx("vkCreateCommandPool")?;
            // (pushed at once so that `Drop` destroys the pool if a later call fails)
            self.slots.push(Slot {
                pool,
                cmd: vk::CommandBuffer::null(),
                upload_cmd: vk::CommandBuffer::null(),
                fence: vk::Fence::null(),
                acquire: vk::Semaphore::null(),
                depth: Target::null(),
                hdr_color: Target::null(),
                query_pending: false,
            });
            let slot = self.slots.last_mut().expect("just pushed");
            let bufs = unsafe {
                d.raw().allocate_command_buffers(
                    &vk::CommandBufferAllocateInfo::default()
                        .command_pool(pool)
                        .level(vk::CommandBufferLevel::PRIMARY)
                        .command_buffer_count(2),
                )
            }
            .ctx("vkAllocateCommandBuffers")?;
            slot.cmd = bufs[0];
            slot.upload_cmd = bufs[1];
            slot.fence = unsafe {
                d.raw().create_fence(&vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED), None)
            }
            .ctx("vkCreateFence")?;
            slot.acquire = unsafe { d.raw().create_semaphore(&vk::SemaphoreCreateInfo::default(), None) }.ctx("vkCreateSemaphore")?;
        }
        self.readback_fence = unsafe { d.raw().create_fence(&vk::FenceCreateInfo::default(), None) }.ctx("vkCreateFence")?;
        // (from here what the passes retire waits for the frames in flight instead of the device)
        d.grave_start(n);
        if options.gpu_timer && d.timestamp_valid_bits() > 0 {
            self.query_pool = unsafe {
                d.raw().create_query_pool(
                    &vk::QueryPoolCreateInfo::default().query_type(vk::QueryType::TIMESTAMP).query_count(2 * n as u32),
                    None,
                )
            }
            .ctx("vkCreateQueryPool")?;
        }
        self.rebuild()?;
        if self.windowed() && self.swapchain.is_none() && self.extent.width > 0 {
            return Err(VkError::Missing("a swapchain for the window"));
        }
        Ok(())
    }

    pub fn device(&self) -> &Arc<Device> {
        &self.device
    }

    /// Installs the client that records into the frames from now on (the GL emulator). Call between frames.
    pub fn set_client(&mut self, client: Arc<dyn FrameClient>) {
        self.client = Some(client);
    }

    /// The offscreen / swapchain colour format and the extent (the client's pipelines depend on the format).
    pub fn color_format(&self) -> vk::Format {
        self.format
    }

    pub fn extent(&self) -> (u32, u32) {
        (self.extent.width, self.extent.height)
    }

    pub fn frames_in_flight(&self) -> usize {
        self.slots.len()
    }

    /// The clear colour handle for the GL stub.
    pub fn clear_color(&self) -> Arc<ClearColor> {
        self.clear.clone()
    }

    /// Installs the native pass drawn into every frame (the terrain). Replaces an earlier one.
    pub fn set_world_pass(&mut self, pass: Arc<dyn WorldPass>) {
        self.world_pass = Some(pass);
    }

    /// Clears every frame to `color` instead of the colour the GL stub saw (a test tool: the drawn pixels are those that differ).
    pub fn set_clear_override(&mut self, color: Option<[f32; 4]>) {
        self.clear_override = color;
    }

    pub fn info(&self) -> RendererInfo {
        RendererInfo {
            device_name: self.device.instance().caps().device_name.clone(),
            windowed: self.windowed(),
            extent: (self.extent.width, self.extent.height),
            format: self.format,
            present_mode: self.swapchain.as_ref().map(|s| s.mode),
            image_count: self.swapchain.as_ref().map_or(1, |s| s.images.len()),
            frames_in_flight: self.slots.len(),
        }
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    pub fn validation_enabled(&self) -> bool {
        self.device.instance().validation_enabled()
    }

    pub fn validation_errors(&self) -> u32 {
        self.device.instance().validation_errors()
    }

    pub fn validation_warnings(&self) -> u32 {
        self.device.instance().validation_warnings()
    }

    pub fn validation_messages(&self) -> Vec<String> {
        self.device.instance().validation_messages()
    }

    /// The window's size changed (the pixel size; 0 x 0 while minimised). The swapchain is made again before the next frame.
    pub fn resize(&mut self, width: u32, height: u32) {
        if self.window_size != (width, height) {
            self.window_size = (width, height);
            self.suboptimal_gate.reset();
            self.dirty = true;
        }
    }

    /// Changes the present mode request (vsync option, `--uncapped-fps`); the swapchain is made again before the next frame.
    pub fn set_present(&mut self, want: PresentWant) {
        if self.want != want {
            self.want = want;
            self.suboptimal_gate.reset();
            self.dirty = true;
        }
    }

    pub fn present_want(&self) -> PresentWant {
        self.want
    }

    /// The GPU time of the frames that finished since the last call, in microseconds (0 without `gpu_timer`).
    pub fn take_gpu_us(&mut self) -> u64 {
        self.gpu_acc_us.swap(0, std::sync::atomic::Ordering::Relaxed)
    }

    /// What [`Renderer::take_gpu_us`] takes, readable without the renderer's lock (the render thread of `emu_thread` may hold it while it waits
    /// for an image).
    pub fn gpu_us_counter(&self) -> Arc<std::sync::atomic::AtomicU64> {
        Arc::clone(&self.gpu_acc_us)
    }

    /// Makes the swapchain (or the offscreen target) and the depth targets for the current size and request. A zero-sized window leaves
    /// no swapchain (`dirty` stays set: the next frame asks the surface again).
    fn rebuild(&mut self) -> Result<(), VkError> {
        let d = self.device.clone();
        unsafe { d.raw().device_wait_idle() }.ctx("vkDeviceWaitIdle")?;
        if self.windowed() {
            self.rebuild_swapchain()?;
        } else {
            d.destroy_target(&mut self.offscreen);
            let extent = vk::Extent2D { width: self.window_size.0.max(1), height: self.window_size.1.max(1) };
            self.offscreen = d.create_target(
                extent,
                OFFSCREEN_FORMAT,
                vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC,
                vk::ImageAspectFlags::COLOR,
                "offscreen color",
            )?;
            self.extent = extent;
            self.format = OFFSCREEN_FORMAT;
            self.rebuild_depth()?;
            self.dirty = false;
        }
        Ok(())
    }

    fn rebuild_depth(&mut self) -> Result<(), VkError> {
        let d = self.device.clone();
        let hdr = self.hdr_frame && self.hires.is_none();
        for slot in &mut self.slots {
            d.destroy_target(&mut slot.depth);
            slot.depth = d.create_target(
                self.extent,
                DEPTH_FORMAT,
                vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
                vk::ImageAspectFlags::DEPTH,
                "depth",
            )?;
            d.destroy_target(&mut slot.hdr_color);
            if hdr {
                slot.hdr_color = d.create_target(
                    self.extent,
                    crate::hdr::FRAME_FORMAT,
                    vk::ImageUsageFlags::COLOR_ATTACHMENT
                        | vk::ImageUsageFlags::SAMPLED
                        | vk::ImageUsageFlags::TRANSFER_SRC
                        | vk::ImageUsageFlags::TRANSFER_DST,
                    vk::ImageAspectFlags::COLOR,
                    "hdr frame",
                )?;
            }
        }
        self.hdr_generation += 1;
        Ok(())
    }

    fn destroy_swapchain_images(&mut self) {
        let d = self.device.clone();
        if let Some(sc) = self.swapchain.as_mut() {
            unsafe {
                for v in sc.views.drain(..) {
                    d.raw().destroy_image_view(v, None);
                }
            }
            // (the presentation engine's wait on a present semaphore is not covered by a wait for the device: they go a few frames later)
            for s in sc.finished.drain(..) {
                d.retire(move |dev| unsafe { dev.raw().destroy_semaphore(s, None) });
            }
            sc.images.clear();
        }
    }

    fn rebuild_swapchain(&mut self) -> Result<(), VkError> {
        let d = self.device.clone();
        let (Some(surface_fn), Some(sc_fn)) = (self.surface_fn.clone(), d.swapchain()) else {
            return Err(VkError::Missing("the swapchain extension"));
        };
        let pd = d.instance().physical_device();
        let caps = unsafe { surface_fn.get_physical_device_surface_capabilities(pd, self.surface) }
            .ctx("vkGetPhysicalDeviceSurfaceCapabilitiesKHR")?;
        let extent = present::choose_extent(caps.current_extent, caps.min_image_extent, caps.max_image_extent, self.window_size);
        // the acquire semaphores are replaced: one may be signalled by an acquire whose frame was dropped
        for slot in &mut self.slots {
            let old = slot.acquire;
            d.retire(move |dev| unsafe { dev.raw().destroy_semaphore(old, None) });
            slot.acquire = unsafe { d.raw().create_semaphore(&vk::SemaphoreCreateInfo::default(), None) }.ctx("vkCreateSemaphore")?;
        }
        if extent.width == 0 || extent.height == 0 {
            // minimised: no swapchain until the window has a size again
            self.destroy_swapchain_images();
            if let Some(sc) = self.swapchain.take() {
                unsafe { sc_fn.destroy_swapchain(sc.handle, None) };
            }
            self.extent = extent;
            self.dirty = true;
            return Ok(());
        }
        let formats = unsafe { surface_fn.get_physical_device_surface_formats(pd, self.surface) }
            .ctx("vkGetPhysicalDeviceSurfaceFormatsKHR")?;
        // HDR: the first swapchain decides whether the frame is the RGBA16F image (kept for the renderer's life); a later one takes the HDR format
        // while the surface lists it, else the SDR format (Windows HDR switched off, the window on an SDR screen: the pass writes the SDR picture)
        let hdr_format = if self.hdr_want { crate::hdr::choose_hdr_surface_format(&formats) } else { None };
        if self.hdr_want && self.stats.swapchains == 0 {
            self.hdr_frame = hdr_format.is_some();
            match hdr_format {
                Some((f, out)) => eprintln!("[render-vk] HDR output: {} ({:?}), the frame is RGBA16F", out.name(), f.format),
                None => eprintln!("[render-vk] HDR is on but the window surface lists no HDR colour space (an SDR display, or HDR off in Windows): SDR output"),
            }
        }
        let (format, output) = match hdr_format.filter(|_| self.hdr_frame) {
            Some(f) => f,
            None => (
                present::choose_surface_format(&formats)
                    .ok_or_else(|| VkError::Unsupported("the window surface has no B8G8R8A8 / R8G8B8A8 UNORM format".into()))?,
                crate::hdr::Output::Sdr,
            ),
        };
        if self.hdr_frame && self.stats.swapchains > 0 && self.swapchain.as_ref().is_some_and(|s| s.output != output) {
            eprintln!("[render-vk] HDR output is now {}", output.name());
        }
        let modes = unsafe { surface_fn.get_physical_device_surface_present_modes(pd, self.surface) }
            .ctx("vkGetPhysicalDeviceSurfacePresentModesKHR")?;
        let mode = present::choose_present_mode(self.want, &modes);
        let count = present::choose_image_count(caps.min_image_count, caps.max_image_count, mode);
        let transfer_src = caps.supported_usage_flags.contains(vk::ImageUsageFlags::TRANSFER_SRC);
        let mut usage = vk::ImageUsageFlags::COLOR_ATTACHMENT;
        if transfer_src {
            usage |= vk::ImageUsageFlags::TRANSFER_SRC;
        }
        let old = self.swapchain.as_ref().map_or(vk::SwapchainKHR::null(), |s| s.handle);
        let info = vk::SwapchainCreateInfoKHR::default()
            .surface(self.surface)
            .min_image_count(count)
            .image_format(format.format)
            .image_color_space(format.color_space)
            .image_extent(extent)
            .image_array_layers(1)
            .image_usage(usage)
            .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
            .pre_transform(caps.current_transform)
            .composite_alpha(present::choose_composite_alpha(caps.supported_composite_alpha))
            .present_mode(mode)
            .clipped(true)
            .old_swapchain(old);
        let handle = match unsafe { sc_fn.create_swapchain(&info, None) }.ctx("vkCreateSwapchainKHR") {
            Ok(h) => h,
            Err(e) => {
                if old_after_create_failure(old != vk::SwapchainKHR::null()) == OldAction::DestroyAndReset {
                    // the device is idle (`rebuild`): the retired old swapchain must not be the next attempt's `oldSwapchain`
                    self.destroy_swapchain_images();
                    unsafe { sc_fn.destroy_swapchain(old, None) };
                    self.swapchain = None;
                }
                return Err(e);
            }
        };
        self.destroy_swapchain_images();
        if old != vk::SwapchainKHR::null() {
            unsafe { sc_fn.destroy_swapchain(old, None) };
        }
        self.swapchain = None;
        let images = unsafe { sc_fn.get_swapchain_images(handle) }.ctx("vkGetSwapchainImagesKHR");
        let images = match images {
            Ok(i) => i,
            Err(e) => {
                unsafe { sc_fn.destroy_swapchain(handle, None) };
                return Err(e);
            }
        };
        let mut sc = Swapchain { handle, images, views: Vec::new(), finished: Vec::new(), mode, transfer_src, format: format.format, output };
        for &image in &sc.images {
            let view = unsafe {
                d.raw().create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(image)
                        .view_type(vk::ImageViewType::TYPE_2D)
                        .format(format.format)
                        .subresource_range(
                            vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1),
                        ),
                    None,
                )
            };
            let sem = unsafe { d.raw().create_semaphore(&vk::SemaphoreCreateInfo::default(), None) };
            match (view, sem) {
                (Ok(v), Ok(s)) => {
                    sc.views.push(v);
                    sc.finished.push(s);
                }
                (v, s) => {
                    unsafe {
                        if let Ok(v) = v {
                            d.raw().destroy_image_view(v, None);
                        }
                        if let Ok(s) = s {
                            d.raw().destroy_semaphore(s, None);
                        }
                    }
                    self.swapchain = Some(sc);
                    return Err(VkError::Vk("creating the swapchain image views", vk::Result::ERROR_INITIALIZATION_FAILED));
                }
            }
        }
        self.swapchain = Some(sc);
        self.extent = extent;
        self.format = if self.hdr_frame { crate::hdr::FRAME_FORMAT } else { format.format };
        self.stats.swapchains += 1;
        self.suboptimal_gate.rebuilt((caps.current_extent.width, caps.current_extent.height, caps.current_transform.as_raw()));
        self.rebuild_depth()?;
        self.set_hdr_metadata();
        self.dirty = false;
        Ok(())
    }

    /// HDR: the swapchain's metadata (`VK_EXT_hdr_metadata`, when the driver has it) for the sliders now. Nothing for an SDR swapchain.
    fn set_hdr_metadata(&self) {
        let (Some(sc), Some(f)) = (self.swapchain.as_ref(), self.device.hdr_metadata()) else { return };
        if sc.output == crate::hdr::Output::Sdr {
            return;
        }
        let m = [crate::hdr::metadata(sc.output, self.hdr_params)];
        // SAFETY: the swapchain is alive; the call takes effect at the next present
        unsafe { f.set_hdr_metadata(&[sc.handle], &m) };
    }

    /// HDR: the Paper White and Max Brightness sliders (nits), live: the next frame's pass and the swapchain's metadata use them.
    pub fn set_hdr_params(&mut self, params: crate::hdr::HdrParams) {
        let params = params.sane();
        if params != self.hdr_params {
            self.hdr_params = params;
            self.set_hdr_metadata();
        }
    }

    /// HDR: what the swapchain takes now; `None` while the frame is not the HDR frame (HDR off, or no HDR surface at start-up).
    pub fn hdr_output(&self) -> Option<crate::hdr::Output> {
        if !self.hdr_frame {
            return None;
        }
        Some(self.swapchain.as_ref().map_or(crate::hdr::Output::Sdr, |s| s.output))
    }

    /// HDR: records the end of a presented frame drawn into the slot's RGBA16F image: the image to `SHADER_READ_ONLY`, the swapchain image
    /// `image` to an attachment, the encoding pass, the swapchain image to `PRESENT_SRC`.
    fn record_hdr_present(&mut self, cmd: vk::CommandBuffer, image: usize) -> Result<(), VkError> {
        let d = self.device.clone();
        let slot = self.cur;
        let (src_image, src_view) = (self.slots[slot].hdr_color.image, self.slots[slot].hdr_color.view);
        let Some(sc) = self.swapchain.as_ref() else { return Ok(()) };
        let (dst_image, dst_view, dst_format, output) = (sc.images[image], sc.views[image], sc.format, sc.output);
        let range = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);
        let barrier = |img: vk::Image, old: vk::ImageLayout, new: vk::ImageLayout, src: vk::AccessFlags, dst: vk::AccessFlags| {
            vk::ImageMemoryBarrier::default()
                .old_layout(old)
                .new_layout(new)
                .src_access_mask(src)
                .dst_access_mask(dst)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(img)
                .subresource_range(range)
        };
        if self.hdr_pass.is_none() {
            self.hdr_pass = Some(crate::hdr::HdrPass::new(&d)?);
        }
        let (extent, mut params, generation) = (self.extent, self.hdr_params, self.hdr_generation);
        // (the calibration screen's pattern, while it is open)
        params.calib = crate::hdr::calibration();
        let params = params.sane();
        let Some(pass) = self.hdr_pass.as_mut() else { return Ok(()) };
        let raw = d.raw();
        let ins = [
            barrier(
                src_image,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                vk::AccessFlags::SHADER_READ,
            ),
            // (the source stage matches the acquire semaphore's wait stage)
            barrier(dst_image, vk::ImageLayout::UNDEFINED, vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL, vk::AccessFlags::empty(), vk::AccessFlags::COLOR_ATTACHMENT_WRITE),
        ];
        // SAFETY: `cmd` is recording outside a rendering scope; the images are alive until the frame is done
        unsafe {
            raw.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::PipelineStageFlags::FRAGMENT_SHADER | vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &ins,
            );
        }
        pass.record(cmd, slot, src_view, generation, dst_view, dst_format, extent, output, params)?;
        let out = [barrier(dst_image, vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL, vk::ImageLayout::PRESENT_SRC_KHR, vk::AccessFlags::COLOR_ATTACHMENT_WRITE, vk::AccessFlags::empty())];
        // SAFETY: as above
        unsafe {
            raw.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT, vk::PipelineStageFlags::BOTTOM_OF_PIPE, vk::DependencyFlags::empty(), &[], &[], &out);
        }
        Ok(())
    }

    /// Starts a frame. `Ok(false)`: nothing can be drawn this time (the window is minimised, or the surface gave no image in time): the
    /// caller skips the frame's drawing and does not call `end_frame` (calling it is harmless).
    pub fn begin_frame(&mut self) -> Result<bool, VkError> {
        self.begin_frame_with(true).map(|(b, _)| b)
    }

    /// [`Renderer::begin_frame`] without telling the client: the frame's [`FrameCtx`] is given back instead (`None` when no frame was begun
    /// now: none can be drawn, or one is in progress already). The emulator's render thread (`emu_thread`) begins the frame this way and
    /// gives the context to the emulator itself, which it holds locked already.
    pub fn begin_frame_detached(&mut self) -> Result<(bool, Option<FrameCtx>), VkError> {
        self.begin_frame_with(false)
    }

    fn begin_frame_with(&mut self, tell: bool) -> Result<(bool, Option<FrameCtx>), VkError> {
        if self.state != State::Idle {
            return Ok((true, None));
        }
        if self.lost {
            return Err(VkError::Vk("the graphics device was lost earlier", vk::Result::ERROR_DEVICE_LOST));
        }
        // PIPELINE-CACHE: one minute in, the cache file is written once (a kill or crash later keeps the pipelines of the first minute)
        self.device.save_pipeline_cache_when_warm();
        self.begin_frame_inner(tell).map_err(|e| self.note_error(e))
    }

    /// Remembers an error that ends the device's life: no call reaches the driver again (a lost device may hang or crash in it).
    fn note_error(&mut self, e: VkError) -> VkError {
        if e.is_fatal_for_device() && !self.lost {
            self.lost = true;
            eprintln!("[render-vk] {e}: drawing stops");
        }
        e
    }

    /// Whether the device was lost (or hung): the caller saves what it can and leaves.
    pub fn device_lost(&self) -> bool {
        self.lost
    }

    /// Acts as if a call had returned `ERROR_DEVICE_LOST` (tests of the lost-device path, which no test machine can provoke for real).
    #[doc(hidden)]
    pub fn simulate_device_lost(&mut self) {
        self.note_error(VkError::Vk("simulated", vk::Result::ERROR_DEVICE_LOST));
    }

    /// A skipped frame: nothing was submitted, so nothing else would free what the passes hold back for the frames in flight (a
    /// minimised window with a world that goes on changing would grow it without end). Every slot's fence is waited for, then everything
    /// retired so far is due.
    pub fn release_idle(&mut self, tell: bool) {
        if self.lost {
            return;
        }
        let d = self.device.clone();
        for s in &self.slots {
            if unsafe { d.raw().wait_for_fences(&[s.fence], true, IDLE_WAIT_NS) }.is_err() {
                return;
            }
        }
        d.all_frames_done();
        if let Some(p) = &self.world_pass {
            p.idle(self.stats.frames);
        }
        if self.client.is_some() {
            let (serial, f) = (self.serial, self.slots.len());
            if tell {
                if let Some(c) = self.client.clone() {
                    c.idle(serial, f);
                }
            } else {
                self.idle_pending = Some((serial, f));
            }
        }
    }

    /// The `(serial, frames in flight)` of the idle release of the last skipped frame begun detached ([`Renderer::begin_frame_detached`]):
    /// the caller hands it to the client it holds locked.
    pub fn take_idle_release(&mut self) -> Option<(u64, usize)> {
        self.idle_pending.take()
    }

    fn skip_frame(&mut self, tell: bool) -> Result<(bool, Option<FrameCtx>), VkError> {
        self.stats.skipped += 1;
        self.release_idle(tell);
        Ok((false, None))
    }

    /// The surface is gone (`ERROR_SURFACE_LOST_KHR`): the swapchain and the surface are destroyed; the next frames make the surface again
    /// ([`Renderer::recreate_surface`]) and skip until it is there.
    fn drop_surface(&mut self) {
        let d = self.device.clone();
        // SAFETY: the device is alive; the call only waits
        unsafe {
            let _ = d.raw().device_wait_idle();
        }
        self.destroy_swapchain_images();
        if let (Some(sc), Some(sc_fn)) = (self.swapchain.take(), d.swapchain()) {
            unsafe { sc_fn.destroy_swapchain(sc.handle, None) };
        }
        if let Some(f) = &self.surface_fn {
            // SAFETY: nothing uses the surface any more (the swapchain on it is gone, the device is idle)
            unsafe { f.destroy_surface(self.surface, None) };
        }
        self.surface = vk::SurfaceKHR::null();
        self.dirty = true;
        self.surface_loss.lose(std::time::Instant::now());
        if self.surface_loss.should_log(std::time::Instant::now()) {
            eprintln!("[render-vk] the window surface was lost: making it and the swapchain again");
        }
    }

    /// Makes the window surface again after a loss. `Ok(true)`: there is a surface; `Ok(false)`: not yet (retried later, never given up).
    fn recreate_surface(&mut self) -> Result<bool, VkError> {
        if self.surface != vk::SurfaceKHR::null() {
            return Ok(true);
        }
        let now = std::time::Instant::now();
        if !self.surface_loss.due(now) {
            return Ok(false);
        }
        self.surface_loss.tried(now);
        let (Some(h), Some(surface_fn)) = (self.handles, self.surface_fn.clone()) else { return Ok(false) };
        let d = self.device.clone();
        let inst = d.instance();
        // SAFETY: the handles are those the first surface was made from; the window outlives the renderer
        let Ok(surface) = (unsafe { ash_window::create_surface(inst.entry(), inst.raw(), h.0, h.1, None) }) else { return Ok(false) };
        // SAFETY: the surface was just made on this instance
        let present = unsafe { surface_fn.get_physical_device_surface_support(inst.physical_device(), d.family(), surface) }.unwrap_or(false);
        if !present {
            unsafe { surface_fn.destroy_surface(surface, None) };
            return Ok(false);
        }
        self.surface = surface;
        self.surface_loss.recovered();
        self.dirty = true;
        eprintln!("[render-vk] the window surface is back");
        Ok(true)
    }

    /// `rebuild`, with a lost surface turned into the state "no surface" (`Ok(false)`: skip the frame). Any other failure that is not a
    /// lost / hung device (`NATIVE_WINDOW_IN_USE`, `INITIALIZATION_FAILED`, out of memory during a resize ...) also skips the frame; `dirty`
    /// stays set, so the rebuild is tried again after a short backoff, and a failure that lasts is never given up.
    fn rebuild_or_lose_surface(&mut self) -> Result<bool, VkError> {
        let now = std::time::Instant::now();
        if self.rebuild_fail.since.is_some() && !self.rebuild_fail.due(now) {
            return Ok(false);
        }
        let result = self.rebuild();
        match rebuild_outcome(&mut self.rebuild_fail, result, now) {
            Err(e) if e.is_surface_lost() => {
                self.drop_surface();
                Ok(false)
            }
            r => r,
        }
    }

    fn begin_frame_inner(&mut self, tell: bool) -> Result<(bool, Option<FrameCtx>), VkError> {
        let d = self.device.clone();
        let slot = self.cur;
        let t_fence = std::time::Instant::now();
        unsafe { d.raw().wait_for_fences(&[self.slots[slot].fence], true, FENCE_TIMEOUT_NS) }.ctx("vkWaitForFences")?;
        crate::frame_times::add(crate::frame_times::Kind::Fence, t_fence);
        self.collect_timestamps(slot)?;
        if let Some(p) = &self.world_pass {
            p.begin_frame(self.stats.frames, self.slots.len());
        }
        if !self.presenting() {
            if self.dirty && self.hires.is_none() {
                self.rebuild()?;
            }
            self.state = State::Acquired { image: 0, waited: true };
            d.frame_begun();
            return Ok((true, self.client_begin(0, tell)?));
        }
        for attempt in 0..2 {
            if self.surface == vk::SurfaceKHR::null() && !self.recreate_surface()? {
                return self.skip_frame(tell);
            }
            if (self.dirty || self.swapchain.is_none()) && !self.rebuild_or_lose_surface()? {
                return self.skip_frame(tell);
            }
            let Some(sc) = self.swapchain.as_ref() else {
                return self.skip_frame(tell);
            };
            let Some(sc_fn) = d.swapchain() else { return Err(VkError::Missing("the swapchain extension")) };
            let t_acquire = std::time::Instant::now();
            let acquired = unsafe { sc_fn.acquire_next_image(sc.handle, ACQUIRE_TIMEOUT_NS, self.slots[slot].acquire, vk::Fence::null()) };
            crate::frame_times::add(crate::frame_times::Kind::Acquire, t_acquire);
            match acquired {
                Ok((image, suboptimal)) => {
                    if suboptimal && self.suboptimal_gate.suboptimal() {
                        // drawn this frame, made again for the next
                        self.dirty = true;
                    }
                    self.state = State::Acquired { image: image as usize, waited: false };
                    d.frame_begun();
                    return Ok((true, self.client_begin(image as usize, tell)?));
                }
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) if attempt == 0 => {
                    self.suboptimal_gate.reset();
                    self.dirty = true;
                }
                Err(vk::Result::ERROR_SURFACE_LOST_KHR) => {
                    self.drop_surface();
                    return self.skip_frame(tell);
                }
                Err(vk::Result::TIMEOUT | vk::Result::NOT_READY | vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                    return self.skip_frame(tell);
                }
                Err(e) => return Err(VkError::Vk("vkAcquireNextImageKHR", e)),
            }
        }
        self.skip_frame(tell)
    }

    /// Whether a frame is in progress (`begin_frame` gave one and `end_frame` has not ended it).
    pub fn in_frame(&self) -> bool {
        matches!(self.state, State::Acquired { .. })
    }

    /// Finishes the frame: clears it, submits and presents. A no-op when `begin_frame` gave no frame.
    pub fn end_frame(&mut self) -> Result<(), VkError> {
        self.end_frame_with(true)
    }

    /// [`Renderer::end_frame`] without telling the client: the caller has ended the client's frame itself (the emulator's render thread).
    pub fn end_frame_detached(&mut self) -> Result<(), VkError> {
        self.end_frame_with(false)
    }

    fn end_frame_with(&mut self, tell: bool) -> Result<(), VkError> {
        if self.lost {
            // (nothing is submitted to a lost device; the frame just ends)
            self.state = State::Idle;
            return Ok(());
        }
        self.end_frame_inner(tell).map_err(|e| self.note_error(e))
    }

    fn end_frame_inner(&mut self, tell: bool) -> Result<(), VkError> {
        let State::Acquired { image, .. } = self.state else { return Ok(()) };
        let t_submit = std::time::Instant::now();
        if let Some(client) = self.client.clone() {
            if tell {
                client.end_frame();
            }
            self.submit_client(image, false)?;
        } else {
            self.submit(image, false)?;
        }
        crate::frame_times::add(crate::frame_times::Kind::Submit, t_submit);
        if let Some(p) = &self.world_pass {
            p.end_frame();
        }
        self.state = State::Idle;
        self.cur = (self.cur + 1) % self.slots.len();
        self.stats.frames += 1;
        if self.presenting() {
            let t_present = std::time::Instant::now();
            let r = self.present(image);
            crate::frame_times::add(crate::frame_times::Kind::Present, t_present);
            r?;
        }
        Ok(())
    }

    fn present(&mut self, image: usize) -> Result<(), VkError> {
        let d = self.device.clone();
        let (Some(sc), Some(sc_fn)) = (self.swapchain.as_ref(), d.swapchain()) else { return Ok(()) };
        let waits = [sc.finished[image]];
        let swapchains = [sc.handle];
        let indices = [image as u32];
        let info = vk::PresentInfoKHR::default().wait_semaphores(&waits).swapchains(&swapchains).image_indices(&indices);
        let mut result = unsafe { sc_fn.queue_present(d.queue(), &info) };
        if self.fake_surface_lost_at == Some(self.stats.frames) {
            self.fake_surface_lost_at = None;
            result = Err(vk::Result::ERROR_SURFACE_LOST_KHR);
        }
        match result {
            Ok(false) => Ok(()),
            // suboptimal or out of date: made again before the next frame
            Ok(true) => {
                if self.suboptimal_gate.suboptimal() {
                    self.dirty = true;
                }
                Ok(())
            }
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                self.suboptimal_gate.reset();
                self.dirty = true;
                Ok(())
            }
            // the surface is made again by the next frames; this one's picture is lost
            Err(vk::Result::ERROR_SURFACE_LOST_KHR) => {
                self.drop_surface();
                Ok(())
            }
            Err(e) => Err(VkError::Vk("vkQueuePresentKHR", e)),
        }
    }

    fn collect_timestamps(&mut self, slot: usize) -> Result<(), VkError> {
        if self.query_pool == vk::QueryPool::null() || !self.slots[slot].query_pending {
            return Ok(());
        }
        let d = &self.device;
        let mut data = [0u64; 2];
        let r = unsafe {
            d.raw().get_query_pool_results(self.query_pool, 2 * slot as u32, &mut data, vk::QueryResultFlags::TYPE_64)
        };
        self.slots[slot].query_pending = false;
        match r {
            Ok(()) => {
                self.gpu_acc_us.fetch_add(present::timestamp_us(data[0], data[1], d.timestamp_period_ns(), d.timestamp_valid_bits()), std::sync::atomic::Ordering::Relaxed);
                Ok(())
            }
            // (the fence is signalled, so the result is there; NOT_READY would be a driver quirk, the frame's time is dropped)
            Err(vk::Result::NOT_READY) => Ok(()),
            Err(e) => Err(VkError::Vk("vkGetQueryPoolResults", e)),
        }
    }

    fn color(&self, image: usize) -> (vk::Image, vk::ImageView) {
        if self.hdr_frame && self.hires.is_none() {
            let t = &self.slots[self.cur].hdr_color;
            return (t.image, t.view);
        }
        match &self.swapchain {
            Some(sc) if self.hires.is_none() => (sc.images[image], sc.views[image]),
            _ => (self.offscreen.image, self.offscreen.view),
        }
    }

    /// Records and submits the frame so far for swapchain image `image`: the barriers in, the clear pass, then either the copy into the
    /// readback buffer (`readback`: waits for it) or the transition to the present layout and the frame's fence.
    fn submit(&mut self, image: usize, readback: bool) -> Result<(), VkError> {
        let d = self.device.clone();
        let slot = self.cur;
        let (cmd, depth_image, depth_view) = {
            let s = &self.slots[slot];
            (s.cmd, s.depth.image, s.depth.view)
        };
        let (color_image, color_view) = self.color(image);
        let windowed = self.presenting();
        let hdr_present = self.hdr_frame && self.hires.is_none() && self.swapchain.is_some();
        let extent = self.extent;
        let full = vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent };
        let timestamps = self.query_pool != vk::QueryPool::null() && !readback;
        let clear = self.clear_override.unwrap_or_else(|| self.clear.get());
        let color_range =
            vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);
        let depth_range = color_range.aspect_mask(vk::ImageAspectFlags::DEPTH);
        if readback {
            self.ensure_readback()?;
        }
        unsafe {
            let raw = d.raw();
            raw.reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty()).ctx("vkResetCommandBuffer")?;
            raw.begin_command_buffer(
                cmd,
                &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )
            .ctx("vkBeginCommandBuffer")?;
            if timestamps {
                raw.cmd_reset_query_pool(cmd, self.query_pool, 2 * slot as u32, 2);
                raw.cmd_write_timestamp(cmd, vk::PipelineStageFlags::TOP_OF_PIPE, self.query_pool, 2 * slot as u32);
            }
            if let Some(p) = &self.world_pass {
                p.record_transfers(cmd, slot);
            }
            let to_color = vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(color_image)
                .subresource_range(color_range);
            // (the source stage matches the acquire semaphore's wait stage; TRANSFER: an earlier readback of this image)
            raw.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT | vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_color],
            );
            let to_depth = vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                .dst_access_mask(
                    vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_READ | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE,
                )
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(depth_image)
                .subresource_range(depth_range);
            raw.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS,
                vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_depth],
            );
            let color_att = [vk::RenderingAttachmentInfo::default()
                .image_view(color_view)
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::CLEAR)
                .store_op(vk::AttachmentStoreOp::STORE)
                .clear_value(vk::ClearValue { color: vk::ClearColorValue { float32: clear } })];
            let depth_att = vk::RenderingAttachmentInfo::default()
                .image_view(depth_view)
                .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::CLEAR)
                .store_op(vk::AttachmentStoreOp::DONT_CARE)
                // reverse-Z: cleared to 0, nearer is larger
                .clear_value(vk::ClearValue { depth_stencil: vk::ClearDepthStencilValue { depth: 0.0, stencil: 0 } });
            let rendering = vk::RenderingInfo::default()
                .render_area(full)
                .layer_count(1)
                .color_attachments(&color_att)
                .depth_attachment(&depth_att);
            d.cmd_begin_rendering(cmd, &rendering);
            if let Some(p) = &self.world_pass {
                p.record_draws(cmd, &PassTarget::plain(extent, self.format, slot));
            }
            d.cmd_end_rendering(cmd);

            if readback {
                let to_src = vk::ImageMemoryBarrier::default()
                    .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                    .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
                    .dst_access_mask(vk::AccessFlags::TRANSFER_READ)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(color_image)
                    .subresource_range(color_range);
                raw.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[to_src],
                );
                let region = vk::BufferImageCopy::default()
                    .image_subresource(
                        vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1),
                    )
                    .image_extent(vk::Extent3D { width: extent.width, height: extent.height, depth: 1 });
                raw.cmd_copy_image_to_buffer(
                    cmd,
                    color_image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    self.readback.buffer,
                    &[region],
                );
                let to_host = vk::BufferMemoryBarrier::default()
                    .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                    .dst_access_mask(vk::AccessFlags::HOST_READ)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .buffer(self.readback.buffer)
                    .size(vk::WHOLE_SIZE);
                raw.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::HOST,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[to_host],
                    &[],
                );
            } else if windowed && hdr_present {
                self.record_hdr_present(cmd, image)?;
            } else if windowed {
                let to_present = vk::ImageMemoryBarrier::default()
                    .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .new_layout(vk::ImageLayout::PRESENT_SRC_KHR)
                    .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(color_image)
                    .subresource_range(color_range);
                raw.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                    vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[to_present],
                );
            }
            if timestamps {
                raw.cmd_write_timestamp(cmd, vk::PipelineStageFlags::BOTTOM_OF_PIPE, self.query_pool, 2 * slot as u32 + 1);
            }
            raw.end_command_buffer(cmd).ctx("vkEndCommandBuffer")?;

            // the first submission of a windowed frame waits for the image; the final one signals the present's semaphore
            let wait_acquire = windowed && matches!(self.state, State::Acquired { waited: false, .. });
            let wait = [self.slots[slot].acquire];
            let stages = [vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT];
            let cmds = [cmd];
            let signal = match &self.swapchain {
                Some(sc) if !readback => [sc.finished[image]],
                _ => [vk::Semaphore::null()],
            };
            let mut submit = vk::SubmitInfo::default().command_buffers(&cmds);
            if wait_acquire {
                submit = submit.wait_semaphores(&wait).wait_dst_stage_mask(&stages);
            }
            if windowed && !readback {
                submit = submit.signal_semaphores(&signal);
            }
            let fence = if readback { self.readback_fence } else { self.slots[slot].fence };
            raw.reset_fences(&[fence]).ctx("vkResetFences")?;
            raw.queue_submit(d.queue(), &[submit], fence).ctx("vkQueueSubmit")?;
            if wait_acquire {
                self.state = State::Acquired { image, waited: true };
            }
            if readback {
                raw.wait_for_fences(&[fence], true, FENCE_TIMEOUT_NS).ctx("vkWaitForFences")?;
            }
        }
        if timestamps {
            self.slots[slot].query_pending = true;
        }
        Ok(())
    }

    /// A client's frame starts: both command buffers begin and the targets go to their attachment layouts, then the client is told (`tell`)
    /// or the context is given back.
    fn client_begin(&mut self, image: usize, tell: bool) -> Result<Option<FrameCtx>, VkError> {
        let Some(client) = self.client.clone() else { return Ok(None) };
        self.record_start(image, false)?;
        self.serial += 1;
        let slot = &self.slots[self.cur];
        let (color_image, color_view) = self.color(image);
        let ctx = FrameCtx {
            cmd: slot.cmd,
            upload_cmd: slot.upload_cmd,
            slot: self.cur,
            frames_in_flight: self.slots.len(),
            serial: self.serial,
            extent: self.extent,
            color_format: self.format,
            color_view,
            depth_view: slot.depth.view,
            color_image,
            depth_image: slot.depth.image,
        };
        if !tell {
            return Ok(Some(ctx));
        }
        client.begin_frame(&ctx);
        Ok(None)
    }

    /// Resets and begins the slot's two command buffers. `resume`: after a readback (the colour image is in `TRANSFER_SRC_OPTIMAL`, the
    /// depth image already in its attachment layout, no timestamps); else the frame's first start (both targets `UNDEFINED`).
    fn record_start(&mut self, image: usize, resume: bool) -> Result<(), VkError> {
        let d = self.device.clone();
        let slot = self.cur;
        let (cmd, upload_cmd, depth_image) = {
            let s = &self.slots[slot];
            (s.cmd, s.upload_cmd, s.depth.image)
        };
        let (color_image, _) = self.color(image);
        let color_range =
            vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);
        let depth_range = color_range.aspect_mask(vk::ImageAspectFlags::DEPTH);
        let timestamps = self.query_pool != vk::QueryPool::null() && !resume;
        unsafe {
            let raw = d.raw();
            for c in [upload_cmd, cmd] {
                raw.reset_command_buffer(c, vk::CommandBufferResetFlags::empty()).ctx("vkResetCommandBuffer")?;
                raw.begin_command_buffer(c, &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT))
                    .ctx("vkBeginCommandBuffer")?;
            }
            if timestamps {
                raw.cmd_reset_query_pool(cmd, self.query_pool, 2 * slot as u32, 2);
                raw.cmd_write_timestamp(cmd, vk::PipelineStageFlags::TOP_OF_PIPE, self.query_pool, 2 * slot as u32);
            }
            let to_color = vk::ImageMemoryBarrier::default()
                .old_layout(if resume { vk::ImageLayout::TRANSFER_SRC_OPTIMAL } else { vk::ImageLayout::UNDEFINED })
                .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .src_access_mask(if resume { vk::AccessFlags::TRANSFER_READ } else { vk::AccessFlags::empty() })
                .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE | vk::AccessFlags::COLOR_ATTACHMENT_READ)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(color_image)
                .subresource_range(color_range);
            // (the source stage matches the acquire semaphore's wait stage; TRANSFER: an earlier readback of this image)
            raw.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT | vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_color],
            );
            if !resume {
                let to_depth = vk::ImageMemoryBarrier::default()
                    .old_layout(vk::ImageLayout::UNDEFINED)
                    .new_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                    .dst_access_mask(
                        vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_READ | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE,
                    )
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(depth_image)
                    .subresource_range(depth_range);
                raw.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS,
                    vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[to_depth],
                );
            }
        }
        Ok(())
    }

    /// Ends and submits a client's frame so far (`upload_cmd`, then `cmd`): `readback` copies the colour image into the readback buffer
    /// and waits (the caller then resumes with [`Renderer::record_start`]); else the image goes to the present layout and the slot's fence
    /// is signalled.
    fn submit_client(&mut self, image: usize, readback: bool) -> Result<(), VkError> {
        let d = self.device.clone();
        let slot = self.cur;
        let (cmd, upload_cmd) = {
            let s = &self.slots[slot];
            (s.cmd, s.upload_cmd)
        };
        let (color_image, _) = self.color(image);
        let windowed = self.presenting();
        let hdr_present = self.hdr_frame && self.hires.is_none() && self.swapchain.is_some();
        let extent = self.extent;
        let timestamps = self.query_pool != vk::QueryPool::null() && !readback;
        let color_range =
            vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);
        if readback {
            self.ensure_readback()?;
        }
        unsafe {
            let raw = d.raw();
            if readback {
                let to_src = vk::ImageMemoryBarrier::default()
                    .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                    .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
                    .dst_access_mask(vk::AccessFlags::TRANSFER_READ)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(color_image)
                    .subresource_range(color_range);
                raw.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[to_src],
                );
                let region = vk::BufferImageCopy::default()
                    .image_subresource(
                        vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1),
                    )
                    .image_extent(vk::Extent3D { width: extent.width, height: extent.height, depth: 1 });
                raw.cmd_copy_image_to_buffer(cmd, color_image, vk::ImageLayout::TRANSFER_SRC_OPTIMAL, self.readback.buffer, &[region]);
                let to_host = vk::BufferMemoryBarrier::default()
                    .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                    .dst_access_mask(vk::AccessFlags::HOST_READ)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .buffer(self.readback.buffer)
                    .size(vk::WHOLE_SIZE);
                raw.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::HOST,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[to_host],
                    &[],
                );
            } else if windowed && hdr_present {
                self.record_hdr_present(cmd, image)?;
            } else if windowed {
                let to_present = vk::ImageMemoryBarrier::default()
                    .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .new_layout(vk::ImageLayout::PRESENT_SRC_KHR)
                    .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(color_image)
                    .subresource_range(color_range);
                raw.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                    vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[to_present],
                );
            }
            if timestamps {
                raw.cmd_write_timestamp(cmd, vk::PipelineStageFlags::BOTTOM_OF_PIPE, self.query_pool, 2 * slot as u32 + 1);
            }
            raw.end_command_buffer(upload_cmd).ctx("vkEndCommandBuffer")?;
            raw.end_command_buffer(cmd).ctx("vkEndCommandBuffer")?;

            // the first submission of a windowed frame waits for the image; the final one signals the present's semaphore
            let wait_acquire = windowed && matches!(self.state, State::Acquired { waited: false, .. });
            let wait = [self.slots[slot].acquire];
            let stages = [vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT];
            let cmds = [upload_cmd, cmd];
            let signal = match &self.swapchain {
                Some(sc) if !readback => [sc.finished[image]],
                _ => [vk::Semaphore::null()],
            };
            let mut submit = vk::SubmitInfo::default().command_buffers(&cmds);
            if wait_acquire {
                submit = submit.wait_semaphores(&wait).wait_dst_stage_mask(&stages);
            }
            if windowed && !readback {
                submit = submit.signal_semaphores(&signal);
            }
            let fence = if readback { self.readback_fence } else { self.slots[slot].fence };
            raw.reset_fences(&[fence]).ctx("vkResetFences")?;
            raw.queue_submit(d.queue(), &[submit], fence).ctx("vkQueueSubmit")?;
            if wait_acquire {
                self.state = State::Acquired { image, waited: true };
            }
            if readback {
                raw.wait_for_fences(&[fence], true, FENCE_TIMEOUT_NS).ctx("vkWaitForFences")?;
            }
        }
        if timestamps {
            self.slots[slot].query_pending = true;
        }
        Ok(())
    }

    fn ensure_readback(&mut self) -> Result<(), VkError> {
        let size = u64::from(self.extent.width) * u64::from(self.extent.height) * self.frame_bytes_per_pixel();
        if self.readback.buffer != vk::Buffer::null() && self.readback.size == size {
            return Ok(());
        }
        let d = self.device.clone();
        self.destroy_readback();
        let buffer = unsafe {
            d.raw().create_buffer(&vk::BufferCreateInfo::default().size(size).usage(vk::BufferUsageFlags::TRANSFER_DST), None)
        }
        .ctx("vkCreateBuffer")?;
        let req = unsafe { d.raw().get_buffer_memory_requirements(buffer) };
        let alloc = match d.allocate("readback", req, MemoryLocation::GpuToCpu, true) {
            Ok(a) => a,
            Err(e) => {
                unsafe { d.raw().destroy_buffer(buffer, None) };
                return Err(e);
            }
        };
        if let Err(e) = unsafe { d.raw().bind_buffer_memory(buffer, alloc.memory(), alloc.offset()) } {
            unsafe { d.raw().destroy_buffer(buffer, None) };
            d.free(alloc);
            return Err(VkError::Vk("vkBindBufferMemory", e));
        }
        self.readback = Readback { buffer, alloc: Some(alloc), size };
        Ok(())
    }

    fn destroy_readback(&mut self) {
        if self.readback.buffer != vk::Buffer::null() {
            unsafe { self.device.raw().destroy_buffer(self.readback.buffer, None) };
            self.readback.buffer = vk::Buffer::null();
        }
        if let Some(a) = self.readback.alloc.take() {
            self.device.free(a);
        }
        self.readback.size = 0;
    }

    /// The frame so far, read back (a screenshot): RGBA, row 0 at the top. Needs a frame in progress (between `begin_frame` and
    /// `end_frame`). The frame continues afterwards; `end_frame` presents it as usual. A window whose surface cannot be copied from
    /// (no `TRANSFER_SRC` usage) is `Err(Missing)`.
    /// Bytes a pixel of the frame holds (8 for the HDR frame's RGBA16F).
    fn frame_bytes_per_pixel(&self) -> u64 {
        if self.format == crate::hdr::FRAME_FORMAT {
            8
        } else {
            4
        }
    }

    pub fn read_frame(&mut self) -> Result<Frame, VkError> {
        let State::Acquired { image, .. } = self.state else { return Err(VkError::Missing("a frame in progress to read")) };
        if self.hires.is_none() && !self.hdr_frame && self.swapchain.as_ref().is_some_and(|s| !s.transfer_src) {
            return Err(VkError::Missing("copies from the window's swapchain images"));
        }
        if self.client.is_some() {
            // (the client has ended its rendering scope: the draws so far are copied out, then the frame resumes with LOAD ops)
            self.submit_client(image, true)?;
        } else {
            self.submit(image, true)?;
        }
        let alloc = self.readback.alloc.as_ref().ok_or_else(|| VkError::Alloc("no readback buffer".into()))?;
        if !alloc.memory_properties().contains(vk::MemoryPropertyFlags::HOST_COHERENT) {
            let off = alloc.offset() / self.coherent_atom * self.coherent_atom;
            let range = vk::MappedMemoryRange::default().memory(unsafe { alloc.memory() }).offset(off).size(vk::WHOLE_SIZE);
            unsafe { self.device.raw().invalidate_mapped_memory_ranges(&[range]) }.ctx("vkInvalidateMappedMemoryRanges")?;
        }
        let len = (u64::from(self.extent.width) * u64::from(self.extent.height) * self.frame_bytes_per_pixel()) as usize;
        let mut rgba = alloc
            .mapped_slice()
            .ok_or_else(|| VkError::Alloc("the readback buffer is not mapped".into()))?
            .get(..len)
            .ok_or_else(|| VkError::Alloc("the readback buffer is too small".into()))?
            .to_vec();
        if self.format == vk::Format::B8G8R8A8_UNORM {
            present::bgra_to_rgba(&mut rgba);
        } else if self.format == crate::hdr::FRAME_FORMAT {
            // (HDR: the SDR look of the frame, as an 8-bit target would hold it)
            rgba = crate::hdr::rgba16f_to_rgba8(&rgba);
        }
        if self.client.is_some() {
            self.record_start(image, true)?;
        }
        Ok(Frame { width: self.extent.width, height: self.extent.height, rgba })
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        let d = self.device.clone();
        unsafe {
            let _ = d.raw().device_wait_idle();
        }
        // (the client's buffers, images and pipelines go before the device does)
        if let Some(client) = self.client.take() {
            client.shutdown();
        }
        d.drain_retired();
        d.grave_start(0);
        self.destroy_readback();
        unsafe {
            if self.readback_fence != vk::Fence::null() {
                d.raw().destroy_fence(self.readback_fence, None);
            }
            if self.query_pool != vk::QueryPool::null() {
                d.raw().destroy_query_pool(self.query_pool, None);
            }
        }
        self.destroy_swapchain_images();
        d.drain_retired();
        if let (Some(sc), Some(sc_fn)) = (self.swapchain.take(), d.swapchain()) {
            unsafe { sc_fn.destroy_swapchain(sc.handle, None) };
        }
        d.destroy_target(&mut self.offscreen);
        self.hdr_pass = None;
        for slot in &mut self.slots {
            d.destroy_target(&mut slot.depth);
            d.destroy_target(&mut slot.hdr_color);
            unsafe {
                if slot.acquire != vk::Semaphore::null() {
                    d.raw().destroy_semaphore(slot.acquire, None);
                }
                if slot.fence != vk::Fence::null() {
                    d.raw().destroy_fence(slot.fence, None);
                }
                // (frees the command buffer with it)
                d.raw().destroy_command_pool(slot.pool, None);
            }
        }
        if let Some(surface_fn) = self.surface_fn.take() {
            unsafe { surface_fn.destroy_surface(self.surface, None) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_surface_is_retried_with_backoff_and_never_given_up() {
        use std::time::{Duration, Instant};
        let t0 = Instant::now();
        let mut l = SurfaceLoss::default();
        assert!(l.since.is_none());
        l.lose(t0);
        assert!(l.since.is_some() && l.due(t0), "the first try is at once");
        l.tried(t0);
        assert!(!l.due(t0 + Duration::from_millis(100)));
        assert!(l.due(t0 + SURFACE_RETRY));
        // the wait doubles: 250, 250, 500, 1000, 2000 ms, then stays at 2 s
        let mut now = t0;
        let mut waits = Vec::new();
        for _ in 0..8 {
            let w = l.backoff();
            waits.push(w.as_millis());
            now += w;
            assert!(l.due(now) && !l.due(now - Duration::from_millis(1)));
            l.tried(now);
        }
        assert_eq!(waits, [250, 250, 500, 1000, 2000, 2000, 2000, 2000]);
        // a second loss before the surface came back keeps the first time; days later it is still retried
        l.lose(now + Duration::from_secs(20));
        let days = now + Duration::from_secs(3 * 24 * 3600);
        assert!(l.due(days), "never given up");
        // one log line per minute
        assert!(l.should_log(t0) && !l.should_log(t0 + Duration::from_secs(59)) && l.should_log(t0 + SURFACE_LOG_EVERY));
        l.recovered();
        assert!(l.since.is_none() && l.tries == 0 && l.due(t0));
    }

    #[test]
    fn a_failed_create_drops_the_retired_swapchain() {
        assert_eq!(old_after_create_failure(true), OldAction::DestroyAndReset);
        assert_eq!(old_after_create_failure(false), OldAction::Keep);
    }

    #[test]
    fn a_permanently_suboptimal_surface_stops_rebuilding_after_three() {
        let caps = (800, 600, 1);
        let mut g = SuboptimalGate::default();
        g.rebuilt(caps); // the first swapchain
        let mut rebuilds = 0;
        for _ in 0..20 {
            if g.suboptimal() {
                rebuilds += 1;
                g.rebuilt(caps);
            }
        }
        assert_eq!(rebuilds, 3);
        // a resize counts again
        g.reset();
        assert!(g.suboptimal());
        // so does a change of the caps
        let mut g2 = SuboptimalGate::default();
        g2.rebuilt(caps);
        for _ in 0..3 {
            assert!(g2.suboptimal());
            g2.rebuilt(caps);
        }
        assert!(!g2.suboptimal());
        g2.rebuilt((1024, 768, 1));
        assert!(g2.suboptimal(), "new caps: counted again");
    }

    #[test]
    fn a_failed_rebuild_skips_the_frame_and_retries_but_a_lost_device_still_errs() {
        use std::time::{Duration, Instant};
        let t0 = Instant::now();
        let mut l = SurfaceLoss::default();
        let in_use = || Err(VkError::Vk("vkCreateSwapchainKHR", vk::Result::ERROR_NATIVE_WINDOW_IN_USE_KHR));
        assert!(matches!(rebuild_outcome(&mut l, in_use(), t0), Ok(false)), "skip the frame");
        assert!(l.since.is_some() && !l.due(t0 + Duration::from_millis(100)) && l.due(t0 + SURFACE_RETRY), "backoff");
        assert!(matches!(rebuild_outcome(&mut l, Ok(()), t0 + SURFACE_RETRY), Ok(true)), "then a normal frame");
        assert!(l.since.is_none(), "recovered");
        let lost = Err(VkError::Vk("vkCreateSwapchainKHR", vk::Result::ERROR_DEVICE_LOST));
        assert!(rebuild_outcome(&mut l, lost, t0).is_err_and(|e| e.is_device_lost()));
        let sl = Err(VkError::Vk("vkCreateSwapchainKHR", vk::Result::ERROR_SURFACE_LOST_KHR));
        assert!(rebuild_outcome(&mut l, sl, t0).is_err_and(|e| e.is_surface_lost()));
        // a failure that never passes is never given up
        assert!(matches!(rebuild_outcome(&mut l, in_use(), t0), Ok(false)));
        assert!(matches!(rebuild_outcome(&mut l, in_use(), t0 + Duration::from_secs(3600)), Ok(false)));
    }

    #[test]
    fn the_clear_color_round_trips_exactly() {
        let c = ClearColor::new([0.0, 0.25, 0.5, 1.0]);
        assert_eq!(c.get(), [0.0, 0.25, 0.5, 1.0]);
        c.set([0.7529412, 0.84705883, 1.0, 0.0]);
        assert_eq!(c.get(), [0.7529412, 0.84705883, 1.0, 0.0]);
        // (each channel on its own: a swapped index would show)
        c.set([1.0, 2.0, 3.0, 4.0]);
        assert_eq!(c.get(), [1.0, 2.0, 3.0, 4.0]);
    }
}
