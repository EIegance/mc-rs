//! The Vulkan renderer's side of the client (`renderer=vulkan` in the options file, VK5; **not vanilla**, an extension): the window, the
//! `render_vk::Renderer` behind it and the GL stub that takes the `gl::X` calls while the emulator (VK6) does not exist. In this slice
//! the window clears to the fog colour and presents; the game runs (input, sound, server) behind it.
//!
//! Without the cargo feature `vulkan` this module is a stub: `init` says why there is no Vulkan and the client starts GL.
//! Environment: `MC_VK_VALIDATION=1` turns the Khronos validation layer on and prints its totals at exit (`[render-vk] validation: ...`),
//! `MC_GPU_TIMER=1` writes GPU timestamps (`#gpu_us` of the frame log), `MC_VK_DEVICE=<index>` picks the physical device,
//! `MC_VK_FOG_RADIAL=0` measures the fog by depth instead of from the eye (the default is the `GL_NV_fog_distance` look).
//!
//! VK9: the renderer also owns the native terrain (`render_vk::terrain::Terrain`, drawn by the frame loop); `terrain_sink` gives the world
//! renderer the `TerrainSink` that feeds it.

use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowAttributes};

/// The emulator worker's figures of a frame: busy us, the frame thread's waits us, sync points, worker cycles, the longest wait (us, file, line), and
/// (longest pick-up latency us, longest lock wait us, timed-out parks, longest sleep us).
pub type EmuFigures = (u64, u64, u64, u64, (u64, &'static str, u32), (u64, u64, u64, u64));

/// P-0: what the render thread did in a frame (`render_vk::emu::rt_stats`): microseconds by subsystem (other, ent, be, terrain, part, gui, sky, frame),
/// idle us, queue entries run, rendering-scope breaks, uploads in KiB, draw commands recorded.
pub type RtFigures = ([u64; 8], u64, u64, u64, u64, u64);
/// P-1: the render thread's streaming figures: microseconds and KiB staged, arena buffers made, KiB the growth copies moved.
pub type StreamFigures = (u64, u64, u64, u64, u64);

/// Whether the fog is measured from the eye rather than by depth when the GL context cannot say. On by default (`MC_VK_FOG_RADIAL=0` turns it
/// off): the original asks for `GL_EYE_RADIAL_NV` where the driver has `GL_NV_fog_distance`, which NVIDIA's do, and the oracle's screens were
/// captured on one (VK9: planar fog differs in the far third of the picture, radial matches at a mean of 0.12).
pub fn radial_fog() -> bool {
    use std::sync::OnceLock;
    static RADIAL: OnceLock<bool> = OnceLock::new();
    *RADIAL.get_or_init(|| std::env::var("MC_VK_FOG_RADIAL").map_or(true, |v| v.trim() != "0"))
}

/// Whether the Vulkan renderer draws into an offscreen target of exactly the asked size instead of the window's swapchain: a screenshot
/// run (`--screenshot`) or `MC_SCENE_FBO` (the oracle capture drew that scene offscreen), unless `MC_VK_WINDOW=1` asks for the swapchain
/// (tests of the window path with a screenshot at the end).
pub fn offscreen_wanted(screenshot: bool, scene_fbo: bool, window_env: Option<&str>) -> bool {
    (screenshot || scene_fbo) && window_env.map(str::trim) != Some("1")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshot_and_scene_runs_draw_offscreen_unless_the_window_is_asked_for() {
        assert!(offscreen_wanted(true, false, None));
        assert!(offscreen_wanted(false, true, None));
        assert!(offscreen_wanted(true, true, Some("0")));
        assert!(offscreen_wanted(true, false, Some("")));
        // a normal run has the window
        assert!(!offscreen_wanted(false, false, None));
        assert!(!offscreen_wanted(false, false, Some("1")));
        // MC_VK_WINDOW=1 keeps the swapchain for a screenshot run
        assert!(!offscreen_wanted(true, false, Some("1")));
        assert!(!offscreen_wanted(true, true, Some(" 1 ")));
    }
}

/// ATM-7: the camera's projection and model-view, the world direction of the light, its colour and its strength (`shafts_frame`).
pub type ShaftView<'a> = (&'a [f32; 16], &'a [f32; 16], [f32; 3], [f32; 3], f32);

#[cfg(feature = "vulkan")]
mod real {
    use super::*;
    use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
    use render_vk::terrain::Terrain;
    use crate::gfx_options::DrawPath;
    use crate::particles::vk_sink::{NativeParticleSink, NativeShared, SharedNative};
    use render_vk::particles::ParticlePass;
    use render_vk::{PresentWant, Renderer, RendererOptions};
    use std::sync::{Arc, Mutex, MutexGuard};

    /// The device of the running renderer, weakly (the F3's VRAM line polls its memory budget; a dead renderer shows nothing).
    static DEVICE: Mutex<Option<std::sync::Weak<render_vk::Device>>> = Mutex::new(None);

    /// The native terrain of the running Vulkan renderer (`init` makes it with `terrain_path=native`; `VkState::drop` lets go of it).
    static TERRAIN: Mutex<Option<Arc<Terrain>>> = Mutex::new(None);
    /// The native terrain is the one the world draws through (`terrain_path=native`; LIVE-GFX: the in-game screen changes it, the pass of an
    /// earlier native terrain stays as an idle world pass).
    static TERRAIN_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    /// The native particle pass is the one the particles draw through (`particle_path=native`).
    static PARTICLES_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    /// `sky_path=native` (the sky's display lists are merged when compiled, the clouds are built once per frame).
    static SKY_NATIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    /// The Vulkan renderer runs, so `fog_mode=curve` can be drawn (VK-FOG).
    static FOG_CURVE_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    /// The native particle pass (`particle_path=native`).
    static PARTICLES: Mutex<Option<SharedNative>> = Mutex::new(None);
    /// The emulator, whose work may run on a worker (`emu_thread`, which can change while the game runs): what [`push_current_normal`] queues on.
    static NORMAL_EMU: std::sync::OnceLock<Arc<render_vk::emu::Emu>> = std::sync::OnceLock::new();

    /// Counts the changes of `vk_vertex_palette` while the game runs (SOD-5): the terrain drops its sections when the vertex form changes, so the
    /// game meshes every section again (`Game::reload_renderers`).
    static VERTEX_PALETTE_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    /// How often `vk_vertex_palette` changed since the start.
    pub fn vertex_palette_generation() -> u64 {
        VERTEX_PALETTE_GEN.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Switches the terrain's vertex form (SOD-5) at once for the meshing workers (which form they make) and where the uploads are ordered for the
    /// terrain itself (the emulator's command stream: the uploads queued before it are dropped by it, the ones after it are in the new form).
    pub fn set_vertex_palette(t: &Arc<Terrain>, on: bool) {
        render_vk::terrain::vertex::set_palette_encoding(on);
        VERTEX_PALETTE_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let t = Arc::clone(t);
        match render_vk::emu::active() {
            Some(emu) => emu.in_stream(move |_| t.set_vertex_palette(on)),
            None => t.set_vertex_palette(on),
        }
    }

    /// Runs `f` on the terrain where the emulator's command stream is ordered (a frame boundary for the worker, which may be a frame behind the
    /// game thread), at once when there is no emulator.
    fn in_stream_or_now(t: &Arc<Terrain>, f: impl FnOnce(&Terrain) + Send + 'static) {
        let t = Arc::clone(t);
        match render_vk::emu::active() {
            Some(emu) => emu.in_stream(move |_| f(&t)),
            None => f(&t),
        }
    }

    /// `glGetFloatv(GL_CURRENT_NORMAL)` for a later [`pop_current_normal`], queued for the emulator's worker (no sync point) when there is
    /// one: true then, and the caller does not read the normal.
    pub fn push_current_normal() -> bool {
        NORMAL_EMU.get().filter(|e| e.threaded()).map(|e| e.push_current_normal()).is_some()
    }

    /// `glNormal3f` of what [`push_current_normal`] saved (only after it gave true).
    pub fn pop_current_normal() {
        if let Some(e) = NORMAL_EMU.get() {
            e.pop_current_normal();
        }
    }

    /// `MC_GFX_DIFF=entity_indirect` (SOD-16): the emulator draws bindless entity batches by one indirect call (or one draw per mesh) from the next
    /// batch on, at once instead of with the options a frame later.
    pub fn set_entity_indirect_now(on: bool) {
        if let Some(emu) = render_vk::emu::active() {
            emu.set_entity_indirect(on);
        }
    }

    /// (entity batches drawn, of them by one indirect call) since the start.
    pub fn entity_batch_counts() -> (u64, u64) {
        render_vk::entities::batch_counts()
    }

    /// `MC_GFX_DIFF=rd80_cpu3` (RD80-CPU-3): the cut-out pass takes the solid pass' culling list (on) or makes its own.
    pub fn set_share_op_list_now(on: bool) {
        render_vk::terrain::set_share_opaque_list(on);
    }

    /// (passes that took a list made for the pass before, 0).
    pub fn share_op_list_counts() -> (u64, u64) {
        (render_vk::terrain::shared_list_count(), 0)
    }

    /// `MC_GFX_DIFF=vk_dry_entities_sink` (SOD-17): the sink on or off from the next hidden entity on.
    pub fn set_dry_sink_now(on: bool) {
        render_vk::emu::dry::set_enabled(on);
    }

    /// (GL calls the dry sink collected, runs it handed to the emulator) since the start.
    pub fn dry_sink_counts() -> (u64, u64) {
        render_vk::emu::dry::counts()
    }

    /// `MC_GFX_DIFF=vk_native_model_walk` (SOD-18): the model walk's ops batched or queued one by one from the next region on.
    pub fn set_model_walk_now(on: bool) {
        render_vk::entities::walk::set_enabled(on);
    }

    /// (region ops handed over in batches, batches) since the start.
    pub fn model_walk_counts() -> (u64, u64) {
        render_vk::entities::walk::counts()
    }

    /// `MC_GFX_DIFF=vk_gpu_pose` (E2): the part matrices of the next regions are made by the GPU (on) or by the emulator thread (off).
    pub fn set_gpu_pose_now(on: bool) {
        render_vk::entities::pose::set_request(on);
    }

    /// (parts drawn with their matrices made by the GPU, the same) since the start.
    pub fn gpu_pose_counts() -> (u64, u64) {
        let n = render_vk::entities::pose::tagged_parts();
        (n, n)
    }

    /// `MC_GFX_DIFF=vk_cached_clouds` (SOD-20): the fancy clouds are drawn from the cached mesh (on) or as the tesselator batch of every frame (off).
    pub fn set_cached_clouds_now(on: bool) {
        // (`MC_EMU_CLOUD_CACHE=0|1`, the bench tools' variable, wins: a control run draws both frames the same way)
        render_vk::emu::cloud::set_request(on);
    }

    /// (cloud passes drawn through the emulator's cloud path, of them from the cached mesh) since the start.
    pub fn cloud_counts() -> (u64, u64) {
        render_vk::emu::cloud::counts()
    }

    /// The fancy clouds are drawn from the cached mesh (`vk_cached_clouds`, with the emulator running).
    pub fn cached_clouds() -> bool {
        render_vk::emu::cloud::enabled() && NORMAL_EMU.get().is_some()
    }

    /// One pass of the fancy clouds from the cached mesh (`sky_render`): the height `var12`, the scroll `var22` / `var23`, the texture offset
    /// `var37` / `var39` and the cloud colour. Only after [`cached_clouds`] gave true.
    pub fn cloud_pass(y: f32, scroll: [f32; 2], uv: [f32; 2], rgb: [f32; 3]) {
        if let Some(e) = NORMAL_EMU.get() {
            e.cloud_draw(render_vk::emu::cloud::CloudParams::new(y, scroll, uv, rgb), render_gl::emu_tag::get() as usize);
        }
    }

    /// `MC_GFX_DIFF=vk_sky_after_opaque` (SOD-22): the sky after the opaque terrain (on) or before it, as the original orders it (off), from the next frame on.
    pub fn set_sky_after_opaque_now(on: bool) {
        render_vk::emu::sky::set_request(on);
    }

    /// Skies drawn after the opaque terrain since the start.
    pub fn sky_late_count() -> u64 {
        render_vk::emu::sky::late_count()
    }

    /// `MC_GFX_DIFF=vk_early_alpha` (PERF-RAIN): draws with the alpha test GREATER / GEQUAL test colour x texture 0 alpha before the lightmap lookup (on) or after it (off).
    pub fn set_early_alpha_now(on: bool) {
        render_vk::emu::state::set_early_alpha(on);
    }

    /// RENDER-AUDIT self-check (`chunk_audit`): the terrain audit's mode from the next frame on.
    pub fn set_chunk_audit(mode: crate::gfx_options::ChunkAudit) {
        use crate::gfx_options::ChunkAudit;
        use render_vk::terrain::audit::Mode;
        render_vk::terrain::audit::set_mode(match mode {
            ChunkAudit::Off => Mode::Off,
            ChunkAudit::Light => Mode::Light,
            ChunkAudit::Full => Mode::Full,
        });
    }

    /// PIPELINE-CACHE (`vk_pipeline_cache`): whether the cache file is read (at the next device) and written (at the next save: after the first minute and at exit).
    pub fn set_pipeline_cache(on: bool) {
        render_vk::pipeline_cache::set_enabled(on);
    }

    /// Draws that carried the early alpha test since the start.
    pub fn early_alpha_count() -> u64 {
        render_vk::emu::state::early_alpha_draws()
    }

    /// The sky may be drawn after the opaque terrain (`vk_sky_after_opaque`, with the emulator running); the caller still checks that nothing
    /// between the two reads the colour.
    pub fn sky_after_opaque() -> bool {
        render_vk::emu::sky::enabled() && NORMAL_EMU.get().is_some()
    }

    /// The sky's draws that follow have the viewport's depth range `[0, 0]` (`on`), until the call that ends it. Only after [`sky_after_opaque`] gave true.
    pub fn sky_depth_flat(on: bool) {
        if let Some(e) = NORMAL_EMU.get() {
            e.sky_depth_flat(on, render_gl::emu_tag::get() as usize);
        }
    }

    /// A hidden entity's renderer starts (`entity_model::with_dry`): its GL calls are collected until [`dry_end`] (every call is paired).
    pub fn dry_begin() {
        if let Some(e) = NORMAL_EMU.get() {
            e.dry_begin();
        }
    }

    /// The hidden entity's renderer ends: what it changes goes to the emulator.
    pub fn dry_end() {
        if let Some(e) = NORMAL_EMU.get() {
            e.dry_end();
        }
    }

    /// The GL calls of the model code are being collected (the native matrix regions are plain GL calls then).
    pub fn dry_sink_active() -> bool {
        render_vk::emu::dry::active()
    }

    /// The F3 lines about the native terrain's last frame (VK10); none while the GL renderer runs or `terrain_path=emulated`.
    /// The F3 line `VRAM: used/budget MB (n%)` (PKG-E; `VK_EXT_memory_budget`, polled at most once a second); `None` without a Vulkan device or the extension.
    pub fn vram_line() -> Option<String> {
        let dev = DEVICE.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.upgrade()?;
        let b = dev.memory_budget()?;
        Some(crate::debug_info::vram_text(b.used, b.budget))
    }

    pub fn terrain_f3_lines() -> Vec<String> {
        if !terrain_active() {
            return Vec::new();
        }
        match TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            // (with `emu_thread` the worker records the passes, maybe in the middle of a frame now: the last frame it ended, EMU-RT2)
            Some(t) if render_vk::emu::active_threaded() => t.ended_frame_stats().f3_lines().to_vec(),
            Some(t) => t.stats().f3_lines().to_vec(),
            None => Vec::new(),
        }
    }

    /// The ordered translucent pass (`vk_gpu_translucent`, SOD-7) on or off, whatever the options say (the `MC_GFX_DIFF` / `MC_GFX_BENCH` harness).
    /// False without a native terrain.
    pub fn set_gpu_translucent(on: bool) -> bool {
        match TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            Some(t) => {
                t.set_gpu_translucent(on);
                true
            }
            None => false,
        }
    }

    /// What the native terrain's passes of the last frame that ended cost the recording thread (microseconds, culling dispatches included) and how many
    /// draw calls and indirect commands they made (the frame log's `#terrain_record_us` / `#terrain_calls` / `#terrain_cmds`; the commands are
    /// counted by the CPU draw path only, with `gpu_culling` on the GPU makes them and the figure is 0).
    pub fn terrain_frame_figures() -> Option<(u64, u64, u64)> {
        let t = TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
        let s = if render_vk::emu::active_threaded() { t.ended_frame_stats() } else { t.stats() };
        Some((u64::from(s.frame.record_us), u64::from(s.frame.calls), u64::from(s.frame.commands)))
    }

    /// CLI-CPU-SMALL (measure only): the draw calls of the last frame that ended by pass kind: the opaque layer, the blended translucent (water) layer, and
    /// its depth-only twin (the frame log's `#terrain_calls_opaque` / `#terrain_calls_water` / `#terrain_calls_water_depth`).
    pub fn terrain_pass_calls() -> Option<(u64, u64, u64)> {
        let t = TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
        let s = if render_vk::emu::active_threaded() { t.ended_frame_stats() } else { t.stats() };
        Some((u64::from(s.frame.opaque_calls), u64::from(s.frame.translucent_calls), u64::from(s.frame.translucent_depth_calls)))
    }

    /// Sections the blended translucent passes listed since the start, and those whose commands the GPU made in the game's order.
    pub fn translucent_totals() -> (u64, u64) {
        match TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            Some(t) => {
                let s = if render_vk::emu::active_threaded() { t.ended_frame_stats() } else { t.stats() };
                (s.total_translucent_sections, s.total_ordered_sections)
            }
            None => (0, 0),
        }
    }

    /// The opaque terrain's nearest-first order (`vk_opaque_front_to_back`, SOD-15) on or off, whatever the options say (the `MC_GFX_DIFF` / `MC_GFX_BENCH`
    /// harness). False without a native terrain.
    pub fn set_front_to_back(on: bool) -> bool {
        match TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            Some(t) => {
                t.set_front_to_back(on);
                true
            }
            None => false,
        }
    }

    /// The two-phase occlusion culling (`vk_gpu_occlusion`) forced on (every opaque pass, whatever it hides) or off, whatever the options say (the
    /// `MC_GFX_DIFF` / `MC_GFX_BENCH` harness). False without a native terrain.
    pub fn set_gpu_occlusion(on: bool) -> bool {
        match TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            Some(t) => {
                t.set_occlusion(if on { render_vk::terrain::OcclusionMode::Always } else { render_vk::terrain::OcclusionMode::Off });
                true
            }
            None => false,
        }
    }

    /// `vk_gpu_occlusion` as the options say it, unless `MC_VK_TERRAIN_OCCLUSION` (`0`, `1` = while it hides enough, `always`) is set.
    fn apply_occlusion(t: &render_vk::terrain::Terrain, on: bool) {
        let mode = render_vk::terrain::OcclusionMode::from_env().unwrap_or(if on { render_vk::terrain::OcclusionMode::Auto } else { render_vk::terrain::OcclusionMode::Off });
        t.set_occlusion(mode);
    }

    /// Sections the occlusion culling tested as candidates since the start, and those it found hidden.
    pub fn occlusion_totals() -> (u64, u64) {
        match TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            Some(t) => {
                let s = if render_vk::emu::active_threaded() { t.ended_frame_stats() } else { t.stats() };
                (s.occ.candidates, s.occ.candidates.saturating_sub(s.occ.visible))
            }
            None => (0, 0),
        }
    }

    /// Regions the GPU-made opaque passes drew since the start, and those drawn nearest first.
    pub fn front_to_back_totals() -> (u64, u64) {
        match TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            Some(t) => {
                let s = if render_vk::emu::active_threaded() { t.ended_frame_stats() } else { t.stats() };
                (s.total_opaque_regions, s.total_sorted_regions)
            }
            None => (0, 0),
        }
    }

    /// Counts the changes of `vk_solid_split` while the game runs (SOD-10): the meshing workers sort the solid quads into their own buckets from the change on, so
    /// the game meshes every section again (`Game::reload_renderers`) to have all of them in the form the option names.
    static SOLID_SPLIT_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    /// The device is an integrated GPU (`MC_VK_IGPU=0|1` overrides it, for stand-in measurements on a discrete card): the sampled
    /// per-pass GPU timestamps follow it (IGPU-VULKAN-AUDIT I-1, I-3).
    static INTEGRATED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    /// PT22 KEEP: the device is a discrete GPU with a resizable BAR (a device-local window over 256 MiB): the LOD retain budget's top tier.
    static LARGE_VRAM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    /// The LOD retain tier of the device: 0 integrated, 1 discrete, 2 discrete with a resizable BAR (`lod_render::retain_tier_mb`).
    pub fn lod_retain_tier() -> u8 {
        if integrated_gpu() {
            0
        } else if LARGE_VRAM.load(std::sync::atomic::Ordering::Relaxed) {
            2
        } else {
            1
        }
    }

    /// Whether the device counts as an integrated GPU.
    pub fn integrated_gpu() -> bool {
        INTEGRATED.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// `vk_solid_split` as the game resolves it: an explicit `on` / `off` wins, `auto` is the graphics card test's pick (the tier rule in `gpu_tiers.rs`).
    fn solid_split_on(o: crate::gfx_options::SolidSplit) -> bool {
        o.resolve(crate::gpu_bench::word("vk_solid_split", "auto") == "on")
    }

    /// How often `vk_solid_split` changed since the start.
    pub fn solid_split_generation() -> u64 {
        SOLID_SPLIT_GEN.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The solid quads' own pass (`vk_solid_split`, SOD-10) on or off, whatever the options say (the `MC_GFX_DIFF` / `MC_GFX_BENCH` harness; the game meshes
    /// the sections again). False without a native terrain.
    pub fn set_solid_split(on: bool) -> bool {
        match TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            Some(t) => {
                set_solid_split_of(&t, on);
                true
            }
            None => false,
        }
    }

    /// `chunk_fade_*` (FADE-IN) to the native terrain: none (0 s; user 2026-11-25: the Fade In switch is the LOD terrain's, real chunks never dither or fade).
    fn apply_fade(t: &Arc<Terrain>, o: crate::chunk_fade::FadeOptions) {
        t.set_fade(o.native_seconds());
        t.set_fade_hold(None);
    }

    /// `shine_emissive` / `shine_glow` (SHINE) to the terrain: the share of the glowing texels' brightness that leaves the lightmap (0 = none, the shader is then
    /// the one it always was).
    fn apply_glow(t: &Arc<Terrain>, o: crate::shine::ShineOptions) {
        t.set_glow(o.strength());
        // HDR: the emissive texels' lift above paper white (fixed for the run: only with the HDR frame)
        t.set_hdr_gain(if crate::hdr::active() { crate::hdr::TERRAIN_GAIN } else { 0 });
    }

    /// `hdr_paper_white` / `hdr_max_nits` (HDR) to the renderer's encoding pass and the swapchain's metadata.
    fn apply_hdr_params(r: &mut Renderer, o: crate::hdr::HdrOptions) {
        let (paper_white, max_nits) = o.nits();
        r.set_hdr_params(render_vk::hdr::HdrParams { paper_white, max_nits, gamma22: o.gamma22, calib: None });
    }

    fn set_solid_split_of(t: &Arc<Terrain>, on: bool) {
        t.set_solid_split(on);
        SOLID_SPLIT_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    /// Quads uploaded to the opaque layer since the start, and those of them in the solid buckets.
    pub fn solid_split_totals() -> (u64, u64) {
        match TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            Some(t) => {
                let s = if render_vk::emu::active_threaded() { t.ended_frame_stats() } else { t.stats() };
                (s.total_opaque_quads, s.total_solid_quads)
            }
            None => (0, 0),
        }
    }

    /// The camera's matrices taken on the emulator's side for the native terrain's next passes (`Emu::snapshot_camera`, EMU-RT2); false
    /// without an emulator (the caller reads them with `glGetFloatv`).
    pub fn snapshot_camera() -> bool {
        render_vk::emu::snapshot_camera()
    }

    /// The native terrain of the running Vulkan renderer (LOD L3 reaches the distant-terrain pass through it).
    pub fn terrain_handle() -> Option<Arc<Terrain>> {
        TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Whether the world draws through the native terrain now (the Vulkan renderer with `terrain_path=native`).
    pub fn terrain_active() -> bool {
        TERRAIN_ON.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Render Scale (LOWEND-2): whether the emulator runs, so the world can be drawn into a smaller target.
    pub fn world_scale_available() -> bool {
        render_vk::emu::active().is_some()
    }

    /// Whether the Vulkan renderer's emulator draws the game's GL calls (false: the OpenGL renderer, which keeps vanilla's draw-time uploads).
    pub fn emu_active() -> bool {
        render_vk::emu::active().is_some()
    }

    /// Render Scale: the frame draws into the world target (`percent` per cent of the window) from this point of the GL stream until [`world_end`].
    /// `taau`: the temporal upscaler draws the world (AA-2; it replaces `aa`).
    /// `shafts` (ATM-7): the light shafts are drawn on the world when it ends, so the world target is in even at 100 % with no anti-aliasing.
    pub fn world_begin(percent: u8, aa: crate::aa_options::AaOption, taau: bool, shafts: bool) {
        let mode = if taau { render_vk::post::AaMode::Taau } else { aa.mode() };
        render_vk::emu::world_target::world_begin_with(u32::from(percent), mode, shafts);
    }

    /// ATM-7 (not vanilla): the light shafts of the frame being drawn, queued at this point of the GL stream: `view` is the camera's projection and
    /// model-view, the world direction of the light, its colour and its strength (0..1). Returns whether anything will be drawn (the light is in front of
    /// the camera and near the picture, and not too faint); `None` or a light that does not show clears the frame's request.
    pub fn shafts_frame(view: Option<super::ShaftView<'_>>) -> bool {
        let params = view.and_then(|(proj, mv, dir, color, strength)| render_vk::post::shafts::frame(proj, mv, dir, color, strength));
        render_vk::emu::world_target::shafts_frame(params);
        params.is_some()
    }

    /// TAAU: the jitter (in pixels of the world target) of frame `frame` at `percent` per cent of a `display`-sized window, and the same in clip space.
    pub fn taau_jitter(frame: u64, percent: u8, display: (i32, i32)) -> ([f32; 2], [f32; 2]) {
        let p = u32::from(percent);
        let size = render_vk::emu::world_target::world_extent((display.0.max(1) as u32, display.1.max(1) as u32), p);
        let j = render_vk::emu::taau::jitter(frame, p);
        (j, render_vk::emu::taau::jitter_ndc(j, size))
    }

    /// TAAU: the screen rectangles (uv: x0, y0, x1, y1, y down) of the entities of the frame being drawn, where the history is not used.
    pub fn taau_dynamic(rects: Vec<[f32; 12]>) {
        render_vk::emu::world_target::taau_dynamic(rects);
    }

    /// TAAU: `proj` moved by the jitter `ndc` (`T * P`), for the passes that take the projection as a value.
    pub fn taau_jitter_projection(proj: &[f32; 16], ndc: [f32; 2]) -> [f32; 16] {
        render_vk::emu::taau::jitter_projection(proj, ndc)
    }

    /// TAAU: the world camera of the frame being drawn (unjittered projection, model-view, the camera's position), the jitter in the projection
    /// (world-target pixels), the sharpening (per cent) and whether the game saw a camera cut; queued at this point of the GL stream.
    pub fn taau_camera(proj: [f32; 16], mv: [f32; 16], pos: [f64; 3], jitter: [f32; 2], sharpness: u8, cut: bool) {
        render_vk::emu::world_target::taau_camera(render_vk::emu::taau::TaauFrame {
            camera: render_vk::emu::taau::CameraFrame { proj, mv, pos },
            jitter,
            sharpness: f32::from(sharpness.min(100)) / 100.0,
            cut,
        });
    }

    /// Render Scale: the world target is stretched over the frame (`upscaler` as `render_scale::upscaler`; `sharpness` per cent for Sharp Bilinear
    /// and FSR 1) and the GUI is drawn on the frame itself after it. `taau` is not a stretch of its own: a frame it could not resolve is bilinear.
    pub fn world_end(upscaler: u8, sharpness: u8) {
        use crate::render_scale::{FSR, SHARP};
        use render_vk::emu::world_target::Upscaler;
        let sharpness = sharpness.min(100);
        let u = match upscaler {
            0 => Upscaler::Nearest,
            SHARP => Upscaler::SharpBilinear(sharpness),
            FSR => Upscaler::Fsr(sharpness),
            _ => Upscaler::Bilinear,
        };
        render_vk::emu::world_target::world_end(u);
    }

    /// Whether the particles draw through the native pass now.
    pub fn particles_native() -> bool {
        PARTICLES_ON.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Whether `sky_path=native` is in use now.
    pub fn sky_native() -> bool {
        SKY_NATIVE.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Whether the renderer draws the custom fog curve: the Vulkan renderer is running (VK-FOG).
    pub fn fog_curve_active() -> bool {
        FOG_CURVE_ACTIVE.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// LIVE-GFX: `mipmap_levels` / `anisotropic` changed while the game runs. The native terrain's sampler follows at the next frame; true when there
    /// is a native terrain and its filter changed (the caller then uploads the atlas again, with the chain it wants now). False for the GL renderer
    /// and `terrain_path=emulated` (the display lists have no mip chain).
    pub fn set_terrain_filter(mip: crate::mip_options::MipOptions) -> bool {
        let Some(t) = TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return false };
        let filter = render_vk::terrain::TerrainFilter { mip_levels: u32::from(mip.levels), anisotropy: u32::from(mip.effective_anisotropy()) };
        let changed = t.set_filter(filter);
        if changed {
            eprintln!(
                "[client] terrain mipmaps now: {} level(s), anisotropic filtering {}",
                mip.levels,
                if mip.effective_anisotropy() == 0 { "off".to_string() } else { format!("{}x", mip.effective_anisotropy()) }
            );
        }
        changed
    }

    /// (mip levels, anisotropy) the native terrain's sampler is made for: what its atlas is fed with. (0, 0) without a native terrain.
    pub fn terrain_filter_key() -> (u8, u8) {
        match TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            Some(t) => {
                let f = t.filter();
                (f.mip_levels as u8, if f.mip_levels == 0 { 0 } else { f.anisotropy as u8 })
            }
            None => (0, 0),
        }
    }

    /// The in-game fog curve editor changed the curve: the shaders read the new points from the next frame on (VK-UI). Without a running
    /// Vulkan renderer there is nothing to tell.
    pub fn apply_fog_curve(points: &[(f32, f32)]) {
        if !fog_curve_active() {
            return;
        }
        match render_vk::fog_curve::Curve::new(points) {
            Some(c) => render_vk::fog_curve::set(Some(c)),
            None => eprintln!("[client] the fog curve {points:?} is not a valid curve, the shaders keep the old one"),
        }
    }

    /// ATM-4 (not vanilla): the biome atmosphere's Full fog for the frame being recorded: the haze, the camera and the noise's drift become the shaders' block
    /// (`render_vk::atmos`), set at this point of the emulator's command stream, so the passes recorded after it draw with it and the ones before do not (the
    /// worker may still be replaying the last frame). `None` (no haze at the camera, the tier off) clears it: every shader then skips the part.
    pub fn set_atmos(frame: Option<&crate::atmos_client::FullFrame>) {
        let block = frame.map(|f| {
            let h = render_vk::atmos::Haze {
                color: f.fog.color,
                density: f.fog.density,
                base_y: f.fog.base_y,
                falloff: f.fog.falloff,
                start: f.fog.start,
                max_opacity: f.fog.max_opacity,
                noise_amount: f.fog.noise_amount,
                noise_scale: f.fog.noise_scale,
            };
            render_vk::atmos::AtmosUniform::build(&h, &render_vk::atmos::View { cam: f.cam, drift: f.drift, modelview: f.modelview, dither: true })
        });
        if !render_vk::emu::in_stream(move |_| render_vk::atmos::set_current(block)) {
            render_vk::atmos::set_current(block);
        }
    }

    /// The `TerrainSink` of the Vulkan renderer, or None while the GL renderer runs or `terrain_path=emulated` (the display lists).
    pub fn terrain_sink() -> Option<Box<dyn crate::terrain_sink::TerrainSink>> {
        if !terrain_active() {
            return None;
        }
        let t = TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
        Some(Box::new(crate::vk_terrain::VkTerrainSink::new(t)))
    }

    /// `Ctx::reload_resources` ran: the particle textures of the packs are loaded again at their next use.
    pub fn resources_reloaded() {
        if let Some(p) = PARTICLES.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            crate::particles::vk_sink::forget_textures(&p);
        }
    }

    /// The `ParticleSink` of the Vulkan renderer, or None while the GL renderer runs or `particle_path=emulated`.
    pub fn particle_sink() -> Option<Box<dyn crate::particles::sink::ParticleSink>> {
        if !particles_native() {
            return None;
        }
        let shared = PARTICLES.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
        // (the native terrain's atlas follows the animated sprites only while the terrain is the one in use)
        let terrain = if terrain_active() { TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone() } else { None };
        Some(Box::new(NativeParticleSink::new(shared, terrain)))
    }

    pub struct VkState {
        window: Window,
        /// `None` only while dropping (the renderer goes before the totals are printed).
        renderer: Option<Arc<Mutex<Renderer>>>,
        offscreen: bool,
        /// The last `begin_frame` gave no frame.
        skipped: std::sync::atomic::AtomicBool,
        counters: Arc<render_vk::instance::Counters>,
        validation: bool,
        /// The emulator. With `emu_thread`'s render thread (EMU-RT, [`render_vk::emu::Emu::pipelined`]; it can change while the game runs) the emulator's
        /// worker begins, submits and presents the frames, and the main thread queues them.
        emu: Option<Arc<render_vk::emu::Emu>>,
        /// The renderer's GPU time counter (`MC_GPU_TIMER`), read without its lock.
        gpu_us: Arc<std::sync::atomic::AtomicU64>,
        /// LIVE-GFX: the options the backend's paths are set up for ([`VkState::apply_options`] looks again when `gfx_options::current` is another).
        applied: Mutex<Arc<crate::gfx_options::GfxOptions>>,
    }

    /// Makes the window and the renderer: a surface and swapchain for the window, or one offscreen target of `size` for a screenshot run
    /// (`offscreen`; the window still exists, the target is the picture). Registers the GL stub. Any error means "start GL instead".
    pub fn init(
        event_loop: &ActiveEventLoop,
        attrs: WindowAttributes,
        size: (u32, u32),
        offscreen: bool,
        uncapped: bool,
    ) -> Result<VkState, String> {
        let window = event_loop.create_window(attrs).map_err(|e| format!("could not create the window: {e}"))?;
        // PIPELINE-CACHE: the file lives in the game directory's `cache` (`vk_pipeline_cache`; `MC_VK_PIPELINE_CACHE_DIR` names another directory: a bench keeps
        // the cache across runs that each get a fresh game directory); read when the device is made
        let cache_dir = std::env::var_os("MC_VK_PIPELINE_CACHE_DIR").map_or_else(|| std::path::PathBuf::from("cache"), std::path::PathBuf::from);
        render_vk::pipeline_cache::configure(Some(cache_dir), crate::gfx_options::get().vk_pipeline_cache);
        let options = RendererOptions {
            validation: std::env::var("MC_VK_VALIDATION").is_ok_and(|v| v.trim() == "1"),
            // (PERF-FLIGHT-1104: the flight recorder keeps the GPU time of each frame; two timestamp queries a frame)
            gpu_timer: std::env::var_os("MC_GPU_TIMER").is_some() || (!offscreen && crate::flight::enabled()),
            want: PresentWant::from_flags(true, uncapped),
            // HDR (`hdr`, docs/extensions/hdr/PLAN.md; a window only): the renderer takes it when the surface offers an HDR colour space
            hdr: !offscreen && crate::gfx_options::get().hdr.on,
        };
        // (GP-0: the per-pass GPU times ride on the same timestamps: a pair round each native pass, no extra flush)
        render_vk::emu::gpass::set_enabled(options.gpu_timer);
        let renderer = if offscreen {
            Renderer::new_offscreen(size.0.max(1), size.1.max(1), &options)
        } else {
            let display = window.display_handle().map_err(|e| e.to_string())?.as_raw();
            let handle = window.window_handle().map_err(|e| e.to_string())?.as_raw();
            let inner = window.inner_size();
            Renderer::new_windowed(display, handle, (inner.width, inner.height), &options)
        }
        .map_err(|e| e.to_string())?;
        let counters = renderer.device().instance().counters();
        let info = renderer.info();
        INTEGRATED.store(
            std::env::var("MC_VK_IGPU").ok().and_then(|v| match v.trim() {
                "1" => Some(true),
                "0" => Some(false),
                _ => None,
            }).unwrap_or(renderer.device().instance().caps().integrated),
            std::sync::atomic::Ordering::Relaxed,
        );
        LARGE_VRAM.store(renderer.device().instance().caps().memory.rebar, std::sync::atomic::Ordering::Relaxed);
        // IGPU-VULKAN-AUDIT I-3: every timestamp stalls an integrated GPU's command streamer; there the per-pass marks are written one frame in 16
        // (the frame pair stays; `MC_GPU_TIMER`, the gate's variable, keeps every mark)
        // (`MC_GPU_SAMPLE=<n>` picks the period whatever the device is: bench A/Bs on a discrete card; 0 and 1 write every frame)
        if let Some(n) = std::env::var("MC_GPU_SAMPLE").ok().and_then(|v| v.trim().parse::<u64>().ok()) {
            render_vk::emu::gpass::set_sample_every(n);
        } else if integrated_gpu() && std::env::var_os("MC_GPU_TIMER").is_none() {
            render_vk::emu::gpass::set_sample_every(16);
        }
        // the device's name, for the modern F3 (`bp_modern_f3`)
        crate::debug_info::set_gpu("", &info.device_name, "Vulkan");
        *DEVICE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::downgrade(renderer.device()));
        // (ATM-2: the biome atmosphere's `auto` quality follows the device type until the micro-bench exists)
        crate::atmos_client::set_device_type(&renderer.device().instance().caps().device_type);
        eprintln!(
            "[client] Vulkan renderer: {} ({}), {}x{} {:?}, {} frames in flight{}{}",
            info.device_name,
            if info.windowed { "window" } else { "offscreen target" },
            info.extent.0,
            info.extent.1,
            info.format,
            info.frames_in_flight,
            info.present_mode.map_or(String::new(), |m| format!(", present mode {m:?}, {} images", info.image_count)),
            if options.validation { ", validation on" } else { "" },
        );
        // GPU-MICROBENCH (MB-2): the one-time test of the card, before the first frame and before anything else owns the queue (the terrain and the emulator
        // come below). `MC_GPU_BENCH=0` skips it; a start with a complete entry in gpu-profile.txt does no GPU work.
        {
            let monitor = window.current_monitor().or_else(|| window.primary_monitor()).map(|m| (m.size().width, m.size().height)).filter(|(w, h)| *w > 0 && *h > 0).unwrap_or((info.extent.0.max(1), info.extent.1.max(1)));
            crate::gpu_bench::start_on_device(renderer.device(), monitor);
        }
        let mut renderer = renderer;
        // HDR: the frame is the RGBA16F frame for the whole run (the terrain's lift and the marked light sources follow it), the sliders now
        crate::hdr::set_active(renderer.hdr_output().is_some());
        if crate::hdr::active() {
            apply_hdr_params(&mut renderer, crate::gfx_options::get().hdr);
        }
        // `MC_VK_CLEAR=rrggbb`: clear to this colour whatever the game asks for, so a test can tell the drawn pixels from the clear
        if let Some(c) = std::env::var("MC_VK_CLEAR").ok().and_then(|v| u32::from_str_radix(v.trim(), 16).ok()) {
            renderer.set_clear_override(Some([(c >> 16 & 255) as f32 / 255.0, (c >> 8 & 255) as f32 / 255.0, (c & 255) as f32 / 255.0, 1.0]));
        }
        // the native paths (VK7b): their sinks draw inside the emulator's frame; the renderer's world pass only brackets the terrain's frames
        let paths = crate::gfx_options::get();
        // `vk_tier` (M0): the emulator made at `register` below reads it (`MC_VK_TIER`, the bench tools' variable, wins)
        render_vk::caps::set_tier_request(match paths.vk_tier {
            crate::gfx_options::VkTier::Auto => render_vk::TierRequest::Auto,
            crate::gfx_options::VkTier::Baseline => render_vk::TierRequest::Baseline,
            crate::gfx_options::VkTier::Modern => render_vk::TierRequest::Modern,
        });
        if paths.terrain_path == DrawPath::Native {
            // `mipmap_levels` and `anisotropic` (F5): the atlas gets a mip chain and the terrain's sampler filters between its levels
            let mip = paths.mip;
            let filter = render_vk::terrain::TerrainFilter { mip_levels: u32::from(mip.levels), anisotropy: u32::from(mip.effective_anisotropy()) };
            let terrain = Arc::new(Terrain::with_filter(renderer.device().clone(), filter).map_err(|e| format!("the native terrain: {e}"))?);
            if mip.on() {
                eprintln!(
                    "[client] terrain mipmaps: {} level(s), anisotropic filtering {}",
                    mip.levels,
                    if mip.effective_anisotropy() == 0 { "off".to_string() } else { format!("{}x", terrain.anisotropy_in_use() as u32) }
                );
            }

            // `gpu_culling` (VK11): the compute pass makes the opaque draw lists (the environment variable of the bench tools, `MC_VK_TERRAIN_GPU`, wins)
            if std::env::var_os("MC_VK_TERRAIN_GPU").is_none() {
                terrain.set_gpu_culling(paths.gpu_culling);
            }
            // `vk_watertight_seams` (SOD-6b): the vertices are placed seam-exact
            terrain.set_watertight(paths.vk_watertight_seams);
            // `chunk_fade_*` (FADE-IN): new sections fade in out of the fog
            apply_fade(&terrain, paths.chunk_fade);
            apply_glow(&terrain, paths.shine);
            // `vk_gpu_translucent` (SOD-7): the blended pass in the game's order on the GPU (the environment variable of the bench tools wins)
            if std::env::var_os("MC_VK_TERRAIN_GPU_TRANSLUCENT").is_none() {
                terrain.set_gpu_translucent(paths.vk_gpu_translucent);
            }
            // `vk_opaque_front_to_back` (SOD-15): the opaque regions nearest first (the environment variable of the bench tools wins)
            if std::env::var_os("MC_VK_TERRAIN_FRONT_TO_BACK").is_none() {
                terrain.set_front_to_back(paths.vk_opaque_front_to_back);
            }
            // `vk_solid_split` (SOD-10): the solid quads without the alpha test (the environment variable of the bench tools wins)
            if std::env::var_os("MC_VK_TERRAIN_SOLID_SPLIT").is_none() {
                terrain.set_solid_split(solid_split_on(paths.vk_solid_split));
            }
            // `vk_gpu_occlusion`: the two-phase occlusion culling of the opaque terrain (`MC_VK_TERRAIN_OCCLUSION=0|1|always` wins)
            apply_occlusion(&terrain, paths.vk_gpu_occlusion);
            // `vk_vertex_palette` (SOD-5): the sections are uploaded as 16-byte palette vertices (nothing is uploaded yet)
            terrain.set_vertex_palette(paths.vk_vertex_palette);
            if paths.gpu_culling && !terrain.gpu_culling_active() {
                eprintln!("[client] gpu_culling is on but the device lacks drawIndirectCount: the CPU draw lists are used");
            }
            if paths.vk_gpu_translucent && !terrain.gpu_translucent_active() {
                eprintln!("[client] vk_gpu_translucent is on but the device lacks drawIndirectCount: the CPU draw lists are used");
            }
            renderer.set_world_pass(terrain.clone());
            *TERRAIN.lock().unwrap_or_else(|e| e.into_inner()) = Some(terrain);
            TERRAIN_ON.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if paths.particle_path == DrawPath::Native {
            let pass = ParticlePass::new(renderer.device(), renderer.color_format(), render_vk::frame::DEPTH_FORMAT, renderer.frames_in_flight())
                .map_err(|e| format!("the native particles: {e}"))?;
            *PARTICLES.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(NativeShared::new(pass)));
            PARTICLES_ON.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        // `gui_path` / `sky_path` (N2 / N5): the merged draws of the emulator made at `register` below (`MC_EMU_MERGE_*`, the bench tools'
        // variables, win)
        render_vk::emu::set_merge_request(paths.gui_path == DrawPath::Native, paths.sky_path == DrawPath::Native);
        // `emu_thread` (EP2): the emulator's work on a worker thread (`MC_EMU_THREAD`, the bench tools' variable, wins)
        render_vk::emu::set_thread_request(paths.emu_thread);
        // `entity_indirect` (SOD-16): a bindless entity batch is one indirect draw (`MC_EMU_ENTITY_INDIRECT`, the bench tools' variable, wins)
        render_vk::emu::set_entity_indirect_request(paths.entity_indirect);
        // `vk_dry_entities_sink` (SOD-17): a hidden entity's GL calls are collected, the emulator gets the net state (`MC_EMU_DRY_SINK` wins)
        render_vk::emu::dry::set_request(paths.vk_dry_entities_sink);
        // `vk_native_model_walk` (SOD-18): the model code's matrix ops reach the worker in batches (`MC_EMU_MODEL_WALK` wins)
        render_vk::entities::walk::set_request(paths.vk_native_model_walk);
        // `vk_gpu_pose` (E2): the part matrices made by a compute pass before the frame's draws (`MC_EMU_GPU_POSE` wins)
        render_vk::entities::pose::set_request(paths.vk_gpu_pose);
        // `vk_cached_clouds` (SOD-20): the fancy clouds from a cached mesh, the scroll in the vertex shader (`MC_EMU_CLOUD_CACHE` wins)
        render_vk::emu::cloud::set_request(paths.vk_cached_clouds);
        // `vk_sky_after_opaque` (SOD-22): the sky after the opaque terrain, where depth and colour allow it (`MC_EMU_SKY_LATE` wins)
        render_vk::emu::sky::set_request(paths.vk_sky_after_opaque);
        // `vk_early_alpha` (PERF-RAIN): the alpha test before the lightmap lookup (`MC_EMU_EARLY_ALPHA` wins)
        render_vk::emu::state::set_early_alpha(paths.vk_early_alpha);
        crate::sky_render::set_native_clouds(paths.sky_path == DrawPath::Native);
        SKY_NATIVE.store(paths.sky_path == DrawPath::Native, std::sync::atomic::Ordering::Relaxed);
        let gpu_us = renderer.gpu_us_counter();
        let renderer = Arc::new(Mutex::new(renderer));
        if !render_vk::gl_stub::register(renderer.clone()) {
            return Err("a GL backend is registered already".to_string());
        }
        // the custom fog curve (VK-FOG): the shaders read it when the game sets the curve fog mode
        render_vk::fog_curve::set(render_vk::fog_curve::Curve::new(paths.fog.curve.points()));
        FOG_CURVE_ACTIVE.store(true, std::sync::atomic::Ordering::Relaxed);
        // the native entities (N1): the model parts become meshes and instances of the emulator's frame
        // (LIVE-GFX: the three sinks are installed whatever the paths say and used while their path is native, so the in-game screen can switch
        // them between frames; an installed sink that is not in use is the GL path to the last call)
        match render_vk::emu::active() {
            Some(emu) => {
                crate::entity_sink::install(Box::new(crate::vk_entity_sink::NativeEntitySink::new(emu.clone())));
                crate::entity_sink::set_native(paths.entity_path == DrawPath::Native);
                // the native 2D path (N2): glyphs and tesselator batches are one call each into the emulator
                crate::vk_gui_sink::install(emu.clone());
                crate::vk_gui_sink::set_enabled(paths.gui_path == DrawPath::Native);
                // the native items (N3): the extruded item sprites become meshes and instances of the entity path
                crate::item_sink::install(Box::new(crate::vk_item_sink::NativeItemSink::new(emu)));
                crate::item_sink::set_native(paths.item_path == DrawPath::Native);
            }
            None => {
                if paths.entity_path == DrawPath::Native {
                    eprintln!("[client] entity_path is native but the emulator is not there: the model parts are display lists");
                }
                if paths.gui_path == DrawPath::Native {
                    eprintln!("[client] gui_path is native but the emulator is not there: the glyphs are GL calls");
                }
                if paths.item_path == DrawPath::Native {
                    eprintln!("[client] item_path is native but the emulator is not there: the item sprites are tesselator batches");
                }
            }
        }
        let emu = render_vk::emu::active();
        if let Some(e) = &emu {
            let _ = NORMAL_EMU.set(e.clone());
        }
        Ok(VkState {
            window,
            renderer: Some(renderer),
            offscreen,
            skipped: Default::default(),
            counters,
            validation: options.validation,
            emu,
            gpu_us,
            applied: Mutex::new(Arc::new(paths.clone())),
        })
    }

    impl VkState {
        /// The emulator while the render thread runs the frames.
        fn piped(&self) -> Option<&Arc<render_vk::emu::Emu>> {
            self.emu.as_ref().filter(|e| e.pipelined())
        }

        fn lock(&self) -> MutexGuard<'_, Renderer> {
            self.renderer.as_ref().expect("the renderer lives until the state is dropped").lock().unwrap_or_else(|e| e.into_inner())
        }

        pub fn window(&self) -> &Window {
            &self.window
        }

        /// LIVE-GFX: sets the paths up for the options as the in-game screen has them now, between two frames: `gpu_culling`, the merged draws
        /// (`gui_path`, `sky_path`), the three sinks (`gui_path`, `item_path`, `entity_path`), the native particle pass and the native terrain
        /// (`particle_path`, `terrain_path`, made when they are first wanted). The game's parts that hold what these chose (the particle manager,
        /// the world renderer, the sky) look at [`particles_native`], [`terrain_active`] and [`sky_native`] and follow.
        pub fn apply_options(&self) {
            let now = crate::gfx_options::current();
            let was = {
                let mut applied = self.applied.lock().unwrap_or_else(|e| e.into_inner());
                if Arc::ptr_eq(&applied, &now) {
                    return;
                }
                std::mem::replace(&mut *applied, now.clone())
            };
            let native = |p: DrawPath| p == DrawPath::Native;
            if now.gpu_culling != was.gpu_culling {
                if let Some(t) = TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone() {
                    if std::env::var_os("MC_VK_TERRAIN_GPU").is_none() {
                        let on = now.gpu_culling;
                        // (through the emulator's stream: the worker, up to a frame behind, must finish the frames the game built under the old mode first)
                        in_stream_or_now(&t, move |t| {
                            t.set_gpu_culling(on);
                            if on && !t.gpu_culling_active() {
                                eprintln!("[client] gpu_culling is on but the device lacks drawIndirectCount: the CPU draw lists are used");
                            }
                        });
                    }
                }
            }
            if now.vk_gpu_translucent != was.vk_gpu_translucent {
                if let Some(t) = TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone() {
                    if std::env::var_os("MC_VK_TERRAIN_GPU_TRANSLUCENT").is_none() {
                        let on = now.vk_gpu_translucent;
                        in_stream_or_now(&t, move |t| t.set_gpu_translucent(on));
                    }
                }
            }
            if now.vk_opaque_front_to_back != was.vk_opaque_front_to_back {
                if let Some(t) = TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone() {
                    if std::env::var_os("MC_VK_TERRAIN_FRONT_TO_BACK").is_none() {
                        t.set_front_to_back(now.vk_opaque_front_to_back);
                    }
                }
            }
            if now.vk_gpu_occlusion != was.vk_gpu_occlusion {
                if let Some(t) = TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone() {
                    apply_occlusion(&t, now.vk_gpu_occlusion);
                }
            }
            if solid_split_on(now.vk_solid_split) != solid_split_on(was.vk_solid_split) {
                if let Some(t) = TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone() {
                    if std::env::var_os("MC_VK_TERRAIN_SOLID_SPLIT").is_none() {
                        set_solid_split_of(&t, solid_split_on(now.vk_solid_split));
                    }
                }
            }
            if now.vk_watertight_seams != was.vk_watertight_seams {
                if let Some(t) = TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone() {
                    t.set_watertight(now.vk_watertight_seams);
                }
            }
            if now.chunk_fade != was.chunk_fade {
                if let Some(t) = TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone() {
                    apply_fade(&t, now.chunk_fade);
                }
            }
            if now.shine != was.shine {
                if let Some(t) = TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone() {
                    apply_glow(&t, now.shine);
                }
            }
            if now.hdr != was.hdr && crate::hdr::active() {
                // (the `hdr` switch itself applies on restart: the frame's format is the renderer's for the whole run)
                apply_hdr_params(&mut self.lock(), now.hdr);
            }
            if now.vk_vertex_palette != was.vk_vertex_palette {
                if let Some(t) = TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).clone() {
                    set_vertex_palette(&t, now.vk_vertex_palette);
                }
            }
            if now.emu_thread != was.emu_thread {
                // (between frames: nothing is begun, and turning it off runs what is queued first)
                if let Some(emu) = &self.emu {
                    if emu.set_thread(now.emu_thread) {
                        crate::vk_entity_sink::set_threaded(emu.threaded());
                    }
                }
            }
            if now.entity_indirect != was.entity_indirect {
                if let Some(emu) = render_vk::emu::active() {
                    emu.set_entity_indirect(now.entity_indirect);
                }
            }
            if now.vk_cached_clouds != was.vk_cached_clouds {
                // (read at the next frame's clouds)
                render_vk::emu::cloud::set_request(now.vk_cached_clouds);
            }
            if now.vk_sky_after_opaque != was.vk_sky_after_opaque {
                // (read at the next frame's sky)
                render_vk::emu::sky::set_request(now.vk_sky_after_opaque);
            }
            if now.vk_early_alpha != was.vk_early_alpha {
                // (read by the next draw)
                render_vk::emu::state::set_early_alpha(now.vk_early_alpha);
            }
            if now.vk_dry_entities_sink != was.vk_dry_entities_sink {
                // (read at the next hidden entity)
                render_vk::emu::dry::set_request(now.vk_dry_entities_sink);
            }
            if now.vk_native_model_walk != was.vk_native_model_walk {
                // (read at the next outermost region)
                render_vk::entities::walk::set_request(now.vk_native_model_walk);
            }
            if now.vk_gpu_pose != was.vk_gpu_pose {
                // (read at the next outermost region)
                render_vk::entities::pose::set_request(now.vk_gpu_pose);
            }
            if let Some(emu) = render_vk::emu::active() {
                if now.gui_path != was.gui_path || now.sky_path != was.sky_path {
                    emu.set_merge(native(now.gui_path), native(now.sky_path));
                }
            }
            if now.gui_path != was.gui_path {
                crate::vk_gui_sink::set_enabled(native(now.gui_path));
            }
            if now.item_path != was.item_path {
                crate::item_sink::set_native(native(now.item_path));
            }
            if now.entity_path != was.entity_path {
                crate::entity_sink::set_native(native(now.entity_path));
            }
            if now.sky_path != was.sky_path {
                crate::sky_render::set_native_clouds(native(now.sky_path));
                SKY_NATIVE.store(native(now.sky_path), std::sync::atomic::Ordering::Relaxed);
            }
            if now.particle_path != was.particle_path {
                self.set_particles(native(now.particle_path));
            }
            if now.terrain_path != was.terrain_path {
                self.set_terrain(native(now.terrain_path), &now);
            }
        }

        /// The native particle pass in use or not; made the first time it is wanted.
        fn set_particles(&self, on: bool) {
            if on {
                let mut slot = PARTICLES.lock().unwrap_or_else(|e| e.into_inner());
                if slot.is_none() {
                    let r = self.lock();
                    match ParticlePass::new(r.device(), r.color_format(), render_vk::frame::DEPTH_FORMAT, r.frames_in_flight()) {
                        Ok(pass) => *slot = Some(Arc::new(NativeShared::new(pass))),
                        Err(e) => {
                            eprintln!("[client] the native particles cannot be made, the particles stay on the GL path: {e}");
                            return;
                        }
                    }
                }
            }
            PARTICLES_ON.store(on, std::sync::atomic::Ordering::Relaxed);
        }

        /// The native terrain in use or not; made the first time it is wanted, with the options' mip filter and `gpu_culling`. One that is not in use
        /// stays as an idle world pass (it draws nothing).
        fn set_terrain(&self, on: bool, now: &crate::gfx_options::GfxOptions) {
            if on {
                let mut slot = TERRAIN.lock().unwrap_or_else(|e| e.into_inner());
                if slot.is_none() {
                    let mip = now.mip;
                    let filter = render_vk::terrain::TerrainFilter { mip_levels: u32::from(mip.levels), anisotropy: u32::from(mip.effective_anisotropy()) };
                    let device = self.lock().device().clone();
                    let terrain = match Terrain::with_filter(device, filter) {
                        Ok(t) => Arc::new(t),
                        Err(e) => {
                            eprintln!("[client] the native terrain cannot be made, the terrain stays on the display lists: {e}");
                            return;
                        }
                    };
                    if std::env::var_os("MC_VK_TERRAIN_GPU").is_none() {
                        terrain.set_gpu_culling(now.gpu_culling);
                    }
                    terrain.set_watertight(now.vk_watertight_seams);
                    apply_fade(&terrain, now.chunk_fade);
                    apply_glow(&terrain, now.shine);
                    if std::env::var_os("MC_VK_TERRAIN_FRONT_TO_BACK").is_none() {
                        terrain.set_front_to_back(now.vk_opaque_front_to_back);
                    }
                    if std::env::var_os("MC_VK_TERRAIN_SOLID_SPLIT").is_none() {
                        terrain.set_solid_split(solid_split_on(now.vk_solid_split));
                    }
                    apply_occlusion(&terrain, now.vk_gpu_occlusion);
                    if std::env::var_os("MC_VK_TERRAIN_GPU_TRANSLUCENT").is_none() {
                        terrain.set_gpu_translucent(now.vk_gpu_translucent);
                    }
                    terrain.set_vertex_palette(now.vk_vertex_palette);
                    match render_vk::emu::active() {
                        Some(emu) => emu.set_world_pass(terrain.clone()),
                        None => self.lock().set_world_pass(terrain.clone()),
                    }
                    *slot = Some(terrain);
                }
            }
            TERRAIN_ON.store(on, std::sync::atomic::Ordering::Relaxed);
        }

        /// The window changed size (a screenshot run's target keeps its size).
        pub fn resize(&self, width: u32, height: u32) {
            if !self.offscreen {
                self.lock().resize(width, height);
            }
        }

        /// The vsync option and `--uncapped-fps` (see `render_vk::PresentWant`).
        pub fn set_present(&self, vsync: bool, uncapped: bool) {
            self.lock().set_present(PresentWant::from_flags(vsync, uncapped));
        }

        /// HIRES-SHOT: the device's `(largest image side, device-local memory in bytes)`.
        pub fn hires_limits(&self) -> (u32, u64) {
            let r = self.lock();
            (r.max_image_dimension(), r.device_local_bytes())
        }

        /// HIRES-SHOT: the next frame is drawn offscreen at `width x height` and not presented (`pixel_scale`: how many of its pixels one pixel
        /// of the normal frame is, for the lines' widths). The emulator's worker finishes the frames queued so far first. `Err`: the targets could not
        /// be made (nothing changed).
        pub fn begin_hires(&self, width: u32, height: u32, pixel_scale: f32) -> Result<(), String> {
            if let Some(emu) = self.piped() {
                emu.finish();
            }
            self.lock().begin_hires(width, height).map_err(|e| e.to_string())?;
            render_vk::emu::set_pixel_scale(pixel_scale);
            Ok(())
        }

        /// HIRES-SHOT: after the high-res frame was ended: frees its targets, the next frame is the window's again.
        pub fn end_hires(&self) {
            if let Some(emu) = self.piped() {
                emu.finish();
            }
            render_vk::emu::set_pixel_scale(1.0);
            self.lock().end_hires();
        }

        /// Starts the frame; false when it cannot be drawn (minimised): the game's GL calls go to the stub either way.
        pub fn begin_frame(&self) -> bool {
            if let Some(emu) = self.piped() {
                // (the render thread begins it; whether it could is known a little later: the last frame's answer is given)
                emu.queue_begin_frame();
                Self::check(emu);
                return !emu.frame_skipped();
            }
            match self.lock().begin_frame() {
                Ok(b) => {
                    self.skipped.store(!b, std::sync::atomic::Ordering::Relaxed);
                    b
                }
                Err(e) => Self::die(&e),
            }
        }

        /// A frame error ends the game: saves the world; a lost (or hung) device relaunches it (RENDER-FIX-BD), any other error leaves.
        fn die(e: &render_vk::VkError) -> ! {
            eprintln!("mc-client: Vulkan: {e}");
            if e.is_fatal_for_device() {
                crate::exit_save::exit_saving_lost();
            }
            crate::exit_save::exit_saving(1);
        }

        /// A Vulkan error of a frame the render thread began or ended: reported as the main thread's own are.
        fn check(emu: &render_vk::emu::Emu) {
            if let Some(e) = emu.take_frame_error() {
                Self::die(&e);
            }
        }

        /// Clears the frame to the fog colour and presents it.
        pub fn end_frame(&self) {
            if let Some(emu) = self.piped() {
                if emu.frame_skipped() {
                    std::thread::sleep(std::time::Duration::from_millis(16));
                }
                emu.queue_end_frame();
                Self::check(emu);
                return;
            }
            if self.skipped.swap(false, std::sync::atomic::Ordering::Relaxed) {
                // a minimised window presents nothing, so nothing paces the loop: a frame's time is slept instead of spinning
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
            if let Err(e) = self.lock().end_frame() {
                Self::die(&e);
            }
        }

        /// The GPU time of the frames that finished since the last call, microseconds (`MC_GPU_TIMER`).
        pub fn take_gpu_us(&self) -> u64 {
            self.gpu_us.swap(0, std::sync::atomic::Ordering::Relaxed)
        }

        /// With `emu_thread`: the emulator worker's busy time, the main thread's waits for it (both microseconds) and the sync points since
        /// the last call (the frame log's `#emu_*` columns); `None` otherwise.
        pub fn take_emu_stats(&self) -> Option<EmuFigures> {
            let s = render_vk::emu::active()?.take_thread_stats()?;
            Some((s.worker_ns / 1000, s.wait_ns / 1000, s.syncs, s.worker_cycles, (s.worst_ns / 1000, s.worst_at.0, s.worst_at.1), (s.pickup_ns / 1000, s.lock_ns / 1000, s.park_timeouts, s.sleep_ns / 1000)))
        }

        /// The renderer's blocking calls since the last call, microseconds: the frame slot's fence wait, the image acquire, the submit, the
        /// present (PERF-FLIGHT-1104; on the render thread with `emu_thread`).
        pub fn take_render_times(&self) -> [u64; 4] {
            render_vk::frame_times::take()
        }

        /// P-0: the render thread's work per subsystem since the last call (only while the recorder keeps it: [`VkState::set_rt_accounting`]).
        pub fn take_rt_figures(&self) -> RtFigures {
            let f = render_vk::emu::rt_stats::take();
            (f.busy_us, f.idle_us, f.calls, f.breaks, f.upload_kb, f.vkcmds)
        }

        /// P-1: the staging time / bytes and the arena growths since the last call.
        pub fn take_stream_figures(&self) -> StreamFigures {
            let f = render_vk::emu::rt_stats::take_stream();
            (f.stage_us, f.stage_kb, f.arena_grows, f.arena_copy_kb, f.arena_kb)
        }

        /// P-0: whether the emulator's worker keeps its per-subsystem clock (the flight recorder is on).
        pub fn set_rt_accounting(&self, on: bool) {
            render_vk::emu::rt_stats::set_enabled(on);
        }
    }

    impl Drop for VkState {
        fn drop(&mut self) {
            // (the render thread's frames are presented first: it holds the renderer only while it runs one)
            if let Some(emu) = self.emu.take().filter(|e| e.pipelined()) {
                emu.finish();
            }
            let stats = self.lock().stats();
            // the renderer goes first: the validation layer reports leaks while the instance is destroyed
            drop(self.renderer.take());
            drop(TERRAIN.lock().unwrap_or_else(|e| e.into_inner()).take());
            drop(PARTICLES.lock().unwrap_or_else(|e| e.into_inner()).take());
            eprintln!("[render-vk] frames: {} submitted, {} skipped, {} swapchains", stats.frames, stats.skipped, stats.swapchains);
            if self.validation {
                eprintln!("[render-vk] validation: {} errors, {} warnings", self.counters.errors(), self.counters.warnings());
                for m in self.counters.messages().iter().take(5) {
                    eprintln!("[render-vk]   {m}");
                }
            }
        }
    }
}

#[cfg(feature = "vulkan")]
pub use real::{lod_retain_tier, shafts_frame, taau_dynamic, taau_camera, taau_jitter, taau_jitter_projection, world_begin, world_end, world_scale_available, emu_active, cached_clouds, cloud_counts, cloud_pass, set_cached_clouds_now, set_sky_after_opaque_now, sky_late_count, set_early_alpha_now, set_chunk_audit, set_pipeline_cache, early_alpha_count, sky_after_opaque, sky_depth_flat, dry_begin, dry_end, dry_sink_active, dry_sink_counts, entity_batch_counts, model_walk_counts, set_dry_sink_now, set_share_op_list_now, share_op_list_counts, set_model_walk_now, set_gpu_pose_now, gpu_pose_counts, set_entity_indirect_now, apply_fog_curve, set_atmos, fog_curve_active, init, particle_sink, particles_native, pop_current_normal, push_current_normal, resources_reloaded, front_to_back_totals, set_front_to_back, set_gpu_occlusion, occlusion_totals, set_gpu_translucent, set_solid_split, solid_split_generation, solid_split_totals, set_terrain_filter, sky_native, snapshot_camera, terrain_active, terrain_handle, terrain_f3_lines, vram_line, terrain_filter_key, terrain_frame_figures, terrain_pass_calls, terrain_sink, translucent_totals, vertex_palette_generation, VkState};

#[cfg(not(feature = "vulkan"))]
mod none {
    use super::*;

    /// No Vulkan in this build: never constructed.
    pub enum VkState {}

    pub fn init(
        _event_loop: &ActiveEventLoop,
        _attrs: WindowAttributes,
        _size: (u32, u32),
        _offscreen: bool,
        _uncapped: bool,
    ) -> Result<VkState, String> {
        Err("this build has no Vulkan renderer (cargo feature vulkan)".to_string())
    }

    /// No Vulkan in this build: the vertex form never changes.
    pub fn vertex_palette_generation() -> u64 {
        0
    }

    /// No Vulkan in this build: no custom fog curve.
    pub fn fog_curve_active() -> bool {
        false
    }

    /// No Vulkan in this build: no custom fog curve to update.
    pub fn apply_fog_curve(_points: &[(f32, f32)]) {}

    /// No Vulkan in this build: the Full fog has no renderer to tell.
    pub fn set_atmos(_frame: Option<&crate::atmos_client::FullFrame>) {}

    /// No Vulkan in this build: no native terrain.
    pub fn set_gpu_translucent(_on: bool) -> bool {
        false
    }

    pub fn translucent_totals() -> (u64, u64) {
        (0, 0)
    }

    /// No Vulkan in this build: no native terrain.
    pub fn set_front_to_back(_on: bool) -> bool {
        false
    }

    pub fn front_to_back_totals() -> (u64, u64) {
        (0, 0)
    }

    /// No Vulkan in this build: no native terrain.
    pub fn set_gpu_occlusion(_on: bool) -> bool {
        false
    }

    pub fn occlusion_totals() -> (u64, u64) {
        (0, 0)
    }

    /// No Vulkan in this build: no native terrain.
    pub fn set_solid_split(_on: bool) -> bool {
        false
    }

    pub fn solid_split_totals() -> (u64, u64) {
        (0, 0)
    }

    /// No Vulkan in this build: the solid split never changes.
    pub fn solid_split_generation() -> u64 {
        0
    }

    pub fn terrain_frame_figures() -> Option<(u64, u64, u64)> {
        None
    }

    pub fn terrain_pass_calls() -> Option<(u64, u64, u64)> {
        None
    }

    pub fn terrain_active() -> bool {
        false
    }

    /// No Vulkan in this build: no render scale.
    pub fn world_scale_available() -> bool {
        false
    }

    /// No Vulkan in this build: no emulator.
    pub fn emu_active() -> bool {
        false
    }

    pub fn world_begin(_percent: u8, _aa: crate::aa_options::AaOption, _taau: bool, _shafts: bool) {}

    /// No Vulkan in this build: no light shafts.
    pub fn shafts_frame(_view: Option<super::ShaftView<'_>>) -> bool {
        false
    }

    /// No Vulkan in this build: no TAAU, no jitter.
    pub fn taau_jitter(_frame: u64, _percent: u8, _display: (i32, i32)) -> ([f32; 2], [f32; 2]) {
        ([0.0; 2], [0.0; 2])
    }

    /// No Vulkan in this build: nothing to tell.
    pub fn taau_dynamic(_rects: Vec<[f32; 12]>) {}

    /// No Vulkan in this build: the projection as it is.
    pub fn taau_jitter_projection(proj: &[f32; 16], _ndc: [f32; 2]) -> [f32; 16] {
        *proj
    }

    /// No Vulkan in this build: nothing to tell.
    pub fn taau_camera(_proj: [f32; 16], _mv: [f32; 16], _pos: [f64; 3], _jitter: [f32; 2], _sharpness: u8, _cut: bool) {}

    pub fn world_end(_upscaler: u8, _sharpness: u8) {}

    /// No Vulkan in this build: no emulator to take the camera.
    pub fn snapshot_camera() -> bool {
        false
    }

    /// No Vulkan in this build: no native particles.
    pub fn particles_native() -> bool {
        false
    }

    /// No Vulkan in this build: no native sky.
    pub fn sky_native() -> bool {
        false
    }

    /// No Vulkan in this build: no native terrain.
    pub fn terrain_filter_key() -> (u8, u8) {
        (0, 0)
    }

    /// No Vulkan in this build: no native terrain to filter.
    pub fn set_terrain_filter(_mip: crate::mip_options::MipOptions) -> bool {
        false
    }

    /// No Vulkan in this build: no native terrain.
    pub fn terrain_sink() -> Option<Box<dyn crate::terrain_sink::TerrainSink>> {
        None
    }

    /// No Vulkan in this build: nothing to forget.
    pub fn resources_reloaded() {}

    /// No Vulkan in this build: the caller reads the normal itself.
    pub fn push_current_normal() -> bool {
        false
    }

    /// No Vulkan in this build: never called ([`push_current_normal`] gave false).
    pub fn pop_current_normal() {}

    /// No Vulkan in this build: no native terrain.
    pub fn terrain_f3_lines() -> Vec<String> {
        Vec::new()
    }

    /// No Vulkan in this build: no VRAM line.
    pub fn vram_line() -> Option<String> {
        None
    }

    /// No Vulkan in this build: nothing to switch.
    pub fn set_entity_indirect_now(_on: bool) {}

    /// No Vulkan in this build: no entity batches.
    pub fn entity_batch_counts() -> (u64, u64) {
        (0, 0)
    }

    /// No Vulkan in this build: nothing to switch.
    pub fn set_dry_sink_now(_on: bool) {}

    /// No Vulkan in this build: nothing to switch.
    pub fn set_share_op_list_now(_on: bool) {}

    /// No Vulkan in this build: nothing to count.
    pub fn share_op_list_counts() -> (u64, u64) {
        (0, 0)
    }

    /// No Vulkan in this build: nothing to switch.
    pub fn set_cached_clouds_now(_on: bool) {}

    /// No Vulkan in this build: nothing to switch.
    pub fn set_sky_after_opaque_now(_on: bool) {}

    /// No Vulkan in this build: nothing to switch.
    pub fn set_early_alpha_now(_on: bool) {}

    /// No Vulkan in this build: nothing to switch.
    pub fn set_chunk_audit(_mode: crate::gfx_options::ChunkAudit) {}

    /// No Vulkan in this build: nothing to switch.
    pub fn set_pipeline_cache(_on: bool) {}

    /// No Vulkan in this build.
    pub fn early_alpha_count() -> u64 {
        0
    }

    /// No Vulkan in this build.
    pub fn sky_late_count() -> u64 {
        0
    }

    /// No Vulkan in this build: the sky is drawn first.
    #[inline]
    pub fn sky_after_opaque() -> bool {
        false
    }

    /// No Vulkan in this build.
    #[inline]
    pub fn sky_depth_flat(_on: bool) {}

    /// No Vulkan in this build: no cached clouds.
    pub fn cloud_counts() -> (u64, u64) {
        (0, 0)
    }

    /// No Vulkan in this build: the clouds are the tesselator batches.
    #[inline]
    pub fn cached_clouds() -> bool {
        false
    }

    /// No Vulkan in this build.
    #[inline]
    pub fn cloud_pass(_y: f32, _scroll: [f32; 2], _uv: [f32; 2], _rgb: [f32; 3]) {}

    /// No Vulkan in this build: no dry sink.
    pub fn dry_sink_counts() -> (u64, u64) {
        (0, 0)
    }

    /// No Vulkan in this build: nothing to switch.
    pub fn set_model_walk_now(_on: bool) {}

    /// No Vulkan in this build.
    pub fn set_gpu_pose_now(_on: bool) {}

    /// No Vulkan in this build.
    pub fn gpu_pose_counts() -> (u64, u64) {
        (0, 0)
    }

    /// No Vulkan in this build: no batched model walk.
    pub fn model_walk_counts() -> (u64, u64) {
        (0, 0)
    }

    /// No Vulkan in this build: the hidden entity's GL calls go the usual way.
    #[inline]
    pub fn dry_begin() {}

    /// No Vulkan in this build.
    #[inline]
    pub fn dry_end() {}


    /// No Vulkan in this build: no native particles.
    #[allow(dead_code)]
    pub fn particle_sink() -> Option<Box<dyn crate::particles::sink::ParticleSink>> {
        None
    }

    impl VkState {
        pub fn window(&self) -> &Window {
            match *self {}
        }
        pub fn resize(&self, _width: u32, _height: u32) {
            match *self {}
        }
        pub fn apply_options(&self) {
            match *self {}
        }
        pub fn set_present(&self, _vsync: bool, _uncapped: bool) {
            match *self {}
        }
        pub fn hires_limits(&self) -> (u32, u64) {
            match *self {}
        }
        pub fn begin_hires(&self, _width: u32, _height: u32, _pixel_scale: f32) -> Result<(), String> {
            match *self {}
        }
        pub fn end_hires(&self) {
            match *self {}
        }
        pub fn begin_frame(&self) -> bool {
            match *self {}
        }
        pub fn end_frame(&self) {
            match *self {}
        }
        pub fn take_gpu_us(&self) -> u64 {
            match *self {}
        }

        pub fn take_emu_stats(&self) -> Option<EmuFigures> {
            match *self {}
        }

        pub fn take_render_times(&self) -> [u64; 4] {
            match *self {}
        }

        pub fn take_rt_figures(&self) -> RtFigures {
            match *self {}
        }

        pub fn take_stream_figures(&self) -> StreamFigures {
            match *self {}
        }

        pub fn set_rt_accounting(&self, _on: bool) {
            match *self {}
        }
    }
}

#[cfg(not(feature = "vulkan"))]
pub use none::{shafts_frame, taau_dynamic, taau_camera, taau_jitter, taau_jitter_projection, world_begin, world_end, world_scale_available, emu_active, cached_clouds, cloud_counts, cloud_pass, set_cached_clouds_now, set_sky_after_opaque_now, sky_late_count, set_early_alpha_now, set_chunk_audit, set_pipeline_cache, early_alpha_count, sky_after_opaque, sky_depth_flat, dry_begin, dry_end, dry_sink_counts, entity_batch_counts, model_walk_counts, set_dry_sink_now, set_share_op_list_now, share_op_list_counts, set_model_walk_now, set_gpu_pose_now, gpu_pose_counts, set_entity_indirect_now, apply_fog_curve, set_atmos, fog_curve_active, init, particles_native, pop_current_normal, push_current_normal, resources_reloaded, front_to_back_totals, set_front_to_back, set_gpu_occlusion, occlusion_totals, set_gpu_translucent, set_solid_split, solid_split_generation, solid_split_totals, set_terrain_filter, sky_native, snapshot_camera, terrain_active, terrain_f3_lines, vram_line, terrain_filter_key, terrain_frame_figures, terrain_pass_calls, terrain_sink, translucent_totals, vertex_palette_generation, VkState};
#[cfg(not(feature = "vulkan"))]
#[allow(unused_imports)]
pub use none::particle_sink;
