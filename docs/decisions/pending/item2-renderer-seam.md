> Superseded in part by `docs/CLIENT_PERF_VULKAN.md` section 6 (VK0, 2026-10-18): S0 kept as VK2, S1-S6 parked (generated GL dispatch instead), the Vulkan outline (section 4) replaced.

## D-pending: the renderer seam (item 2) - a typed GL 1.x command interface, GL backend unchanged, Vulkan later

Spec only (architect, 2026-10-17). Source: REVIEW_2026-10-15 3.5 / 5.9 ("No renderer seam": `render-gl` is bindings +
`Tesselator`, the client calls `gl::` directly), PERF 6 / 8.3 / 14 (C1) / 15 (C2). Nothing was run for this note; the call
counts below are from the source, and the per-frame numbers are estimates that slice S0 replaces with measured ones.

### 0. Decision in one paragraph

The seam sits **at the GL call level**: a safe, typed mirror of the ~95 fixed-function entry points the client uses
(matrix stack, capabilities, state setters, current attributes, immediate mode, the tesselator's array draw, display
lists, textures, frame / readback). `render-gl` implements it as a zero-sized `GlBackend` whose methods make exactly the
`gl::` call they replace, so the GL call stream is unchanged by construction. A **GL call trace** (slice S0) proves this per slice on
the scene set, without the GPU. A future `render-vk` implements the same interface as a **fixed-function emulator**:
it tracks GL state on the CPU, turns state into pipeline keys and push constants, batches immediate mode into a ring
buffer and replays display lists as recorded command lists. The modern concepts the brief names (device, frame, pass,
mesh, texture, state block, immediate batch) live **inside** `render-vk`. They are not part of the seam.

Why not a higher-level seam (passes / pipelines / meshes at the interface)? Every client renderer is a line-for-line
port of a vanilla GL sequence, and the scenes are 0.000 % *because* the call order is vanilla's: redundant binds, state
leaking between renderers (D-C1's shared poses, current normal / texcoord after a list), `Color4f` carried from one draw
into the next. An abstraction that groups or reorders work would have to re-derive all of that, and the GL backend
could no longer promise an identical stream. A GL-shaped seam keeps the port reviewable against vanilla, makes the
migration mechanical (mostly scriptable), and pushes the hard part (emulation) into the optional backend.

### 1. Inventory (main at abe49a64)

`grep "gl::X("` over `crates/client/src` + `render-gl`: **1938 call sites, 94 distinct entry points, 50 files**.
There is no GL use outside the client and render-gl. All GL calls are on the main thread. Meshing threads only build
`TessBuffer`s (`Tesselator::take`), and `make_list` uploads on the main thread.

**Entry points by count (call sites):** Rotatef 224, Enable 222, Disable 200, Translatef 196, Color4f 154, PopMatrix
121, PushMatrix 120, Scalef 105, BlendFunc 58, DepthMask 48, Vertex3f 41, TexCoord2f 41, MatrixMode 38, LoadIdentity 21,
TexParameteri 20, Begin/End 19, DepthFunc 18, ShadeModel 17, BindTexture 15, Vertex3d 14, Color3f 14, Normal3f 12, Fogf
12, ColorMask 10, ActiveTexture 10, Viewport 8, AlphaFunc 8, Color4ub 7, Clear 7, GetFloatv 6, Fogi 6,
ClientActiveTexture 6, TexSubImage2D 5, TexCoord2d 5, New/EndList 5, Enable/DisableClientState 5, CallList 5, TexGeni 4,
TexGenfv 4, Lightfv 4, IsEnabled 4, GetIntegerv 4, DeleteLists 4, GenLists 3, DeleteTextures 3, CullFace 3, and 1-2 each:
TexParameterf, TexCoord/Vertex/Color/NormalPointer, DrawArrays, PolygonOffset, LineWidth, LogicOp, ReadPixels,
PixelStorei, Normal3b, ColorMaterial, ClearColor, ClearDepth, Ortho, MultMatrixf, MultiTexCoord2f, LightModelfv, Fogfv,
GetTexImage, GetTexEnviv, GetLightfv, GetMaterialfv, GetBooleanv, GetString, GenTextures, TexImage2D,
CopyTexSubImage2D, CallLists, Flush, Finish, and the EXT framebuffer set (Gen/Bind Framebuffers / Renderbuffers,
RenderbufferStorage, FramebufferRenderbuffer, CheckFramebufferStatus).

**Capabilities toggled:** BLEND 96, LIGHTING 65, TEXTURE_2D 55, ALPHA_TEST 50, RESCALE_NORMAL 54 (as a local const
32826), CULL_FACE 36, DEPTH_TEST 28, FOG 11, COLOR_MATERIAL 5 (two as the literal `0x0B57`), NORMALIZE 3 (local const),
TEXTURE_GEN_S/T/R/Q 2 each, POLYGON_OFFSET_FILL 2, LIGHT0 / LIGHT1 2, COLOR_LOGIC_OP 2. Literals and local consts are why
the trace hooks the functions, not the constants.

**By subsystem (call-site lines; per-frame estimate in brackets):**

| subsystem | files | sites | GL features used | per frame (estimate) |
|---|---|---|---|---|
| backend core | `render-gl/src/lib.rs` | ~45 | client arrays + `DrawArrays` (32-byte vertex: pos f32x3, uv f32x2, colour u8x4, normal i8x3, lightmap i16x2 on unit 1), lightmap texture (unit 1, texture matrix 1/256 + 8, LINEAR, `GL_CLAMP`), `gluPerspective` via `MultMatrixf`, `TexImage2D` RGBA NEAREST/REPEAT, `GL_NV_fog_distance` query | ~12 calls per tesselator batch |
| frame / device | `main.rs` | 57 | init state (`TEXTURE_2D`, `SMOOTH`, `ClearDepth 1`, `LEQUAL`, `ALPHA_TEST GREATER 0.1`, `CullFace BACK`), per-frame `Clear` / `Viewport` / `Ortho(0,w,h,0,1000,3000)`, EXT FBO for `MC_SCENE_FBO`, `ReadPixels` RGB for screenshots, `Flush` / `Finish`, atlas animation `TexSubImage2D`, mcmeta blur / clamp params; glutin context, swap interval | ~30 + swap |
| world frame | `game.rs` (138: `render_world` 34, `setup_fog` 23, `render_hud` 21, overlays ~50), `frustum.rs` (`GetFloatv` P and MV) | 140 | fog LINEAR / EXP (+ NV radial), clear colour = fog colour with alpha 0, `PolygonOffset(-3,-3)` cracks, `ColorMask` depth pre-pass for fancy water, `GetTexImage` (debug dump) | ~150 |
| terrain | `render_world.rs` | 41 | per section and layer a display list: `PushMatrix`, `Translatef(off & 1023)`, `T(-8) S(1.000001) T(8)`, the array draw, `PopMatrix`; per pass `PushMatrix`, `Translatef(region - cam)`, `CallLists`, `PopMatrix` per 1024-block region; outline `LINE_STRIP` / `LINES` at `LineWidth 2` | ~4 passes x (10 + 4 per region) + up to ~17 k list ids in `CallLists` |
| sky / clouds / weather | `sky_render.rs` 98, `weather.rs` 9, `game.rs` clouds | 110 | 3 lists (stars, light / dark sky), sunrise fan, sun / moon, end sky, fancy clouds (`ColorMask` pre-pass), rain / snow tesselator | ~120 |
| entities | `entity_render.rs` 462, `entity_model.rs` 54, `animal_models` 20, `mob_models` 11, `vehicle_models` 27, `vehicle_render` 180, `equipment_render` 71 | 825 | `ModelPart` display lists (immediate `QUADS` with `Normal3b` / `TexCoord2f` / `Vertex3f`, compiled on first use), item lighting (2 lights, `COLOR_MATERIAL`, `FLAT`, `LightModel` ambient 0.4), `RESCALE_NORMAL` / `NORMALIZE`, texture-matrix scrolling (creeper charge, wither armour, glint), `DepthFunc EQUAL` overlays, `ColorMask` (invisible-player pass), `CullFace FRONT` (minecart), name tags without depth test | ~80-150 per mob; 100 mobs: 10-15 k |
| block entities | `block_entity_render.rs` | 141 | chests, signs (text), skulls, beacon beam, end portal (`TexGen` OBJECT/EYE_LINEAR on S/T/R/Q + texture matrix, 16 layers), spawner, pistons | ~20-50 each; end portal ~300 |
| hand / items | `game/hand.rs` 112, `item_render.rs` 100 | 212 | held item, extruded items, glint (`SRC_COLOR, ONE`, `DepthFunc EQUAL`, texture matrix), GUI items (`turn_on_gui` lights), screen overlays (fire, water, in-wall), `GetFloatv(CURRENT_NORMAL)` | ~100-300 |
| particles | `particles/mod.rs` | 9 | one tesselator batch per layer, lit / unlit | ~30 |
| GUI / text | `gui.rs` 17, `font.rs` 27, `widgets.rs` 23 (`LogicOp OR_REVERSE` text cursor), `title.rs` 52 (panorama: 64 cube passes, `CopyTexSubImage2D` 256 x 256 blur, `ColorMask` alpha), `container*.rs` ~110, `map_render` 36, chat / death / credits / book / sign / creative / potion ~40 | ~310 | immediate `TRIANGLE_STRIP` per glyph (Begin + 4 x (TexCoord2f, Vertex3f) + End = 10 calls), tesselator quads, gradients (`SMOOTH`, blend) | ~10 per glyph: F3 screen ~30 k, a container screen ~2-3 k |
| debug only | `occlusion_audit.rs` | 20 | full state readback (`Get*`, `IsEnabled`) for `MC_OCC_AUDIT` | 0 normally |

What is **not** used (so need not be emulated): shaders, VBOs, `TexEnv` (always MODULATE: only read back by the audit), mipmaps
(1.6.4 has none: `atlas.rs` "no mipmaps, as `TextureUtil.upload`"), LOD bias, anisotropy, stencil, scissor (only read by the
audit), occlusion queries (`advancedOpengl` off), sRGB, multisampling, `glTranslated` / `glRotated`, accumulation buffer.
Anaglyph 3D: not ported (if ported later it adds `ColorMask` per eye, already in the interface).

### 2. The seam

#### 2.1 Crates

- **`render-api`** (new, no GL): the `Backend` trait, the typed enums, the handles (`TexId(u32)`, `ListId(u32)`), `TessBuffer`
  (pure data, `Send`), `Image` (PNG decode moves here), the `glu_perspective` matrix (computed, then `mult_matrixf`).
- **`render-gl`**: `pub struct GlBackend;` (zero-sized) `impl Backend for GlBackend`, all `#[inline]`, each method one or
  more literal `gl::` calls; `GlDevice` (glutin context, surface, swap interval, the scene FBO), moved from `main.rs`;
  feature `gl-trace` (S0); `pub(crate) mod gl` at the end of the migration.
- **`render-vk`** (later, optional): `VkBackend` + `VkDevice`.
- **client `src/rd.rs`**: the dispatch, plus `Tesselator` (CPU code; its `end()` calls `rd::draw_tess`), `LightMapTexture`,
  `Texture` helpers. Call sites use free functions: `rd::rotatef(a, x, y, z)`, `rd::enable(Cap::Blend)`. No `unsafe`, no
  renderer argument threaded through 50 files, and the diff for each call site is one line.

Dispatch (zero cost in the default build):

```rust
#[cfg(not(feature = "vulkan"))]
#[inline(always)] fn b() -> render_gl::GlBackend { render_gl::GlBackend }      // ZST: static, inlined calls
#[cfg(feature = "vulkan")]
#[inline(always)] fn b() -> &'static dyn render_api::Backend { ACTIVE.get().expect("renderer chosen") }  // --renderer gl|vulkan
#[inline] pub fn rotatef(deg: f32, x: f32, y: f32, z: f32) { debug_main_thread(); b().rotatef(deg, x, y, z) }
```

Methods take `&self` (the GL backend has no state; the Vulkan backend keeps a `RefCell` on the main thread). A debug
assertion checks the thread id: the GL context is only current on the main thread.

#### 2.2 The trait (signatures keep the GL argument types: `f32` stays `f32`, `f64` stays `f64`, `i8` stays `i8`; the seam never converts)

```rust
pub trait Backend {
    // matrix stack (GL: the driver's; VK: CPU stacks per mode, MV 32 / P 2 / texture 2 per unit, like GL's minimums)
    fn matrix_mode(&self, m: MatrixMode);                 // Modelview | Projection | Texture
    fn push_matrix(&self); fn pop_matrix(&self); fn load_identity(&self);
    fn translatef(&self, x: f32, y: f32, z: f32);
    fn rotatef(&self, deg: f32, x: f32, y: f32, z: f32);
    fn scalef(&self, x: f32, y: f32, z: f32);
    fn mult_matrixf(&self, m: &[f32; 16]);
    fn ortho(&self, l: f64, r: f64, b: f64, t: f64, n: f64, f: f64);
    fn get_matrix(&self, which: MatrixMode) -> [f32; 16];  // GL: glGetFloatv (the frustum and C1 keep the driver's floats)

    // capabilities and fixed-function state
    fn enable(&self, c: Cap); fn disable(&self, c: Cap); fn is_enabled(&self, c: Cap) -> bool;
    // Cap: Blend Lighting Texture2D AlphaTest RescaleNormal Normalize CullFace DepthTest Fog ColorMaterial
    //      TexGen(S|T|R|Q) PolygonOffsetFill Light(0|1) ColorLogicOp
    fn blend_func(&self, s: Factor, d: Factor);
    fn alpha_func(&self, f: Compare, reference: f32);
    fn depth_func(&self, f: Compare); fn depth_mask(&self, write: bool);
    fn color_mask(&self, r: bool, g: bool, b: bool, a: bool);
    fn cull_face(&self, f: Face); fn shade_model(&self, m: Shade);
    fn polygon_offset(&self, factor: f32, units: f32); fn line_width(&self, w: f32);
    fn logic_op(&self, op: LogicOp);
    fn fog_mode(&self, m: FogMode); fn fogf(&self, p: FogParam, v: f32); fn fog_color(&self, c: &[f32; 4]);
    fn fog_distance_mode_nv(&self, radial: bool);
    fn light(&self, l: u8, p: LightParam, v: &[f32; 4]);  // GL: Lightfv; POSITION is taken through the current MV
    fn light_model_ambient(&self, v: &[f32; 4]);
    fn color_material(&self, face: Face, mode: ColorMaterialMode);
    fn tex_gen_mode(&self, c: TexCoordName, m: TexGenMode);
    fn tex_gen_plane(&self, c: TexCoordName, p: PlaneKind, v: &[f32; 4]);  // EYE plane uses the MV at call time
    fn active_texture(&self, unit: u8); fn client_active_texture(&self, unit: u8);

    // current attributes and immediate mode
    fn color4f(&self, r: f32, g: f32, b: f32, a: f32); fn color3f(&self, r: f32, g: f32, b: f32);
    fn color4ub(&self, r: u8, g: u8, b: u8, a: u8);
    fn normal3f(&self, x: f32, y: f32, z: f32); fn normal3b(&self, x: i8, y: i8, z: i8);
    fn tex_coord2f(&self, u: f32, v: f32); fn tex_coord2d(&self, u: f64, v: f64);
    fn multi_tex_coord2f(&self, unit: u8, u: f32, v: f32);  // the lightmap coordinate
    fn begin(&self, p: Prim);                              // Quads Triangles TriangleStrip TriangleFan Lines LineStrip
    fn vertex3f(&self, x: f32, y: f32, z: f32); fn vertex3d(&self, x: f64, y: f64, z: f64);
    fn end(&self);
    fn current_normal(&self) -> [f32; 3];

    // the tesselator's vertex-array draw (GL: TessBuffer::draw's exact pointer / enable / DrawArrays / disable sequence)
    fn draw_tess(&self, b: &TessBuffer);

    // display lists (ids are contiguous per gen_lists, the sky uses base + 1, + 2)
    fn gen_lists(&self, n: i32) -> ListId; fn new_list(&self, id: ListId); fn end_list(&self);
    fn call_list(&self, id: ListId); fn call_lists(&self, ids: &[ListId]); fn delete_lists(&self, id: ListId, n: i32);

    // textures
    fn gen_texture(&self) -> TexId; fn bind_texture(&self, t: TexId); fn delete_texture(&self, t: TexId);
    fn tex_parameteri(&self, p: TexParam, v: TexValue); fn tex_parameterf(&self, p: TexParam, v: TexValue);
    fn tex_image_rgba(&self, w: i32, h: i32, rgba: &[u8]);
    fn tex_sub_image(&self, x: i32, y: i32, w: i32, h: i32, f: PixelFormat, px: &[u8]);  // RGBA bytes | BGRA 8888_REV
    fn copy_tex_sub_image(&self, dx: i32, dy: i32, x: i32, y: i32, w: i32, h: i32);      // the panorama blur
    fn get_tex_image_rgba(&self, out: &mut [u8]);                                     // MC_ATLAS_DUMP only

    // frame
    fn viewport(&self, x: i32, y: i32, w: i32, h: i32);
    fn clear_color(&self, r: f32, g: f32, b: f32, a: f32); fn clear_depth(&self, d: f64); fn clear(&self, m: ClearMask);
    fn read_pixels_rgb(&self, x: i32, y: i32, w: i32, h: i32, out: &mut [u8]);           // bottom-up rows, as GL
    fn flush(&self); fn finish(&self);
    fn has_ext(&self, e: Ext) -> bool;                                                  // NvFogDistance
    fn debug_state(&self) -> Vec<String>;                // MC_OCC_AUDIT: GL = today's queries; VK = its state machine
}

pub trait Device {   // window side, created with the winit window (GL: glutin needs the config before the window)
    fn resize(&mut self, w: u32, h: u32); fn set_vsync(&mut self, on: bool);
    fn begin_frame(&mut self); fn present(&mut self);
    fn offscreen(&mut self, w: i32, h: i32);              // MC_SCENE_FBO
}
```

Rules for the GL backend (checked by the trace): one seam call = the same GL calls with the same arguments, in the same
order, including vanilla's redundancies (`LightMapTexture::enable` sets MIN / MAG twice; `TexParameterf` stays `f`).
Typed enums map to the GL constant with `as u32` matches. The trace compares calls, not Rust code, so nothing else needs
proof.

#### 2.3 Fixed-function semantics needed for parity: kept in GL, emulated in Vulkan

| semantic | GL backend | Vulkan backend (emulation; how close) |
|---|---|---|
| matrices (f32, `glRotatef` axis normalisation, MV x vertex then P, or the driver's combined MVP) | the driver | CPU f32 stacks with vanilla's formulas; push constants (MV, P, normal matrix, texture matrices). **Unknown whether NVIDIA's GL computes MV x P on the CPU in float.** V0 probes the CPU mirror against `glGetFloatv` bit for bit; vertex positions differ in the last bit at worst (edge pixels) |
| depth range / clip | GL [-1, 1] | `VK_EXT_depth_clip_control` (negativeOneToOne) keeps GL's clip z and the same projection; negative viewport height (core 1.1) keeps y and CCW front faces; depth D24S8 like GL's default (NVIDIA / Intel have it, **AMD has no D24**: D32F there changes z-fight ties) |
| QUADS | the driver splits (NVIDIA: probe which diagonal) | index pattern of the measured split; `TRIANGLE_FAN` / `STRIP` native |
| flat shading (item lighting uses `FLAT`) | provoking vertex = the quad's last vertex | `VK_EXT_provoking_vertex` LAST; for quads the CPU copies vertex 3's normal / colour into a `flat` attribute of both triangles (triangle 0-1-2 has no vertex 3) |
| lighting (2 directional lights, `COLOR_MATERIAL` ambient and diffuse, model ambient 0.4, no specular, per vertex, clamped) | the driver | vertex shader with GL 2.1's formula; light positions transformed by the MV **at `light` time**; `RESCALE_NORMAL` / `NORMALIZE` as GL. Within tolerance (the driver's internal precision and FMA use are unknown) |
| fog LINEAR (start / end), EXP (density 0.1 / 2.0), NV radial vs eye-plane z, fog colour; alpha untouched | the driver | per-fragment from the interpolated eye position (most likely what NVIDIA does; V0 checks with a fog-ramp scene). Within tolerance |
| alpha test `GREATER 0.1` (and the other refs) | the driver | `discard` unless `a > ref` on the final alpha (texture x colour, before fog); exact except colours on the 0.1 boundary |
| texture env MODULATE, unit 1 lightmap | the driver | fragment `tex0 * colour * tex1`; lightmap coordinates `R16G16_SSCALED` x texture matrix (1/256 scale, translate 8): texel centres, so `GL_CLAMP` vs clamp-to-edge never matters (NVIDIA treats `GL_CLAMP` as `CLAMP_TO_EDGE` by default anyway) |
| filtering: NEAREST atlas / entities / font, LINEAR for blur (pumpkin, vignette, clouds per mcmeta, panorama), no mipmaps | the driver | the same samplers; nearest and linear use the same texture units on the same GPU, so they are likely exact |
| texgen OBJECT_LINEAR / EYE_LINEAR (end portal) | the driver | vertex shader; the eye plane is multiplied by the inverse MV at `tex_gen_plane` time, as GL does |
| polygon offset (-3, -3) | the driver | `depthBias` (constant -3, slope -3) dynamic state; the same definition of "units" on the same hardware |
| line width 2 (block outline) | aliased GL lines | `wideLines` + `VK_EXT_line_rasterization` BRESENHAM. Close; aliased wide-line rules are not specified exactly |
| logic op OR_REVERSE (text cursor) | the driver | `logicOp` feature (NVIDIA / AMD / Intel have it), UNORM attachment |
| colour mask, depth mask, blend factors, cull face | the driver | dynamic state (`VK_EXT_extended_dynamic_state` 1-3), otherwise pipeline key bits |
| clear (colour = fog colour, alpha 0; depth 1.0; mid-frame depth clears for hand / HUD) | the driver | load-op clear at the start, `vkCmdClearAttachments` mid-frame (no pass break) |
| `CopyTexSubImage2D` from the framebuffer (panorama) | the driver | pass break: end the pass, copy image to image, resume with LOAD |
| texture upload after a draw that used it, in the same frame | GL orders it | pass break + barrier (or copy-on-write image version); atlas animation and the lightmap normally upload before the world pass |
| current attributes after `DrawArrays` with arrays enabled (the spec leaves them undefined; vanilla's renderers then rely on the driver) | the driver | V0 probes NVIDIA's value (probably the last vertex's) and the backend copies it |
| `ReadPixels` RGB bottom-up | the driver | copy to a buffer, flip rows |
| gamma / colour space | none: brightness is in the CPU lightmap | UNORM swapchain (`B8G8R8A8_UNORM`), never `_SRGB`; textures UNORM |
| framebuffer 8-bit rounding of colours | the driver | same hardware ROP; UNORM8 vertex colours `c / 255` |

### 3. Migration plan

Each slice: the client builds with no new `unsafe`; **the GL trace of the scene set is identical** to main's (S0); a
release frame-time check (below); `cargo test -p client` + clippy on GCP. `screens.py all` (all scenes at 0.000 %) runs
on the PC at S3 and at S6 and before any push of the series, when the user frees the PC. An identical trace already implies
identical pixels on the same driver, so the screens only confirm it.

| slice | content | call-site lines | size |
|---|---|---|---|
| **S0** | GL call trace: `gl-trace` feature on `render-gl` (generated wrappers), `MC_GL_TRACE`, `tools/scripts/gltrace.py record / diff`; a determinism check (two runs of one build are identical); measured call counts per function and per frame for the inventory | 0 (tooling) | S-M |
| **S1** | `render-api` (trait, enums, `TessBuffer`, `Image`), `GlBackend` with the **whole** trait, client `rd.rs` (dispatch, `Tesselator`, `LightMapTexture`, `Texture`, `glu_perspective`); render-gl's own helpers go through it; first consumers: the 2D GUI files (gui, widgets, font, screen, chat, death, credits, book_screen, sign_screen, multiplayer, inventory_screen, creative, potion_gui) | ~110 | M |
| **S2** | title (panorama, `CopyTexSubImage2D`), container + container_screens/*, map_render, item_render, atlas | ~290 | M |
| **S3** | game/hand, game/{remote,sleep,pickup}, equipment_render, weather, particles, sky_render | ~330 | M |
| **S4** | game.rs (frame, fog, overlays, HUD), render_world (lists, `CallLists`, outline), frustum (`get_matrix`), main.rs (init, frame, `GlDevice`: glutin, FBO, screenshots), occlusion_audit (as `debug_state`) | ~260 | M |
| **S5** | entity_model (part lists, dry draws), animal / mob / vehicle models, vehicle_render, block_entity_render (texgen, beacon, signs) | ~430 | M |
| **S6** | entity_render; then `render_gl::gl` becomes `pub(crate)`, plus a gate in `verify.py` (grep: no `gl::` in `crates/client`) | ~460 | M |

Total about 7 M slices (an L item). Much of S2-S6 is mechanical and suits a script (`tools/scripts/gl2rd.py`: `gl::Rotatef(` ->
`rd::rotatef(`, `gl::Enable(gl::BLEND)` -> `rd::enable(Cap::Blend)`, constant tables, dropping `unsafe {}` blocks that become
empty of unsafe), with the pointer calls and the odd literals (`0x0B57`, local `RESCALE_NORMAL`, `GL_TEXTURE`) done by hand. The
trace then catches any mistake in the script.

**Performance through the seam.**
- Default build: `GlBackend` is a ZST called statically and `#[inline]`, so the machine code is the GL calls as today.
  Check per slice: release `.text` size within 0.5 %, and when the PC is free `MC_OCC_BENCH=200:7` on `occl_open`,
  `explore` and a text-heavy scene, against main (no regression beyond noise).
- `vulkan` feature builds pay one indirect call per seam call (about 20-30 k a frame, under 0.1 ms).
- **C1 occlusion**: unchanged logic. `FaceMasks::scan` reads `TessBuffer`s (CPU data). The eye comes from `Frustum::model`,
  which now comes from `get_matrix` (still `glGetFloatv` in GL, free in Vulkan; PERF 14.4's stall goes away there). A dry
  draw keeps calling `normal3b` / `tex_coord2f`, which set the current attributes the list would leave; the Vulkan
  backend tracks those too. `MC_OCC_DIFF` compares frames with `read_pixels_rgb`, and `MC_OCC_AUDIT` uses `debug_state`,
  so both work on either backend.
- **Multithreaded meshing / C2 fill gate / mesh_ahead**: CPU only; `Tesselator::take` stays thread-safe CPU code; uploads
  (`new_list` .. `draw_tess` .. `end_list`) stay on the main thread in pick order. Vulkan may later copy section vertex data
  into device buffers from the workers (a Vulkan-only perf-layer option); GL keeps today's order.

**How to test (S0 design).**
- `render-gl` feature `gl-trace`: `build.rs` emits, besides the `GlobalGenerator` bindings (moved to `mod raw`), a wrapper
  per registry command with the same name and signature. When `MC_GL_TRACE=<file>` is set, each wrapper appends
  `(fn id, args as u64 words)` and then calls `raw`. Pointer arguments are recorded by content: an FNV-1a / xxh64 hash of
  the bytes, with a length table for the functions used (`MultMatrixf` 16 f32; `Lightfv` / `LightModelfv` / `Fogfv` /
  `TexGenfv` 4; `CallLists` n x u32; `TexImage2D` / `TexSubImage2D` w x h x bytes per pixel of format and type; `Delete*`
  n). Outputs (`Get*`, `Gen*`, `ReadPixels`, `IsEnabled`, `CheckFramebufferStatus`) record the **returned** values,
  because they feed CPU decisions (the frustum). The `*Pointer` calls are recorded with their size, type and stride; at
  `DrawArrays` the tracer hashes the bytes of every enabled array for `first .. first + count`.
- GL names (textures, lists) are renumbered by first appearance in the trace, so allocation noise cannot fail a diff.
  The frames are cut at `swap_buffers` / the screenshot.
- `gltrace.py record <rev-or-exe> [scenes]` runs screens.py's scene preparation (`render_rust` without the diff) with
  `MC_GL_TRACE` and stores one trace per scene. `gltrace.py diff A B` prints, per scene, `identical` or the first
  differing call of the first differing frame with 10 calls of context, decoded. Ends with `GLTRACE OK n/n` or
  `GLTRACE FAILED k of n: <names>`.
- **Determinism**: the 12 ms meshing budget is wall-clock, so the number of lists made per frame can vary between runs. S0
  measures it on two runs. If it varies, the diff compares the screenshot frame exactly and the load frames as the
  multiset of `(list content hash)` compiled, plus the exact stream with the list-compile spans cut out.
- Scene set: all scenes (cheap: no pixel diff), at least the 40 listed in the S0 brief.
- Where: the trace needs a GL context but not the PC's GPU. On the GCP VM it needs Mesa llvmpipe (GL 4.5
  compatibility profile, has fixed function) under Xvfb or EGL, the client building on Linux (cpal: ALSA headers; or a
  `no-audio` feature), and the scene goldens synced to the VM. S0 finds out. The fallback is the PC when it is free (a
  trace run is about 1 s per scene). llvmpipe has no `GL_NV_fog_distance`, so the radial-fog branch is only traced on the
  PC. Each trace records `GetString(EXTENSIONS)` and the vendor, and a diff refuses traces from different drivers.

### 4. Vulkan backend outline (later)

**Crate: `ash`** (0.38, raw Vulkan 1.3) + `ash-window` / `raw-window-handle` for the surface (winit 0.30 is already the
window), `gpu-allocator` for memory. **Not wgpu**, because it cannot express what parity needs:
- no provoking-vertex choice (WGSL `flat` is first-vertex or "either"), and GL's flat quads need the last vertex;
- no wide lines (the outline is 2 px; you would have to expand it to quads, which changes pixels);
- no logic ops (the text cursor's OR_REVERSE cannot be done with blending);
- no depth-clip control (GL's [-1, 1] z would be remapped in the shader, which changes depth values and z-fight ties);
- no `D24` choice, no dynamic depth bias;
- its own shader translation adds bounds checks and freedom we cannot pin.

wgpu's portability (Metal / DX12) is not a goal: Windows is the target. `vulkano` lags on extensions and adds safety
layers we do not need.

**Structure inside `render-vk`.**
- **Device**: instance, physical device (require `provoking_vertex`, `depth_clip_control`, `line_rasterization`,
  `extended_dynamic_state` 1-3 where present, `wideLines`, `logicOp`), queue, swapchain (`B8G8R8A8_UNORM`, FIFO / MAILBOX
  for vsync on / off), and the offscreen target for scenes.
- **Frame**: 2 frames in flight, a per-frame ring buffer (immediate vertices, uniforms) and command buffer. One
  dynamic-rendering pass (`VK_KHR_dynamic_rendering`), broken only for `copy_tex_sub_image`, a mid-frame upload of a
  texture already drawn with, and `read_pixels`.
- **State machine**: the GL state vector. A draw hashes the pipeline-relevant part (blend enable / factors if not dynamic,
  shader variant bits: texture on, lightmap on, lighting, fog mode, alpha test, texgen, flat) into a pipeline cache key;
  everything else goes in push constants (MV, P, texture matrices, current colour / normal, fog parameters, alpha
  reference) and dynamic state.
- **Shaders**: one GLSL uber-shader pair (vertex: transform, lighting, texgen, texture matrices, fog coordinate;
  fragment: MODULATE x2, alpha test, fog, logic op via the fixed stage), with specialisation constants for the variant
  bits. Compiled to SPIR-V in `build.rs` with `naga` (pure Rust; no shaderc / C++), or checked-in SPIR-V with a recompile
  test. `precise` on the fog / lighting arithmetic, `invariant gl_Position`.
- **Immediate mode**: begin / vertex / end accumulate into the ring buffer, in the 32-byte tesselator layout (one vertex
  format and one pipeline layout for everything). Quads become indexed triangles with a static index buffer.
- **Display lists**: a recorded op list (matrix ops, state, attribute sets, draws with their vertices copied to a
  device-local buffer at `end_list`), replayed through the state machine by `call_list`. A chunk section is 6 matrix ops + 1
  draw, so `call_lists` costs one `vkCmdDraw` + push constants per section (~17 k at view 16, about 1-2 ms of CPU). A
  later fast path can recognise the translate-only pattern for an indirect multi-draw, with the same per-section matrix
  floats.
- **Textures**: `VkImage` RGBA8 UNORM per GL name, sampler objects per (filter, wrap). `GL_CLAMP` maps to `CLAMP_TO_EDGE`
  (what NVIDIA's GL does by default; V0 confirms). Uploads through a staging ring.

**Parity target (realistic).** Bit-exact against the GL oracle is the goal and is likely for nearest-sampled, unlit,
fog-free 2D: GUI, text, containers, the title screen except the blurred panorama. For 3D scenes the driver's internal
fixed-function shader (its matrix order, per-vertex vs per-fragment fog, FMA, the quad diagonal, wide-line rules)
cannot be read, only probed. So the target there is **within tolerance**: a new `screens.py --renderer vulkan` gate with
per-class thresholds fixed after V1-V2 measurements (proposal: <= 0.5 % of pixels differ, by at most 3 / 255 per
channel, and no 4-connected cluster of differing pixels over 16 px, so a missing face or z-fight band always fails). GL
stays the default and the only renderer the oracle gates at 0.000 %. The launcher offers Vulkan as an option, and the
user is told it is approximate.

**Vulkan slices (after S6).**
- **V0** (S): GL driver probes on the PC: quad diagonal, provoking vertex, current colour after an array draw, the CPU
  matrix mirror vs `glGetFloatv` over all scenes, `GL_CLAMP`, fog per vertex or per fragment (fog-ramp scene), aliased
  2-px lines.
- **V1** (L): device, swapchain, frame, clear, readback, state machine core, immediate mode, textures, the 2D GUI scenes
  exact.
- **V2** (L): lists, terrain, fog, lightmap, sky.
- **V3** (L): lighting, entities, texgen, glint / EQUAL overlays, polygon offset, lines, logic op.
- **V4** (M): tolerance gate, perf (pipeline cache warm-up, indirect terrain), launcher option.

Together XL.

**Risks** (ranked):
1. The driver's hidden fixed-function details (above): Vulkan stays "within tolerance" in 3D.
2. AMD has no D24: z-fight ties differ there.
3. Vanilla relies on undefined GL behaviour: the current attributes after array draws, `GL_CLAMP`.
4. The seam migration itself: low risk thanks to the trace, but the trace is only as good as its pointer-length table.
   An unknown pointer call must fail the trace build: the generator refuses any pointer-taking command used that has no
   table entry.
5. Scene determinism of the load frames (the wall-clock meshing budget): handled in S0.
6. The Linux / Mesa trace environment on the VM may not build (audio, X11): fallback PC.
7. Pipeline explosion in Vulkan: mitigated by dynamic state 3 and specialisation constants; measure the distinct key
   count in V1.

### 5. Sizes and the first two briefs

Seam S0-S6: 7 slices, each M (S0 S-M), about one L item for the migration. Vulkan V0-V4: XL. Order: S0, S1, then S2-S6 in
any order (they are independent once S1 lands; S6 last because of the gate), then V0 when the PC is free.

---

#### Brief S0

First read `.claude/agents/porter.md` and follow it: it is your role definition.
You work in a fresh git worktree: first `python -I tools/scripts/worktree.py link`, then `git merge --ff-only main`; never
edit files under `U:\Minecraft Rewrite\` itself; commit in your worktree.

# Slice S0: the GL call trace (renderer seam, item 2)

## What exists
`crates/render-gl/build.rs` generates GL 2.1 compatibility bindings with `gl_generator::GlobalGenerator` (+
`GL_EXT_framebuffer_object`) into `OUT_DIR/gl_bindings.rs`, included as `render_gl::gl`. The client calls `gl::X(..)`
directly (1938 sites, 94 entry points: see `docs/decisions/pending/item2-renderer-seam.md` section 1). `tools/scripts/screens.py`
`render_rust(name, exe)` prepares a scene's game dir and runs `mc-client --scene ... --screenshot`.

## Behaviour to keep (instead of "vanilla to port")
1. Without the `gl-trace` feature, the bindings and the release binary are unchanged. Check: `render_gl::gl` has the same
   items; the client builds untouched.
2. With `gl-trace`, `build.rs` writes the generated bindings into `mod raw`. `mod gl` re-exports all `raw` constants and
   types, and defines one wrapper per command with the identical name and signature (iterate
   `gl_generator::Registry.cmds`). Each wrapper records and then calls `raw`. The trace is a buffered binary file
   (`MC_GL_TRACE=<path>`; off when unset: one relaxed atomic load). A record is `(u16 fn id, args as u64 words)`. Pointer
   args are replaced by a hash of the pointed bytes, from a hand-written length table (pointer setup and `DrawArrays`:
   track the `*Pointer` calls, the client-active texture and the enabled client state; at `DrawArrays` hash the bytes of
   every enabled array for the drawn vertices). Out-values (`Get*`, `Gen*`, `IsEnabled`, `ReadPixels`, `GetString`,
   `CheckFramebufferStatusEXT`) are recorded **after** the call. A pointer-taking command that the client uses and that has
   no table entry fails the build.
3. Frame marks: the client calls `render_gl::trace_frame()` right after each `swap_buffers` and before the screenshot
   save. It is a no-op without the feature.
4. GL texture and list names are renumbered by first appearance when decoding (`gltrace.py`), not when recording.
Pitfalls: `Fogi` / `TexParameteri` with enum values (record raw ints); `CallLists` takes a type: hash `n x size(type)`;
`TexImage2D` / `TexSubImage2D` byte count from (format, type, `UNPACK_ALIGNMENT`); `GetString` returns a pointer: record the
string's hash; glutin's own calls (none expected) would appear before frame 1, and that is fine.

## Trace scenario (instead of a probe)
`tools/scripts/gltrace.py`: `record --exe <mc-client> --out <dir> [SCENE ...]` (reuses screens.py's `load_scene` /
`render_rust` preparation, sets `MC_GL_TRACE`); `diff <dirA> <dirB>` (per scene `identical` or the first differing call,
decoded with names, 10 calls of context; ends `GLTRACE OK n/n` / `GLTRACE FAILED k of n: ...`); `stats <dir>` (calls per
function per frame, total per frame). Default scene set (every subsystem): `hud_hotbar inv_items_atlas inv_creative_tab
ench_gui_15 book_gui_tip sign_edit chest_open explore forest plains night sunset rain water view_water nv_day blind_10
occl_open occl_zoo ents_hostile ents_passive ents_glint ents_horses ents_players ents_names ents_paintings ents_end
ents_nether carts_pose ride_f5_horse hand_sword hand_bow_pull2 hand_eat skull_walls part_explode part_potion crack_cake
outline_stairs portal_overlay tnt_cave`, plus `--all`.

## Test
1. Determinism: record the default set twice with one build and `diff` them. If the load frames differ (the wall-clock
   12 ms meshing budget), implement the fallback: compare the screenshot frame exactly, and the earlier frames as the
   exact stream with list-compile spans (`NewList` .. `EndList`) cut out, plus the multiset of compiled list hashes.
   Report which was needed.
2. Sensitivity: a deliberate one-line change (e.g. one `Color4f` argument in `gui.rs`) must give `GLTRACE FAILED` naming the
   call. Revert it.
3. `stats` on the default set: put the measured per-frame counts per subsystem into the pending note (replace the
   estimates of section 1).
4. Unit tests for the decoder / renumbering in `tools/scripts/test_gltrace.py` (pattern: `test_screens.py`).

## May panic as not ported
Nothing new. A scene the client cannot render is reported and skipped, not a failure of the tool.

## Where to run
The PC is busy (playtest): **no client runs on the PC**. First try the GCP VM: `remote.py` build of the client on Linux.
If cpal / ALSA blocks, add a `no-audio` cargo feature that stubs `sound_mixer` output, only if that is small; otherwise
report it. Then Xvfb + Mesa llvmpipe (`LIBGL_ALWAYS_SOFTWARE=1`) and the screens goldens on the VM (`remote.py sync`; ask the
coordinator if the scene goldens are not there). If the VM cannot run the client, deliver the tool with its unit tests
and the build feature, mark the determinism and sensitivity runs "pending PC", and stop. Never `remote.py verify`.

## Files you own
`crates/render-gl/build.rs`, `crates/render-gl/src/lib.rs` (the trace module), `crates/render-gl/Cargo.toml`, the frame-mark
lines in `crates/client/src/main.rs`, `tools/scripts/gltrace.py`, `tools/scripts/test_gltrace.py`, a `no-audio` feature
if needed; `docs/decisions/pending/s0-gl-trace.md`. Scope: stay within the brief.

## Done
1. Determinism and sensitivity results (or "pending PC" with the reason), `test_gltrace.py` passing.
2. `python -I tools/scripts/remote.py clippy --vm gcp` prints `CLIPPY OK`, and the same with `--features render-gl/gl-trace`
   if the script allows it (else `cargo clippy -p render-gl --features gl-trace` on GCP).
3. One commit `feat(render): GL call trace for the renderer seam (S0)`.
4. The pending note (determinism outcome, VM setup, measured counts).
5. No helper processes left running. Mutants: not applicable (tooling), say so.
6. Report <= 200 words.

---

#### Brief S1

First read `.claude/agents/porter.md` and follow it: it is your role definition.
You work in a fresh git worktree: first `python -I tools/scripts/worktree.py link`, then `git merge --ff-only main`; never
edit files under `U:\Minecraft Rewrite\` itself; commit in your worktree.

# Slice S1: `render-api`, the GL backend, `rd::`, and the 2D GUI through the seam

## What exists
S0's trace (`gltrace.py`, feature `render-gl/gl-trace`). `render-gl/src/lib.rs`: `Tesselator`, `TessBuffer::draw`,
`LightMapTexture`, `set_lightmap_coords`, `has_nv_fog_distance`, `glu_perspective`, `Image`, `Texture`. The client calls
`gl::` directly everywhere.

## Behaviour to keep
1. New crate `crates/render-api` (no GL dependency): the `Backend` trait **complete** as in section 2.2 of
   `docs/decisions/pending/item2-renderer-seam.md` (every entry point of the inventory, so S2-S6 add no trait methods;
   add any the inventory missed), the enums (`Cap`, `Factor`, `Compare`, `Face`, `Shade`, `Prim`, `MatrixMode`, `FogMode`,
   `FogParam`, `LightParam`, `ColorMaterialMode`, `TexCoordName`, `TexGenMode`, `PlaneKind`, `TexParam`, `TexValue`,
   `PixelFormat`, `ClearMask`, `LogicOp`, `Ext`), `TexId`, `ListId`, `TessBuffer` (moved), `Image` (moved).
2. `render-gl`: `pub struct GlBackend;` implementing every method with the literal GL call(s), `#[inline]`. Enum ->
   constant by `match` (including `RescaleNormal` = 32826, `Normalize` = 0x0BA1, `ColorMaterial` = 0x0B57). The argument
   types are never converted (`vertex3d` takes `f64` and calls `Vertex3d`). `draw_tess` = today's `TessBuffer::draw`, byte
   for byte. `debug_state` = the queries of `client/src/occlusion_audit.rs` (move them; the audit calls it in S4).
3. Client `src/rd.rs`: the free functions (one per trait method, `debug_assert` on the main thread), the static
   `GlBackend` dispatch (no `vulkan` feature yet), `Tesselator` moved here (its `end()` -> `rd::draw_tess`; `take()`
   unchanged and usable from the meshing threads), `LightMapTexture`, `Texture::upload/blank/bind`, `glu_perspective`
   (computes the matrix, then `rd::mult_matrixf`), `has_nv_fog_distance` -> `rd::has_ext(Ext::NvFogDistance)`. Keep
   `render_gl::{gl, ...}` re-exports working for the files not migrated yet.
4. Migrate to `rd::` (no `gl::` left, no `unsafe` left for GL): `gui.rs`, `widgets.rs`, `font.rs`, `screen.rs`, `chat.rs`,
   `death.rs`, `credits.rs`, `book_screen.rs`, `sign_screen.rs`, `multiplayer.rs`, `inventory_screen.rs`, `creative.rs`,
   `potion_gui.rs`, plus every user of `render_gl::Tesselator` / `TessBuffer` / `Texture` / `LightMapTexture` (imports only).
Pitfalls: `Color4ub` and `Color4f` stay distinct; `TexParameterf` vs `i`; the order inside each former `unsafe` block; a
helper called inside a display list compile must still be called there; `widgets.rs` `LogicOp(OR_REVERSE)` +
`COLOR_LOGIC_OP`; the font's 10-call glyph strip is hot (it must inline: check the release `.text` size).

## Trace scenario
`gltrace.py record` on main (or S0's commit) and on this branch, the default set + `--all` if S0 made it cheap; `diff`
must print `GLTRACE OK n/n`.

## Test
`gltrace.py diff` = `GLTRACE OK`; `remote.py test --vm gcp -- -p client -p render-api -p render-gl` all passed; release
`.text` size of `mc-client` within 0.5 % of main's (`size` / `objdump -h` on the GCP build; report both numbers). A
render-api unit test: every `Cap` / enum maps to the GL constant it names (a table test against `render_gl::gl`
constants).

## May panic as not ported
Nothing. No Vulkan code in this slice.

## Where to run
No client runs on the PC (playtest). Traces where S0 established them (VM or "pending PC": then report the diff as
pending and the coordinator runs it). Builds, tests and clippy on GCP. Never `remote.py verify`.

## Files you own
`crates/render-api/**` (new; add to the workspace), `crates/render-gl/src/lib.rs`, `crates/render-gl/Cargo.toml`,
`crates/client/src/rd.rs` (new), `crates/client/Cargo.toml`, the 13 GUI files above, import lines of other client files,
`crates/client/src/occlusion_audit.rs` (only to call the moved queries if needed);
`docs/decisions/pending/s1-render-api.md`. Scope: stay within the brief (no other call sites: they are S2-S6).

## Done
1. `GLTRACE OK n/n` (or pending PC, stated), the test pass line, the `.text` sizes.
2. `python -I tools/scripts/remote.py clippy --vm gcp` prints `CLIPPY OK`.
3. One commit `refactor(render): render-api backend trait, GL backend, the 2D GUI through the seam (S1)`.
4. The pending note.
5. No helper processes left. Mutants: run `mutgen.py HEAD --max 30` on `render-gl` / `render-api` only (the enum maps):
   the table test must kill them; report.
6. Report <= 200 words.
