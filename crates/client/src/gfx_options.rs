//! The Rust client's graphics options (client performance / Vulkan track, decision D6; **not vanilla**, an extension).
//!
//! SET-2: the values live in the one settings store (`settings_store.rs`, the file `<game dir>/rust-extensions.txt`, format 2: only the keys that
//! differ from the default). This module is the typed view of its graphics keys, [`GfxOptions`]; `key=value` lines, `#` starts a comment. Every key
//! can be overridden by the environment variable `MC_OPT_<KEY>` or its old name `MC_GFX_<KEY>` (upper case), which wins over the file: for tests and
//! benches. A missing key takes the default; an unknown key or an unusable value gets one warning on stderr. The options are read once, at the first
//! use (`init_from_args` at start-up); the in-game screens and a launcher edit of the file change them while the client runs ([`edit_many`]).
//!
//! Keys (the defaults keep the vanilla look):
//! - `renderer=gl|vulkan`: `vulkan` (the default since VULKAN-DEFAULT, 2026-11-09) needs a build with the cargo feature `vulkan` and a device that meets
//!   the baseline, else the client says why (log and title screen) and starts `gl` ([`fall_back_to_gl`]); a build without the feature starts `gl` too
//!   ([`default_renderer`]). `gl` is the vanilla-exact renderer, kept only when the file says so. Anything else warns and means `gl`.
//! - `gl_no_error_context=on|off` (SOD-14, `renderer=gl`, applies at start; not vanilla in speed only, the picture is the same): the OpenGL context is
//!   made with the driver's "no error" flag when the driver has the extension (`gl_no_error.rs`). Default off.
//! - `terrain_path=native|emulated` (VK7b, `renderer=vulkan` only): `native` (default) draws the terrain with `render-vk`'s own pass at the
//!   terrain passes' places in the frame; `emulated` keeps the display lists through the GL emulator (debug / comparison).
//! - `particle_path=native|emulated` (VK7b, `renderer=vulkan` only): the same for the particles (instanced billboards or the emulator's immediate mode).
//! - `gpu_culling=on|off` (VK11, `renderer=vulkan` only): the native terrain's frustum and facing tests run in a compute pass and the opaque draws are
//!   `vkCmdDrawIndexedIndirectCount` (`render-vk`'s `gpucull`); `off` keeps VK10's CPU draw lists. The picture is the same; default [`GPU_CULLING_DEFAULT`].
//! - `vk_gpu_translucent=on|off` (SOD-7, `renderer=vulkan` with the native terrain, a device with `drawIndirectCount`): the blended translucent pass (water, ice, glass) and its
//!   depth-only twin are made on the GPU too, in the game's order (an ordered compaction over the list, `render-vk`'s `gpuorder`; quads are never sorted).
//!   The picture is the same; default [`VK_GPU_TRANSLUCENT_DEFAULT`]. Applies at once.
//! - `section_graph=on|off` (SOD-6, `renderer=vulkan`): sections that no line of sight from the eye reaches past the drawn opaque faces are
//!   left out of the terrain passes (`section_graph.rs`). The picture is the same; default [`SECTION_GRAPH_DEFAULT`] (off). `section_graph_gl=on|off`:
//!   the same for the `gl` renderer, default off (the GL renderer's call sequence is the parity reference). Both apply at once.
//! - `region_cull=on|off` (SOD-19, both renderers; the flags and the picture are the same): the chunk frustum flags of `cullChunks` are decided per region, column and
//!   quarter column where a whole box is inside or outside the view, and only the boxes a plane cuts run vanilla's per-chunk test. Default [`REGION_CULL_DEFAULT`] (on). Applies at once.
//! - `cull_faces=on|off` (CULL-FACES, both renderers; the picture is the same): the mesher leaves out the faces of a partial block (slab, stair, fence, door ...) that
//!   lie on the wall of their cell and look into a solid neighbour. Default [`CULL_FACES_DEFAULT`] (on). Applies at once (the sections are meshed again).
//! - `entity_graph_cull=on|off` (SOD-9, both renderers, needs the section graph; the picture is the same): the entities and chests that occlusion culling judges are also
//!   drawn without their models when every section their bounds touch is one the section graph's walk did not reach. Default [`ENTITY_GRAPH_CULL_DEFAULT`] (on). Applies at once.
//! - `vk_opaque_front_to_back=on|off` (SOD-15, `renderer=vulkan` with the native terrain and `gpu_culling`; the picture is the same): the opaque terrain's regions are
//!   drawn nearest first (by the distance from the eye to the region's box), so the depth test rejects hidden fragments early. Only the order of the draws
//!   changes. Default [`VK_OPAQUE_FRONT_TO_BACK_DEFAULT`]. Applies at once.
//! - `vk_solid_split=on|off` (SOD-10, `renderer=vulkan` with the native terrain; the picture is the same): the opaque terrain's quads that no alpha test can discard
//!   (their texels are opaque in every frame and at every mip level) are drawn first by a fragment shader without `discard`, so a graphics card can test and write
//!   depth before it runs the shader (early-Z). Default [`VK_SOLID_SPLIT_DEFAULT`] (off: no gain on a discrete card). Applies at once (the sections are meshed again).
//! - `vk_watertight_seams=on|off` (SOD-6b, `renderer=vulkan` with the native terrain; NOT vanilla): the terrain's vertices are placed from their absolute
//!   position alone, so neighbouring sections' shared corners are bit-identical and the 1-pixel cracks of the original's per-section matrices (and its
//!   sparkle) are gone; the section graph then lets the faces on a section's box block (much more culling). Default [`VK_WATERTIGHT_DEFAULT`] (on); off is the
//!   original's chain of matrices. Applies at once.
//! - `vk_vertex_palette=on|off` (SOD-5, `renderer=vulkan` with the native terrain; the picture is the same): the terrain's vertices are 16 bytes (five 16-bit
//!   indices into a per-section palette of the exact `f32` values, colour, light) instead of 28, which saves vertex memory and bandwidth on weak graphics
//!   cards. Default [`VK_VERTEX_PALETTE_DEFAULT`]. Switching it meshes the world again.
//! - `emu_thread=on|off` (EP2, `renderer=vulkan` only): the GL emulator's work (state, batching, Vulkan recording) runs on a worker thread,
//!   which also submits and presents the frames (EMU-RT); the main thread only queues the GL calls and goes on to the next frame. The picture
//!   is the same; default [`EMU_THREAD_DEFAULT`].
//! - `entity_indirect=on|off` (SOD-16, `renderer=vulkan`, modern tier; the picture is the same): a batch of mobs, items and item frames is drawn by one
//!   indirect call per arena chunk instead of one draw per mesh, about 100 draw calls a frame instead of 1 200-3 200, which is what a weak graphics card's
//!   driver pays for. Default [`ENTITY_INDIRECT_DEFAULT`]. Applies at once.
//! - `vk_dry_entities_sink=on|off` (SOD-17, `renderer=vulkan`; the picture is the same): an entity or block entity that the occlusion culling hides still
//!   runs its renderer, but its GL calls go to a sink on the game's thread that hands the emulator only the net state change (`render-vk`'s `emu::dry`),
//!   not 20-40 calls each. Default [`VK_DRY_ENTITIES_SINK_DEFAULT`]. Applies at once.
//! - `vk_native_model_walk=on|off` (SOD-18, `renderer=vulkan` with `emu_thread`; the picture is the same): the matrix calls of a mob's model parts (push,
//!   translate, rotate, scale, a part drawn, pop: three quarters of what the game thread hands the emulator with a crowd) wait in a buffer on the game's
//!   thread and reach the worker as one command (`render-vk`'s `entities::walk`), not one command each. Default [`VK_NATIVE_MODEL_WALK_DEFAULT`]. Applies at once.
//! - `vk_gpu_pose=on|off` (E2, `renderer=vulkan` with `emu_thread`; the picture is nearly the same, not bit for bit: the normal matrices are made in `f32`): the part
//!   matrices of a mob's model (the push / translate / rotate / scale chain of each part) are not multiplied on the emulator thread; they go to a tape and one compute
//!   dispatch before the frame's draws fills the entity records (`render-vk`'s `entities::pose`). Default [`VK_GPU_POSE_DEFAULT`] (on). Applies at once.
//! - `vk_sky_after_opaque=on|off` (SOD-22, `renderer=vulkan`; the picture is the same): the sky is drawn after the opaque terrain, only where the terrain left the depth
//!   buffer clear (viewport depth range `[0, 0]`, depth function EQUAL); not when clouds are drawn before the terrain. Default [`VK_SKY_AFTER_OPAQUE_DEFAULT`]. Applies at once.
//! - `vk_early_alpha=on|off` (PERF-RAIN, `renderer=vulkan`; the picture is the same): a draw with the alpha test GREATER / GEQUAL (rain, snow, entities) whose
//!   colour x texture alpha is already below the reference skips the lightmap lookup (the lightmap's alpha is in [0, 1], so it cannot lift the alpha over the
//!   reference). Default [`VK_EARLY_ALPHA_DEFAULT`]. Applies at once.
//! - `be_cheap_culling=on|off` (GP-2, `renderer=vulkan`; the picture is the same): the line-of-sight proof that hides a chest, sign or skull behind terrain costs at most
//!   150 probes (a proof that runs out says "in view", and a hidden block entity that is drawn costs its draw and no pixel), and its answer is kept while the eye and the
//!   terrain stay as they were (`occlusion::BE_BUDGET`). GP-2b: the same for the mobs (`occlusion::ENT_BUDGET`; their answers are kept for the exact box, so a mob that
//!   stands still costs no proof and one that walks is proven again). Default [`BE_CHEAP_CULLING_DEFAULT`]. Applies at once.
//! - `chunk_audit=off|light|full` (RENDER-AUDIT self-check, `renderer=vulkan` only; not vanilla): `light` (default) is the always-on audit as it was (the listed
//!   ids every pass, 16 table slots every 4th frame, the graph audit every 3rd frame); `full` checks the whole table over 64 frames, a slice every frame, and the
//!   graph every frame (for chasing missing chunks); `off` does no audit work. Applies at once.
//! - `vk_cached_clouds=on|off` (SOD-20, `renderer=vulkan` with `sky_path=native`; the picture is the same): the fancy clouds' 64 cells are not built again every frame
//!   (about 5 600 vertices a pass, written and uploaded twice): the mesh is made once on the graphics card and its vertex shader adds the scroll with the original's
//!   `f32` operations in the original's order. Default [`VK_CACHED_CLOUDS_DEFAULT`]. Applies at once.
//! - `particle_culling=on`: a particle whose billboard lies wholly outside the view frustum is not built (changes no pixel).
//! - `rod_fix`: the fishing line leaves the rod's tip as drawn, not vanilla's approximate place (`rod_fix.rs`). Default `off` with the `gl` renderer
//!   (exactly vanilla), `on` with `vulkan` ([`default_rod_fix`]).
//! - `lazy_animation=on|off` (SOD-8, not vanilla, invisible): animated textures are written to the graphics card only when something drawn shows them
//!   (`anim_lazy.rs`); the picture is the same. Default `on` with `vulkan`, `off` with `gl` ([`default_lazy_animation`]). `MC_LAZY_ANIMATION` wins
//!   over the file. Applies at once when set in game.
//! - `client_relight=off`: draw with light recomputed from the blocks (`client_light.rs`: vanilla's light rule, stale values gone; a fallback for vanilla servers, edited by hand in the file: its launcher and in-game checkboxes went with SRL-4, the server extension `server-relight` replaced them)
//!   instead of the light the world holds. Server games only; the world's own light and the server are untouched.
//! - `slab_shading_fix=off` (VK-S): a face next to a half block that hangs from above (a top slab, an upside-down stair) is lit by the light
//!   of the open half under it as well, as vanilla already does with the air above a bottom slab; off keeps vanilla's black band along ceilings
//!   (`block_renderer.rs`, both renderers). A stair (PT9-STAIRS) also takes the light of a slab or stair beside it on its open sides (the side its half
//!   slab leaves free, its front and flanks, not its back), which vanilla reads as a wall. Read at start-up.
//!
//! - `render_distance=2..80` (VK-RD, `renderer=vulkan` only): the render distance in chunks, instead of the game's Far / Normal / Short / Tiny presets
//!   (which are 16 / 8 / 4 / 2 chunks); a value outside 2..32 is limited with a warning. Also the single-player server's view distance (it sends
//!   what is drawn). On a server the client draws what the server sends and never asks for more: the picture ends where the chunks end.
//!   Absent: the presets. The `gl` renderer ignores it.
//! - `fps_limit` (VK-F): `10`..`1000` frames per second (the launcher's slider: 10 to 260 in steps of 10) or `unlimited`. Absent: the target comes
//!   from the game's own Performance option (Max FPS: none, Balanced: 120, Power saver: 35).
//! - `frame_limiter=smooth` (default) | `vanilla`: the limiter that holds the limit (`frame_limiter.rs`); `smooth` changes no pixel.
//! - `limiter_point=before_present` (default) | `before_input` | `after_present`: where the smooth limiter waits.
//! - `fog_scale=1`, `sky`, `stars`, `sun_moon`, `clouds`, `animated_textures`, `name_tags`, `beacon_beam`, `fps_overlay` (VK-D, the "Details" block at
//!   the end of this file): detail toggles, all vanilla by default except the Rust-only `fps_overlay` (off).
//! - `fog_mode=vanilla|preset|curve`, `fog_start=off|0.8|0.6|0.4|0.2`, `fog_curve=x:y,...` (VK-FOG, `fog_options.rs`): OptiFine-style fog presets and a
//!   custom fog curve (Vulkan only); vanilla's fog by default.
//! - `rain_radius=fancy|fast` (LOWEND-5, default fancy = vanilla): under fancy graphics `fast` draws the rain and snow over the Fast radius (`weather.rs`, both renderers).
//! - `biome_blend=0..7` (GFXFIX-2, default 1 = vanilla's 3 x 3): the radius of the square of biome columns grass, leaves and water average (0 = no blend,
//!   7 = 15 x 15; `biome_blend.rs`), both renderers. Applies at once when set in game (the sections are meshed again).
//! - `fog_cull=off|exact|on` (LOWEND-FOG, default exact): the native Vulkan terrain leaves out the sections wholly past the linear fog's end (`fog_cull.rs`):
//!   `exact` where the picture stays the same (the Nether, the Short and Tiny render distances), `on` everywhere (the sky shows instead of fog colour where it draws), `off` draws all.
//! - `dynamic_lights=off|fast|fancy` (GFXFIX-3, default off): held, dropped and burning light sources light the blocks and models around them (`dyn_lights.rs`;
//!   the native Vulkan terrain only): `fast` the 8 nearest at their tick positions, `fancy` the 32 nearest at their interpolated ones. Applies at once when set in game.
//! - `dynamic_lights_strength=0..100` (PT9-DYNLIGHT, default 50): the brightness of every dynamic light as a share of the full one (100 = today's look; a lower
//!   value lowers the light level by the matching number of steps, so the light is dimmer and reaches less far); `dyn_lights.rs`. Applies at once when set in game.
//! - `weather_opacity=0..100` (EXT-RAIN, default 100 = vanilla): the alpha of the falling rain and snow (`weather.rs`, both renderers); the
//!   splashes are not changed. Applies at once when set in game.
//! - `sound_master`, `sound_music`, `sound_jukebox`, `sound_weather`, `sound_blocks`, `sound_hostile`, `sound_friendly`, `sound_players`,
//!   `sound_ambient` = `0..100` (EXT-SND, default 100 = vanilla): the volume levels of the sound categories (`sound_category.rs`), on top of
//!   the Music and Sound sliders of options.txt. Apply at once when set in game.
//! - `zoom_key=on|off` (EXT-ZOOM, default on): holding the zoom key (`key.zoom` of the controls, C) divides the FOV by 4 and the mouse by 4
//!   (`zoom.rs`); off: the key does nothing.
//! - `zoom_amount=2..10` (EXT-ZOOM2, default 4), `zoom_easing=on|off` (default off), `zoom_easing_speed=1..10` (default 5), `zoom_scroll=on|off`
//!   (default off), `zoom_hide=nothing|crosshair|hud|both` (default nothing): the zoom's divisor, its glide, the wheel while zoomed and what the
//!   HUD leaves out (`zoom.rs`). The defaults are the zoom of EXT-ZOOM. Apply at once.
//! - `depth_fog=0..100` (EXT-DEPTHFOG, default 100 = vanilla): how far the fog colour darkens towards the void at low Y, and how far the void fog pulls the fog distance in (`depth_fog.rs`).
//!   Applies at once.
//! - `atmos_fog=auto|off|simple|full` (ATM-3, ATM-4, default auto): the profiles' haze, read while `biome_atmosphere` is on. Simple tints and shortens the game's own
//!   fog (both renderers); Full is the Vulkan shaders' height fog with noise (`render-vk` `parts/atmos.wgsl`); Auto is Full on a Vulkan GPU, else Simple; Full on OpenGL is Simple.
//! - `light_shafts=on|off` (ATM-7, `shafts.rs`, default off, Vulkan only, live): screen-space light shafts of the sun and the moon on the finished world (`render-vk` `post/shafts.rs`);
//!   a biome atmosphere's haze colour tints them. Off records no pass and brings no world target in.
//! - `biome_atmosphere=on|off` (ATM-2, `atmos_client.rs`, default off) and `atmos_particles=auto|off|low|medium|high` (default auto): the particles
//!   (and later the haze) the world's packs bring for a biome; Vulkan only. Applies at once.
//! - `light_overlay=on|off`, `light_overlay_mode`, `light_overlay_radius`, `light_overlay_red`, `light_overlay_source`, `light_overlay_hide_safe`
//!   (EXT-LIGHTOV, `light_overlay.rs`, default off): the light level overlay on the top faces of the blocks a mob could spawn on; the key
//!   `key.lightoverlay` (F9) flips `light_overlay`. Applies at once.
//! - `connected_textures=on|off` (EXT-CTM, default on; off = vanilla; the old words `pack`, `glass`, `glass+panes` read as on): OptiFine-style connected
//!   textures (`ctm.rs`): glass and stained glass next to the same drop their border on that side, and so do panes and iron bars; a resource pack's rules apply too. The block atlas holds the variants made from the
//!   vanilla textures only while it is on; applies at once when set in game (the atlas is stitched again and the sections meshed again).
//!
//! The boolean keys can also be switched while the client runs ([`set_bool`]): `MC_GFX_DIFF` / `MC_GFX_BENCH` draw a frame with a key
//! off and on and compare them.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use crate::frame_limiter::{FpsLimit, Kind as LimiterKind, Point as LimiterPoint};
#[cfg(test)]
use crate::settings_store::parse_file;

/// The boolean keys, in the order of [`LIVE`]. The second field is the default.
pub const BOOL_KEYS: [(&str, bool); 4] = [("particle_culling", true), ("rod_fix", false), ("client_relight", false), ("slab_shading_fix", false)];

/// How the Vulkan renderer draws a subsystem (`terrain_path`, `particle_path`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawPath {
    /// `render-vk`'s own pass, recorded among the emulated passes.
    Native,
    /// The GL calls of the vanilla code through the emulator.
    Emulated,
}

impl DrawPath {
    pub fn parse(v: &str) -> Option<DrawPath> {
        match v.trim().to_ascii_lowercase().as_str() {
            "native" => Some(DrawPath::Native),
            "emulated" => Some(DrawPath::Emulated),
            _ => None,
        }
    }
}

/// The parsed options, as read at start-up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GfxOptions {
    /// `renderer`: always `gl` for now.
    pub renderer: String,
    /// `gl_no_error_context` (SOD-14; only the OpenGL renderer's context creation reads it, at start): the context skips the driver's error
    /// checks when the driver has `WGL/GLX/EGL` no-error support (`gl_no_error.rs`).
    pub gl_no_error_context: bool,
    /// `terrain_path` (VK7b; only the Vulkan renderer reads it).
    pub terrain_path: DrawPath,
    /// `particle_path` (VK7b; only the Vulkan renderer reads it).
    pub particle_path: DrawPath,
    /// `entity_path` (N1; only the Vulkan renderer reads it).
    pub entity_path: DrawPath,
    /// `gui_path` (N2; only the Vulkan renderer reads it): glyphs and tesselator batches handed to the emulator whole, consecutive draws under
    /// the same state merged into one.
    pub gui_path: DrawPath,
    /// `sky_path` (N5; only the Vulkan renderer reads it): the draws of a display list merged when it is compiled (the sky, star and void
    /// lists: 169 tiles are one draw).
    pub sky_path: DrawPath,
    /// `item_path` (N3; only the Vulkan renderer reads it): the extruded sprites of dropped, held and framed items (and their glint) are
    /// meshes made once and drawn as instances, like the model parts of `entity_path`.
    pub item_path: DrawPath,
    /// `particle_culling`.
    pub particle_culling: bool,
    /// `gpu_culling` (VK11; only the Vulkan renderer's native terrain reads it).
    pub gpu_culling: bool,
    /// `vk_gpu_translucent` (SOD-7; only the Vulkan renderer's native terrain reads it).
    pub vk_gpu_translucent: bool,
    /// `section_graph` (SOD-6; the Vulkan renderer's) and `section_graph_gl` (the OpenGL renderer's).
    pub section_graph: bool,
    pub section_graph_gl: bool,
    /// `region_cull` (SOD-19; both renderers): the chunk frustum flags are set per region where a whole box is surely in or out.
    pub region_cull: bool,
    /// `cull_faces` (CULL-FACES; both renderers): the mesher leaves out the faces of a partial block that look into a solid neighbour (`face_cull.rs`).
    pub cull_faces: bool,
    /// `draw_lists` (PERF-1 / PERF-2; both renderers): the terrain passes walk per-layer lists of the sections that have geometry and the F3 counts are made only
    /// while shown. The draws and the numbers are the same.
    pub draw_lists: bool,
    /// `entity_graph_cull` (SOD-9; both renderers): entities and block entities in sections the graph did not reach are drawn dry.
    pub entity_graph_cull: bool,
    /// `vk_opaque_front_to_back` (SOD-15; only the Vulkan renderer's native terrain reads it).
    pub vk_opaque_front_to_back: bool,
    /// `vk_solid_split` (SOD-10; only the Vulkan renderer's native terrain reads it): `Auto` is on for integrated GPUs ([`SolidSplit::resolve`]).
    pub vk_solid_split: SolidSplit,
    /// `vk_gpu_occlusion` (two-phase GPU occlusion culling of the opaque terrain; only the Vulkan renderer's native terrain reads it).
    pub vk_gpu_occlusion: bool,
    /// `vk_watertight_seams` (SOD-6b; only the Vulkan renderer's native terrain reads it).
    pub vk_watertight_seams: bool,
    /// `vk_vertex_palette` (SOD-5; only the Vulkan renderer's native terrain reads it).
    pub vk_vertex_palette: bool,
    /// `emu_thread` (EP2; only the Vulkan renderer reads it): the GL emulator's work on a worker thread.
    pub emu_thread: bool,
    /// `entity_indirect` (SOD-16; only the Vulkan renderer's bindless entity batches read it).
    pub entity_indirect: bool,
    /// `vk_dry_entities_sink` (SOD-17; only the Vulkan renderer's emulator reads it).
    pub vk_dry_entities_sink: bool,
    /// `vk_native_model_walk` (SOD-18; only the Vulkan renderer's threaded emulator reads it).
    pub vk_native_model_walk: bool,
    /// `vk_gpu_pose` (E2; only the Vulkan renderer's threaded emulator reads it).
    pub vk_gpu_pose: bool,
    /// `vk_cached_clouds` (SOD-20; only the Vulkan renderer's emulator reads it).
    pub vk_cached_clouds: bool,
    /// `vk_sky_after_opaque` (SOD-22; only the Vulkan renderer's emulator reads it).
    pub vk_sky_after_opaque: bool,
    /// `vk_early_alpha` (PERF-RAIN; only the Vulkan renderer's emulator reads it).
    pub vk_early_alpha: bool,
    /// `be_cheap_culling` (GP-2; the Vulkan renderer only): the line-of-sight proofs of chests, signs, skulls and mobs are capped and their verdicts kept while eye and terrain
    /// (and, for a mob, its box) stay as they were.
    pub be_cheap_culling: bool,
    /// `chunk_audit` (RENDER-AUDIT self-check; the Vulkan renderer's terrain audit and the client's graph audit read it; GL keeps the light check).
    pub chunk_audit: ChunkAudit,
    /// `vk_pipeline_cache` (PIPELINE-CACHE; the Vulkan renderer only): the driver's compiled pipelines are kept in a file between runs.
    pub vk_pipeline_cache: bool,
    /// `vk_tier` (M0; only the Vulkan renderer reads it).
    pub vk_tier: VkTier,
    /// `rod_fix` (the default follows `renderer`).
    pub rod_fix: bool,
    /// `lazy_animation` (SOD-8; the default follows `renderer`, [`default_lazy_animation`]): animated sprites are written only when drawn.
    pub lazy_animation: bool,
    /// `client_relight`.
    pub client_relight: bool,
    /// `slab_shading_fix` (VK-S).
    pub slab_shading_fix: bool,
    /// `fps_limit` (VK-F): none when the key is absent (the game's Performance option decides).
    pub fps_limit: Option<FpsLimit>,
    /// `frame_limiter` (VK-F).
    pub frame_limiter: LimiterKind,
    /// `limiter_point` (VK-F).
    pub limiter_point: LimiterPoint,
    /// `weather_opacity` (EXT-RAIN, not vanilla): the rain and snow's alpha in per cent (100 = vanilla).
    pub weather_opacity: u8,
    /// `rain_radius` (LOWEND-5, not vanilla): with fancy graphics the rain and snow are drawn over the Fast radius (5 columns, 11 x 11) instead of the fancy 10 (21 x 21).
    pub fast_rain: bool,
    /// `entity_shadows` (LOWEND-6, not vanilla when off): the shadows under the mobs and players (`EntityRenderer.renderShadow`, fancy
    /// graphics); off skips the quads and sets the state they leave (`entity_render.rs`).
    pub entity_shadows: bool,
    /// `biome_blend` (GFXFIX-2, not vanilla unless 1): the radius of the biome colour average, 0 to 7.
    pub biome_blend: u8,
    /// `fog_cull` (LOWEND-FOG, not vanilla): the terrain sections wholly past the fog end are left out.
    pub fog_cull: crate::fog_cull::Mode,
    /// `dynamic_lights` (GFXFIX-3, not vanilla): held, dropped and burning light sources light their surroundings (the native Vulkan terrain only).
    pub dynamic_lights: crate::dyn_lights::Mode,
    /// `dynamic_lights_strength` (PT9-DYNLIGHT, not vanilla): the dynamic lights' brightness in per cent of the full one (100 = full).
    pub dynamic_lights_strength: u8,
    /// The `sound_<category>` levels in per cent (EXT-SND, not vanilla; 100 = vanilla), in the order of `sound_category::ALL`.
    pub sound_levels: crate::sound_category::Levels,
    /// `zoom_key` (EXT-ZOOM, not vanilla): holding the zoom key zooms (on by default).
    pub zoom_key: bool,
    /// `zoom_amount` (EXT-ZOOM2, not vanilla): the zoom's divisor, 2 to 10 (default 4).
    pub zoom_amount: u8,
    /// `zoom_easing` (EXT-ZOOM2): the zoom glides in and out (off by default).
    pub zoom_easing: bool,
    /// `zoom_easing_speed` (EXT-ZOOM2): 1 to 10 (default 5).
    pub zoom_easing_speed: u8,
    /// `zoom_scroll` (EXT-ZOOM2): the wheel sets the zoom amount while the zoom key is held (off by default: the wheel is the hotbar's).
    pub zoom_scroll: bool,
    /// `zoom_hide` (EXT-ZOOM2): what the HUD leaves out while zoomed.
    pub zoom_hide: crate::zoom::Hide,
    /// `depth_fog` (EXT-DEPTHFOG, not vanilla unless 100): the darkening of the fog colour towards the void and the void fog's pull-in of the fog distance, in per cent (100 = vanilla).
    pub depth_fog: u8,
    /// `connected_textures` (EXT-CTM, not vanilla): connected textures for glass, panes and bars (off = vanilla).
    pub connected_textures: crate::ctm::CtmLevel,
    /// `clear_glass_water` (not vanilla, default on): water draws no face against a glass or stained glass block, so glass under water is clear
    /// (`BlockRenderer::should_render_face`); off is 1.6.4's overlay of the water's texture on the glass.
    pub clear_glass_water: bool,
    /// `translucent_sort` (not vanilla, default on): the translucent layer (water, ice, stained glass) is sorted back to front and drawn far to near
    /// without depth writes, back faces culled (`translucent_sort`); off is 1.6.4's depth-only pass that keeps the nearest surface only.
    pub translucent_sort: bool,
    /// The particle options (VK-P): `particle_amount_<group>`, `potion_particles`, `far_block_particles`.
    pub particles: ParticleOptions,
    /// The "Details" toggles (VK-D).
    pub details: Details,
    /// `render_distance` (VK-RD): chunks, 2..=32; none = the game's presets decide.
    pub render_distance: Option<i32>,
    /// `render_distance_gl` (VK-UI): the render distance in chunks, 2..=16, of the OpenGL renderer when it is not one of the presets (16 / 8 / 4 / 2 chunks
    /// are the presets: no key, `viewDistance` of options.txt says it); none = the preset of options.txt decides.
    pub render_distance_gl: Option<i32>,
    /// The fog presets and curve (VK-FOG).
    pub fog: crate::fog_options::FogOptions,
    /// `mipmap_levels` and `anisotropic` (F5; only the Vulkan renderer's native terrain reads them).
    pub mip: crate::mip_options::MipOptions,
    /// `antialiasing` (F2, F3; only the Vulkan renderer reads it).
    pub aa: crate::aa_options::AaOption,
    /// The `light_overlay*` keys (EXT-LIGHTOV, not vanilla; `light_overlay.rs`): the light level overlay, off by default.
    pub light_overlay: crate::light_overlay::OverlayOptions,
    /// The `hud_*` keys (HUD-FADE, not vanilla; `hud_fade.rs`): the HUD parts' opacity and the idle fade, vanilla by default.
    pub hud: crate::hud_fade::HudOptions,
    /// The `clouds_far*` keys (CLOUDS-FAR, not vanilla; `clouds_far.rs`): clouds past the render distance with a fade-out, off by default.
    pub clouds_far: crate::clouds_far::CloudsFar,
    /// The `biome_atmosphere` / `atmos_particles` keys (ATM-2, not vanilla; `atmos_client.rs`): the biome atmosphere's particles, off by default.
    pub atmos: crate::atmos_client::AtmosOptions,
    /// The `chunk_fade_*` keys (FADE-IN, not vanilla; `chunk_fade.rs`; only the Vulkan renderer's native terrain reads them): off by default.
    pub chunk_fade: crate::chunk_fade::FadeOptions,
    /// The `shine_*` keys (SHINE, not vanilla; `shine.rs`): emissive glow, coloured light and bloom, off by default.
    pub shine: crate::shine::ShineOptions,
    /// The `hdr*` keys (HDR, not vanilla; `hdr.rs`, `docs/extensions/hdr/PLAN.md`): HDR output on an HDR display, off by default.
    pub hdr: crate::hdr::HdrOptions,
}

impl Default for GfxOptions {
    fn default() -> Self {
        Self {
            renderer: default_renderer().into(),
            gl_no_error_context: false,
            terrain_path: DrawPath::Native,
            particle_path: DrawPath::Native,
            entity_path: DrawPath::Native,
            gui_path: DrawPath::Native,
            sky_path: DrawPath::Native,
            item_path: DrawPath::Native,
            particle_culling: true,
            gpu_culling: GPU_CULLING_DEFAULT,
            vk_gpu_translucent: VK_GPU_TRANSLUCENT_DEFAULT,
            section_graph: SECTION_GRAPH_DEFAULT,
            vk_opaque_front_to_back: VK_OPAQUE_FRONT_TO_BACK_DEFAULT,
            vk_solid_split: VK_SOLID_SPLIT_DEFAULT,
            vk_gpu_occlusion: VK_GPU_OCCLUSION_DEFAULT,
            vk_watertight_seams: VK_WATERTIGHT_DEFAULT,
            vk_vertex_palette: VK_VERTEX_PALETTE_DEFAULT,
            section_graph_gl: false,
            region_cull: REGION_CULL_DEFAULT,
            cull_faces: CULL_FACES_DEFAULT,
            draw_lists: DRAW_LISTS_DEFAULT,
            entity_graph_cull: ENTITY_GRAPH_CULL_DEFAULT,
            emu_thread: EMU_THREAD_DEFAULT,
            entity_indirect: ENTITY_INDIRECT_DEFAULT,
            vk_dry_entities_sink: VK_DRY_ENTITIES_SINK_DEFAULT,
            vk_native_model_walk: VK_NATIVE_MODEL_WALK_DEFAULT,
            vk_gpu_pose: VK_GPU_POSE_DEFAULT,
            vk_cached_clouds: VK_CACHED_CLOUDS_DEFAULT,
            vk_sky_after_opaque: VK_SKY_AFTER_OPAQUE_DEFAULT,
            vk_early_alpha: VK_EARLY_ALPHA_DEFAULT,
            be_cheap_culling: BE_CHEAP_CULLING_DEFAULT,
            chunk_audit: CHUNK_AUDIT_DEFAULT,
            vk_pipeline_cache: VK_PIPELINE_CACHE_DEFAULT,
            vk_tier: VkTier::Auto,
            rod_fix: default_rod_fix(default_renderer()),
            lazy_animation: default_lazy_animation(default_renderer()),
            client_relight: false,
            slab_shading_fix: false,
            weather_opacity: 100,
            fast_rain: false,
            entity_shadows: true,
            biome_blend: crate::biome_blend::VANILLA,
            fog_cull: crate::fog_cull::Mode::Exact,
            dynamic_lights: crate::dyn_lights::Mode::Off,
            dynamic_lights_strength: crate::dyn_lights::DEFAULT_STRENGTH,
            sound_levels: crate::sound_category::VANILLA,
            zoom_key: true,
            zoom_amount: crate::zoom::AMOUNT_DEFAULT,
            zoom_easing: false,
            zoom_easing_speed: crate::zoom::SPEED_DEFAULT,
            zoom_scroll: false,
            zoom_hide: crate::zoom::Hide::Nothing,
            depth_fog: crate::depth_fog::DEFAULT,
            connected_textures: crate::ctm::CtmLevel::GlassPanes,
            clear_glass_water: true,
            translucent_sort: true,
            fps_limit: None,
            frame_limiter: LimiterKind::Smooth,
            limiter_point: LimiterPoint::BeforePresent,
            particles: ParticleOptions::default(),
            details: Details::default(),
            render_distance: None,
            render_distance_gl: None,
            fog: crate::fog_options::FogOptions::default(),
            mip: crate::mip_options::MipOptions::default(),
            aa: crate::aa_options::AaOption::default(),
            light_overlay: crate::light_overlay::OverlayOptions::default(),
            hud: crate::hud_fade::HudOptions::default(),
            clouds_far: crate::clouds_far::CloudsFar::default(),
            atmos: crate::atmos_client::AtmosOptions::default(),
            chunk_fade: crate::chunk_fade::FadeOptions::default(),
            shine: crate::shine::ShineOptions::default(),
            hdr: crate::hdr::HdrOptions::default(),
        }
    }
}

/// The renderer a file that never names one gets: the registry's default (Vulkan) in a build that has the Vulkan renderer, else `gl`.
pub fn default_renderer() -> &'static str {
    if cfg!(feature = "vulkan") {
        "vulkan"
    } else {
        "gl"
    }
}

/// The default of `rod_fix` for a renderer: off in the vanilla-exact GL renderer, on in the Vulkan one (decision Q2 of the track).
pub fn default_rod_fix(renderer: &str) -> bool {
    renderer == "vulkan"
}

/// The default of `lazy_animation` for a renderer: on with the Vulkan renderer (SOD-8), off with GL (it runs vanilla's upload sequence).
pub fn default_lazy_animation(renderer: &str) -> bool {
    renderer == "vulkan" && crate::anim_lazy::DEFAULT_ON_VULKAN
}

/// `lazy_animation` from the file / environment: `MC_LAZY_ANIMATION` (the bench tools' variable) wins over the file, then the key's `on` / `off`;
/// a bad value warns and keeps the renderer's default.
fn resolve_lazy_animation(env: &dyn Fn(&str) -> Option<String>, value: &dyn Fn(&str) -> Option<String>, renderer: &str, warnings: &mut Vec<String>) -> bool {
    let default = default_lazy_animation(renderer);
    if let Some(v) = env("MC_LAZY_ANIMATION") {
        return crate::anim_lazy::parse(Some(&v), default);
    }
    match value("lazy_animation") {
        None => default,
        Some(v) => match parse_bool(&v) {
            Some(b) => b,
            None => {
                warnings.push(format!("lazy_animation '{v}' is not on or off, using {}", if default { "on" } else { "off" }));
                default
            }
        },
    }
}

/// The live values of the boolean keys (what the render code reads); seeded from the parsed options, changed by [`set_bool`].
static LIVE: [AtomicBool; BOOL_KEYS.len()] = [const { AtomicBool::new(true) }, const { AtomicBool::new(false) }, const { AtomicBool::new(false) }, const { AtomicBool::new(false) }];
static OPTIONS: OnceLock<GfxOptions> = OnceLock::new();

/// A boolean value: `on` / `off`, `true` / `false`, `1` / `0`, `yes` / `no`, any case.
pub fn parse_bool(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "1" | "yes" => Some(true),
        "off" | "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

/// The options of a file's `key=value` map with `env` (the `MC_GFX_<KEY>` variables) over it. Warnings (an unknown key, a bad value)
/// are appended to `warnings`, one per cause.
pub fn resolve(file: &HashMap<String, String>, env: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>) -> GfxOptions {
    resolve_for(file, env, warnings, None)
}

/// [`resolve`] with the renderer-dependent defaults (`rod_fix`, `lazy_animation`) taken from the renderer that `running` names instead of the
/// file's `renderer` word (LIVE-APPLY: the Renderer row is a restart row, so an edit of it must not change these defaults in the running session).
fn resolve_for(file: &HashMap<String, String>, env: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>, running: Option<&str>) -> GfxOptions {
    let mut keys: Vec<&String> = file.keys().collect();
    keys.sort();
    for k in keys {
        if mc_settings::setting(k).is_none() {
            warnings.push(format!("unknown key '{k}' in the options file"));
        }
    }
    // (the environment wins over the file)
    let value = |key: &str| env(&format!("MC_GFX_{}", key.to_ascii_uppercase())).or_else(|| file.get(key).cloned());
    let mut o = GfxOptions::default();
    if let Some(v) = value("renderer") {
        let v = v.trim().to_ascii_lowercase();
        if v == "gl" || (v == "vulkan" && cfg!(feature = "vulkan")) {
            o.renderer = v;
        } else if v == "vulkan" {
            warnings.push("renderer 'vulkan' needs a build with the cargo feature vulkan, using gl".to_string());
        } else {
            warnings.push(format!("renderer '{v}' is not available, using gl"));
        }
    }
    for (key, slot) in [("terrain_path", &mut o.terrain_path), ("particle_path", &mut o.particle_path), ("gui_path", &mut o.gui_path), ("sky_path", &mut o.sky_path), ("item_path", &mut o.item_path)] {
        if let Some(v) = value(key) {
            match DrawPath::parse(&v) {
                Some(p) => *slot = p,
                None => warnings.push(format!("{key} '{v}' is not native or emulated, using native")),
            }
        }
    }
    if let Some(v) = value("particle_culling") {
        match parse_bool(&v) {
            Some(b) => o.particle_culling = b,
            None => warnings.push(format!("particle_culling '{v}' is not on or off, using on")),
        }
    }
    // (the default of `rod_fix` follows the renderer chosen above)
    let defaults_for = running.unwrap_or(&o.renderer).to_string();
    o.rod_fix = default_rod_fix(&defaults_for);
    if let Some(v) = value("rod_fix") {
        match parse_bool(&v) {
            Some(b) => o.rod_fix = b,
            None => warnings.push(format!("rod_fix '{v}' is not on or off, using {}", if o.rod_fix { "on" } else { "off" })),
        }
    }
    // (SOD-8: the default follows the renderer too; `MC_LAZY_ANIMATION` wins over the file)
    o.lazy_animation = resolve_lazy_animation(env, &value, &defaults_for, warnings);
    if let Some(v) = value("client_relight") {
        match parse_bool(&v) {
            Some(b) => o.client_relight = b,
            None => warnings.push(format!("client_relight '{v}' is not on or off, using off")),
        }
    }
    if let Some(v) = value("slab_shading_fix") {
        match parse_bool(&v) {
            Some(b) => o.slab_shading_fix = b,
            None => warnings.push(format!("slab_shading_fix '{v}' is not on or off, using off")),
        }
    }
    o.gpu_culling = resolve_gpu_culling(&value, warnings);
    o.vk_gpu_translucent = resolve_switch(&value, "vk_gpu_translucent", VK_GPU_TRANSLUCENT_DEFAULT, warnings);
    o.section_graph = resolve_switch(&value, "section_graph", SECTION_GRAPH_DEFAULT, warnings);
    o.section_graph_gl = resolve_switch(&value, "section_graph_gl", false, warnings);
    o.gl_no_error_context = resolve_switch(&value, "gl_no_error_context", false, warnings);
    o.region_cull = resolve_switch(&value, "region_cull", REGION_CULL_DEFAULT, warnings);
    o.cull_faces = resolve_switch(&value, "cull_faces", CULL_FACES_DEFAULT, warnings);
    o.draw_lists = resolve_switch(&value, "draw_lists", DRAW_LISTS_DEFAULT, warnings);
    o.entity_graph_cull = resolve_switch(&value, "entity_graph_cull", ENTITY_GRAPH_CULL_DEFAULT, warnings);
    o.vk_opaque_front_to_back = resolve_switch(&value, "vk_opaque_front_to_back", VK_OPAQUE_FRONT_TO_BACK_DEFAULT, warnings);
    o.vk_solid_split = resolve_solid_split(&value, warnings);
    o.vk_gpu_occlusion = resolve_switch(&value, "vk_gpu_occlusion", VK_GPU_OCCLUSION_DEFAULT, warnings);
    o.vk_watertight_seams = resolve_switch(&value, "vk_watertight_seams", VK_WATERTIGHT_DEFAULT, warnings);
    o.vk_vertex_palette = resolve_switch(&value, "vk_vertex_palette", VK_VERTEX_PALETTE_DEFAULT, warnings);
    o.emu_thread = resolve_emu_thread(&value, warnings);
    o.entity_indirect = resolve_switch(&value, "entity_indirect", ENTITY_INDIRECT_DEFAULT, warnings);
    o.vk_dry_entities_sink = resolve_switch(&value, "vk_dry_entities_sink", VK_DRY_ENTITIES_SINK_DEFAULT, warnings);
    o.vk_native_model_walk = resolve_switch(&value, "vk_native_model_walk", VK_NATIVE_MODEL_WALK_DEFAULT, warnings);
    o.vk_gpu_pose = resolve_switch(&value, "vk_gpu_pose", VK_GPU_POSE_DEFAULT, warnings);
    o.vk_cached_clouds = resolve_switch(&value, "vk_cached_clouds", VK_CACHED_CLOUDS_DEFAULT, warnings);
    o.vk_sky_after_opaque = resolve_switch(&value, "vk_sky_after_opaque", VK_SKY_AFTER_OPAQUE_DEFAULT, warnings);
    o.vk_early_alpha = resolve_switch(&value, "vk_early_alpha", VK_EARLY_ALPHA_DEFAULT, warnings);
    o.be_cheap_culling = resolve_switch(&value, "be_cheap_culling", BE_CHEAP_CULLING_DEFAULT, warnings);
    o.chunk_audit = resolve_chunk_audit(&value, warnings);
    o.vk_pipeline_cache = resolve_switch(&value, "vk_pipeline_cache", VK_PIPELINE_CACHE_DEFAULT, warnings);
    o.entity_path = resolve_entity_path(&value, warnings);
    o.vk_tier = resolve_vk_tier(&value, warnings);
    resolve_frame_limiter(&value, &mut o, warnings);
    o.particles = resolve_particles(file, env, warnings);
    o.details = resolve_details(&value, warnings);
    o.render_distance = resolve_render_distance(&value, "render_distance", RENDER_DISTANCE_RANGE, warnings);
    o.render_distance_gl = resolve_render_distance(&value, "render_distance_gl", GL_RENDER_DISTANCE_RANGE, warnings);
    if let Some(v) = value("weather_opacity") {
        match parse_percent(&v) {
            Some(p) => o.weather_opacity = p,
            None => warnings.push(format!("weather_opacity '{v}' is not 0 to 100, using 100")),
        }
    }
    if let Some(v) = value("rain_radius") {
        match v.trim().to_ascii_lowercase().as_str() {
            "fancy" => o.fast_rain = false,
            "fast" => o.fast_rain = true,
            _ => warnings.push(format!("rain_radius '{v}' is not fancy or fast, using fancy")),
        }
    }
    if let Some(v) = value("entity_shadows") {
        match parse_bool(&v) {
            Some(b) => o.entity_shadows = b,
            None => warnings.push(format!("entity_shadows '{v}' is not on or off, using on")),
        }
    }
    if let Some(v) = value("biome_blend") {
        match crate::biome_blend::parse_radius(&v) {
            Some(r) => o.biome_blend = r,
            None => warnings.push(format!("biome_blend '{v}' is not 0 to 7, using 1")),
        }
    }
    if let Some(v) = value("fog_cull") {
        match crate::fog_cull::Mode::parse(&v) {
            Some(m) => o.fog_cull = m,
            None => warnings.push(format!("fog_cull '{v}' is not off, exact or on, using exact")),
        }
    }
    if let Some(v) = value("dynamic_lights") {
        match crate::dyn_lights::Mode::parse(&v) {
            Some(m) => o.dynamic_lights = m,
            None => warnings.push(format!("dynamic_lights '{v}' is not off, fast or fancy, using off")),
        }
    }
    for (key, slot) in crate::sound_category::KEYS.iter().zip(o.sound_levels.iter_mut()) {
        if let Some(v) = value(key) {
            match parse_percent(&v) {
                Some(p) => *slot = p,
                None => warnings.push(format!("{key} '{v}' is not 0 to 100, using 100")),
            }
        }
    }
    if let Some(v) = value("zoom_key") {
        match parse_bool(&v) {
            Some(b) => o.zoom_key = b,
            None => warnings.push(format!("zoom_key '{v}' is not on or off, using on")),
        }
    }
    if let Some(v) = value("clear_glass_water") {
        match parse_bool(&v) {
            Some(b) => o.clear_glass_water = b,
            None => warnings.push(format!("clear_glass_water '{v}' is not on or off, using on")),
        }
    }
    if let Some(v) = value("translucent_sort") {
        match parse_bool(&v) {
            Some(b) => o.translucent_sort = b,
            None => warnings.push(format!("translucent_sort '{v}' is not on or off, using on")),
        }
    }
    if let Some(v) = value("connected_textures") {
        match crate::ctm::CtmLevel::parse(&v) {
            Some(l) => o.connected_textures = l,
            None => warnings.push(format!("connected_textures '{v}' is not on or off, using on")),
        }
    }
    resolve_zoom(&value, &mut o, warnings);
    if let Some(v) = value("dynamic_lights_strength") {
        match parse_percent(&v) {
            Some(p) => o.dynamic_lights_strength = p,
            None => warnings.push(format!("dynamic_lights_strength '{v}' is not 0 to 100, using 50")),
        }
    }
    if let Some(v) = value("depth_fog") {
        match parse_percent(&v) {
            Some(p) => o.depth_fog = p,
            None => warnings.push(format!("depth_fog '{v}' is not 0 to 100, using 100")),
        }
    }
    o.fog = crate::fog_options::resolve(&value, warnings);
    o.mip = crate::mip_options::resolve(&value, warnings);
    o.aa = crate::aa_options::resolve(&value, warnings);
    o.light_overlay = crate::light_overlay::resolve(&value, warnings);
    o.hud = crate::hud_fade::resolve(&value, warnings);
    o.clouds_far = crate::clouds_far::resolve(&value, warnings);
    o.atmos = crate::atmos_client::resolve(&value, warnings);
    o.chunk_fade = crate::chunk_fade::resolve(&value, warnings);
    o.shine = crate::shine::resolve(&value, warnings);
    o.hdr = crate::hdr::resolve(&value, warnings);
    o
}

/// The zoom keys after `zoom_key` (EXT-ZOOM2): `zoom_amount`, `zoom_easing`, `zoom_easing_speed`, `zoom_scroll`, `zoom_hide`.
#[cfg(test)]
pub const ZOOM_KEYS: &[&str] = &["zoom_amount", "zoom_easing", "zoom_easing_speed", "zoom_scroll", "zoom_hide"];

/// A whole number from `lo` to `hi`, with an optional unit after it (`4x`).
pub(crate) fn parse_ranged(v: &str, lo: u8, hi: u8, unit: char) -> Option<u8> {
    let n: u8 = v.trim().trim_end_matches(unit).trim().parse().ok()?;
    (lo..=hi).contains(&n).then_some(n)
}

fn resolve_zoom(value: &dyn Fn(&str) -> Option<String>, o: &mut GfxOptions, warnings: &mut Vec<String>) {
    use crate::zoom::{AMOUNT_RANGE, SPEED_RANGE};
    if let Some(v) = value("zoom_amount") {
        match parse_ranged(&v, AMOUNT_RANGE.0, AMOUNT_RANGE.1, 'x') {
            Some(n) => o.zoom_amount = n,
            None => warnings.push(format!("zoom_amount '{v}' is not {} to {}, using {}", AMOUNT_RANGE.0, AMOUNT_RANGE.1, o.zoom_amount)),
        }
    }
    if let Some(v) = value("zoom_easing") {
        match parse_bool(&v) {
            Some(b) => o.zoom_easing = b,
            None => warnings.push(format!("zoom_easing '{v}' is not on or off, using off")),
        }
    }
    if let Some(v) = value("zoom_easing_speed") {
        match parse_ranged(&v, SPEED_RANGE.0, SPEED_RANGE.1, ' ') {
            Some(n) => o.zoom_easing_speed = n,
            None => warnings.push(format!("zoom_easing_speed '{v}' is not {} to {}, using {}", SPEED_RANGE.0, SPEED_RANGE.1, o.zoom_easing_speed)),
        }
    }
    if let Some(v) = value("zoom_scroll") {
        match parse_bool(&v) {
            Some(b) => o.zoom_scroll = b,
            None => warnings.push(format!("zoom_scroll '{v}' is not on or off, using off")),
        }
    }
    if let Some(v) = value("zoom_hide") {
        match crate::zoom::Hide::parse(&v) {
            Some(h) => o.zoom_hide = h,
            None => warnings.push(format!("zoom_hide '{v}' is not nothing, crosshair, hud or both, using nothing")),
        }
    }
}

/// The frame limiter keys (VK-F).
fn resolve_frame_limiter(value: &dyn Fn(&str) -> Option<String>, o: &mut GfxOptions, warnings: &mut Vec<String>) {
    if let Some(v) = value("fps_limit") {
        match FpsLimit::parse(&v) {
            Some(l) => o.fps_limit = Some(l),
            None => warnings.push(format!("fps_limit '{v}' is not unlimited or a number from 10 to 1000, using the game's Performance option")),
        }
    }
    if let Some(v) = value("frame_limiter") {
        match LimiterKind::parse(&v) {
            Some(k) => o.frame_limiter = k,
            None => warnings.push(format!("frame_limiter '{v}' is not smooth or vanilla, using smooth")),
        }
    }
    if let Some(v) = value("limiter_point") {
        match LimiterPoint::parse(&v) {
            Some(p) => o.limiter_point = p,
            None => warnings.push(format!("limiter_point '{v}' is not before_present, before_input or after_present, using before_present")),
        }
    }
}

/// The options the store's map and `env` give: `MC_OPT_<KEY>` and the old `MC_GFX_<KEY>` variables over the file (silent for a key an edit touched),
/// the renderer forced to GL when `gl` (the Vulkan renderer could not start). This is the typed view of the one settings store (SET-2).
pub fn resolve_store(store: &crate::settings_store::Store, env: &dyn Fn(&str) -> Option<String>, gl: bool) -> GfxOptions {
    let env = store.env(env);
    if gl {
        resolve_gl(store.map(), &env)
    } else {
        resolve(store.map(), &env, &mut Vec::new())
    }
}

/// [`resolve_store`] over the process-wide store and the real environment.
fn effective(gl: bool) -> GfxOptions {
    let store = crate::settings_store::with(|s| s.clone());
    resolve_store(&store, &|name| std::env::var(name).ok(), gl)
}

/// [`effective`] for the running session (an edit, the file changed on disk): the renderer-dependent defaults follow the renderer that runs
/// (the start-up one, or GL after the fall back), not the file's `renderer` word, which only a restart applies.
fn effective_running() -> GfxOptions {
    if FALLEN_BACK.load(Ordering::Relaxed) {
        return effective(true);
    }
    let store = crate::settings_store::with(|s| s.clone());
    let env = store.env(&|name| std::env::var(name).ok());
    resolve_for(store.map(), &env, &mut Vec::new(), Some(&get().renderer))
}

/// The live values of the boolean keys take the options' (and the renderer that runs is told).
fn seed_live(o: &GfxOptions) {
    apply_live(o);
    RD_VULKAN.store(o.renderer == "vulkan", Ordering::Relaxed);
    apply_section_graph(o);
}

/// SOD-6: the section graph of the renderer that runs (`section_graph` with Vulkan, `section_graph_gl` with OpenGL) is switched as the options say.
fn apply_section_graph(o: &GfxOptions) {
    let vulkan = RD_VULKAN.load(Ordering::Relaxed);
    crate::section_graph::set_enabled(if vulkan { o.section_graph } else { o.section_graph_gl });
    // (SOD-6b: the faces on a section's box block only where the vertices are seam-exact: the Vulkan renderer's native terrain with the option on)
    crate::section_graph::set_seams_block(vulkan && o.vk_watertight_seams && o.terrain_path == DrawPath::Native);
}

/// The live values that can change while the client runs take the options' (the in-game screens, [`edit`]). `client_relight` and
/// `slab_shading_fix` too (LIVE-GFX): the game looks at [`relight_generation`] / [`slab_generation`] and meshes every section again (and builds or
/// drops the relight overlay), see `Game::reload_renderers`.
fn apply_live(o: &GfxOptions) {
    CTM_LIVE.store(o.connected_textures as u8, Ordering::Relaxed);
    LIVE[0].store(o.particle_culling, Ordering::Relaxed);
    crate::region_cull::set_enabled(o.region_cull);
    crate::face_cull::set_enabled(o.cull_faces);
    crate::render_world::set_draw_lists(o.draw_lists);
    crate::occlusion::set_graph_enabled(o.entity_graph_cull);
    crate::occlusion::set_be_cheap(o.be_cheap_culling);
    crate::occlusion::set_ent_cheap(o.be_cheap_culling);
    LIVE[1].store(o.rod_fix, Ordering::Relaxed);
    LIVE[2].store(o.client_relight, Ordering::Relaxed);
    LIVE[3].store(o.slab_shading_fix, Ordering::Relaxed);
    seed_details(&o.details);
    crate::biome_blend::set_radius(o.biome_blend);
    crate::dyn_lights::set_mode(o.dynamic_lights);
    crate::dyn_lights::set_strength(o.dynamic_lights_strength);
    crate::shine::set_live(&o.shine);
    RD_LIVE.store(o.render_distance.unwrap_or(0), Ordering::Relaxed);
    RD_GL_LIVE.store(o.render_distance_gl.unwrap_or(0), Ordering::Relaxed);
    CHUNK_AUDIT_LIVE.store(o.chunk_audit as u8, Ordering::Relaxed);
    crate::vk_backend::set_chunk_audit(o.chunk_audit);
    crate::vk_backend::set_pipeline_cache(o.vk_pipeline_cache);
}

fn install() -> &'static GfxOptions {
    OPTIONS.get_or_init(|| {
        let mut warnings = Vec::new();
        let store = crate::settings_store::with(|s| s.clone());
        let o = resolve(store.map(), &store.env(&|name| std::env::var(name).ok()), &mut warnings);
        for w in warnings {
            eprintln!("[client] graphics options: {w}");
        }
        seed_live(&o);
        let fog = Arc::new(o.fog.clone());
        let _ = GLOBAL.set(Mutex::new(Global { current: Arc::new(o.clone()), fog }));
        o
    })
}

/// Reads the options once, at start-up, from the settings store (`rust-extensions.txt`; opened here when `ext_options::init` has not) and the
/// environment.
pub fn init_from_args(args: &[String]) -> &'static GfxOptions {
    let game_dir = args.iter().position(|a| a == "--gameDir").and_then(|i| args.get(i + 1)).map(std::path::PathBuf::from).unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
    crate::settings_store::init(&game_dir, args);
    install()
}

/// The Vulkan renderer could not start and the client runs on GL: the live values whose default follows the renderer (`rod_fix`) take
/// the GL defaults, as if the file had said `renderer=gl` (an explicit key of the file or the environment still wins).
pub fn fall_back_to_gl(reason: &str) {
    FALLEN_BACK.store(true, Ordering::Relaxed);
    *FALLBACK_NOTE.lock().unwrap_or_else(|e| e.into_inner()) = Some(fallback_message(reason));
    get();
    let mut g = global();
    let eff = effective(true);
    seed_live(&eff);
    crate::anim_lazy::set_enabled(eff.lazy_animation);
    g.set_current(eff);
}

/// Whether [`fall_back_to_gl`] ran (the options are then resolved with `renderer=gl` forced).
static FALLEN_BACK: AtomicBool = AtomicBool::new(false);

/// What the player is told when the Vulkan renderer (the default) could not start (VULKAN-DEFAULT): the title screen shows it.
static FALLBACK_NOTE: Mutex<Option<String>> = Mutex::new(None);

/// The text of the notice for the reason the Vulkan renderer gave.
pub fn fallback_message(reason: &str) -> String {
    format!("Vulkan could not start on this computer ({reason}), so the game runs on OpenGL. To hide this, set Renderer to OpenGL in Options > Extensions > Performance.")
}

/// The notice to show the player when the game fell back from Vulkan to OpenGL, else `None`.
pub fn fallback_note() -> Option<String> {
    FALLBACK_NOTE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The options of the file map `file` with `renderer=gl` forced over everything (the environment `env` included).
fn resolve_gl(file: &HashMap<String, String>, env: &dyn Fn(&str) -> Option<String>) -> GfxOptions {
    let mut ignored = Vec::new();
    let env = |name: &str| if name == "MC_GFX_RENDERER" { Some("gl".to_string()) } else { env(name) };
    resolve(file, &env, &mut ignored)
}

/// The options of the file `text` with `renderer=gl` forced over everything (the environment `env` included).
#[cfg(test)]
fn gl_fallback(text: &str, env: &dyn Fn(&str) -> Option<String>) -> GfxOptions {
    let mut ignored = Vec::new();
    resolve_gl(&parse_file(text, &mut ignored), env)
}

/// The options as read at start-up (from the settings store and the environment if `init_from_args` was not called).
pub fn get() -> &'static GfxOptions {
    OPTIONS.get().unwrap_or_else(install)
}

/// Whether particle frustum culling is on (the live value).
pub fn particle_culling() -> bool {
    get();
    LIVE[0].load(Ordering::Relaxed)
}

/// Whether the fishing-line fix is on (the live value).
pub fn rod_fix() -> bool {
    get();
    LIVE[1].load(Ordering::Relaxed)
}

/// Whether the client relight is on (the live value): drawing reads the overlay light of `client_light.rs`.
pub fn client_relight() -> bool {
    get();
    LIVE[2].load(Ordering::Relaxed)
}

/// Whether the slab shading fix is on (the live value): the terrain mesher also reads the light under a hanging half block.
pub fn slab_shading_fix() -> bool {
    get();
    LIVE[3].load(Ordering::Relaxed)
}

/// The index of a boolean key.
fn bool_index(key: &str) -> Option<usize> {
    BOOL_KEYS.iter().position(|(k, _)| *k == key)
}

/// Sets a boolean key while the client runs (the diff / bench harness). Returns false for a key that is not a boolean key.
pub fn set_bool(key: &str, value: bool) -> bool {
    get();
    match bool_index(key) {
        Some(i) => {
            LIVE[i].store(value, Ordering::Relaxed);
            true
        }
        None => set_detail(key, value),
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// VK-D: the "Details" toggles (a separate block; docs/decisions/pending/vk-d-details.md). Client-side drawing only: a switched-off feature
// is skipped (its work too), no Random stream and no game state depends on any of them. The defaults draw vanilla's frame.
// ---------------------------------------------------------------------------------------------------------------------------------------

/// The Details booleans, in the order of [`DETAIL_LIVE`] and [`Details::flags`]; the second field is the default.
pub const DETAIL_BOOL_KEYS: [(&str, bool); 9] = [
    ("sky", true),
    ("stars", true),
    ("sun_moon", true),
    ("clouds", true),
    ("animated_textures", true),
    ("name_tags", true),
    ("beacon_beam", true),
    ("fps_overlay", false),
    ("deep_view", true),
];

/// `fog_scale`: the factor on the fog's start and end (1.0 = vanilla); the accepted range.
pub const FOG_SCALE_RANGE: (f32, f32) = (0.25, 4.0);

/// The Details options as parsed.
#[derive(Clone, Debug, PartialEq)]
pub struct Details {
    /// `fog_scale`: multiplies the linear fog's start and end (the render-distance fog; the liquid and blindness fogs are the game's, untouched).
    pub fog_scale: f32,
    /// The booleans in [`DETAIL_BOOL_KEYS`] order: `sky` (the sky planes, the horizon's dark disc and the sunrise glow), `stars`, `sun_moon`,
    /// `clouds`, `animated_textures` (off: the water / lava / fire / portal / compass / clock sprites keep frame 0), `name_tags`, `beacon_beam`,
    /// `fps_overlay` (the small counter, Rust-only).
    pub flags: [bool; DETAIL_BOOL_KEYS.len()],
}

// (`fog_scale` is always finite: the parser refuses anything else)
impl Eq for Details {}

impl Default for Details {
    fn default() -> Self {
        let mut flags = [false; DETAIL_BOOL_KEYS.len()];
        for (f, (_, d)) in flags.iter_mut().zip(DETAIL_BOOL_KEYS) {
            *f = d;
        }
        Self { fog_scale: 1.0, flags }
    }
}

/// The Details options from the file / environment values: a bad value warns once and keeps the default.
fn resolve_details(value: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>) -> Details {
    let mut d = Details::default();
    for (i, (key, default)) in DETAIL_BOOL_KEYS.iter().enumerate() {
        if let Some(v) = value(key) {
            match parse_bool(&v) {
                Some(b) => d.flags[i] = b,
                None => warnings.push(format!("{key} '{v}' is not on or off, using {}", if *default { "on" } else { "off" })),
            }
        }
    }
    if let Some(v) = value("fog_scale") {
        match v.trim().parse::<f32>() {
            Ok(x) if x.is_finite() => {
                let (lo, hi) = FOG_SCALE_RANGE;
                if x < lo || x > hi {
                    warnings.push(format!("fog_scale '{v}' is outside {lo} to {hi}, using {}", x.clamp(lo, hi)));
                }
                d.fog_scale = x.clamp(lo, hi);
            }
            _ => warnings.push(format!("fog_scale '{v}' is not a number, using 1")),
        }
    }
    d
}

/// The live values of the Details booleans (what the render code reads), seeded from the options, changed by [`set_bool`].
static DETAIL_LIVE: [AtomicBool; DETAIL_BOOL_KEYS.len()] = [
    const { AtomicBool::new(true) },
    const { AtomicBool::new(true) },
    const { AtomicBool::new(true) },
    const { AtomicBool::new(true) },
    const { AtomicBool::new(true) },
    const { AtomicBool::new(true) },
    const { AtomicBool::new(true) },
    const { AtomicBool::new(false) },
    const { AtomicBool::new(true) },
];
/// The live `fog_scale` (the bits of an `f32`).
static FOG_SCALE_BITS: AtomicU32 = AtomicU32::new(0x3F80_0000);

fn seed_details(d: &Details) {
    for (live, on) in DETAIL_LIVE.iter().zip(d.flags) {
        live.store(on, Ordering::Relaxed);
    }
    FOG_SCALE_BITS.store(d.fog_scale.to_bits(), Ordering::Relaxed);
}

fn set_detail(key: &str, value: bool) -> bool {
    match DETAIL_BOOL_KEYS.iter().position(|(k, _)| *k == key) {
        Some(i) => {
            DETAIL_LIVE[i].store(value, Ordering::Relaxed);
            true
        }
        None => false,
    }
}

// ---- VK11: GPU-driven culling of the native terrain (a separate block; docs/decisions/pending/vk11-gpu-culling.md) ----

/// The default of `gpu_culling`: on, because the bench showed a gain (the bench world at view 10 and 16: +9 to +14 % fps over the CPU draw lists, see
/// `docs/decisions/pending/vk11-gpu-culling.md`). The picture is the same either way; a device without `drawIndirectCount` uses the CPU lists.
pub const GPU_CULLING_DEFAULT: bool = true;

/// The default of `vk_gpu_translucent` (SOD-7): on. The translucent pass' commands are made by an ordered compaction on the GPU; every frame is
/// byte-identical to the CPU path's (`MC_GFX_DIFF=vk_gpu_translucent`), and the render thread saves the draw list it built per section.
pub const VK_GPU_TRANSLUCENT_DEFAULT: bool = true;

/// The default of `vk_opaque_front_to_back` (SOD-15): on. The GPU-made opaque pass draws its regions nearest first so early-Z rejects hidden fragments;
/// the picture is the same (`MC_GFX_DIFF=vk_opaque_front_to_back`, the CPU lists as the deterministic gate).
pub const VK_OPAQUE_FRONT_TO_BACK_DEFAULT: bool = true;

/// `vk_solid_split` (SOD-10, IGPU-1): the opaque terrain's solid quads are drawn without the alpha test (early-Z); the picture is the same
/// (`MC_GFX_DIFF=vk_solid_split`, the CPU lists as the deterministic gate). On an NVIDIA card the second pass costs more than early-Z saves
/// (`docs/decisions/pending/sod10-solid-split.md`), but the discard shader loses early-Z on AMD integrated GPUs, so the default is `auto`: the
/// graphics card test's tier rule decides (`gpu_tiers.rs`: off on a discrete card that fills at 10 Gpix/s or more, on otherwise; user 2026-11-12;
/// `docs/decisions/pending/igpu-vulkan-wins.md`, `docs/extensions/perf/IGPU-VULKAN-AUDIT.md` I-1). An explicit `on` / `off` wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SolidSplit {
    Auto,
    On,
    Off,
}

impl SolidSplit {
    /// Whether the split is on; `auto_pick` is what the graphics card test picked for `auto` (`gpu_bench::word`).
    #[cfg(any(feature = "vulkan", test))]
    pub fn resolve(self, auto_pick: bool) -> bool {
        match self {
            SolidSplit::Auto => auto_pick,
            SolidSplit::On => true,
            SolidSplit::Off => false,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            SolidSplit::Auto => "auto",
            SolidSplit::On => "on",
            SolidSplit::Off => "off",
        }
    }
}

/// Auto (user 2026-11-12): on measured RTX 4060 Ti the split is slower (+5..14 % frame GPU ms), the tier rule turns it off there; the iGPU gain is unmeasured.
pub const VK_SOLID_SPLIT_DEFAULT: SolidSplit = SolidSplit::Auto;

/// `vk_solid_split` from the file / environment value (`auto`, `on` / `off` and their spellings): a bad value warns and keeps the default.
fn resolve_solid_split(value: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>) -> SolidSplit {
    match value("vk_solid_split") {
        None => VK_SOLID_SPLIT_DEFAULT,
        Some(v) if v.trim().eq_ignore_ascii_case("auto") => SolidSplit::Auto,
        Some(v) => match parse_bool(&v) {
            Some(true) => SolidSplit::On,
            Some(false) => SolidSplit::Off,
            None => {
                warnings.push(format!("vk_solid_split '{v}' is not auto, on or off, using the default"));
                VK_SOLID_SPLIT_DEFAULT
            }
        },
    }
}

/// The default of `vk_gpu_occlusion`: the two-phase occlusion culling of the opaque terrain (`render-vk` `terrain/occlude.rs`). The picture is the same
/// (`MC_GFX_DIFF=vk_gpu_occlusion`); see `docs/decisions/pending/gpu-occlusion.md` for the measurements behind the default.
pub const VK_GPU_OCCLUSION_DEFAULT: bool = true;

// ---- M0: the tier of the Vulkan renderer (a separate block; docs/decisions/pending/n1c-bindless-entities.md) ----

/// `vk_tier`: how much of the hardware the Vulkan renderer's native paths may use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VkTier {
    /// The modern paths wherever the device has what they use (descriptor indexing for the bindless entity textures), else the baseline.
    #[default]
    Auto,
    /// Never the modern paths: one batch per texture, as on a device without descriptor indexing (A/B, debugging).
    Baseline,
    /// The modern paths; a device that cannot says so and uses the baseline.
    Modern,
}

impl VkTier {
    pub fn parse(v: &str) -> Option<VkTier> {
        match v.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(VkTier::Auto),
            "baseline" => Some(VkTier::Baseline),
            "modern" => Some(VkTier::Modern),
            _ => None,
        }
    }
}

/// `vk_tier` from the file / environment value: a bad value warns and keeps auto.
fn resolve_vk_tier(value: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>) -> VkTier {
    match value("vk_tier") {
        None => VkTier::Auto,
        Some(v) => VkTier::parse(&v).unwrap_or_else(|| {
            warnings.push(format!("vk_tier '{v}' is not auto, baseline or modern, using auto"));
            VkTier::Auto
        }),
    }
}

/// `entity_path=native|emulated` (N1, `renderer=vulkan` only): `native` (default) draws the model parts of the entities and block entities as
/// instances of device meshes batched by GL state (`render-vk`'s `entities`); `emulated` keeps one display list per part through the emulator
/// (debug / comparison). A bad value warns and keeps native.
fn resolve_entity_path(value: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>) -> DrawPath {
    match value("entity_path") {
        None => DrawPath::Native,
        Some(v) => DrawPath::parse(&v).unwrap_or_else(|| {
            warnings.push(format!("entity_path '{v}' is not native or emulated, using native"));
            DrawPath::Native
        }),
    }
}

/// The default of `region_cull` (SOD-19): on. `cullChunks` sets a render chunk's frustum flag without its own test where the region, the column or a
/// quarter of it is wholly inside or outside the frustum (with a margin); the flags are the per-chunk test's (`region_cull.rs` tests them against it).
pub const REGION_CULL_DEFAULT: bool = true;

/// The default of `cull_faces` (CULL-FACES): on. A face on the wall of its cell that looks into a solid neighbour is not meshed; the faces are back faces to every
/// viewer outside the blocks, so no pixel changes (`face_cull.rs`; `MC_GFX_DIFF=cull_faces` and the mesh tests prove it).
pub const CULL_FACES_DEFAULT: bool = true;

/// The default of `draw_lists` (PERF-1, PERF-2): on. The same sections are drawn in the same order and the F3 numbers are the same; only the scans of the whole window and the
/// counts of frames that show none are gone.
pub const DRAW_LISTS_DEFAULT: bool = true;

/// The default of `entity_graph_cull` (SOD-9): on. An entity or chest whose bounds touch only sections the section graph's walk left untouched cannot win a depth
/// test, so it is drawn dry like one C1 hides (`MC_GFX_DIFF=entity_graph_cull` proves it); it does nothing while the graph is off.
pub const ENTITY_GRAPH_CULL_DEFAULT: bool = true;

// ---- SOD-6: the section graph (a separate block; docs/decisions/pending/<branch>.md) ----

/// The default of `section_graph` (the Vulkan renderer's): on, together with [`VK_WATERTIGHT_DEFAULT`]. `MC_GFX_DIFF=section_graph` proves the picture
/// the same; with the seam-exact vertices the faces on a section's box block too, and caves and valleys leave most of their sections out (the bench of
/// `docs/decisions/pending/sod6-section-graph.md`). The OpenGL renderer's `section_graph_gl` stays off.
pub const SECTION_GRAPH_DEFAULT: bool = true;

/// The default of `vk_watertight_seams` (SOD-6b): on. Not vanilla (the Vulkan renderer only): the 1-pixel seam cracks of the original are gone.
pub const VK_WATERTIGHT_DEFAULT: bool = true;

/// The default of `vk_vertex_palette` (SOD-5): on. The picture is byte-identical to the 28-byte vertex (`MC_GFX_DIFF=vertex_palette`); the vertices take
/// 16 bytes instead of 28 on the graphics card.
pub const VK_VERTEX_PALETTE_DEFAULT: bool = true;

/// The default of `entity_indirect` (SOD-16): on. The draws are the same commands in the same order (`MC_GFX_DIFF=entity_indirect`); a batch is one indirect
/// call instead of one draw per mesh. It only matters on the modern tier (bindless entity textures), and is ignored elsewhere.
pub const ENTITY_INDIRECT_DEFAULT: bool = true;

/// The default of `vk_dry_entities_sink` (SOD-17): on. A hidden entity's renderer leaves the emulator in the state its full call stream leaves
/// (`render_vk::emu::dry`'s tests, `MC_GFX_DIFF=vk_dry_entities_sink`); only the Vulkan renderer reads it.
pub const VK_DRY_ENTITIES_SINK_DEFAULT: bool = true;

/// The default of `vk_native_model_walk` (SOD-18): on. The worker runs the same region ops in the same order, only as one command per batch
/// (`render_vk::entities::walk`, `MC_GFX_DIFF=vk_native_model_walk`); only the Vulkan renderer with `emu_thread` reads it.
pub const VK_NATIVE_MODEL_WALK_DEFAULT: bool = true;
/// The default of `vk_gpu_pose` (E2): on (user decision 2026-11-10, after the side-by-side pictures: 0 differing pixels in 9 scenes). The part matrices of the entity models are made by a compute pass
/// before the frame's draws (`render_vk::entities::pose`, `MC_GFX_DIFF=vk_gpu_pose` with `MC_GFX_DIFF_LOOK=1`); only the Vulkan renderer with `emu_thread` reads it.
pub const VK_GPU_POSE_DEFAULT: bool = true;
/// The default of `vk_cached_clouds` (SOD-20): on. The fancy clouds are drawn from a mesh kept on the graphics card; every frame is byte-identical to the
/// tesselator batch's (`MC_GFX_DIFF=vk_cached_clouds`); only the Vulkan renderer with `sky_path=native` reads it.
pub const VK_CACHED_CLOUDS_DEFAULT: bool = true;
/// The default of `vk_sky_after_opaque` (SOD-22): on. The sky is drawn after the opaque terrain with the viewport's depth range `[0, 0]` and the depth
/// function EQUAL, so it reaches only the pixels the terrain left clear; the picture is the same (`MC_GFX_DIFF=vk_sky_after_opaque`). It is taken only
/// when nothing between the sky and the terrain reads the colour (no clouds drawn before the terrain); only the Vulkan renderer reads it.
pub const VK_SKY_AFTER_OPAQUE_DEFAULT: bool = true;
/// The default of `vk_early_alpha` (PERF-RAIN): on. The fragment stage of a draw with the alpha test GREATER / GEQUAL tests colour x texture 0 alpha before it
/// samples the lightmap and discards when the lightmap (alpha in [0, 1]) cannot lift it over the reference; the picture is the same (`MC_GFX_DIFF=vk_early_alpha`).
pub const VK_EARLY_ALPHA_DEFAULT: bool = true;
/// The default of `vk_pipeline_cache` (PIPELINE-CACHE): on. The renderer keeps one `VkPipelineCache` and saves it in `cache/vk-pipeline-<vendor>-<device>-<driver>.bin` (after the first
/// minute and at exit); the next run starts from it, so the pipelines the emulator makes when a state first shows up are found, not compiled. A file of another card, driver or build
/// is not read. The pictures are the same. Only the Vulkan renderer reads it.
pub const VK_PIPELINE_CACHE_DEFAULT: bool = true;
/// The default of `be_cheap_culling` (GP-2): on. A chest, sign or skull's line-of-sight proof is capped at 150 probes (the full proof is 3000; a failing one cost 10 us a block
/// entity in a farm scene, its draw 0.3 us, so a block entity drawn although hidden is the cheaper side), and its verdict is kept while the eye bits and the renderer's
/// `Source::mask_epoch` are those it was made for (`MC_BE_MEMO_CHECK=1` proves every kept verdict again, `MC_GFX_DIFF=be_cheap_culling` compares the frames).
/// Only the Vulkan renderer reads it.
pub const BE_CHEAP_CULLING_DEFAULT: bool = true;

/// The RENDER-AUDIT self-check (`chunk_audit`): what the audit of the Vulkan terrain and of the client's section graph does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkAudit {
    /// No audit work at all: no listed-id judge, no book scan, no graph audit (a lost section is not healed).
    Off,
    /// Today's check: the listed ids every pass, 16 table slots every 4th frame, the graph every 3rd frame.
    Light,
    /// The whole table over 64 frames (a slice every frame), the graph every frame.
    Full,
}

/// The default of `chunk_audit`: light (the check that has always run).
pub const CHUNK_AUDIT_DEFAULT: ChunkAudit = ChunkAudit::Light;

/// The live value of `chunk_audit` (the renderer that runs reads it through [`chunk_audit`]).
static CHUNK_AUDIT_LIVE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);

/// `chunk_audit` from the file / environment value: a bad value warns and keeps the default.
fn resolve_chunk_audit(value: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>) -> ChunkAudit {
    match value("chunk_audit") {
        None => CHUNK_AUDIT_DEFAULT,
        Some(v) => match v.as_str() {
            "off" => ChunkAudit::Off,
            "light" => ChunkAudit::Light,
            "full" => ChunkAudit::Full,
            _ => {
                warnings.push(format!("chunk_audit '{v}' is not off, light or full, using light"));
                CHUNK_AUDIT_DEFAULT
            }
        },
    }
}

/// The self-check as it runs now. Only the Vulkan renderer has it: with GL the light check stays (the option is a Vulkan-only row).
pub fn chunk_audit() -> ChunkAudit {
    if !RD_VULKAN.load(Ordering::Relaxed) {
        return ChunkAudit::Light;
    }
    match CHUNK_AUDIT_LIVE.load(Ordering::Relaxed) {
        0 => ChunkAudit::Off,
        2 => ChunkAudit::Full,
        _ => ChunkAudit::Light,
    }
}

/// Whether the client's graph audit looks at the walk of frame `frame` (counted from 1) in `mode`: every third frame in Light, every frame in Full,
/// never in Off.
pub fn graph_audit_due(mode: ChunkAudit, frame: u64) -> bool {
    match mode {
        ChunkAudit::Off => false,
        ChunkAudit::Light => frame.is_multiple_of(graph_audit_period()),
        ChunkAudit::Full => true,
    }
}

/// CLIENT-PLAN-3 AUDIT-SAMPLE (user decision D1): the frames between two graph audits in Light, 16 (it was 3; `MC_AUDIT_SAMPLE=off` brings 3 back).
/// The render thread's judge of the listed ids samples the same way (`render_vk::terrain::audit::SAMPLE_PERIOD`, 16 too; the client builds without
/// the Vulkan crate, so the number is spelled here).
pub fn graph_audit_period() -> u64 {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var("MC_AUDIT_SAMPLE").map_or(true, |v| !matches!(v.trim(), "off" | "0"))) {
        16
    } else {
        3
    }
}

/// An on / off key from the file / environment value: a bad value warns and keeps the default.
fn resolve_switch(value: &dyn Fn(&str) -> Option<String>, key: &str, default: bool, warnings: &mut Vec<String>) -> bool {
    match value(key) {
        None => default,
        Some(v) => parse_bool(&v).unwrap_or_else(|| {
            warnings.push(format!("{key} '{v}' is not on or off, using {}", if default { "on" } else { "off" }));
            default
        }),
    }
}

/// `gpu_culling` from the file / environment value: a bad value warns and keeps the default.
fn resolve_gpu_culling(value: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>) -> bool {
    match value("gpu_culling") {
        None => GPU_CULLING_DEFAULT,
        Some(v) => parse_bool(&v).unwrap_or_else(|| {
            warnings.push(format!("gpu_culling '{v}' is not on or off, using {}", if GPU_CULLING_DEFAULT { "on" } else { "off" }));
            GPU_CULLING_DEFAULT
        }),
    }
}

// ---- EP2: the GL emulator's work on a worker thread (a separate block; docs/decisions/pending/ep-entity-path.md, "emu_thread") ----

/// The default of `emu_thread`: off until the interleaved A/B bench decides (the picture is the same either way).
pub const EMU_THREAD_DEFAULT: bool = true;

/// `emu_thread` from the file / environment value: a bad value warns and keeps the default.
fn resolve_emu_thread(value: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>) -> bool {
    match value("emu_thread") {
        None => EMU_THREAD_DEFAULT,
        Some(v) => parse_bool(&v).unwrap_or_else(|| {
            warnings.push(format!("emu_thread '{v}' is not on or off, using {}", if EMU_THREAD_DEFAULT { "on" } else { "off" }));
            EMU_THREAD_DEFAULT
        }),
    }
}

// ---- VK-P: particle amounts, potion particles, far block particles (not vanilla; the defaults keep every particle) ----

/// The particle groups `particle_amount_<group>` sets, in the order of [`ParticleOptions::amounts`] (the particles' `Group`).
pub const PARTICLE_GROUPS: [&str; 10] = ["block_break", "explosion", "smoke", "water", "potion", "crit", "portal", "redstone", "flame", "other"];

/// Whether a key belongs to this block: `potion_particles`, `far_block_particles`, `particle_amount_<group>`.
#[cfg(test)]
pub fn is_particle_key(key: &str) -> bool {
    matches!(key, "potion_particles" | "far_block_particles") || key.strip_prefix("particle_amount_").is_some_and(|g| PARTICLE_GROUPS.contains(&g))
}

/// The particle options (VK-P). `amounts` are per cent of the particles a group makes: 100 keeps all (vanilla), less drops a share after
/// they are made (the draws of the making all happen; see `particles/mod.rs`, `admitted`). `potion_particles` off drops the mob and
/// witch swirls; `far_block_particles` off drops the block chips beyond 8 blocks of the camera.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParticleOptions {
    /// `particle_amount_<group>` in per cent, in the order of [`PARTICLE_GROUPS`].
    pub amounts: [u8; PARTICLE_GROUPS.len()],
    /// `potion_particles`.
    pub potion_particles: bool,
    /// `far_block_particles`.
    pub far_block_particles: bool,
}

impl Default for ParticleOptions {
    fn default() -> Self {
        Self { amounts: [100; PARTICLE_GROUPS.len()], potion_particles: true, far_block_particles: true }
    }
}

/// A per cent value, 0 to 100 (a trailing `%` is accepted).
pub fn parse_percent(v: &str) -> Option<u8> {
    let p: u8 = v.trim().trim_end_matches('%').trim().parse().ok()?;
    (p <= 100).then_some(p)
}

/// The particle options of a file's `key=value` map with `env` over it, as [`resolve`] does for the others. A bad value warns and keeps
/// the default.
pub fn resolve_particles(file: &HashMap<String, String>, env: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>) -> ParticleOptions {
    let value = |key: &str| env(&format!("MC_GFX_{}", key.to_ascii_uppercase())).or_else(|| file.get(key).cloned());
    let mut o = ParticleOptions::default();
    for (i, group) in PARTICLE_GROUPS.iter().enumerate() {
        let key = format!("particle_amount_{group}");
        if let Some(v) = value(&key) {
            match parse_percent(&v) {
                Some(p) => o.amounts[i] = p,
                None => warnings.push(format!("{key} '{v}' is not 0 to 100, using 100")),
            }
        }
    }
    if let Some(v) = value("potion_particles") {
        match parse_bool(&v) {
            Some(b) => o.potion_particles = b,
            None => warnings.push(format!("potion_particles '{v}' is not on or off, using on")),
        }
    }
    if let Some(v) = value("far_block_particles") {
        match parse_bool(&v) {
            Some(b) => o.far_block_particles = b,
            None => warnings.push(format!("far_block_particles '{v}' is not on or off, using on")),
        }
    }
    o
}

/// The particle options now (the file and the environment at the start; the in-game screens change them, see [`epoch`]).
pub fn particle_options() -> ParticleOptions {
    current().particles.clone()
}

fn detail(i: usize) -> bool {
    get();
    DETAIL_LIVE[i].load(Ordering::Relaxed)
}

/// `fog_scale`: the factor on the fog's start and end (1.0 = vanilla).
pub fn fog_scale() -> f32 {
    get();
    f32::from_bits(FOG_SCALE_BITS.load(Ordering::Relaxed))
}

/// The fog distance `distance` (the render distance, or what darkness shortens it to) times `scale`; 1.0 returns it untouched, bit for bit.
pub fn scaled_fog(distance: f32, scale: f32) -> f32 {
    if scale == 1.0 {
        distance
    } else {
        distance * scale
    }
}

/// The fog presets and curve (VK-FOG) now: the start-up values, or what the in-game screens set (a snapshot per call).
pub fn fog() -> Arc<crate::fog_options::FogOptions> {
    get();
    let g = global();
    Arc::clone(&g.fog)
}

/// The sound category levels now, in per cent, in the order of `sound_category::ALL` (what the in-game screen sets; EXT-SND).
pub fn sound_levels() -> crate::sound_category::Levels {
    current().sound_levels
}

/// `weather_opacity` now: the rain and snow's alpha in per cent (what the in-game screens set).
pub fn weather_opacity() -> u8 {
    current().weather_opacity
}
/// `rain_radius` now: whether the rain and snow are drawn over the Fast radius also under fancy graphics (LOWEND-5).
pub fn fast_rain() -> bool {
    current().fast_rain
}

/// `clear_glass_water` now: whether water leaves out its faces against glass blocks (the mesher reads it when it is made).
pub fn clear_glass_water() -> bool {
    current().clear_glass_water
}

/// `translucent_sort` now: whether the translucent layer is sorted (the mesher reads it when it is made, the renderer every frame). Stained glass
/// (`bp_stained_glass`) is a translucent block 1.6.4 does not have, and only a sort draws it right with the water (PT22-B2): while the world has it,
/// the layer is sorted whatever the option says; the option off keeps 1.6.4's depth-only pass for worlds without stained glass.
pub fn translucent_sort() -> bool {
    translucent_sorted(current().translucent_sort, mc_core::bp_ext::render::is(mc_backports::Feature::StainedGlass))
}

/// The rule of [`translucent_sort`]: the option, or stained glass in the world.
pub fn translucent_sorted(option: bool, stained_glass: bool) -> bool {
    option || stained_glass
}

/// `entity_shadows` now (LOWEND-6): whether the shadows under the mobs and players are drawn.
pub fn entity_shadows() -> bool {
    current().entity_shadows
}

/// `fog_cull` now (LOWEND-FOG).
pub fn fog_cull() -> crate::fog_cull::Mode {
    current().fog_cull
}

/// The live `connected_textures` (a `CtmLevel` as a number): read when an atlas is stitched.
static CTM_LIVE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(crate::ctm::CtmLevel::GlassPanes as u8);

/// `connected_textures` now (EXT-CTM): the level the block atlas is stitched with. The game stitches it again when [`ctm_generation`] moves.
pub fn connected_textures() -> crate::ctm::CtmLevel {
    get();
    match CTM_LIVE.load(Ordering::Relaxed) {
        1 => crate::ctm::CtmLevel::Pack,
        2 => crate::ctm::CtmLevel::Glass,
        3 => crate::ctm::CtmLevel::GlassPanes,
        _ => crate::ctm::CtmLevel::Off,
    }
}

/// `zoom_key` now: holding the zoom key zooms.
pub fn zoom_key() -> bool {
    current().zoom_key
}

/// The zoom options now (EXT-ZOOM2): the amount, the glide, the wheel and what the HUD hides.
pub fn zoom() -> crate::zoom::Options {
    let o = current();
    crate::zoom::Options { amount: o.zoom_amount, easing: o.zoom_easing, speed: o.zoom_easing_speed, scroll: o.zoom_scroll, hide: o.zoom_hide }
}

/// The far clouds now (CLOUDS-FAR): off, or the distance and the fade.
pub fn clouds_far() -> crate::clouds_far::CloudsFar {
    current().clouds_far
}

/// `cloud_height` now (WG-D6): the cloud layer's height in blocks (128, vanilla's, unless the option moved it).
pub fn cloud_height() -> f32 {
    f32::from(current().clouds_far.height)
}

/// The biome atmosphere's options now (ATM-2): the master switch and the particle quality (live).
pub fn atmos() -> crate::atmos_client::AtmosOptions {
    current().atmos
}

/// The HUD options now (HUD-FADE): the parts' opacity and the idle fade.
pub fn hud() -> crate::hud_fade::HudOptions {
    current().hud
}

/// `depth_fog` now: the darkening of the fog colour towards the void and the void fog's pull-in of the fog distance, in per cent (100 = vanilla).
pub fn depth_fog() -> u8 {
    current().depth_fog
}

/// The sky planes, the horizon's dark disc and the sunrise glow are drawn.
pub fn sky() -> bool {
    detail(0)
}
/// The stars are drawn.
pub fn stars() -> bool {
    detail(1)
}
/// The sun and the moon are drawn.
pub fn sun_moon() -> bool {
    detail(2)
}
/// The clouds are drawn.
pub fn clouds() -> bool {
    detail(3)
}
/// The block atlas's animated sprites and the compass and clock tick.
pub fn animated_textures() -> bool {
    detail(4)
}
/// Name tags are drawn.
pub fn name_tags() -> bool {
    detail(5)
}
/// The beacon's beam is drawn.
pub fn beacon_beam() -> bool {
    detail(6)
}
/// The FPS counter is drawn.
pub fn fps_overlay() -> bool {
    detail(7)
}
/// DEEP-EXPOSED-VIEW: the Deep seen through an opening in the bedrock is drawn (the client asks the server for those sections); off: the dark floor.
pub fn deep_view() -> bool {
    detail(8)
}

// ---- VK-RD: the render distance in chunks (a separate block; docs/decisions/pending/vk-rd-render-distance.md) ----

/// The smallest and largest `render_distance`, in chunks, with the Vulkan renderer (the slider goes to 80; native chunks, not LOD).
/// 2, 4, 8 and 16 are the game's Tiny, Short, Normal and Far presets.
pub const RENDER_DISTANCE_RANGE: (i32, i32) = (2, 80);
/// The same for the OpenGL renderer (`render_distance_gl`): vanilla's Far, 16 chunks, is the most.
pub const GL_RENDER_DISTANCE_RANGE: (i32, i32) = (2, 16);

/// The chunks a Far / Normal / Short / Tiny preset (`GameOptions.viewDistance` 0..=3) stands for: `256 >> preset` blocks.
pub fn preset_chunks(preset: i32) -> i32 {
    16 >> preset.clamp(0, 3)
}

/// The preset (0..=3) whose logic (the fog colour's sunrise tint, the sky pass, the fog brightness) a render distance in chunks follows: the
/// largest preset that is not farther than the distance (16 or more is Far, 8 to 15 Normal, 4 to 7 Short, below that Tiny).
pub fn preset_of(chunks: i32) -> i32 {
    match chunks {
        16.. => 0,
        8..=15 => 1,
        4..=7 => 2,
        _ => 3,
    }
}

/// The preset (0 Far .. 3 Tiny) whose distance (16 / 8 / 4 / 2 chunks) is nearest to `chunks`; halfway between two, the farther one. This is what the in-game
/// slider writes to `viewDistance` of options.txt, so a vanilla game reads a sensible value from it.
pub fn nearest_preset(chunks: i32) -> i32 {
    (0..=3).min_by_key(|&p| ((preset_chunks(p) - chunks).abs(), p)).unwrap_or(0)
}

/// Whether `chunks` is exactly one of the presets' distances (16, 8, 4, 2).
pub fn is_preset_chunks(chunks: i32) -> bool {
    preset_chunks(nearest_preset(chunks)) == chunks
}

/// The `key` (`render_distance`, `render_distance_gl`) from the file / environment value: a number in `range` (a number outside it is limited, with a
/// warning); anything else warns and means no value.
fn resolve_render_distance(value: &dyn Fn(&str) -> Option<String>, key: &str, range: (i32, i32), warnings: &mut Vec<String>) -> Option<i32> {
    let v = value(key)?;
    let (lo, hi) = range;
    match v.trim().parse::<i64>() {
        Ok(n) => {
            let c = n.clamp(lo as i64, hi as i64) as i32;
            if c as i64 != n {
                warnings.push(format!("{key} '{v}' is outside {lo} to {hi}, using {c}"));
            }
            Some(c)
        }
        Err(_) => {
            warnings.push(format!("{key} '{v}' is not a number from {lo} to {hi}, using the game's render distance option"));
            None
        }
    }
}

/// Whether the Vulkan renderer is the one running (the `render_distance` value and the in-game slider apply only then).
static RD_VULKAN: AtomicBool = AtomicBool::new(false);
/// The live render distance in chunks (0 = none: the presets decide); the file's value, changed by [`set_render_distance`].
static RD_LIVE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
/// The same for the OpenGL renderer (`render_distance_gl`).
static RD_GL_LIVE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// The render distance in chunks when there is one besides the presets: the Vulkan renderer's `render_distance`, or with OpenGL the `render_distance_gl` of a
/// distance that is not a preset (the in-game slider moved). None means the game's Far / Normal / Short / Tiny preset decides.
pub fn render_distance() -> Option<i32> {
    get();
    let vulkan = RD_VULKAN.load(Ordering::Relaxed);
    let live = if vulkan { RD_LIVE.load(Ordering::Relaxed) } else { RD_GL_LIVE.load(Ordering::Relaxed) };
    (live != 0).then(|| if vulkan { live.min(RENDER_DISTANCE_RANGE.1) } else { live })
}

/// The render distance the slider asks for, in chunks (what the file says; none: the presets decide).
pub fn render_distance_requested() -> Option<i32> {
    get();
    let vulkan = RD_VULKAN.load(Ordering::Relaxed);
    let live = if vulkan { RD_LIVE.load(Ordering::Relaxed) } else { RD_GL_LIVE.load(Ordering::Relaxed) };
    let (lo, hi) = range_for(vulkan);
    (live != 0).then(|| live.clamp(lo, hi))
}

/// The least and most chunks the render distance slider has: 2 to 80 with the Vulkan renderer, 2 to 16
/// (vanilla's Far) with OpenGL.
pub fn render_distance_range() -> (i32, i32) {
    get();
    range_for(RD_VULKAN.load(Ordering::Relaxed))
}

/// The slider's range: 2 to 80 with Vulkan, 2 to 16 (vanilla's Far) with OpenGL. A server may send less (`rd_state::cap_label`).
fn range_for(vulkan: bool) -> (i32, i32) {
    if vulkan {
        RENDER_DISTANCE_RANGE
    } else {
        GL_RENDER_DISTANCE_RANGE
    }
}

/// What the render distance slider at `chunks` writes: the distance limited to the renderer's range, the key and its value (none: the key is removed).
/// With OpenGL a preset's distance (16 / 8 / 4 / 2 chunks) removes `render_distance_gl`; the game then runs the preset `viewDistance` of options.txt says.
pub fn render_distance_edit(chunks: i32, vulkan: bool) -> (i32, &'static str, Option<String>) {
    let (lo, hi) = range_for(vulkan);
    let c = chunks.clamp(lo, hi);
    if vulkan {
        (c, "render_distance", Some(c.to_string()))
    } else if is_preset_chunks(c) {
        (c, "render_distance_gl", None)
    } else {
        (c, "render_distance_gl", Some(c.to_string()))
    }
}

/// Sets the render distance (the in-game slider), limited to [`render_distance_range`], and returns it. The file is written the next time the game saves
/// ([`save_if_dirty`]; the launcher takes the value over, VK-UI): `render_distance` with Vulkan; with OpenGL `render_distance_gl`, removed for a preset's
/// distance (16 / 8 / 4 / 2 chunks), which the caller stores in `viewDistance` of options.txt ([`nearest_preset`]) and the game then runs as vanilla does.
pub fn set_render_distance(chunks: i32) -> i32 {
    let (c, key, value) = render_distance_edit(chunks, vulkan_running());
    edit(key, value.as_deref());
    c
}

// ---- VK-UI: the in-game graphics screens edit the options file (a separate block; docs/decisions/pending/vk-ui.md) ----

/// The keys in the order the files list them (the launcher's order; the keys it does not know come after, sorted).
#[cfg(test)]
pub fn file_order() -> Vec<String> {
    let mut v: Vec<String> =
        ["renderer", "gl_no_error_context", "particle_culling", "client_relight", "rod_fix", "lazy_animation", "slab_shading_fix", "fps_limit", "frame_limiter", "limiter_point", "gpu_culling", "vk_gpu_translucent", "vk_opaque_front_to_back", "vk_solid_split", "vk_gpu_occlusion", "section_graph", "section_graph_gl", "region_cull", "cull_faces", "draw_lists", "entity_graph_cull", "vk_watertight_seams", "vk_vertex_palette", "emu_thread", "entity_indirect", "vk_dry_entities_sink", "vk_native_model_walk", "vk_gpu_pose", "vk_cached_clouds", "vk_sky_after_opaque", "vk_early_alpha", "be_cheap_culling", "chunk_audit", "vk_pipeline_cache", "render_distance", "render_distance_gl", "vk_tier", "terrain_path", "particle_path", "entity_path", "gui_path", "sky_path", "item_path"]
            .iter()
            .map(|k| k.to_string())
            .collect();
    v.extend(PARTICLE_GROUPS.iter().map(|g| format!("particle_amount_{g}")));
    v.extend(["potion_particles", "far_block_particles", "weather_opacity", "rain_radius", "entity_shadows", "biome_blend", "dynamic_lights", "dynamic_lights_strength", "fog_cull", "zoom_key"].iter().map(|k| k.to_string()));
    v.extend(ZOOM_KEYS.iter().map(|k| k.to_string()));
    v.push("depth_fog".to_string());
    v.extend(crate::hud_fade::KEYS.iter().map(|k| k.to_string()));
    v.push("connected_textures".to_string());
    v.push("clear_glass_water".to_string());
    v.push("translucent_sort".to_string());
    v.extend(crate::sound_category::KEYS.iter().map(|k| k.to_string()));
    v.push("fog_scale".to_string());
    v.extend(DETAIL_BOOL_KEYS.iter().map(|(k, _)| k.to_string()));
    v.extend(crate::clouds_far::KEYS.iter().map(|k| k.to_string()));
    v.extend(crate::chunk_fade::KEYS.iter().map(|k| k.to_string()));
    v.extend(crate::shine::KEYS.iter().map(|k| k.to_string()));
    v.extend(crate::hdr::KEYS.iter().map(|k| k.to_string()));
    v.extend(["fog_mode", "fog_start", "fog_curve"].iter().map(|k| k.to_string()));
    v.extend(crate::mip_options::KEYS.iter().map(|k| k.to_string()));
    v.push("antialiasing".to_string());
    v.extend(crate::light_overlay::KEYS.iter().map(|k| k.to_string()));
    v.extend(crate::atmos_client::KEYS.iter().map(|k| k.to_string()));
    v
}

/// `on` / `off`.
fn onoff(b: bool) -> String {
    if b { "on" } else { "off" }.to_string()
}

impl DrawPath {
    pub fn key(self) -> &'static str {
        match self {
            DrawPath::Native => "native",
            DrawPath::Emulated => "emulated",
        }
    }
}

impl VkTier {
    pub fn key(self) -> &'static str {
        match self {
            VkTier::Auto => "auto",
            VkTier::Baseline => "baseline",
            VkTier::Modern => "modern",
        }
    }
}

/// The text of `fog_scale` for a factor: `1`, `0.85`, `2.5` (at most two places, trailing zeros dropped).
pub fn fog_scale_text(scale: f32) -> String {
    let percent = (scale * 100.0).round() as i64;
    format!("{}.{:02}", percent / 100, percent % 100).trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Every key of the options with the text the file would hold for it (`fps_limit` only with a value: absent, the game's Performance option
/// decides). The in-game rows read their values from here; the file text of a fully written file is these lines.
pub fn entries(o: &GfxOptions) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = vec![
        ("renderer".into(), o.renderer.clone()),
        ("gl_no_error_context".into(), onoff(o.gl_no_error_context)),
        ("particle_culling".into(), onoff(o.particle_culling)),
        ("client_relight".into(), onoff(o.client_relight)),
        ("rod_fix".into(), onoff(o.rod_fix)),
        ("lazy_animation".into(), onoff(o.lazy_animation)),
        ("slab_shading_fix".into(), onoff(o.slab_shading_fix)),
    ];
    if let Some(l) = o.fps_limit {
        v.push(("fps_limit".into(), match l {
            FpsLimit::Fps(n) => n.to_string(),
            FpsLimit::Unlimited => "unlimited".to_string(),
        }));
    }
    v.push(("frame_limiter".into(), match o.frame_limiter {
        LimiterKind::Smooth => "smooth",
        LimiterKind::Vanilla => "vanilla",
    }
    .into()));
    v.push(("limiter_point".into(), match o.limiter_point {
        LimiterPoint::BeforeInput => "before_input",
        LimiterPoint::AfterPresent => "after_present",
        LimiterPoint::BeforePresent => "before_present",
    }
    .into()));
    v.push(("gpu_culling".into(), onoff(o.gpu_culling)));
    v.push(("vk_gpu_translucent".into(), onoff(o.vk_gpu_translucent)));
    v.push(("vk_opaque_front_to_back".into(), onoff(o.vk_opaque_front_to_back)));
    v.push(("vk_solid_split".into(), o.vk_solid_split.key().into()));
    v.push(("vk_gpu_occlusion".into(), onoff(o.vk_gpu_occlusion)));
    v.push(("section_graph".into(), onoff(o.section_graph)));
    v.push(("section_graph_gl".into(), onoff(o.section_graph_gl)));
    v.push(("region_cull".into(), onoff(o.region_cull)));
    v.push(("cull_faces".into(), onoff(o.cull_faces)));
    v.push(("draw_lists".into(), onoff(o.draw_lists)));
    v.push(("entity_graph_cull".into(), onoff(o.entity_graph_cull)));
    v.push(("vk_watertight_seams".into(), onoff(o.vk_watertight_seams)));
    v.push(("vk_vertex_palette".into(), onoff(o.vk_vertex_palette)));
    v.push(("emu_thread".into(), onoff(o.emu_thread)));
    v.push(("entity_indirect".into(), onoff(o.entity_indirect)));
    v.push(("vk_dry_entities_sink".into(), onoff(o.vk_dry_entities_sink)));
    v.push(("vk_native_model_walk".into(), onoff(o.vk_native_model_walk)));
    v.push(("vk_gpu_pose".into(), onoff(o.vk_gpu_pose)));
    v.push(("vk_cached_clouds".into(), onoff(o.vk_cached_clouds)));
    v.push(("vk_sky_after_opaque".into(), onoff(o.vk_sky_after_opaque)));
    v.push(("vk_early_alpha".into(), onoff(o.vk_early_alpha)));
    v.push(("be_cheap_culling".into(), onoff(o.be_cheap_culling)));
    v.push(("chunk_audit".into(), match o.chunk_audit {
        ChunkAudit::Off => "off",
        ChunkAudit::Light => "light",
        ChunkAudit::Full => "full",
    }
    .into()));
    v.push(("vk_pipeline_cache".into(), onoff(o.vk_pipeline_cache)));
    if let Some(rd) = o.render_distance {
        v.push(("render_distance".into(), rd.to_string()));
    }
    if let Some(rd) = o.render_distance_gl {
        v.push(("render_distance_gl".into(), rd.to_string()));
    }
    v.push(("vk_tier".into(), o.vk_tier.key().into()));
    v.push(("terrain_path".into(), o.terrain_path.key().into()));
    v.push(("particle_path".into(), o.particle_path.key().into()));
    v.push(("entity_path".into(), o.entity_path.key().into()));
    v.push(("gui_path".into(), o.gui_path.key().into()));
    v.push(("sky_path".into(), o.sky_path.key().into()));
    v.push(("item_path".into(), o.item_path.key().into()));
    for (g, pct) in PARTICLE_GROUPS.iter().zip(o.particles.amounts) {
        v.push((format!("particle_amount_{g}"), pct.to_string()));
    }
    v.push(("potion_particles".into(), onoff(o.particles.potion_particles)));
    v.push(("far_block_particles".into(), onoff(o.particles.far_block_particles)));
    v.push(("weather_opacity".into(), o.weather_opacity.to_string()));
    v.push(("rain_radius".into(), if o.fast_rain { "fast" } else { "fancy" }.into()));
    v.push(("entity_shadows".into(), onoff(o.entity_shadows)));
    v.push(("biome_blend".into(), o.biome_blend.to_string()));
    v.push(("fog_cull".into(), o.fog_cull.key().into()));
    v.push(("dynamic_lights".into(), o.dynamic_lights.key().into()));
    v.push(("dynamic_lights_strength".into(), o.dynamic_lights_strength.to_string()));
    v.push(("zoom_key".into(), onoff(o.zoom_key)));
    v.push(("zoom_amount".into(), o.zoom_amount.to_string()));
    v.push(("zoom_easing".into(), onoff(o.zoom_easing)));
    v.push(("zoom_easing_speed".into(), o.zoom_easing_speed.to_string()));
    v.push(("zoom_scroll".into(), onoff(o.zoom_scroll)));
    v.push(("zoom_hide".into(), o.zoom_hide.key().into()));
    v.push(("depth_fog".into(), o.depth_fog.to_string()));
    v.extend(crate::hud_fade::entries(&o.hud));
    v.push(("connected_textures".into(), o.connected_textures.as_str().into()));
    v.push(("clear_glass_water".into(), onoff(o.clear_glass_water)));
    v.push(("translucent_sort".into(), onoff(o.translucent_sort)));
    for (key, pct) in crate::sound_category::KEYS.iter().zip(o.sound_levels) {
        v.push((key.to_string(), pct.to_string()));
    }
    v.push(("fog_scale".into(), fog_scale_text(o.details.fog_scale)));
    for ((k, _), on) in DETAIL_BOOL_KEYS.iter().zip(o.details.flags) {
        v.push((k.to_string(), onoff(on)));
    }
    v.extend(crate::clouds_far::entries(&o.clouds_far));
    v.extend(crate::chunk_fade::entries(&o.chunk_fade));
    v.extend(crate::shine::entries(&o.shine));
    v.extend(crate::hdr::entries(&o.hdr));
    v.push(("fog_mode".into(), o.fog.mode.key().into()));
    v.push(("fog_start".into(), o.fog.start.key().into()));
    v.push(("fog_curve".into(), o.fog.curve.to_string()));
    v.push(("mipmap_levels".into(), crate::mip_options::levels_text(o.mip.levels)));
    v.push(("anisotropic".into(), crate::mip_options::anisotropic_text(o.mip.anisotropic)));
    v.push(("antialiasing".into(), o.aa.key().into()));
    v.extend(crate::light_overlay::entries(&o.light_overlay));
    v.extend(crate::atmos_client::entries(&o.atmos));
    v
}

/// The text of one key in `entries(o)`.
#[cfg(test)]
pub fn entry(o: &GfxOptions, key: &str) -> Option<String> {
    entries(o).into_iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// The options as they are now (the start-up options with the edits of the in-game screens).
struct Global {
    current: Arc<GfxOptions>,
    fog: Arc<crate::fog_options::FogOptions>,
}

impl Global {
    fn set_current(&mut self, eff: GfxOptions) {
        if eff.client_relight != self.current.client_relight {
            RELIGHT_GEN.fetch_add(1, Ordering::Relaxed);
        }
        if eff.slab_shading_fix != self.current.slab_shading_fix {
            SLAB_GEN.fetch_add(1, Ordering::Relaxed);
        }
        // (the meshes follow: the same generation as the connected textures, which also meshes again)
        if eff.connected_textures != self.current.connected_textures
            || eff.clear_glass_water != self.current.clear_glass_water
            || eff.translucent_sort != self.current.translucent_sort
        {
            CTM_GEN.fetch_add(1, Ordering::Relaxed);
        }
        if eff.fog.curve != self.current.fog.curve {
            crate::vk_backend::apply_fog_curve(eff.fog.curve.points());
        }
        if eff.fog != *self.fog {
            self.fog = Arc::new(eff.fog.clone());
        }
        self.current = Arc::new(eff);
        EPOCH.fetch_add(1, Ordering::Relaxed);
    }
}

static GLOBAL: OnceLock<Mutex<Global>> = OnceLock::new();
/// Count the changes of `client_relight` and `slab_shading_fix` (LIVE-GFX): the game builds again what depends on them when its copy of the number
/// is old.
static RELIGHT_GEN: AtomicU64 = AtomicU64::new(0);
static SLAB_GEN: AtomicU64 = AtomicU64::new(0);

static CTM_GEN: AtomicU64 = AtomicU64::new(0);

/// How many times `connected_textures` changed since the start (EXT-CTM): the app stitches the block atlas again and the game meshes again.
pub fn ctm_generation() -> u64 {
    CTM_GEN.load(Ordering::Relaxed)
}

/// How many times `client_relight` changed since the start.
pub fn relight_generation() -> u64 {
    RELIGHT_GEN.load(Ordering::Relaxed)
}

/// How many times `slab_shading_fix` changed since the start.
pub fn slab_generation() -> u64 {
    SLAB_GEN.load(Ordering::Relaxed)
}

/// Counts the changes of the options (a consumer that copied some of them looks again when it moved).
static EPOCH: AtomicU64 = AtomicU64::new(0);

fn global() -> MutexGuard<'static, Global> {
    get();
    GLOBAL.get().expect("the options are installed").lock().unwrap_or_else(|e| e.into_inner())
}

/// The options now: the start-up options with every [`edit`] since.
pub fn current() -> Arc<GfxOptions> {
    Arc::clone(&global().current)
}

/// How many times the options changed since the start (see [`edit_many`]).
pub fn epoch() -> u64 {
    EPOCH.load(Ordering::Relaxed)
}

/// Sets a key of the options file (`None`: removes it) and applies it: see [`edit_many`].
pub fn edit(key: &str, value: Option<&str>) {
    edit_many(&[(key, value)]);
}

/// Sets keys of the options file (`None`: removes the key) as the in-game screens do. The values that can change while the game runs take effect
/// at once (the booleans, the Details, the particle amounts, `fps_limit`, the render distance, the fog and its curve); [`pending_restart`] lists the
/// others. The file is written by the next [`save_if_dirty`].
pub fn edit_many(edits: &[(&str, Option<&str>)]) {
    let mut g = global();
    // (HUD-FADE: with `hud_opacity_link` on, an edit of one opacity key sets the other three to the same word)
    let link = g.current.hud.link;
    let linked: Vec<(&'static str, Option<String>)> = edits.iter().flat_map(|(k, v)| crate::hud_fade::linked_edits(link, k, *v)).collect();
    let changed = crate::settings_store::with(|s| {
        let mut changed = false;
        for (k, v) in edits {
            changed |= s.set(k, *v);
        }
        for (k, v) in &linked {
            changed |= s.set(k, v.as_deref());
        }
        changed
    });
    if changed {
        refresh(&mut g);
    }
}

/// The options now are those of the store again (an edit, or the file changed on disk): the live values and the generations follow.
fn refresh(g: &mut Global) {
    let was = g.current.lazy_animation;
    let eff = effective_running();
    apply_live(&eff);
    apply_section_graph(&eff);
    // (SOD-8: the lazy sprite uploads follow the option; the game reads the switch every frame)
    if eff.lazy_animation != was {
        crate::anim_lazy::set_enabled(eff.lazy_animation);
    }
    g.set_current(eff);
}

/// The file changed on disk (`settings_store::poll`): the options are those of the store again.
pub fn reapply() {
    let mut g = global();
    refresh(&mut g);
}

/// Writes the settings file if an edit changed it (a run without a file keeps the edits for the session).
pub fn save_if_dirty() {
    crate::settings_store::save_if_dirty();
}

/// Whether there is a settings file the edits are written to.
pub fn has_file() -> bool {
    crate::settings_store::has_file()
}

/// Whether the Vulkan renderer is the one running.
pub fn vulkan_running() -> bool {
    get();
    RD_VULKAN.load(Ordering::Relaxed)
}

/// Whether this build has the Vulkan renderer at all.
pub const fn vulkan_built() -> bool {
    cfg!(feature = "vulkan")
}

/// The keys whose edit needs a restart (the registry's `Apply::Restart` rows): the options now (as the file says them) against those the client
/// started with.
pub fn restart_keys(start: &GfxOptions, now: &GfxOptions) -> Vec<&'static str> {
    let now = entries(now);
    entries(start)
        .into_iter()
        .filter_map(|(k, v)| {
            let s = mc_settings::setting(&k).filter(|s| s.apply == mc_settings::Apply::Restart)?;
            (now.iter().find(|(nk, _)| *nk == k).map(|(_, nv)| nv) != Some(&v)).then_some(s.key)
        })
        .collect()
}

/// The keys changed in this session that only a restart applies (see [`restart_keys`]).
pub fn pending_restart() -> Vec<&'static str> {
    let now = effective(false);
    restart_keys(get(), &now)
}

/// The fog curve as the options hold it now, for the editor.
pub fn fog_curve() -> crate::fog_options::FogCurve {
    fog().curve.clone()
}


#[cfg(test)]
#[path = "gfx_options_tests.rs"]
mod store_tests;

#[cfg(test)]
mod tests {

    /// PT22-B2: stained glass in the world sorts the translucent layer even with `translucent_sort` off (a stained glass frame without a sort drew the
    /// glass over the water in front of it); without glass the option decides.
    #[test]
    fn stained_glass_in_the_world_sorts_the_translucent_layer_with_the_option_off() {
        assert!(!translucent_sorted(false, false), "off without glass: 1.6.4's depth-only pass");
        assert!(translucent_sorted(false, true), "off with glass: sorted");
        assert!(translucent_sorted(true, false) && translucent_sorted(true, true));
        let glass = mc_backports::Backports::none().with(mc_backports::Feature::StainedGlass, true);
        assert!(mc_core::bp_ext::render::scoped(glass, || mc_core::bp_ext::render::is(mc_backports::Feature::StainedGlass)));
        assert!(!mc_core::bp_ext::render::scoped(mc_backports::Backports::none(), || mc_core::bp_ext::render::is(mc_backports::Feature::StainedGlass)));
    }
    use super::*;

    fn env_of<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| v.to_string())
    }

    fn options(file: &str, env: &[(&str, &str)]) -> (GfxOptions, Vec<String>) {
        let mut warnings = Vec::new();
        let map = parse_file(file, &mut warnings);
        let o = resolve(&map, &env_of(env), &mut warnings);
        (o, warnings)
    }

    /// Like [`options`] with the renderer pinned to GL (the file's own `renderer` line still wins): the renderer-dependent defaults are the GL ones
    /// in the default build and in the shipped Vulkan build alike.
    fn gl_options(file: &str, env: &[(&str, &str)]) -> (GfxOptions, Vec<String>) {
        options(&format!("renderer=gl\n{file}"), env)
    }

    #[test]
    fn no_file_gives_the_defaults() {
        let (o, w) = options("", &[]);
        assert_eq!(o, GfxOptions::default());
        // (VULKAN-DEFAULT: a file that names no renderer gets Vulkan in a build that has it, else gl)
        assert_eq!((o.renderer.as_str(), o.particle_culling, o.client_relight), (if cfg!(feature = "vulkan") { "vulkan" } else { "gl" }, true, false));
        assert!(w.is_empty());
    }

    #[test]
    fn a_file_sets_the_keys() {
        let (o, w) = options("# written by the launcher\nrenderer = gl\n\nParticle_Culling=off\n", &[]);
        assert!(!o.particle_culling);
        assert_eq!(o.renderer, "gl");
        assert!(w.is_empty());
        for (text, want) in [("on", true), ("TRUE", true), ("1", true), ("yes", true), ("off", false), ("False", false), ("0", false), ("no", false)] {
            assert_eq!(options(&format!("particle_culling={text}"), &[]).0.particle_culling, want, "{text}");
        }
    }

    #[test]
    fn client_relight_is_off_unless_asked_for_and_has_its_own_switch() {
        assert!(!options("", &[]).0.client_relight);
        assert!(options("client_relight=on", &[]).0.client_relight);
        assert!(!options("client_relight=on", &[("MC_GFX_CLIENT_RELIGHT", "0")]).0.client_relight);
        assert!(options("", &[("MC_GFX_CLIENT_RELIGHT", "yes")]).0.client_relight);
        let (o, w) = options("client_relight=sometimes", &[]);
        assert!(!o.client_relight && w.len() == 1, "{w:?}");
        // (the file's other keys do not touch it)
        assert!(!options("particle_culling=off", &[]).0.client_relight);
    }

    #[test]
    fn connected_textures_is_one_switch_on_by_default() {
        use crate::ctm::CtmLevel;
        let (o, w) = options("", &[]);
        assert_eq!((o.connected_textures, w.len()), (CtmLevel::GlassPanes, 0), "on by default: glass, stained glass, panes, bars and the pack's rules");
        assert_eq!(options("connected_textures=on", &[]).0.connected_textures, CtmLevel::GlassPanes);
        assert_eq!(options("connected_textures=off", &[]).0.connected_textures, CtmLevel::Off);
        // (the words of the former choice: off stays off, every other is on)
        for old in ["pack", "glass", "glass+panes", "Glass+Panes"] {
            assert_eq!(options(&format!("connected_textures={old}"), &[]).0.connected_textures, CtmLevel::GlassPanes, "{old}");
        }
        assert_eq!(options("connected_textures=glass", &[("MC_GFX_CONNECTED_TEXTURES", "off")]).0.connected_textures, CtmLevel::Off);
        // the file text holds it, the key list knows it, and the game edits it as a switch
        let o = GfxOptions { connected_textures: CtmLevel::Off, ..GfxOptions::default() };
        assert!(entries(&o).contains(&("connected_textures".to_string(), "off".to_string())));
        assert_eq!(entry(&GfxOptions::default(), "connected_textures").as_deref(), Some("on"));
        assert!(file_order().contains(&"connected_textures".to_string()));
        assert!(restart_keys(&GfxOptions::default(), &o).is_empty(), "applies at once");
    }

    #[test]
    fn rain_radius_is_fancy_until_fast_is_asked_for() {
        assert!(!GfxOptions::default().fast_rain);
        assert!(options("rain_radius=fast", &[]).0.fast_rain);
        assert!(options("rain_radius=FAST", &[]).0.fast_rain);
        assert!(!options("rain_radius=fancy", &[]).0.fast_rain);
        assert!(options("", &[("MC_GFX_RAIN_RADIUS", "fast")]).0.fast_rain);
        assert!(!options("rain_radius=fast", &[("MC_GFX_RAIN_RADIUS", "fancy")]).0.fast_rain, "the variable wins over the file");
        let (o, w) = options("rain_radius=huge", &[]);
        assert!(!o.fast_rain && w.len() == 1 && w[0].contains("rain_radius"), "{w:?}");
        let mut o = GfxOptions::default();
        assert_eq!(entry(&o, "rain_radius").as_deref(), Some("fancy"));
        o.fast_rain = true;
        assert_eq!(entry(&o, "rain_radius").as_deref(), Some("fast"));
    }

    #[test]
    fn entity_shadows_is_on_until_it_is_turned_off() {
        assert!(GfxOptions::default().entity_shadows);
        assert!(options("", &[]).0.entity_shadows);
        assert!(!options("entity_shadows=off", &[]).0.entity_shadows);
        assert!(options("entity_shadows=on", &[]).0.entity_shadows);
        assert!(!options("", &[("MC_GFX_ENTITY_SHADOWS", "off")]).0.entity_shadows);
        assert!(options("entity_shadows=off", &[("MC_GFX_ENTITY_SHADOWS", "on")]).0.entity_shadows, "the variable wins over the file");
        let (o, w) = options("entity_shadows=maybe", &[]);
        assert!(o.entity_shadows && w.len() == 1 && w[0].contains("entity_shadows"), "{w:?}");
        let mut o = GfxOptions::default();
        assert_eq!(entry(&o, "entity_shadows").as_deref(), Some("on"));
        o.entity_shadows = false;
        assert_eq!(entry(&o, "entity_shadows").as_deref(), Some("off"));
    }

    #[test]
    fn biome_blend_is_vanillas_3x3_until_a_radius_is_asked_for() {
        assert_eq!(GfxOptions::default().biome_blend, 1);
        for r in 0..=7u8 {
            assert_eq!(options(&format!("biome_blend={r}"), &[]).0.biome_blend, r);
        }
        assert_eq!(options("", &[("MC_GFX_BIOME_BLEND", "5")]).0.biome_blend, 5);
        assert_eq!(options("biome_blend=2", &[("MC_GFX_BIOME_BLEND", "6")]).0.biome_blend, 6, "the variable wins over the file");
        let (o, w) = options("biome_blend=8", &[]);
        assert!(o.biome_blend == 1 && w.len() == 1 && w[0].contains("biome_blend"), "{w:?}");
        let mut o = GfxOptions::default();
        assert_eq!(entry(&o, "biome_blend").as_deref(), Some("1"));
        o.biome_blend = 7;
        assert_eq!(entry(&o, "biome_blend").as_deref(), Some("7"));
    }

    #[test]
    fn dynamic_lights_are_off_until_asked_for() {
        use crate::dyn_lights::Mode;
        assert_eq!(GfxOptions::default().dynamic_lights, Mode::Off);
        assert_eq!(options("dynamic_lights=fast", &[]).0.dynamic_lights, Mode::Fast);
        assert_eq!(options("dynamic_lights=Fancy", &[]).0.dynamic_lights, Mode::Fancy);
        assert_eq!(options("", &[("MC_GFX_DYNAMIC_LIGHTS", "fancy")]).0.dynamic_lights, Mode::Fancy);
        assert_eq!(options("dynamic_lights=fancy", &[("MC_GFX_DYNAMIC_LIGHTS", "off")]).0.dynamic_lights, Mode::Off, "the variable wins over the file");
        let (o, w) = options("dynamic_lights=on", &[]);
        assert!(o.dynamic_lights == Mode::Off && w.len() == 1 && w[0].contains("dynamic_lights"), "{w:?}");
        let mut o = GfxOptions::default();
        assert_eq!(entry(&o, "dynamic_lights").as_deref(), Some("off"));
        o.dynamic_lights = Mode::Fast;
        assert_eq!(entry(&o, "dynamic_lights").as_deref(), Some("fast"));
    }

    #[test]
    fn fog_cull_is_exact_until_asked_for() {
        use crate::fog_cull::Mode;
        assert_eq!(GfxOptions::default().fog_cull, Mode::Exact);
        assert_eq!(options("fog_cull=off", &[]).0.fog_cull, Mode::Off);
        assert_eq!(options("fog_cull=exact", &[]).0.fog_cull, Mode::Exact);
        assert_eq!(options("fog_cull=ON", &[]).0.fog_cull, Mode::On);
        assert_eq!(options("", &[("MC_GFX_FOG_CULL", "on")]).0.fog_cull, Mode::On);
        assert_eq!(options("fog_cull=on", &[("MC_GFX_FOG_CULL", "off")]).0.fog_cull, Mode::Off, "the variable wins over the file");
        let (o, w) = options("fog_cull=maybe", &[]);
        assert!(o.fog_cull == Mode::Exact && w.len() == 1 && w[0].contains("fog_cull"), "{w:?}");
        let mut o = GfxOptions::default();
        assert_eq!(entry(&o, "fog_cull").as_deref(), Some("exact"));
        o.fog_cull = Mode::On;
        assert_eq!(entry(&o, "fog_cull").as_deref(), Some("on"));
    }

    #[test]
    fn weather_opacity_is_a_percent_that_starts_at_100() {
        let (o, w) = options("", &[]);
        assert_eq!((o.weather_opacity, o.zoom_key, w.len()), (100, true, 0));
        assert_eq!(options("weather_opacity=40", &[]).0.weather_opacity, 40);
        assert_eq!(options("weather_opacity=25%", &[]).0.weather_opacity, 25);
        assert_eq!(options("", &[("MC_GFX_WEATHER_OPACITY", "0")]).0.weather_opacity, 0);
        assert_eq!(options("weather_opacity=40", &[("MC_GFX_WEATHER_OPACITY", "70")]).0.weather_opacity, 70);
        for bad in ["101", "-1", "half"] {
            let (o, w) = options(&format!("weather_opacity={bad}"), &[]);
            assert_eq!((o.weather_opacity, w.len()), (100, 1), "{bad}");
            assert!(w[0].contains("weather_opacity"), "{w:?}");
        }
        assert!(!options("zoom_key=off", &[]).0.zoom_key);
        assert!(options("zoom_key=off", &[("MC_GFX_ZOOM_KEY", "on")]).0.zoom_key);
        let (o, w) = options("zoom_key=sometimes", &[]);
        assert!(o.zoom_key && w.len() == 1 && w[0].contains("zoom_key"), "{w:?}");
        // the file text of the defaults holds both, and the key list knows them
        let text = entries(&GfxOptions::default());
        assert!(text.contains(&("weather_opacity".to_string(), "100".to_string())) && text.contains(&("zoom_key".to_string(), "on".to_string())));
        assert!(file_order().contains(&"weather_opacity".to_string()) && file_order().contains(&"zoom_key".to_string()));
    }

    #[test]
    fn the_zoom_keys_default_to_the_plain_zoom_and_parse_with_warnings() {
        let (o, w) = options("", &[]);
        assert_eq!((o.zoom_amount, o.zoom_easing, o.zoom_easing_speed, o.zoom_scroll, o.zoom_hide, o.depth_fog, w.len()), (4, false, 5, false, crate::zoom::Hide::Nothing, 100, 0));
        let (o, w) = options("zoom_amount=8x\nzoom_easing=on\nzoom_easing_speed=3\nzoom_scroll=yes\nzoom_hide=HUD\ndepth_fog=0", &[]);
        assert_eq!((o.zoom_amount, o.zoom_easing, o.zoom_easing_speed, o.zoom_scroll, o.zoom_hide, o.depth_fog, w.len()), (8, true, 3, true, crate::zoom::Hide::Hud, 0, 0));
        assert_eq!(options("zoom_amount=3", &[("MC_GFX_ZOOM_AMOUNT", "9")]).0.zoom_amount, 9);
        for (line, key) in [("zoom_amount=1", "zoom_amount"), ("zoom_amount=11", "zoom_amount"), ("zoom_easing=maybe", "zoom_easing"), ("zoom_easing_speed=0", "zoom_easing_speed"), ("zoom_scroll=2", "zoom_scroll"), ("zoom_hide=all", "zoom_hide"), ("depth_fog=101", "depth_fog")] {
            let (o, w) = options(line, &[]);
            assert_eq!(w.len(), 1, "{line}: {w:?}");
            assert!(w[0].contains(key), "{w:?}");
            assert_eq!(entries(&o), entries(&GfxOptions::default()), "{line}: a bad value keeps the default");
        }
        // the file text holds all six, in the order of the key list, right after zoom_key
        let text = entries(&GfxOptions::default());
        let order = file_order();
        let at = order.iter().position(|k| k == "zoom_key").unwrap();
        let wanted = ["zoom_amount", "zoom_easing", "zoom_easing_speed", "zoom_scroll", "zoom_hide", "depth_fog"];
        assert_eq!(&order[at + 1..at + 7], wanted);
        for (i, key) in wanted.iter().enumerate() {
            assert_eq!(text.iter().position(|(k, _)| k == key), text.iter().position(|(k, _)| k == "zoom_key").map(|p| p + 1 + i));
        }
    }

    #[test]
    fn slab_shading_fix_is_off_unless_asked_for_and_has_its_own_switch() {
        assert!(!options("", &[]).0.slab_shading_fix);
        assert!(options("slab_shading_fix=on", &[]).0.slab_shading_fix);
        assert!(!options("slab_shading_fix=on", &[("MC_GFX_SLAB_SHADING_FIX", "0")]).0.slab_shading_fix);
        assert!(options("", &[("MC_GFX_SLAB_SHADING_FIX", "yes")]).0.slab_shading_fix);
        let (o, w) = options("slab_shading_fix=sometimes", &[]);
        assert!(!o.slab_shading_fix && w.len() == 1 && w[0].contains("slab_shading_fix"), "{w:?}");
        // (no other key switches it, and it switches no other key; the renderer does not change its default)
        let (o, w) = options("client_relight=on
rod_fix=on
particle_culling=off", &[]);
        assert!(!o.slab_shading_fix && w.is_empty(), "{w:?}");
        assert!(!options("renderer=vulkan", &[]).0.slab_shading_fix);
        let (o, _) = options("slab_shading_fix=on", &[]);
        assert!(!o.client_relight && o.rod_fix == default_rod_fix(&o.renderer) && o.particle_culling);
    }

    #[test]
    fn the_last_duplicate_wins() {
        assert!(!options("particle_culling=on\nparticle_culling=off", &[]).0.particle_culling);
        assert!(options("particle_culling=off\nparticle_culling=on", &[]).0.particle_culling);
    }

    #[test]
    fn the_environment_wins_over_the_file() {
        assert!(!options("particle_culling=on", &[("MC_GFX_PARTICLE_CULLING", "0")]).0.particle_culling);
        assert!(options("particle_culling=off", &[("MC_GFX_PARTICLE_CULLING", "1")]).0.particle_culling);
        assert!(!options("", &[("MC_GFX_PARTICLE_CULLING", "off")]).0.particle_culling);
        // (another key's variable does not matter)
        assert!(options("particle_culling=on", &[("MC_GFX_RENDERER", "gl")]).0.particle_culling);
    }

    #[test]
    fn an_unknown_key_warns_once_and_changes_nothing() {
        let (o, w) = options("shadows=off\nshadows=on\nbogus = 3\nparticle_culling=off", &[]);
        assert!(!o.particle_culling);
        assert_eq!(w.len(), 2, "{w:?}");
        assert!(w[0].contains("'bogus'") && w[1].contains("'shadows'"), "{w:?}");
    }

    #[test]
    fn a_bad_value_warns_and_keeps_the_default() {
        let (o, w) = options("particle_culling=maybe", &[]);
        assert!(o.particle_culling);
        assert_eq!(w.len(), 1);
        let (o, w) = options("renderer=vulkan", &[]);
        if cfg!(feature = "vulkan") {
            // (a build with Vulkan takes the request; the device check happens when the window is made)
            assert_eq!(o.renderer, "vulkan");
            assert!(w.is_empty(), "{w:?}");
            // and the Vulkan renderer's default of rod_fix follows
            assert!(o.rod_fix);
        } else {
            assert_eq!(o.renderer, "gl");
            assert!(w[0].contains("'vulkan'"), "{w:?}");
            assert!(!o.rod_fix);
        }
        let (o, w) = options("renderer=gl", &[("MC_GFX_RENDERER", "metal")]);
        assert_eq!(o.renderer, default_renderer(), "a bad environment value keeps the build's default renderer");
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn the_vulkan_paths_default_to_native_and_follow_the_keys() {
        let (o, w) = options("", &[]);
        assert_eq!((o.terrain_path, o.particle_path), (DrawPath::Native, DrawPath::Native));
        assert!(w.is_empty());
        let (o, w) = options("terrain_path=emulated\nparticle_path = Native", &[]);
        assert_eq!((o.terrain_path, o.particle_path), (DrawPath::Emulated, DrawPath::Native));
        assert!(w.is_empty(), "{w:?}");
        // the environment wins; a bad value warns once and keeps native
        let (o, w) = options("terrain_path=emulated", &[("MC_GFX_TERRAIN_PATH", "native"), ("MC_GFX_PARTICLE_PATH", "both")]);
        assert_eq!((o.terrain_path, o.particle_path), (DrawPath::Native, DrawPath::Native));
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("particle_path"), "{w:?}");
    }

    #[test]
    fn lazy_animation_follows_the_renderer_the_key_and_the_environment() {
        assert!(!default_lazy_animation("gl") && default_lazy_animation("vulkan") == crate::anim_lazy::DEFAULT_ON_VULKAN);
        assert!(!gl_options("", &[]).0.lazy_animation);
        assert!(gl_options("lazy_animation=on", &[]).0.lazy_animation);
        assert!(!gl_options("lazy_animation=off", &[]).0.lazy_animation);
        assert!(!gl_options("lazy_animation=on", &[("MC_LAZY_ANIMATION", "0")]).0.lazy_animation);
        assert!(gl_options("lazy_animation=off", &[("MC_LAZY_ANIMATION", "yes")]).0.lazy_animation);
        assert!(gl_options("lazy_animation=off", &[("MC_GFX_LAZY_ANIMATION", "on")]).0.lazy_animation);
        assert!(!gl_options("", &[("MC_LAZY_ANIMATION", "maybe")]).0.lazy_animation);
        let (o, w) = gl_options("lazy_animation=maybe", &[]);
        assert_eq!((o.lazy_animation, w.len()), (false, 1));
        assert!(w[0].contains("lazy_animation"), "{w:?}");
        // the renderer's default, and the renderer that fell back to GL
        let none = |_: &str| None;
        assert!(!gl_fallback("renderer=vulkan", &none).lazy_animation);
        assert!(gl_fallback("renderer=vulkan
lazy_animation=on", &none).lazy_animation);
        let (o, _) = gl_options("renderer=vulkan", &[]);
        assert_eq!(o.lazy_animation, o.renderer == "vulkan" && crate::anim_lazy::DEFAULT_ON_VULKAN);
    }

    #[test]
    fn the_renderer_row_does_not_move_the_renderer_dependent_defaults_in_the_running_session() {
        let none = |_: &str| None;
        let run = |file: &str, running: &str| {
            let mut w = Vec::new();
            resolve_for(&parse_file(file, &mut w), &none, &mut w, Some(running))
        };
        // a Vulkan session whose file now says gl keeps the Vulkan defaults, a GL session whose file says vulkan keeps the GL ones
        let o = run("renderer=gl", "vulkan");
        assert!(o.rod_fix && o.lazy_animation == crate::anim_lazy::DEFAULT_ON_VULKAN);
        assert_eq!(o.renderer, "gl", "the file's word stays for the restart notice");
        let o = run("renderer=vulkan", "gl");
        assert!(!o.rod_fix && !o.lazy_animation);
        // explicit keys still win
        assert!(!run("renderer=vulkan\nrod_fix=off", "vulkan").rod_fix);
        assert!(run("rod_fix=on", "gl").rod_fix);
        // without a running renderer the file decides (start-up)
        assert_eq!(resolve_for(&parse_file("renderer=gl", &mut Vec::new()), &none, &mut Vec::new(), None).rod_fix, default_rod_fix("gl"));
    }

    #[test]
    fn rod_fix_is_off_for_gl_and_follows_the_key() {
        assert!(!default_rod_fix("gl") && default_rod_fix("vulkan"));
        assert!(!gl_options("", &[]).0.rod_fix);
        assert!(gl_options("rod_fix=on", &[]).0.rod_fix);
        assert!(!gl_options("rod_fix=off", &[]).0.rod_fix);
        assert!(gl_options("rod_fix=off", &[("MC_GFX_ROD_FIX", "yes")]).0.rod_fix);
        assert!(!gl_options("rod_fix=on", &[("MC_GFX_ROD_FIX", "0")]).0.rod_fix);
        // (the key is known: no warning; a bad value warns and keeps the renderer's default)
        let (o, w) = gl_options("rod_fix=on", &[]);
        assert!(o.rod_fix && w.is_empty(), "{w:?}");
        let (o, w) = gl_options("rod_fix=sometimes", &[]);
        assert!(!o.rod_fix && w.len() == 1 && w[0].contains("rod_fix"), "{w:?}");
        // (the other keys leave it alone)
        assert!(!gl_options("particle_culling=off", &[]).0.rod_fix);
        assert!(gl_options("rod_fix=on\nparticle_culling=off", &[]).0.rod_fix);
    }

    #[test]
    fn the_frame_limiter_keys_default_to_smooth_before_present_and_no_limit() {
        let o = options("", &[]).0;
        assert_eq!((o.fps_limit, o.frame_limiter, o.limiter_point), (None, LimiterKind::Smooth, LimiterPoint::BeforePresent));
    }

    #[test]
    fn the_frame_limiter_keys_parse() {
        let (o, w) = options("fps_limit=144\nframe_limiter=vanilla\nlimiter_point=after_present\n", &[]);
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(o.fps_limit, Some(FpsLimit::Fps(144)));
        assert_eq!((o.frame_limiter, o.limiter_point), (LimiterKind::Vanilla, LimiterPoint::AfterPresent));
        assert_eq!(options("fps_limit=Unlimited", &[]).0.fps_limit, Some(FpsLimit::Unlimited));
        // the environment wins over the file
        let (o, _) = options("fps_limit=60\nframe_limiter=smooth", &[("MC_GFX_FPS_LIMIT", "120"), ("MC_GFX_FRAME_LIMITER", "vanilla"), ("MC_GFX_LIMITER_POINT", "after_present")]);
        assert_eq!(o.fps_limit, Some(FpsLimit::Fps(120)));
        assert_eq!((o.frame_limiter, o.limiter_point), (LimiterKind::Vanilla, LimiterPoint::AfterPresent));
        // the other keys leave them alone
        assert_eq!(options("rod_fix=on\nparticle_culling=off", &[]).0.fps_limit, None);
    }

    #[test]
    fn a_bad_frame_limiter_value_warns_once_and_keeps_the_default() {
        for (text, what) in [("fps_limit=fast", "fps_limit"), ("fps_limit=5", "fps_limit"), ("frame_limiter=rtss", "frame_limiter"), ("limiter_point=middle", "limiter_point")] {
            let (o, w) = options(text, &[]);
            assert_eq!(o, GfxOptions::default(), "{text}");
            assert!(w.len() == 1 && w[0].contains(what), "{text}: {w:?}");
        }
    }

    #[test]
    fn the_fallback_to_gl_gives_the_gl_defaults_but_keeps_explicit_keys() {
        // `fall_back_to_gl` resolves the file again with `MC_GFX_RENDERER=gl`
        let none = |_: &str| None;
        let o = gl_fallback("renderer=vulkan", &none);
        assert_eq!(o.renderer, "gl");
        assert!(!o.rod_fix);
        assert!(gl_fallback("renderer=vulkan\nrod_fix=on", &none).rod_fix, "an explicit key of the file stays");
        // the other environment variables still count, and a renderer in the environment does not
        let env = |name: &str| match name {
            "MC_GFX_ROD_FIX" => Some("yes".to_string()),
            "MC_GFX_RENDERER" => Some("vulkan".to_string()),
            _ => None,
        };
        let o = gl_fallback("", &env);
        assert!(o.rod_fix && o.renderer == "gl");
        // without a file: the plain defaults, with OpenGL's own for what follows the renderer
        assert_eq!(gl_fallback("", &none), GfxOptions { renderer: "gl".into(), rod_fix: false, lazy_animation: false, ..GfxOptions::default() });
    }

    /// VULKAN-DEFAULT: a file that never named a renderer runs Vulkan in a build that has it and gl in one that has not; an explicit `gl` stays gl; and
    /// what the player is told when the device cannot run Vulkan names the reason and the way to stop the notice.
    #[test]
    fn the_default_renderer_is_vulkan_where_the_build_has_it_and_an_explicit_gl_stays_gl() {
        let want = if cfg!(feature = "vulkan") { "vulkan" } else { "gl" };
        assert_eq!(default_renderer(), want);
        assert_eq!(GfxOptions::default().renderer, want);
        assert_eq!(options("", &[]).0.renderer, want);
        assert_eq!(options("particle_culling=off", &[]).0.renderer, want, "a file that names other keys only");
        let (o, w) = options("renderer=gl", &[]);
        assert_eq!((o.renderer.as_str(), o.rod_fix, o.lazy_animation), ("gl", false, false));
        assert!(w.is_empty(), "{w:?}");
        // the defaults that follow the renderer follow the default one
        assert_eq!(options("", &[]).0.rod_fix, default_rod_fix(want));
        // the fallback: OpenGL whatever the file says (an explicit gl needs none), and the notice
        assert_eq!(gl_fallback("", &|_: &str| None).renderer, "gl");
        let note = fallback_message("no Vulkan 1.2 device");
        assert!(note.contains("no Vulkan 1.2 device") && note.contains("OpenGL") && note.contains("Extensions"), "{note}");
    }

    #[test]
    fn a_line_without_an_equals_sign_is_reported() {
        let (o, w) = options("particle_culling\n", &[]);
        assert!(o.particle_culling);
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn the_boolean_keys_are_switchable_at_run_time() {
        assert!(!set_bool("nope", false) && !set_bool("renderer", false));
        let before = particle_culling();
        assert!(set_bool("particle_culling", !before));
        assert_eq!(particle_culling(), !before);
        assert!(set_bool("particle_culling", before));
        assert_eq!(particle_culling(), before);
        // the options seed the live values (one test: the live values are shared by the process)
        seed_live(&GfxOptions { particle_culling: false, ..GfxOptions::default() });
        assert!(!particle_culling());
        seed_live(&GfxOptions::default());
        assert!(particle_culling());
        // (the relight's own live value)
        seed_live(&GfxOptions { client_relight: true, ..GfxOptions::default() });
        assert!(client_relight() && particle_culling());
        seed_live(&GfxOptions::default());
        assert!(!client_relight());
        set_bool("particle_culling", before);
        // the second boolean key is `rod_fix`; the two do not share a slot
        let rod = rod_fix();
        assert!(set_bool("rod_fix", !rod));
        assert_eq!((rod_fix(), particle_culling()), (!rod, before));
        seed_live(&GfxOptions { rod_fix: true, ..GfxOptions::default() });
        assert!(rod_fix());
        seed_live(&GfxOptions::default());
        assert_eq!(rod_fix(), GfxOptions::default().rod_fix);
        set_bool("rod_fix", rod);
        // `slab_shading_fix` has its own slot, and the options seed it
        let slab = slab_shading_fix();
        assert!(set_bool("slab_shading_fix", !slab));
        assert_eq!((slab_shading_fix(), rod_fix(), client_relight()), (!slab, rod, false));
        seed_live(&GfxOptions { slab_shading_fix: true, ..GfxOptions::default() });
        assert!(slab_shading_fix() && !client_relight());
        seed_live(&GfxOptions::default());
        assert!(!slab_shading_fix());
        set_bool("slab_shading_fix", slab);
        // the Details keys: switchable one by one, they do not share a slot with the others, and the options seed them
        // (the same test: the live values are shared by the process)
        let all = || [sky(), stars(), sun_moon(), clouds(), animated_textures(), name_tags(), beacon_beam(), fps_overlay(), deep_view()];
        let before_details = all();
        for (i, (key, _)) in DETAIL_BOOL_KEYS.iter().enumerate() {
            assert!(set_bool(key, !before_details[i]), "{key}");
            for (j, v) in all().iter().enumerate() {
                assert_eq!(*v, if j == i { !before_details[j] } else { before_details[j] }, "{key} changed slot {j}");
            }
            assert!(set_bool(key, before_details[i]));
        }
        assert_eq!((rod_fix(), particle_culling()), (rod, before));
        let d = Details { flags: [false, false, false, false, false, false, false, true, false], fog_scale: 0.5 };
        seed_live(&GfxOptions { details: d, ..GfxOptions::default() });
        assert_eq!(all(), [false, false, false, false, false, false, false, true, false]);
        assert_eq!(fog_scale(), 0.5);
        seed_live(&GfxOptions::default());
        assert_eq!(all(), [true, true, true, true, true, true, true, false, true]);
        assert_eq!(fog_scale(), 1.0);
    }

    #[test]
    fn section_graph_keys_take_their_defaults_the_file_and_the_environment() {
        let o = GfxOptions::default();
        assert_eq!((o.section_graph, o.section_graph_gl), (SECTION_GRAPH_DEFAULT, false));
        let (o, w) = options("section_graph=off\nsection_graph_gl=on", &[]);
        assert_eq!((o.section_graph, o.section_graph_gl, w.len()), (false, true, 0));
        assert!(options("section_graph=off", &[("MC_GFX_SECTION_GRAPH", "on")]).0.section_graph);
        let (o, w) = options("section_graph_gl=maybe", &[]);
        assert_eq!((o.section_graph_gl, w.len()), (false, 1));
        let e = entries(&GfxOptions::default());
        let word = if SECTION_GRAPH_DEFAULT { "on" } else { "off" };
        assert!(e.contains(&("section_graph".to_string(), word.to_string())) && e.contains(&("section_graph_gl".to_string(), "off".to_string())));
    }

    #[test]
    fn vk_watertight_seams_takes_its_default_the_file_and_the_environment() {
        // (SOD-6b: both Vulkan switches are on by default, the OpenGL graph stays off)
        let o = GfxOptions::default();
        assert_eq!((o.section_graph, o.section_graph_gl, o.vk_watertight_seams), (true, false, true));
        let (o, w) = options("vk_watertight_seams=off", &[]);
        assert_eq!((o.vk_watertight_seams, w.len()), (false, 0));
        assert!(options("vk_watertight_seams=off", &[("MC_GFX_VK_WATERTIGHT_SEAMS", "on")]).0.vk_watertight_seams);
        let (o, w) = options("vk_watertight_seams=maybe", &[]);
        assert_eq!((o.vk_watertight_seams, w.len()), (VK_WATERTIGHT_DEFAULT, 1));
        let e = entries(&GfxOptions { vk_watertight_seams: false, ..GfxOptions::default() });
        assert!(e.contains(&("vk_watertight_seams".to_string(), "off".to_string())));
        assert!(file_order().contains(&"vk_watertight_seams".to_string()));
    }

    #[test]
    fn vk_gpu_translucent_takes_its_default_the_file_and_the_environment() {
        assert_eq!(GfxOptions::default().vk_gpu_translucent, VK_GPU_TRANSLUCENT_DEFAULT);
        let (o, w) = options("vk_gpu_translucent=off", &[]);
        assert_eq!((o.vk_gpu_translucent, w.len()), (false, 0));
        assert!(options("vk_gpu_translucent=off", &[("MC_GFX_VK_GPU_TRANSLUCENT", "on")]).0.vk_gpu_translucent);
        let (o, w) = options("vk_gpu_translucent=maybe", &[]);
        assert_eq!((o.vk_gpu_translucent, w.len()), (VK_GPU_TRANSLUCENT_DEFAULT, 1));
        let e = entries(&GfxOptions { vk_gpu_translucent: false, ..GfxOptions::default() });
        assert!(e.contains(&("vk_gpu_translucent".to_string(), "off".to_string())));
        let order = file_order();
        let at = |k: &str| order.iter().position(|o| o == k).unwrap();
        assert_eq!(at("vk_gpu_translucent"), at("gpu_culling") + 1);
    }

    #[test]
    fn vk_opaque_front_to_back_takes_its_default_the_file_and_the_environment() {
        assert_eq!(GfxOptions::default().vk_opaque_front_to_back, VK_OPAQUE_FRONT_TO_BACK_DEFAULT);
        let (o, w) = options("vk_opaque_front_to_back=off", &[]);
        assert_eq!((o.vk_opaque_front_to_back, w.len()), (false, 0));
        assert!(options("vk_opaque_front_to_back=off", &[("MC_GFX_VK_OPAQUE_FRONT_TO_BACK", "on")]).0.vk_opaque_front_to_back);
        let (o, w) = options("vk_opaque_front_to_back=maybe", &[]);
        assert_eq!((o.vk_opaque_front_to_back, w.len()), (VK_OPAQUE_FRONT_TO_BACK_DEFAULT, 1));
        let e = entries(&GfxOptions { vk_opaque_front_to_back: false, ..GfxOptions::default() });
        assert!(e.contains(&("vk_opaque_front_to_back".to_string(), "off".to_string())));
        let order = file_order();
        let at = |k: &str| order.iter().position(|o| o == k).unwrap();
        assert_eq!(at("vk_opaque_front_to_back"), at("vk_gpu_translucent") + 1);
    }

    #[test]
    fn vk_solid_split_takes_its_default_the_file_and_the_environment() {
        assert_eq!(GfxOptions::default().vk_solid_split, SolidSplit::Auto);
        let (o, w) = options("vk_solid_split=off", &[]);
        assert_eq!((o.vk_solid_split, w.len()), (SolidSplit::Off, 0));
        assert_eq!(options("vk_solid_split=off", &[("MC_GFX_VK_SOLID_SPLIT", "on")]).0.vk_solid_split, SolidSplit::On);
        assert_eq!(options("vk_solid_split=Auto", &[]).0.vk_solid_split, SolidSplit::Auto);
        let (o, w) = options("vk_solid_split=maybe", &[]);
        assert_eq!((o.vk_solid_split, w.len()), (VK_SOLID_SPLIT_DEFAULT, 1));
        let e = entries(&GfxOptions { vk_solid_split: SolidSplit::Off, ..GfxOptions::default() });
        assert!(e.contains(&("vk_solid_split".to_string(), "off".to_string())));
        let e = entries(&GfxOptions::default());
        assert!(e.contains(&("vk_solid_split".to_string(), "auto".to_string())));
        let order = file_order();
        let at = |k: &str| order.iter().position(|o| o == k).unwrap();
        assert_eq!(at("vk_solid_split"), at("vk_opaque_front_to_back") + 1);
    }

    #[test]
    fn solid_split_auto_follows_the_tier_pick_and_an_explicit_word_wins() {
        assert!(SolidSplit::Auto.resolve(true) && !SolidSplit::Auto.resolve(false));
        assert!(SolidSplit::On.resolve(false) && !SolidSplit::Off.resolve(true));
    }

    #[test]
    fn vk_vertex_palette_takes_its_default_the_file_and_the_environment() {
        assert_eq!(GfxOptions::default().vk_vertex_palette, VK_VERTEX_PALETTE_DEFAULT);
        let (o, w) = options("vk_vertex_palette=off", &[]);
        assert_eq!((o.vk_vertex_palette, w.len()), (false, 0));
        assert!(options("vk_vertex_palette=off", &[("MC_GFX_VK_VERTEX_PALETTE", "on")]).0.vk_vertex_palette);
        let (o, w) = options("vk_vertex_palette=maybe", &[]);
        assert_eq!((o.vk_vertex_palette, w.len()), (VK_VERTEX_PALETTE_DEFAULT, 1));
        let e = entries(&GfxOptions { vk_vertex_palette: false, ..GfxOptions::default() });
        assert!(e.contains(&("vk_vertex_palette".to_string(), "off".to_string())));
        let order = file_order();
        let at = |k: &str| order.iter().position(|o| o == k).unwrap();
        assert_eq!(at("vk_vertex_palette"), at("vk_watertight_seams") + 1);
    }

    #[test]
    fn entity_indirect_takes_its_default_the_file_and_the_environment() {
        assert_eq!(GfxOptions::default().entity_indirect, ENTITY_INDIRECT_DEFAULT);
        let (o, w) = options("entity_indirect=off", &[]);
        assert_eq!((o.entity_indirect, w.len()), (false, 0));
        assert!(options("entity_indirect=off", &[("MC_GFX_ENTITY_INDIRECT", "on")]).0.entity_indirect);
        let (o, w) = options("entity_indirect=maybe", &[]);
        assert_eq!((o.entity_indirect, w.len()), (ENTITY_INDIRECT_DEFAULT, 1));
        let e = entries(&GfxOptions { entity_indirect: false, ..GfxOptions::default() });
        assert!(e.contains(&("entity_indirect".to_string(), "off".to_string())));
        let order = file_order();
        let at = |k: &str| order.iter().position(|o| o == k).unwrap();
        assert_eq!(at("entity_indirect"), at("emu_thread") + 1);
    }

    #[test]
    fn vk_dry_entities_sink_takes_its_default_the_file_and_the_environment() {
        assert_eq!(GfxOptions::default().vk_dry_entities_sink, VK_DRY_ENTITIES_SINK_DEFAULT);
        let (o, w) = options("vk_dry_entities_sink=off", &[]);
        assert_eq!((o.vk_dry_entities_sink, w.len()), (false, 0));
        assert!(options("vk_dry_entities_sink=off", &[("MC_GFX_VK_DRY_ENTITIES_SINK", "on")]).0.vk_dry_entities_sink);
        let (o, w) = options("vk_dry_entities_sink=maybe", &[]);
        assert_eq!((o.vk_dry_entities_sink, w.len()), (VK_DRY_ENTITIES_SINK_DEFAULT, 1));
        let e = entries(&GfxOptions { vk_dry_entities_sink: false, ..GfxOptions::default() });
        assert!(e.contains(&("vk_dry_entities_sink".to_string(), "off".to_string())));
        let order = file_order();
        let at = |k: &str| order.iter().position(|o| o == k).unwrap();
        assert_eq!(at("vk_dry_entities_sink"), at("entity_indirect") + 1);
    }

    #[test]
    fn vk_native_model_walk_takes_its_default_the_file_and_the_environment() {
        assert_eq!(GfxOptions::default().vk_native_model_walk, VK_NATIVE_MODEL_WALK_DEFAULT);
        let (o, w) = options("vk_native_model_walk=off", &[]);
        assert_eq!((o.vk_native_model_walk, w.len()), (false, 0));
        assert!(options("vk_native_model_walk=off", &[("MC_GFX_VK_NATIVE_MODEL_WALK", "on")]).0.vk_native_model_walk);
        let (o, w) = options("vk_native_model_walk=maybe", &[]);
        assert_eq!((o.vk_native_model_walk, w.len()), (VK_NATIVE_MODEL_WALK_DEFAULT, 1));
        let e = entries(&GfxOptions { vk_native_model_walk: false, ..GfxOptions::default() });
        assert!(e.contains(&("vk_native_model_walk".to_string(), "off".to_string())));
        let order = file_order();
        let at = |k: &str| order.iter().position(|o| o == k).unwrap();
        assert_eq!(at("vk_native_model_walk"), at("vk_dry_entities_sink") + 1);
    }

    #[test]
    fn vk_gpu_pose_is_on_by_default_and_takes_the_file_and_the_environment() {
        assert!(GfxOptions::default().vk_gpu_pose, "on by default (user decision 2026-11-10)");
        assert_eq!(GfxOptions::default().vk_gpu_pose, VK_GPU_POSE_DEFAULT);
        let (o, w) = options("vk_gpu_pose=off", &[]);
        assert_eq!((o.vk_gpu_pose, w.len()), (false, 0));
        assert!(options("vk_gpu_pose=off", &[("MC_GFX_VK_GPU_POSE", "on")]).0.vk_gpu_pose);
        let (o, w) = options("vk_gpu_pose=maybe", &[]);
        assert_eq!((o.vk_gpu_pose, w.len()), (VK_GPU_POSE_DEFAULT, 1));
        let e = entries(&GfxOptions { vk_gpu_pose: false, ..GfxOptions::default() });
        assert!(e.contains(&("vk_gpu_pose".to_string(), "off".to_string())));
        let order = file_order();
        let at = |k: &str| order.iter().position(|o| o == k).unwrap();
        assert_eq!(at("vk_gpu_pose"), at("vk_native_model_walk") + 1);
    }

    #[test]
    fn vk_cached_clouds_takes_its_default_the_file_and_the_environment() {
        assert_eq!(GfxOptions::default().vk_cached_clouds, VK_CACHED_CLOUDS_DEFAULT);
        let (o, w) = options("vk_cached_clouds=off", &[]);
        assert_eq!((o.vk_cached_clouds, w.len()), (false, 0));
        assert!(options("vk_cached_clouds=off", &[("MC_GFX_VK_CACHED_CLOUDS", "on")]).0.vk_cached_clouds);
        let (o, w) = options("vk_cached_clouds=maybe", &[]);
        assert_eq!((o.vk_cached_clouds, w.len()), (VK_CACHED_CLOUDS_DEFAULT, 1));
        let e = entries(&GfxOptions { vk_cached_clouds: false, ..GfxOptions::default() });
        assert!(e.contains(&("vk_cached_clouds".to_string(), "off".to_string())));
        let order = file_order();
        let at = |k: &str| order.iter().position(|o| o == k).unwrap();
        assert_eq!(at("vk_cached_clouds"), at("vk_gpu_pose") + 1);
    }

    #[test]
    fn vk_sky_after_opaque_takes_its_default_the_file_and_the_environment() {
        assert_eq!(GfxOptions::default().vk_sky_after_opaque, VK_SKY_AFTER_OPAQUE_DEFAULT);
        let (o, w) = options("vk_sky_after_opaque=off", &[]);
        assert_eq!((o.vk_sky_after_opaque, w.len()), (false, 0));
        assert!(options("vk_sky_after_opaque=off", &[("MC_GFX_VK_SKY_AFTER_OPAQUE", "on")]).0.vk_sky_after_opaque);
        let (o, w) = options("vk_sky_after_opaque=maybe", &[]);
        assert_eq!((o.vk_sky_after_opaque, w.len()), (VK_SKY_AFTER_OPAQUE_DEFAULT, 1));
        let e = entries(&GfxOptions { vk_sky_after_opaque: false, ..GfxOptions::default() });
        assert!(e.contains(&("vk_sky_after_opaque".to_string(), "off".to_string())));
        let order = file_order();
        let at = |k: &str| order.iter().position(|o| o == k).unwrap();
        assert_eq!(at("vk_sky_after_opaque"), at("vk_cached_clouds") + 1);
    }

    #[test]
    fn vk_early_alpha_takes_its_default_the_file_and_the_environment() {
        assert_eq!(GfxOptions::default().vk_early_alpha, VK_EARLY_ALPHA_DEFAULT);
        let (o, w) = options("vk_early_alpha=off", &[]);
        assert_eq!((o.vk_early_alpha, w.len()), (false, 0));
        assert!(options("vk_early_alpha=off", &[("MC_GFX_VK_EARLY_ALPHA", "on")]).0.vk_early_alpha);
        let (o, w) = options("vk_early_alpha=maybe", &[]);
        assert_eq!((o.vk_early_alpha, w.len()), (VK_EARLY_ALPHA_DEFAULT, 1));
        let e = entries(&GfxOptions { vk_early_alpha: false, ..GfxOptions::default() });
        assert!(e.contains(&("vk_early_alpha".to_string(), "off".to_string())));
        let order = file_order();
        let at = |k: &str| order.iter().position(|o| o == k).unwrap();
        assert_eq!(at("vk_early_alpha"), at("vk_sky_after_opaque") + 1);
    }

    #[test]
    fn chunk_audit_takes_its_default_the_file_and_the_environment() {
        assert_eq!(GfxOptions::default().chunk_audit, ChunkAudit::Light, "the default is the check that has always run");
        for (text, want) in [("off", ChunkAudit::Off), ("light", ChunkAudit::Light), ("full", ChunkAudit::Full)] {
            let (o, w) = options(&format!("chunk_audit={text}"), &[]);
            assert_eq!((o.chunk_audit, w.len()), (want, 0), "{text}");
            let e = entries(&GfxOptions { chunk_audit: want, ..GfxOptions::default() });
            assert!(e.contains(&("chunk_audit".to_string(), text.to_string())), "{text} is written as its word");
        }
        assert_eq!(options("chunk_audit=off", &[("MC_GFX_CHUNK_AUDIT", "full")]).0.chunk_audit, ChunkAudit::Full, "the variable wins over the file");
        let (o, w) = options("chunk_audit=maybe", &[]);
        assert_eq!((o.chunk_audit, w.len()), (CHUNK_AUDIT_DEFAULT, 1), "a bad value warns and keeps light");
        let order = file_order();
        let at = |k: &str| order.iter().position(|o| o == k).unwrap();
        assert_eq!(at("chunk_audit"), at("be_cheap_culling") + 1);
    }

    #[test]
    fn vk_pipeline_cache_takes_its_default_the_file_and_the_environment() {
        assert_eq!(GfxOptions::default().vk_pipeline_cache, VK_PIPELINE_CACHE_DEFAULT);
        const { assert!(VK_PIPELINE_CACHE_DEFAULT, "lossless perf: on") };
        let (o, w) = options("vk_pipeline_cache=off", &[]);
        assert_eq!((o.vk_pipeline_cache, w.len()), (false, 0));
        assert!(options("vk_pipeline_cache=off", &[("MC_GFX_VK_PIPELINE_CACHE", "on")]).0.vk_pipeline_cache);
        let (o, w) = options("vk_pipeline_cache=maybe", &[]);
        assert_eq!((o.vk_pipeline_cache, w.len()), (VK_PIPELINE_CACHE_DEFAULT, 1));
        let e = entries(&GfxOptions { vk_pipeline_cache: false, ..GfxOptions::default() });
        assert!(e.contains(&("vk_pipeline_cache".to_string(), "off".to_string())));
        let order = file_order();
        let at = |k: &str| order.iter().position(|o| o == k).unwrap();
        assert_eq!(at("vk_pipeline_cache"), at("chunk_audit") + 1);
    }

    #[test]
    fn be_cheap_culling_takes_its_default_the_file_and_the_environment() {
        assert_eq!(GfxOptions::default().be_cheap_culling, BE_CHEAP_CULLING_DEFAULT);
        let (o, w) = options("be_cheap_culling=off", &[]);
        assert_eq!((o.be_cheap_culling, w.len()), (false, 0));
        assert!(options("be_cheap_culling=off", &[("MC_GFX_BE_CHEAP_CULLING", "on")]).0.be_cheap_culling);
        let (o, w) = options("be_cheap_culling=maybe", &[]);
        assert_eq!((o.be_cheap_culling, w.len()), (BE_CHEAP_CULLING_DEFAULT, 1));
        let e = entries(&GfxOptions { be_cheap_culling: false, ..GfxOptions::default() });
        assert!(e.contains(&("be_cheap_culling".to_string(), "off".to_string())));
        let order = file_order();
        let at = |k: &str| order.iter().position(|o| o == k).unwrap();
        assert_eq!(at("be_cheap_culling"), at("vk_early_alpha") + 1);
    }

    #[test]
    fn the_graph_audit_looks_every_sixteenth_frame_in_light_every_frame_in_full_and_never_in_off() {
        assert!((1..=30).all(|f| !graph_audit_due(ChunkAudit::Off, f)), "off: no graph audit");
        let light: Vec<u64> = (1..=40).filter(|&f| graph_audit_due(ChunkAudit::Light, f)).collect();
        assert_eq!(light, vec![16, 32], "light: every sixteenth frame (AUDIT-SAMPLE)");
        assert!((1..=30).all(|f| graph_audit_due(ChunkAudit::Full, f)), "full: every frame");
    }

    #[test]
    fn gpu_culling_takes_its_default_the_file_and_the_environment() {
        let (o, w) = options("", &[]);
        assert_eq!(o.gpu_culling, GPU_CULLING_DEFAULT);
        assert!(w.is_empty());
        for (text, want) in [("on", true), ("off", false), ("1", true), ("No", false)] {
            let (o, w) = options(&format!("gpu_culling={text}"), &[]);
            assert_eq!((o.gpu_culling, w.len()), (want, 0), "{text}");
        }
        // the environment wins over the file; the key is known (no 'unknown key' warning)
        assert!(!options("gpu_culling=on", &[("MC_GFX_GPU_CULLING", "0")]).0.gpu_culling);
        assert!(options("gpu_culling=off", &[("MC_GFX_GPU_CULLING", "on")]).0.gpu_culling);
        // a bad value warns once and keeps the default
        let (o, w) = options("gpu_culling=maybe", &[]);
        assert_eq!((o.gpu_culling, w.len()), (GPU_CULLING_DEFAULT, 1));
        // it changes nothing else
        let (o, _) = options("gpu_culling=on", &[]);
        assert_eq!(GfxOptions { gpu_culling: GPU_CULLING_DEFAULT, ..o }, GfxOptions::default());
    }

    #[test]
    fn render_distance_is_a_number_of_chunks_from_2_to_80() {
        // absent: none (the presets decide); the key is known; nothing else changes
        let (o, w) = options("", &[]);
        assert_eq!((o.render_distance, w.len()), (None, 0));
        for (text, want) in [("12", 12), ("2", 2), ("32", 32), (" 24 ", 24), ("16", 16), ("33", 33), ("80", 80)] {
            let (o, w) = options(&format!("render_distance={text}"), &[]);
            assert_eq!((o.render_distance, w.len()), (Some(want), 0), "{text}");
        }
        let (o, _) = options("render_distance=20", &[]);
        assert_eq!(GfxOptions { render_distance: None, ..o }, GfxOptions::default());
        // outside the range: limited, with one warning
        for (text, want) in [("81", 80), ("1000000", 80), ("1", 2), ("0", 2), ("-4", 2), ("99999999999", 80)] {
            let (o, w) = options(&format!("render_distance={text}"), &[]);
            assert_eq!((o.render_distance, w.len()), (Some(want), 1), "{text}");
            assert!(w[0].contains("render_distance") && w[0].contains(&format!("using {want}")), "{w:?}");
        }
        // not a number: none, with a warning
        for text in ["far", "", "1.5", "16 chunks"] {
            let (o, w) = options(&format!("render_distance={text}"), &[]);
            assert_eq!((o.render_distance, w.len()), (None, 1), "{text:?}");
        }
        // the environment wins over the file
        assert_eq!(options("render_distance=8", &[("MC_GFX_RENDER_DISTANCE", "30")]).0.render_distance, Some(30));
        assert_eq!(options("", &[("MC_GFX_RENDER_DISTANCE", "5")]).0.render_distance, Some(5));
    }

    #[test]
    fn the_presets_are_2_4_8_16_chunks_and_a_distance_follows_the_preset_below_it() {
        assert_eq!([0, 1, 2, 3].map(preset_chunks), [16, 8, 4, 2]);
        assert_eq!(preset_chunks(-1), 16);
        assert_eq!(preset_chunks(9), 2);
        for p in 0..=3 {
            assert_eq!(preset_of(preset_chunks(p)), p, "a preset's own distance");
        }
        assert_eq!([2, 3, 4, 7, 8, 15, 16, 32].map(preset_of), [3, 3, 2, 2, 1, 1, 0, 0]);
    }

    #[test]
    fn the_details_default_to_vanilla_and_the_fps_overlay_is_off() {
        let (o, w) = options("", &[]);
        assert!(w.is_empty());
        assert_eq!(o.details, Details::default());
        assert_eq!(o.details.fog_scale, 1.0);
        assert_eq!(o.details.flags, [true, true, true, true, true, true, true, false, true]);
        assert_eq!(DETAIL_BOOL_KEYS.map(|(k, _)| k), ["sky", "stars", "sun_moon", "clouds", "animated_textures", "name_tags", "beacon_beam", "fps_overlay", "deep_view"]);
    }

    #[test]
    fn a_file_and_the_environment_set_the_details() {
        let file = "# details\nSky = off\nstars=no\nsun_moon=0\nclouds=false\nanimated_textures=off\nname_tags=off\nbeacon_beam=off\nfps_overlay=on\ndeep_view=off\nfog_scale=0.5\n";
        let (o, w) = options(file, &[]);
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(o.details.flags, [false, false, false, false, false, false, false, true, false]);
        assert_eq!(o.details.fog_scale, 0.5);
        // each key alone moves only its own slot
        for (i, (key, default)) in DETAIL_BOOL_KEYS.iter().enumerate() {
            let (o, w) = options(&format!("{key}={}", if *default { "off" } else { "on" }), &[]);
            assert!(w.is_empty());
            let mut want = Details::default().flags;
            want[i] = !default;
            assert_eq!(o.details.flags, want, "{key}");
        }
        // the environment wins over the file
        let (o, _) = options(file, &[("MC_GFX_SKY", "on"), ("MC_GFX_FPS_OVERLAY", "0"), ("MC_GFX_FOG_SCALE", "2")]);
        assert!(o.details.flags[0] && !o.details.flags[7]);
        assert_eq!(o.details.fog_scale, 2.0);
        // (the other keys are untouched by the details)
        assert!(o.particle_culling && o.rod_fix == default_rod_fix(&o.renderer));
    }

    #[test]
    fn a_bad_detail_value_warns_once_and_keeps_the_default() {
        let (o, w) = options("sky=maybe\nfps_overlay=2\nfog_scale=thick\nstars=off", &[]);
        assert_eq!(o.details.flags, [true, false, true, true, true, true, true, false, true]);
        assert_eq!(o.details.fog_scale, 1.0);
        assert_eq!(w.len(), 3, "{w:?}");
        assert!(w.iter().any(|m| m.contains("sky 'maybe'") && m.contains("using on")));
        assert!(w.iter().any(|m| m.contains("fps_overlay '2'") && m.contains("using off")));
        assert!(w.iter().any(|m| m.contains("fog_scale 'thick'")));
        // infinity and NaN are not scales
        for bad in ["inf", "NaN", "-inf"] {
            let (o, w) = options(&format!("fog_scale={bad}"), &[]);
            assert_eq!((o.details.fog_scale, w.len()), (1.0, 1), "{bad}");
        }
    }

    #[test]
    fn the_fog_scale_multiplies_the_distance_and_one_leaves_it_alone() {
        for d in [5.0f32, 12.5, 32.0, 100.0 * 0.37, 128.0, 256.0, f32::MIN_POSITIVE] {
            assert_eq!(scaled_fog(d, 1.0).to_bits(), d.to_bits());
        }
        assert_eq!(scaled_fog(128.0, 0.5), 64.0);
        assert_eq!(scaled_fog(128.0, 2.0), 256.0);
        assert_eq!(scaled_fog(100.0, 0.25), 25.0);
        // (the multiplication is f32, as the fog's own arithmetic)
        assert_eq!(scaled_fog(100.0 * 0.37f32, 0.3).to_bits(), (100.0f32 * 0.37 * 0.3).to_bits());
    }

    #[test]
    fn fog_scale_is_clamped_to_its_range() {
        for (text, want, warns) in [("1", 1.0, 0), ("0.25", 0.25, 0), ("4", 4.0, 0), ("4.0", 4.0, 0), ("0.1", 0.25, 1), ("0", 0.25, 1), ("-2", 0.25, 1), ("9", 4.0, 1), (" 1.5 ", 1.5, 0)] {
            let (o, w) = options(&format!("fog_scale={text}"), &[]);
            assert_eq!((o.details.fog_scale, w.len()), (want, warns), "{text}");
        }
    }
}

#[cfg(test)]
mod particle_option_tests {
    use super::*;

    fn env_of<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| v.to_string())
    }

    fn particles(file: &str, env: &[(&str, &str)]) -> (ParticleOptions, Vec<String>) {
        let mut warnings = Vec::new();
        let map = parse_file(file, &mut warnings);
        let o = resolve(&map, &env_of(env), &mut warnings);
        (o.particles, warnings)
    }

    #[test]
    fn the_defaults_keep_every_particle_as_vanilla() {
        let (p, w) = particles("", &[]);
        assert_eq!(p, ParticleOptions::default());
        assert!(p.amounts.iter().all(|&a| a == 100) && p.potion_particles && p.far_block_particles);
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(GfxOptions::default().particles, ParticleOptions::default());
    }

    #[test]
    fn the_groups_are_ten_distinct_names() {
        assert_eq!(PARTICLE_GROUPS.len(), 10);
        let mut names = PARTICLE_GROUPS.to_vec();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), PARTICLE_GROUPS.len());
        assert_eq!(PARTICLE_GROUPS[2], "smoke");
        assert_eq!(PARTICLE_GROUPS[9], "other");
    }

    #[test]
    fn an_amount_per_group_parses_and_the_others_stay_at_100() {
        let (p, w) = particles("particle_amount_smoke=50
particle_amount_block_break = 0 %
", &[]);
        assert_eq!(p.amounts[2], 50);
        assert_eq!(p.amounts[0], 0);
        assert_eq!(p.amounts[1], 100);
        assert!(w.is_empty(), "{w:?}");
        for (text, want) in [("0", 0), ("100", 100), ("7%", 7), (" 33 ", 33)] {
            assert_eq!(particles(&format!("particle_amount_crit={text}"), &[]).0.amounts[5], want, "{text}");
        }
    }

    #[test]
    fn a_bad_amount_warns_and_keeps_100() {
        for bad in ["101", "-1", "half", "", "5.5"] {
            let (p, w) = particles(&format!("particle_amount_flame={bad}"), &[]);
            assert_eq!(p.amounts[8], 100, "{bad}");
            assert_eq!(w.len(), 1, "{bad}: {w:?}");
            assert!(w[0].contains("particle_amount_flame"), "{w:?}");
        }
    }

    #[test]
    fn an_unknown_group_is_an_unknown_key() {
        let (p, w) = particles("particle_amount_fire=50", &[]);
        assert_eq!(p, ParticleOptions::default());
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("'particle_amount_fire'"), "{w:?}");
    }

    #[test]
    fn the_two_switches_parse_and_warn_on_a_bad_value() {
        let (p, w) = particles("potion_particles=off
far_block_particles=no
", &[]);
        assert!(!p.potion_particles && !p.far_block_particles && w.is_empty(), "{w:?}");
        let (p, w) = particles("potion_particles=maybe", &[]);
        assert!(p.potion_particles && w.len() == 1, "{w:?}");
    }

    #[test]
    fn the_environment_wins_over_the_file_for_the_particle_keys() {
        let (p, _) = particles("particle_amount_smoke=50", &[("MC_GFX_PARTICLE_AMOUNT_SMOKE", "25")]);
        assert_eq!(p.amounts[2], 25);
        let (p, _) = particles("", &[("MC_GFX_FAR_BLOCK_PARTICLES", "off")]);
        assert!(!p.far_block_particles);
        // (the other keys do not touch them)
        let (p, _) = particles("rod_fix=on
particle_culling=off", &[]);
        assert_eq!(p, ParticleOptions::default());
    }

    #[test]
    fn the_particle_keys_are_known_and_nothing_else_is() {
        assert!(is_particle_key("potion_particles") && is_particle_key("particle_amount_redstone") && is_particle_key("far_block_particles"));
        assert!(!is_particle_key("particle_amount_") && !is_particle_key("particle_amount_smoke2") && !is_particle_key("particle_culling"));
    }

    #[test]
    fn percents_are_0_to_100() {
        assert_eq!(parse_percent("0"), Some(0));
        assert_eq!(parse_percent("100%"), Some(100));
        assert_eq!(parse_percent("101"), None);
        assert_eq!(parse_percent("256"), None);
        assert_eq!(parse_percent("%"), None);
    }

    #[test]
    fn the_file_keys_reach_the_client_options() {
        let o = resolve(&parse_file("particle_amount_portal=10
potion_particles=off", &mut Vec::new()), &env_of(&[]), &mut Vec::new());
        assert_eq!(o.particles.amounts[6], 10);
        assert!(!o.particles.potion_particles);
        assert_eq!(o.rod_fix, default_rod_fix(default_renderer()));
    }
}

#[cfg(test)]
mod vk_tier_tests {
    use super::*;

    fn options(file: &str, env: &[(&str, &str)]) -> (GfxOptions, Vec<String>) {
        let mut warnings = Vec::new();
        let map = parse_file(file, &mut warnings);
        let env: HashMap<String, String> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let o = resolve(&map, &|name| env.get(name).cloned(), &mut warnings);
        (o, warnings)
    }

    #[test]
    fn vk_tier_is_auto_unless_the_file_or_the_environment_says_otherwise() {
        assert_eq!(options("", &[]).0.vk_tier, VkTier::Auto);
        for (text, want) in [("auto", VkTier::Auto), ("baseline", VkTier::Baseline), (" Modern ", VkTier::Modern)] {
            let (o, w) = options(&format!("vk_tier={text}"), &[]);
            assert_eq!((o.vk_tier, w.len()), (want, 0), "{text}");
        }
        // the environment wins
        assert_eq!(options("vk_tier=modern", &[("MC_GFX_VK_TIER", "baseline")]).0.vk_tier, VkTier::Baseline);
        assert_eq!(options("", &[("MC_GFX_VK_TIER", "modern")]).0.vk_tier, VkTier::Modern);
        // a bad value warns once and keeps auto; the key is known
        let (o, w) = options("vk_tier=fast", &[]);
        assert_eq!(o.vk_tier, VkTier::Auto);
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("vk_tier"), "{w:?}");
        // it does not touch the entity path
        assert_eq!(options("vk_tier=baseline", &[]).0.entity_path, DrawPath::Native);
    }
}

#[cfg(test)]
mod entity_path_tests {
    use super::*;

    fn options(file: &str, env: &[(&str, &str)]) -> (GfxOptions, Vec<String>) {
        let mut warnings = Vec::new();
        let map = parse_file(file, &mut warnings);
        let env: HashMap<String, String> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let o = resolve(&map, &|name| env.get(name).cloned(), &mut warnings);
        (o, warnings)
    }

    #[test]
    fn entity_path_is_native_unless_the_file_or_the_environment_says_otherwise() {
        assert_eq!(options("", &[]).0.entity_path, DrawPath::Native);
        for (text, want) in [("native", DrawPath::Native), ("emulated", DrawPath::Emulated), (" Emulated ", DrawPath::Emulated)] {
            let (o, w) = options(&format!("entity_path={text}"), &[]);
            assert_eq!((o.entity_path, w.len()), (want, 0), "{text}");
        }
        // the environment wins
        assert_eq!(options("entity_path=emulated", &[("MC_GFX_ENTITY_PATH", "native")]).0.entity_path, DrawPath::Native);
        assert_eq!(options("", &[("MC_GFX_ENTITY_PATH", "emulated")]).0.entity_path, DrawPath::Emulated);
        // a bad value warns once and keeps native; the key is known (no 'unknown key' warning)
        let (o, w) = options("entity_path=fast", &[]);
        assert_eq!(o.entity_path, DrawPath::Native);
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("entity_path"), "{w:?}");
        // it does not touch the other paths
        let (o, _) = options("entity_path=emulated", &[]);
        assert_eq!((o.terrain_path, o.particle_path), (DrawPath::Native, DrawPath::Native));
    }

    #[test]
    fn item_path_is_native_unless_the_file_or_the_environment_says_otherwise() {
        assert_eq!(options("", &[]).0.item_path, DrawPath::Native);
        for (text, want) in [("native", DrawPath::Native), ("emulated", DrawPath::Emulated)] {
            let (o, w) = options(&format!("item_path={text}"), &[]);
            assert_eq!((o.item_path, w.len()), (want, 0), "{text}");
        }
        assert_eq!(options("item_path=emulated", &[("MC_GFX_ITEM_PATH", "native")]).0.item_path, DrawPath::Native);
        assert_eq!(options("", &[("MC_GFX_ITEM_PATH", "emulated")]).0.item_path, DrawPath::Emulated);
        let (o, w) = options("item_path=fast", &[]);
        assert_eq!((o.item_path, w.len()), (DrawPath::Native, 1));
        assert!(w[0].contains("item_path"), "{w:?}");
        // it does not touch the other paths
        let (o, _) = options("item_path=emulated", &[]);
        assert_eq!((o.entity_path, o.gui_path, o.sky_path), (DrawPath::Native, DrawPath::Native, DrawPath::Native));
        // it is written to the file and a change of it applies at once (LIVE-GFX)
        let on = GfxOptions { item_path: DrawPath::Emulated, ..GfxOptions::default() };
        assert!(entries(&on).contains(&("item_path".to_string(), "emulated".to_string())));
        assert!(restart_keys(&GfxOptions::default(), &on).is_empty());
    }
}

#[cfg(test)]
mod fog_option_tests {
    use super::*;
    use crate::fog_options::{FogMode, FogStart};

    fn options(file: &str, env: &[(&str, &str)]) -> (GfxOptions, Vec<String>) {
        let mut warnings = Vec::new();
        let map = parse_file(file, &mut warnings);
        let env: HashMap<String, String> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let o = resolve(&map, &|name| env.get(name).cloned(), &mut warnings);
        (o, warnings)
    }

    #[test]
    fn the_fog_keys_come_from_the_file_and_the_environment_without_an_unknown_key_warning() {
        let (o, w) = options("", &[]);
        assert_eq!(o.fog, crate::fog_options::FogOptions::default());
        assert!(w.is_empty());
        let (o, w) = options("fog_mode=preset\nfog_start=0.4\nfog_curve=0:0,1:0.5\n", &[]);
        assert_eq!((o.fog.mode, o.fog.start, o.fog.curve.to_string()), (FogMode::Preset, FogStart::P04, "0:0,1:0.5".to_string()));
        assert!(w.is_empty(), "{w:?}");
        // the environment wins over the file
        let (o, _) = options("fog_mode=preset\nfog_start=0.4", &[("MC_GFX_FOG_MODE", "curve"), ("MC_GFX_FOG_START", "off")]);
        assert_eq!((o.fog.mode, o.fog.start), (FogMode::Curve, FogStart::Off));
        // a bad value warns once; the other keys are untouched
        let (o, w) = options("fog_mode=curve\nfog_curve=1:1,0:0", &[]);
        assert_eq!((o.fog.mode, w.len()), (FogMode::Curve, 1));
        assert_eq!(o.fog.curve, crate::fog_options::FogCurve::default());
    }

    #[test]
    fn the_mipmap_keys_default_to_off_and_come_from_the_file_and_the_environment() {
        let (o, w) = options("", &[]);
        assert_eq!(o.mip, crate::mip_options::MipOptions { levels: 0, anisotropic: 0 });
        assert!(w.is_empty(), "no unknown-key warning: {w:?}");
        let (o, w) = options("mipmap_levels=2
anisotropic=16
", &[]);
        assert_eq!((o.mip.levels, o.mip.anisotropic), (2, 16));
        assert!(w.is_empty(), "{w:?}");
        // the environment wins over the file
        let (o, _) = options("mipmap_levels=2", &[("MC_GFX_MIPMAP_LEVELS", "4"), ("MC_GFX_ANISOTROPIC", "off")]);
        assert_eq!((o.mip.levels, o.mip.anisotropic), (4, 0));
        // a bad value warns once and keeps the default, the other key is untouched
        let (o, w) = options("mipmap_levels=7
anisotropic=4", &[]);
        assert_eq!((o.mip.levels, o.mip.anisotropic, w.len()), (0, 4, 1));
        // both keys are in the written file, in the launcher's place (the end, before the six keys of the light overlay)
        let (e, tail) = (entries(&GfxOptions::default()), crate::light_overlay::KEYS.len() + crate::atmos_client::KEYS.len());
        assert_eq!(&e[e.len() - tail - 3..e.len() - tail], [("mipmap_levels".to_string(), "0".to_string()), ("anisotropic".to_string(), "off".to_string()), ("antialiasing".to_string(), "off".to_string())]);
        let order = file_order();
        assert_eq!(&order[order.len() - tail - 3..order.len() - tail], ["mipmap_levels", "anisotropic", "antialiasing"]);
        assert_eq!(&order[order.len() - tail..order.len() - crate::atmos_client::KEYS.len()], crate::light_overlay::KEYS);
        assert_eq!(&order[order.len() - crate::atmos_client::KEYS.len()..], crate::atmos_client::KEYS);
    }
}
