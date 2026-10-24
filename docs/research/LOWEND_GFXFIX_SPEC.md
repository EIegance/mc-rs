# LOWEND and GFXFIX: specs for the low-end and graphics-fix extensions

Architect, 2026-10-24, on main `a18fd1bc`. Docs only, no code. This file holds the QUEUE rows **LOWEND** (LOWEND-1 leaf culling is
landed; this file specs LOWEND-2..10) and **GFXFIX** (GFXFIX-1..4).

Target: players on **weak integrated GPUs** (Intel UHD / Iris, older AMD APUs). We judge each item by GPU ms, bytes and draws. The
measurements and the "iGPU at 1080p is about a 4060 Ti at 4K x 12" stand-in come from `docs/research/SODIUM_GAPS.md` sections 2-3. The
estimates below use that factor and are marked *est.*

Rules that apply to every slice here:

- **GL is the default renderer and stays vanilla-exact with every option at its vanilla value.**
  - Proof is `screens.py all` at 0.000 % and, where the GL call stream could change, `GLTRACE OK` (`tools/scripts/gltrace.py`).
  - Vulkan is the perf track. A Vulkan-only row is `.vk()` in the registry (greyed under GL, hidden in a build without Vulkan).
- **Settings.** Every new key is one row of the registry crate `mc-settings` (SET-1: `crates/mc-settings/src/registry.rs` on
  `worktree-agent-afe474bda33e65a84`, landing with INTEG-1).
  - Each row has a vanilla-style short label, a default and `Live` apply (all applied in game without a restart).
  - Each row has a one-sentence `.hint()`, which shows only with Option Hints ON (off by default).
  - Rows appear in game (SET-3) and in the launcher (SET-5) from the registry.
  - **If a slice lands before SET-2/3/5:** also add the key the old way, as LOWEND-1 did:
    - `crates/client/src/ext_options.rs`: `KEYS`, the `ExtOptions` field, its default, get / set, `Live` + `live_changes` + `apply_live`;
    - a row in `crates/client/src/ext_rows.rs`;
    - the launcher's `Settings` field + `crates/launcher/src/ext_file.rs` + `extensions_tab.rs`.
- **Live changes that need a remesh** use the LOWEND-1 pattern:
  1. a module static plus a `generation()` counter (`crates/client/src/leaf_cull.rs`);
  2. `Game::reload_renderers` compares the counter (`crates/client/src/game.rs` ~1085: `leaf_gen`) and sets `remesh = true`.
- **Look-changing default-ON option (GFXFIX-1 only).** The screens tool must still compare vanilla scenes with the option off; see
  GFXFIX-1 "Screens".
- Decision entries go to `docs/decisions/pending/<slice-slug>.md`. Never put them in `docs/DECISIONS.md`.

## 0. Where the rows go (registry pages)

SET-1's tree caps a page at 12 controls + navs. Today **Video holds 12**:
- Draw Distance, Entity Distance, Rain and Snow, Skin Transparency, Connected, Mipmaps, Anisotropic Filter, Slab Shading Fix, Fishing Line Fix,
  Watertight Seams, Fog..., Details...

**Low-End** holds 4: Cull Leaves, Far Block Chips, Potion Swirls, Particles...

**Particles** holds 10 sliders.

This file changes the page assignment of five existing rows. File keys never change; only the `page` field moves.

| page | rows after LOWEND + GFXFIX | count |
|---|---|---|
| Video | Draw Distance, Entity Distance (min lowered, LOWEND-6), Rain and Snow, Skin Transparency, Connected, Mipmaps, Anisotropic Filter, **Biome Blend** (GFXFIX-2), **Dynamic Lights** (GFXFIX-3), Fog..., Details..., **Fixes...** | 12 |
| Video > **Fixes** (new `PageId::Fixes`, title "Fixes", nav "Fixes...") | Slab Shading Fix, Fishing Line Fix, Watertight Seams (moved from Video), **Item Model Fix** (GFXFIX-1) | 4 |
| Low-End | **Render Scale**, **Upscaler**, **Sharpness** (LOWEND-2/4), Cull Leaves, **Rain** (LOWEND-5), **Entity Shadows** (LOWEND-6), **Cloud Style**, **Vignette** (LOWEND-7), **Particle Distance** (LOWEND-8), Particles..., **Presets...** (LOWEND-9) | 11 |
| Low-End > Particles | the 10 amount sliders, Far Block Chips, Potion Swirls (both moved from Low-End) | 12 |

The first slice to land adds `PageId::Fixes` and the moves (GFXFIX-1), or the Low-End moves (LOWEND-2). SET-1's tests ("every page
<= 12", "reachable from the hub", label fit 150 px) must stay green.

---

## LOWEND: low-end hardware options (all OFF by default)

### Ranking by expected win on an iGPU

| rank | slice | what | where it wins | est. win, iGPU 1080p | size |
|---|---|---|---|---|---|
| 1 | **LOWEND-2** | Render Scale (Vulkan world target, Nearest / Bilinear upscale) | every scene: terrain fragments are 63-87 % of the Vulkan GPU frame | forest ~20 ms -> ~7 ms at 50 % (GPU ms scale with pixels) | M |
| 2 | **LOWEND-5** (= SOD-21) | Rain: Fast radius under fancy graphics | rain/snow: weather fill 47 % of the frame in `rain` | ~9 ms -> ~2.5 ms while it rains (-73 % columns) | S |
| 3 | **LOWEND-4** | FSR 1 (EASU + RCAS) and sharpened bilinear for Render Scale | same as LOWEND-2, at a better look per pixel | lets 50-67 % look like 75-85 %; costs ~0.6-1.5 ms *est.* | S-M |
| 4 | **LOWEND-6** | Entity Distance below 100 % + Entity Shadows off | mob scenes: draw-bound (1 199-3 211 draws, ~3-15 ms *est.*) and the emulator's CPU | 50 %: about 1/4 of the open-field entities drawn; shadows ~1 draw per mob | S |
| 5 | **LOWEND-7** | Cloud Style: Fast under fancy graphics; Vignette off | fixed full-screen passes | fancy clouds ~1.2 ms -> ~0.35 ms *est.*; vignette ~0.1 ms | S |
| 6 | **LOWEND-3** | Render Scale on GL (FBO + blit) | same as LOWEND-2, for GL players (GL terrain 4K 8.4 ms) | same ratio as LOWEND-2 | S |
| 7 | **LOWEND-8** | Particle Distance | particle storms (GL more than Vulkan: part_storm GL 0.73 vs VK 0.22 ms at 4K) | small, <0.5 ms | S |
| 8 | **LOWEND-9** | Presets... (Low / Lowest bundles) | convenience | none of its own | S |
| 9 | **LOWEND-10** (optional, crossroads) | TAAU-like temporal upscaler | as LOWEND-4, with better quality at 50 % | ~1-2 ms *est.*, ghosting risk | M-L |
| - | rejected | lower lightmap update rate | - | < 0.01 ms: 256 texels at 20 Hz, uploaded only when dirty (X2, PERF 16.2) | - |
| - | not new | simpler sky | - | already the Details toggles `sky` / `stars` / `sun_moon`; SOD-22 is the exact form | - |

### LOWEND-2 (M): Render Scale, Vulkan: the world at a lower resolution, GUI native

**What.** The 3D world is drawn into an offscreen colour + depth target at `s` x the window size:
- that covers everything `Game::render_world` draws: sky, terrain, entities, particles, weather, the first-person hand;
- `s` = `render_scale` / 100, 25..100 %.

Then it is upscaled into the swapchain image, and the GUI (HUD, screens, text, vignette, pumpkin and portal overlays, toasts) is drawn on
top at native resolution. 100 % = no target and no pass: today's frame exactly. This slice ships the upscalers **Nearest** (crisp
pixelated, best at 50 %) and **Bilinear**. FSR comes in LOWEND-4.

**Keys** (page Low-End, `.vk()` until LOWEND-3 lands, then `Both`):

| key | label | control | default | apply |
|---|---|---|---|---|
| `render_scale` | Render Scale | Slider 25..100 step 5, unit `%`, high end `End::Off` (100 shows "Off") | 100 | Live |
| `upscaler` | Upscaler | Choice `nearest` "Nearest", `bilinear` "Bilinear" (+ `fsr` "FSR" in LOWEND-4) | `ByRenderer { gl: bilinear, vk: bilinear }` (LOWEND-4 makes vk `fsr`) | Live |

Hints: "The world is drawn at this share of the window's resolution and stretched to fit; the menus stay sharp." / "How the smaller
picture is stretched to the window."

**Algorithm (Vulkan).**

1. **Targets.** `render-vk` gets a `WorldTarget` per frame slot:
   - a colour image (`ctx.color_format`, usage `COLOR_ATTACHMENT | SAMPLED`);
   - a depth image (`DEPTH_FORMAT`);
   - size `max(1, round(W * s)) x max(1, round(H * s))` of the frame extent.

   It is made on the first frame that needs it and remade when the extent or `s` changes. Make it with `device_wait_idle` on a change:
   that is rare and simpler than per-slot retirement. It is dropped when `s` = 1.
2. **Switch in.** The client calls `Emu::world_begin(s)` at the top of `Game::render_world`
   (`crates/client/src/game.rs:2118`, before its `gl::Viewport` / `gl::Clear` at ~2185-2191). This must be a **stream command**: with
   `emu_thread` on, it is queued in order like any GL call (`crates/render-vk/src/emu/thread.rs`). It:
   - ends the current scope;
   - swaps `FrameState.ctx`'s `color_view` / `color_image` / `depth_view` / `depth_image` / `extent` for the world target's (keep the frame's
     own in a `saved` field);
   - begins a scope with `CLEAR` (colour = the GL clear colour, depth 0 = far, reverse-Z).

   Every native pass (terrain `record_*`, particles `particles/replay.rs`, entities, marks) then gets the world target through
   `Inner::native_pass`'s `PassTarget { extent: ctx.extent, .. }` (`emu/mod.rs` ~321) and the views in `ctx`. **Grep every reader of
   `ctx.extent`, `color_view`, `depth_view`, `color_image`, `depth_image` under `crates/render-vk/src`** and make each one read the current
   (swapped) ctx, not a copy taken at `begin_frame`. Examples: `emu/calls.rs:890`, `emu/mod.rs:240`, `particles/replay.rs:360-380`, the
   terrain's GPU culling / Hi-Z of `gpu_occlusion` (M2: its pyramid must be built from the world depth at the world size).
3. **Viewport and lines.** While the world target is bound, `FrameState::apply_viewport` (`emu/rec.rs:210`) scales the game's viewport:
   `[floor(x*s), floor(y*s), max(1, round(w*s)), max(1, round(h*s))]`. The game keeps calling `gl::Viewport(0, 0, display_w, display_h)`;
   its projection's aspect is unchanged.

   Lines drawn as quads (`LineParams`, `emu/rec.rs:505-510`) take `line_width * s` (at least 1.0), so the block outline keeps its native
   thickness. The emulator's state keeps the unscaled values, so `glGet` answers as before.
4. **Switch out + upscale.** The client calls `Emu::world_end()` right after `render_world` returns. Today that is before the GUI's
   `gl::Viewport(0, 0, dw, dh)`: `crates/client/src/main.rs:2533`, and the two scene paths at ~3586 and ~3822 (grep `render_world(`). It:
   - ends the scope;
   - moves the world colour image to `SHADER_READ_ONLY_OPTIMAL`;
   - restores the frame ctx;
   - begins a scope on the frame colour with `DONT_CARE` load (the pass covers every pixel) and the frame depth with `CLEAR`. The GUI clears
     depth itself, so a cleared depth is what it expects.

   It then draws one full-screen triangle with the upscale pipeline:
   - **Nearest:** `textureLoad` at `floor(frag * world_size / frame_size)`.
   - **Bilinear:** a linear-clamp sampler at the pixel centre `(frag + 0.5) / frame_size`.

   The new shader is `crates/render-vk/shaders/upscale.wgsl`, built like the others (`build.rs`, no y flip). The pass is a native pass, so
   the emulator resets its bound state afterwards (`frame.reset_bound()`).
5. **Off path.** With `s = 1`, `world_begin` / `world_end` are no-ops that return before touching state. The client calls them only when
   `render_scale < 100` (one `if`), so the stream is unchanged.

**Pitfalls.**
- `read_frame` (screenshots, `--scene --screenshot`) and F2 read the final full-size image: correct as is.
- `title.rs:170` `CopyTexSubImage2D` is a menu path outside `render_world`: unaffected.
- The debug `ReadPixels` of depth at a point (`main.rs:3642`) reads the frame depth; with Render Scale on it is meaningless. Leave it (a tool path).
- `MC_GPU_PASS` marks inside the world still work. Add a lap `l_upscale` (`frame_log::lap` + `gpu_marks::mark("upscale")`) after the pass,
  for the bench.
- The swapchain may be recreated mid-run (resize): remake the world target from the new extent on the next `world_begin`.
- Zoom (EXT-ZOOM) and the FOV are projection-only: unaffected.
- Mouse picking is a CPU ray: unaffected.

**Proof.**
- **Off is the old frame.** `render_scale=100`: no new command is recorded.
  - Vulkan: `MC_GFX_RENDERER=vulkan python -I tools/scripts/screens.py rust <look-gate scenes>` on main and on the branch; every `rust.png`
    is byte-equal (copy `run/screens` aside between the runs and compare with `screendiff.py` at tol 0).
  - GL: `screens.py all` 0.000 % and `GLTRACE OK`. GL code is untouched in this slice.
- **Unit tests** (`render-vk`, no GPU):
  - viewport scaling (rounding, never 0, full-size identity at `s = 1`);
  - the world size of odd extents;
  - the line width scaling.
- **Look scenes, Rust-only:**
  - `tools/screens/scenes/xlow_scale50_nearest.txt`, `xlow_scale50_bilinear.txt`, `xlow_scale75_bilinear.txt`;
  - each has `golden=forest`, `rustonly=1`, `env.MC_GFX_RENDERER=vulkan`, `env.MC_OPT_RENDER_SCALE=50` (or the old-style alias that
    `ext_options` reads), `env.MC_OPT_UPSCALER=...`;
  - plus one with the hand and the HUD (`golden=hand_sword`), to show that the GUI is native and the hand is scaled.
- **Validation layers clean** on lavapipe (VM) with the option at 50 % (`MC_VK_VALIDATION=1`, 0 errors).

**Bench.** The SODIUM_GAPS method (section 2):
- runner: scratch `scene_prof.py`, offscreen `MC_SCENE_FBO=1`, `MC_FRAME_LOG`, `MC_GPU_TIMER`, `MC_GPU_PASS`;
- scenes: forest, sg_village, n1_mobs, rain, at 1280x720 and 3840x2160;
- settings: `render_scale` 100 / 75 / 50 x upscaler nearest / bilinear, interleaved A/B rounds;
- note any concurrent GPU load (other agents' clients).

Report per run:
- GPU ms per frame and `#g_l_terrain` / `#g_l_upscale`;
- the main-thread CPU, which must be unchanged within noise;
- the VRAM of the new targets (bytes).

Expected at 4K forest: GPU 1.67 ms -> ~0.6 ms at 50 % (terrain 1.46 -> ~0.37 ms, plus a ~0.03 ms bilinear pass). Re-measure on a real
iGPU if one is available.

**Files.**
- `crates/render-vk/src/emu/{mod,rec,calls,thread}.rs`, new `crates/render-vk/src/emu/world_target.rs`;
- `crates/render-vk/shaders/upscale.wgsl`, `crates/render-vk/build.rs`, `crates/render-vk/src/shaders.rs`;
- `crates/client/src/{game,main,vk_backend}.rs`;
- new `crates/client/src/render_scale.rs` (option static + parse, like `leaf_cull.rs`);
- registry, scenes.

**Sonnet brief (LOWEND-2).**
> Implement Render Scale for the Vulkan renderer (spec: `docs/research/LOWEND_GFXFIX_SPEC.md`, LOWEND-2; read section 0 and LOWEND-2 only).
> 1. Add `crates/client/src/render_scale.rs`: `static SCALE: AtomicU8` (25..=100, default 100), `UPSCALER: AtomicU8`
>    (0 nearest, 1 bilinear), `set`, `get`, `parse` (garbage -> 100) and unit tests.
> 2. Add registry rows `render_scale` (Slider 25..100 step 5 "%", high `End::Off`) and `upscaler` (Choice nearest/bilinear) on page
>    LowEnd, `.vk()`, Live. Move `far_block_particles` and `potion_particles` to page Particles. If SET-2 has not landed, also wire the keys
>    through `ext_options.rs` / `ext_rows.rs` / the launcher as LOWEND-1 did.
> 3. In `render-vk`, add `emu/world_target.rs` (a per-slot colour + depth pair at `round(extent * s)`, remade on a size change after
>    `device_wait_idle`). Add `Emu::world_begin(s)` and `Emu::world_end(upscaler)` as stream commands (`emu/thread.rs`). Begin swaps
>    `FrameState.ctx`'s views, images and extent for the target's and begins a CLEAR scope. End transitions the image to SHADER_READ_ONLY,
>    restores the ctx, begins a scope on the frame target (colour DONT_CARE, depth CLEAR) and draws a full-screen triangle with the new
>    `shaders/upscale.wgsl` (nearest = `textureLoad` at `floor(p * src / dst)`, bilinear = linear-clamp sample at the pixel centre), as a
>    native pass.
> 4. Make every reader of the frame's extent / views / images read the current ctx. Grep `ctx.extent|color_view|depth_view|color_image|depth_image`
>    in `crates/render-vk/src`. Include the terrain Hi-Z of `gpu_occlusion` and `particles/replay.rs`.
> 5. In `apply_viewport` (`emu/rec.rs`), scale the viewport by `s` while the world target is bound (floor for x/y, round for w/h, min 1).
>    Scale the line width for lines-as-quads by `s` (min 1).
> 6. In the client, call `world_begin` at the top of `Game::render_world` and `world_end` right after it returns, at every `render_world(`
>    call site in `main.rs`, only when the renderer is Vulkan and `render_scale < 100`. Add the frame-log lap `l_upscale` and the GPU mark.
> 7. Tests: unit tests for the scaling maths. Rust-only scenes `xlow_scale50_nearest`, `xlow_scale50_bilinear`, `xlow_scale75_bilinear`
>    (`golden=forest`, `rustonly=1`, `env.MC_GFX_RENDERER=vulkan` + the option env) and `xlow_scale50_hand` (`golden=hand_sword`).
>    Prove off = before: VK renders of the look-gate scenes byte-equal to main's; `screens.py all` OK on GL. 0 validation errors on lavapipe.
> 8. Bench per the spec's "Bench" paragraph and put the table in `docs/decisions/pending/lowend-2-render-scale.md`.
>
> Do not change GL code. Do not change anything when the scale is 100.

### LOWEND-3 (S): Render Scale on GL

**Feasible.** GL 3.0 / `ARB_framebuffer_object` gives `glGenFramebuffers` / `glBlitFramebuffer`. The client already draws
`MC_SCENE_FBO` scenes into an FBO, so the bindings exist in `render-gl`.

**Algorithm:**
1. At the top of `render_world`, when `render_scale < 100`: remember the bound draw framebuffer (`GL_DRAW_FRAMEBUFFER_BINDING`: 0, or the
   scene FBO).
2. Bind the world FBO: a colour RGBA8 renderbuffer + DEPTH24 renderbuffer at the scaled size, remade on a size change.
3. Replace the game's `gl::Viewport(0, 0, display_w, display_h)` inside `render_world` with the scaled size. Route it through one helper
   `ctx.world_viewport()`. Keep the aspect from the full size.
4. Multiply `gl::LineWidth` by `s` (min 1).
5. After `render_world`: `glBindFramebuffer(READ, world)`, `glBindFramebuffer(DRAW, saved)`,
   `glBlitFramebuffer(0, 0, sw, sh, 0, 0, W, H, COLOR_BUFFER_BIT, NEAREST|LINEAR)`, then rebind `saved` for both.

Upscalers on GL: Nearest and Bilinear only. FSR on GL needs a GLSL program in a fixed-function client; that is possible (GLSL 1.20,
`texture2D` with offsets) but it is a separate later slice, only if asked. Without FBO support, the row is greyed with the status
line "Needs OpenGL 3.0."

**Proof:**
- `render_scale=100` makes no new GL call: `GLTRACE OK`, `screens.py all` 0.000 %.
- Scenes `xlow_gl_scale50_{nearest,bilinear}` (`golden=forest`, `rustonly=1`).

**Bench:** the same table as LOWEND-2 with the GL renderer (GL forest 4K terrain 8.4 ms is the big number).

**Files:**
- `crates/client/src/{game,main,render_scale}.rs`;
- `crates/render-gl/src/lib.rs` (only if a binding is missing);
- the registry row's renderer becomes `Both`.

**Sonnet brief (LOWEND-3).**
> Port Render Scale to the GL renderer (spec `docs/research/LOWEND_GFXFIX_SPEC.md` LOWEND-3; the option module `render_scale.rs` exists
> from LOWEND-2).
> 1. With `render_scale < 100` under GL: save `GL_DRAW_FRAMEBUFFER_BINDING`, bind a world FBO (RGBA8 + DEPTH24 renderbuffers at
>    `round(W*s) x round(H*s)`, remade on resize), and draw `render_world` into it with the scaled viewport. Make the viewport calls inside
>    `render_world` use one helper that returns the scaled size, and keep the projection aspect from the full size. Scale `glLineWidth` by `s`.
> 2. Blit to the saved framebuffer (NEAREST or LINEAR per `upscaler`) and rebind it.
> 3. Grey the row when the context has no FBO support.
> 4. Make no GL call at all when the scale is 100.
> 5. Prove `GLTRACE OK` + `screens.py all` OK with the option off. Add Rust-only scenes `xlow_gl_scale50_nearest|bilinear`.
> 6. Bench GL forest / sg_village at 4K, 100 / 75 / 50.

### LOWEND-4 (S-M): FSR 1 (EASU + RCAS) and sharpened bilinear, Vulkan

**What.** It adds `upscaler=fsr` and the key `upscale_sharpness` (label "Sharpness", Slider 0..100 step 5 "%", default 50, `needs:
render_scale` below 100, Live).

FSR 1 is AMD FidelityFX Super Resolution 1.0, MIT licence. Port the algorithm from the public `ffx_fsr1.h` and keep the MIT notice in the
shader header:
- **EASU** (Edge-Adaptive Spatial Upsampling): 12 taps per output pixel, a Lanczos-2-like kernel shaped by the local edge direction and length.
- **RCAS** (Robust Contrast-Adaptive Sharpening): 5 taps, a limited negative lobe that cannot overshoot the local min/max.

**Passes:**
- **FSR:** world target -> EASU into a full-size intermediate colour image (one per slot, `SAMPLED | COLOR_ATTACHMENT`) -> RCAS into the
  swapchain image. Two full-screen passes.
- **Bilinear + Sharpness > 0** ("sharpened bilinear"): ONE pass. RCAS reads its 5 taps as 5 bilinear samples of the world image, at the
  output pixel and its 4 neighbours in output space. No intermediate image.
- **Nearest:** no sharpening (the row is greyed: `needs` upscaler != nearest; add that `needs` form if the registry lacks it, or leave
  sharpening as a no-op).

Mapping: RCAS takes "sharpness in stops", 0 = strongest. `stops = 2.0 * (1 - p / 100)`, so 100 % = 0 stops and 0 % = no RCAS (skip the
pass, plain bilinear or plain EASU). Constants are computed on the CPU per size change, as `FsrEasuCon` / `FsrRcasCon` do, into a push
constant block.

Pixel art: EASU keeps edges sharp but softens 16x textures at 50 %. That is why Nearest stays, as the crisp choice. The user decides from
screenshots (CROSSROADS `lowend-upscaler`: forest and hand at 50 % and 67 %, each upscaler, plus FPS) which upscaler is the Vulkan
default. Until then the default is `fsr` on Vulkan, `bilinear` on GL.

**Proof:**
- Off paths are untouched (`render_scale=100`).
- Unit test of the CPU constants against values worked out from the reference formulas (EASU con0..con3, RCAS con) at 960x540 -> 1920x1080.
- A shader smoke test on lavapipe: a 2x upscale of a checkerboard has no NaN and stays within [0, 1].
- Look scenes `xlow_scale50_fsr`, `xlow_scale67_fsr`, `xlow_scale50_bilinear_sharp`.

**Bench:** as LOWEND-2. Add `#g_l_upscale` per upscaler at 4K: est. bilinear 0.03, sharpened bilinear 0.06, FSR 0.15-0.25 ms on the 4060 Ti,
x12 on an iGPU. The headline is the FPS at equal look. The user judges equal look from the crossroads screenshots.

**Files:** `crates/render-vk/shaders/{fsr_easu,fsr_rcas}.wgsl` (or one file, two entry points), `emu/world_target.rs` (the intermediate
image), `render_scale.rs`, registry, scenes.

**Sonnet brief (LOWEND-4).**
> Add FSR 1 and sharpened bilinear to the Vulkan Render Scale (spec `docs/research/LOWEND_GFXFIX_SPEC.md` LOWEND-4; LOWEND-2 landed:
> `emu/world_target.rs`, `shaders/upscale.wgsl`).
> 1. Port EASU and RCAS from AMD's MIT `ffx_fsr1.h` (32-bit float path) to WGSL. Keep the MIT notice.
> 2. FSR = EASU into a per-slot full-size intermediate image, then RCAS into the frame target. Bilinear with sharpness > 0 = one pass,
>    RCAS over 5 bilinear samples. Sharpness 0 skips RCAS.
> 3. Compute the constants on the CPU per size change. Add a unit test against hand-computed values.
> 4. Add the registry rows (`upscaler` gains `fsr`; `upscale_sharpness` 0..100 step 5, default 50).
> 5. Add the scenes `xlow_scale50_fsr`, `xlow_scale67_fsr`, `xlow_scale50_bilinear_sharp`.
> 6. Lavapipe validation clean.
> 7. Write `docs/reports/vk-choices/lowend-upscaler.md` with the screenshots list and the per-upscaler GPU ms (CROSSROADS for the user).

### LOWEND-10 (M-L, optional; only after the LOWEND-4 crossroads): TAAU-like temporal upscaler

Do this only if the user finds FSR at 50 % too soft.

**What it needs:**
1. **Sub-pixel jitter.** A Halton(2, 3) 8-phase jitter of the projection. Inject it where the game builds its projection: `glu_perspective`
   in `game.rs` and the hand's FOV path, as `P' = T(jx * 2 / w, jy * 2 / h) * P` on the Vulkan path only. The world passes all derive from
   the GL projection stack, so terrain, entities and particles follow.
2. **History.** A full-size RGBA16F history per slot. 1080p is 16 MB, and an iGPU shares that with system RAM.
3. **Resolve pass.**
   - Reproject with the camera only: the world depth and the previous frame's unjittered view-projection.
   - Clamp the history to the YCoCg min/max of the 3x3 world neighbourhood.
   - Blend 0.1 current / 0.9 history.
   - Reset on a camera cut (a dimension change, a teleport > 8 blocks, a FOV jump).

**Known costs:**
- **No entity motion vectors.** The emulator draws entities from GL matrices, and per-draw previous matrices are a large change. Moving
  mobs ghost until the clamp catches them.
- **Animated textures** (water, lava, fire, portal) smear.
- The cost is about one EASU pass plus a history read.
- Alpha-tested leaves stop shimmering, which is the gain.

**Proof:** jitter off = the LOWEND-4 frame. Screens look scenes need `wait` frames for convergence: the screens tool draws N frames of a
still scene, so add `frames=32` to the scene keys if absent.

Size M-L. No brief until the user asks.

### LOWEND-5 (S) = SOD-21: Rain radius

**What.** Key `rain_radius`, label "Rain", Choice `fancy` "Fancy" / `fast` "Fast", default `fancy`, page Low-End, Both, Live. With
fancy graphics and `fast`, `GameRenderer.renderSnowAndRain` uses the Fast column radius 5 instead of 10: 11 x 11 = 121 columns instead of
441. Vanilla `GameRenderer.java:1075-1086` sets `var16 = 5` and makes it 10 when `fancyGraphics`; the port is `weather.rs:135-142`.

**Only the draw changes:**
- `tickRain` (the splash particles, the sound, the `/2` of fast graphics, `GameRenderer.java:979`) keeps the fancy behaviour, because it
  reads `fancyGraphics` itself.
- The draw's `JavaRandom` is local and reseeded per column (`weather.rs:118, 174`), so no other stream changes.

**Proof:**
- Default `fancy`: `screens.py all` 0.000 % (`rain`, `xui_rain*`).
- Scene `xlow_rain_fast.txt` (`golden=rain`, `rustonly=1`, option env).
- Unit test: the radius chosen per (fancy, option).

**Bench:** `rain` scene at 720p / 4K, both renderers, `#g_l_weather` (was 81 µs 720p, 715-777 µs 4K): expect -70 %.

**Files:** `crates/client/src/weather.rs` (the `fancy` flag for the radius only), registry.

**Sonnet brief (LOWEND-5).**
> Add `rain_radius = fancy|fast` (label "Rain", page LowEnd, default fancy, Live). In `crates/client/src/weather.rs`
> `render_snow_and_rain`, the column radius (lines ~135-142: 5, or 10 when `w.fancy`) becomes 5 when the option is `fast`. Nothing else
> reads the option, and `tickRain` stays as it is.
> Tests: a unit test of the radius selection, `screens.py all` OK, and a Rust-only scene `xlow_rain_fast` (`golden=rain`).
> Bench `#g_l_weather` on `rain` at 720p and 4K, GL and Vulkan, in the decision file `docs/decisions/pending/lowend-5-rain-radius.md`.

### LOWEND-6 (S): Entity Distance below 100 % + Entity Shadows

1. **Entity Distance.** The existing key `entity_distance` (Video, 100..400 %) gets a minimum of **25**:
   - `ENTITY_DISTANCE_RANGE` in `ext_options.rs` and the launcher;
   - `entity_cull::parse` / `set_factor` (`crates/client/src/entity_cull.rs`: "clamped to 1 ..= 4" becomes 0.25 ..= 4);
   - the registry slider.

   Every distance rule (`Entity.shouldRender`, `BlockEntity.getSquaredViewDistance`) is already multiplied by the factor. 100 stays
   vanilla. Rendering only: ticking, sounds and particles are untouched.
2. **Entity Shadows.** Key `entity_shadows`, label "Entity Shadows", Toggle, default on, page Low-End, Both, Live.
   - Off skips `render_shadow` (`crates/client/src/entity_render.rs:1133`; vanilla `EntityRenderer.java:255`: `fancyGraphics && shadowSize > 0
     && !invisible`).
   - **Pitfall:** the shadow code sets GL state (blend, depth mask, texture). Check that the state after `render_shadow` returns equals the
     state before. If it is not equal, the skip path must apply the same net state changes, so the next draw sees the vanilla state. Prove it
     with `GLTRACE`: the trace with shadows off is the trace with shadows on minus the shadow's calls.

**Proof:**
- Defaults: `screens.py all` OK.
- Unit tests: factor parse 0.25..4, the shadow gate.
- Scenes `xlow_entdist50` (`golden=n1_mobs`) and `xlow_noshadow` (`golden=n1_mobs`).

**Bench:** n1_mobs and occl_open on Vulkan: draws / calls per frame (`MC_EMU_PROFILE`), render-thread ms, GPU `#g_l_entities`, at
entity distance 100 / 50 / 25 and shadows on / off.

**Sonnet brief (LOWEND-6).**
> 1. Lower the minimum of `entity_distance` from 100 to 25: `entity_cull.rs` (parse and clamp to 0.25..=4, the doc comment), the
>    `ENTITY_DISTANCE_RANGE` constants in the client and the launcher, the registry slider. Unit tests of the parse at 25 / 24 / garbage.
> 2. Add `entity_shadows` (Toggle "Entity Shadows", LowEnd, default on, Live). When off, skip `render_shadow` in `entity_render.rs`.
>    First check whether `render_shadow` leaves GL state changed. If it does, apply the same net state in the skip path.
> 3. `screens.py all` OK. Add Rust-only scenes `xlow_entdist50` and `xlow_noshadow` (`golden=n1_mobs`).
> 4. Bench `MC_EMU_PROFILE` draws and render-thread ms on n1_mobs / occl_open in the decision file.

### LOWEND-7 (S): Cloud Style + Vignette

1. **Cloud Style.** Key `cloud_style`, label "Cloud Style", Choice `game` "Game" / `fast` "Fast", default `game`, Low-End, Both, Live.
   - `fast` makes `render_clouds(.., fancy)` (`crates/client/src/sky_render.rs:281-287`) take the fast branch under fancy graphics, which is
     vanilla's own `renderClouds` else branch (`WorldRenderer.java:936-940`).
   - The Details toggle `clouds` still hides them completely.
   - Pitfalls:
     - SOD-20 (cached fancy cloud mesh) and N5 (native fancy clouds batch, `sky_render.rs:487`) only apply to the fancy branch, so `fast`
       bypasses them, as fast graphics already does.
     - Fancy clouds are drawn in two colour-mask passes. Check where the port decides the number of passes and make it follow the same
       `fancy` value.
2. **Vignette.** Key `vignette`, label "Vignette", Toggle, default on, Low-End, Both, Live.
   - Off skips the draw in `render_vignette` (`crates/client/src/game.rs:3355`) but keeps:
     - the brightness smoothing (`vignette_brightness.set(..)`), so turning it on again matches vanilla;
     - the net GL state: vanilla's non-fancy branch sets `glBlendFunc(770, 771)` (`GameGui.java:70-74`), and the vignette itself ends with
       that blend func. Check the port's state after `render_vignette` and reproduce it.

**Proof:** defaults `screens.py all` OK; GLTRACE minus the skipped calls; scenes `xlow_clouds_fast` (`golden=vkd_clouds`) and
`xlow_novignette` (`golden=hand_sword`).

**Bench:** forest at 4K `#g_l_clouds` (93-115 µs fancy) game vs fast; main-thread `clouds` lap on GL (0.28 ms fancy).

**Sonnet brief (LOWEND-7).**
> 1. Add `cloud_style` (game|fast) and `vignette` (on|off) on page LowEnd (spec `docs/research/LOWEND_GFXFIX_SPEC.md` LOWEND-7).
>    `cloud_style=fast` passes `fancy=false` to `render_clouds` only, including the number of passes; no other fancy-graphics behaviour changes.
>    `vignette=off` skips the vignette quad but keeps the brightness update and leaves the same GL state as the vanilla draw does
>    (blend func 770/771, depth state).
> 2. Prove the defaults with `screens.py all`. Add scenes `xlow_clouds_fast` and `xlow_novignette`. Bench the clouds lap.

### LOWEND-8 (S): Particle Distance

**What.** Key `particle_distance`, label "Particle Distance", Slider 8..64 step 4 blocks, high end `End::Off` (64 = "Off" = vanilla, no
limit), default Off, Low-End, Both, Live. Particles farther than the distance from the camera are not drawn. They still spawn and tick,
so every Random stream and the particle counts and limits stay vanilla.

**Where:** `ParticleManager::render` (`crates/client/src/particles/mod.rs:587`), in the per-particle loop, before the tesselator emits. Use
the same place as `particle_culling`'s frustum test (VK1). The native path (VK12 instances, `particles/vk_sink.rs`) gets the same test
where it gathers instances. Use squared distance in f64 from the interpolated particle position to the camera.

**Proof:**
- Off: `screens.py all` OK (`part_*`).
- Unit test: a particle at d < limit drawn, at d > limit not, and the tick count unchanged.
- Scene `xlow_partdist16` (`golden=part_explode`).

**Bench:** `part_storm` on GL and Vulkan: `l_particles` and `#g_l_particles` at Off / 32 / 16.

**Sonnet brief (LOWEND-8).**
> Add `particle_distance` (Slider 8..64 step 4, 64 = Off, page LowEnd, Live). Skip drawing (never ticking) particles farther than the
> limit, in `particles/mod.rs` `render` and in the native sink's gather, next to the `particle_culling` frustum test.
> Add a unit test, prove the default with `screens.py all`, add scene `xlow_partdist16`, and bench `part_storm`.

### LOWEND-9 (S): Presets...

**What.** A button "Presets..." on Low-End opens a small page with three buttons and Done.
- **Vanilla:** every Low-End key and its sub-page's keys to their defaults, plus `entity_distance` 100.
- **Low:** `render_scale` 75, `upscaler` per renderer default, `rain_radius` fast, `cloud_style` fast, `entity_shadows` off,
  `entity_distance` 75, `particle_distance` 32, `cull_leaves` 2.
- **Lowest:** `render_scale` 50, `upscaler` nearest on GL / fsr on Vulkan, `rain_radius` fast, `cloud_style` fast, `entity_shadows` off,
  `vignette` off, `entity_distance` 50, `particle_distance` 16, `cull_leaves` 1, every `particle_amount_*` 50.

Each one goes through the vanilla-style confirm screen ("Apply the Low preset?" Yes / Cancel), the same as SET-3's Defaults.

In the registry, add `Control::Action(&'static str)` (a button without a value, `Shown::Everywhere`, no file key), or keep the presets a
client-side table `presets.rs` that the generic page renders as one extra nav. Prefer the table: it does not widen the registry's types.
Launcher: the same three buttons at the top of its Low-End panel.

**Proof:** a unit test that each preset's keys exist in the registry and its values parse; applying Vanilla after Lowest gives the
defaults. Scenes: none (the rows' own scenes cover the look).

**Brief:** as above. Files are `crates/client/src/presets.rs`, the SET-3 page code (`ext_screens.rs`) and the launcher Low-End panel.

---

## GFXFIX: graphics fixes and features

### Ranking

| rank | slice | what | default | renderers | size |
|---|---|---|---|---|---|
| 1 | **GFXFIX-1** | Item Model Fix: extruded item sprites without gaps | **ON** (user) | both | S-M |
| 2 | **GFXFIX-2** | Biome Blend radius (Off, 3x3 = vanilla, ... 15x15) | 3x3 (vanilla) | both | S |
| 3 | **GFXFIX-3** | Dynamic Lights (held, dropped, burning), shader path | Off | Vulkan | M |
| 4 | **GFXFIX-4** (optional) | Dynamic Lights on GL: light overlay in the mesher + section remesh | Off | GL | M |

### GFXFIX-1 (S-M): Item Model Fix

**What 1.6.4 does.** `ItemInHandRenderer.draw` (`reference/.../client/render/ItemInHandRenderer.java:112-200`; port
`entity_render::extruded_batches`, `crates/client/src/entity_render.rs:2780`) makes an item's 3D slab out of:
- a front quad at z = 0 and a back quad at z = -depth, mapping x in [0, 1] linearly onto u in [u0, u1] and y onto [v1, v0];
- `width` strips per side direction (-X, +X) at x = i / width, and `height` per -Y / +Y at y = i / height. Each strip spans the whole
  slab, and its u (or v) is fixed at the centre of texel column i: `u0 + (u1 - u0) * i / w - 0.5 * (u0 - u1) / w`.

Transparent texels are removed by the alpha test (`GL_GREATER 0.1`).

**The gap (why 1.6.4 shows thin lines through held and dropped items).** The sprite's u range is inset by 0.01 atlas texel per side
(`TextureAtlasSprite.init`: `uMin = x / atlasW + 0.01 / atlasW`, `uMax = (x + w) / atlasW - 0.01 / atlasW`; the port's `Sprite` uses the
same values). So the front face's texel boundary k sits at x = (k - 0.01) / (w - 0.02), while the strip of that boundary sits at x = k / w.

For a 16 px sprite the two differ by up to 0.01 / 16 = 6.3e-4 slab units at the outer columns, and 0 at the middle. Where a solid texel
ends towards a transparent one on the side whose front boundary lies *inside* the strip, the strip and the front face's alpha edge leave a
slit up to 6e-4 units wide. In first person the slab is ~600 px across at 1080p, so the slit is ~0.4 px: a line of flickering background
pixels along the item's edges as it moves.

That is the 1.6.4 form of what modelfix-multi fixes (MC-73186). Its 1.8+ cause, "texture zooming" in `FaceBakery`, does not exist in
1.6.4, so there is nothing to remove there. Its Forge "extra fix" builds side quads only for runs of solid pixels and enlarges them
slightly. GFXFIX-1 does that, and moves the quads onto the front face's real alpha edges.

**Algorithm (when `item_model_fix` is on and a solid mask is known).**
1. **Mask.**
   - `M[i][j]` = the texel's alpha byte >= 26 (`a / 255 > 0.1`, the same threshold as `atlas_mip::ALPHA_PASS_MIN`) in **any** frame of the
     sprite (`Sprite.frames`; the union covers the clock and the compass, whose needle moves).
   - Built once per (atlas, sprite) from `Sprite.frames` and cached; remade when the atlas is restitched (resource-pack change).
   - The texel grid is the sprite's own `width x height`. The caller's `width, height` are the grid vanilla draws strips for (16, 16 in the
     port's calls, `entity_render.rs:3025`, `equipment_render.rs:160`).
   - If the caller's grid differs from the sprite's texel grid (an HD pack), resample the mask to the caller's grid: a cell is solid if any
     texel in it is. Strips are only made on the caller's grid, as vanilla does.
2. **Front and back quads: unchanged**, the same vertices and UVs. Their pixels are vanilla's except where a moved side quad covers them.
3. **Boundary positions.** For column edge k in 0..=w: `x_k = (u_edge(k) - u0) / (u1 - u0)`, where `u_edge(k)` is the true texel edge
   `(sprite.x + k) / atlasW`. Mirror it when u0 > u1: the dropped-item and hand calls pass `u_max, v_min, u_min, v_max`, so the mirror
   comes out of the formula as long as the true edge is mapped through the same linear map. The same applies to `y_k` with v (y = 0 is v1).
   Compute in f64 and store as f32.
4. **Side quads only where a face is exposed.** For each column edge k and each row j, the face is exposed when exactly one of `M[k-1][j]`,
   `M[k][j]` is solid (outside the grid counts as transparent). Merge consecutive exposed rows with the same facing into runs.
   - Each run is one quad on the plane x = x_k, facing -X if the solid texel is k (its left face) or +X if it is k-1. It spans y from
     `y_{j0}` to `y_{j1+1}` and z from -depth to 0.
   - Its u is vanilla's centre formula for the solid column (so it samples the same texels as vanilla's strip).
   - Its v at the run ends is vanilla's linear map `v1 + (v0 - v1) * y` at `y_{j0}` / `y_{j1+1}`.
   - Rows use the same rule with -Y / +Y.
5. **Overlap.** Each side quad is grown by `EPS` (2^-12 slab units, ~0.15 px at 600 px per unit; a `const` the bench may tune):
   - in z to [-depth - EPS, +EPS];
   - along its run, by EPS at each end;
   - the UVs of a grown vertex are those of the ungrown corner (no extrapolation, so no texel outside the sprite is ever sampled).
6. **Batches.** The six tesselator batches stay in vanilla's order and normals (front, back, -X, +X, +Y, -Y). Only their quad lists
   change. A batch with no quad is still begun and ended, so the GL call sequence keeps its shape.
7. **Glint.** `hand_glint` / the dropped-item glint call `draw_extruded(0, 0, 1, 1, 255|256, 255|256, depth)` with `GL_EQUAL` depth.
   - In vanilla its 256 strips coincide with the item's 16 only at every 16th, so the glint on the sides is sporadic.
   - With the fix on, the glint passes draw **the item's fixed geometry** with the glint's UV mapping: the same positions, u and v
     recomputed as the linear (0, 0, 1, 1) map of the vertex's x, y. EQUAL then matches everywhere, and the glint covers the sides evenly.
   - So the glint needs the item's mask key: pass it from the item draw to the glint call (a small `ExtrudeKey` argument).
8. **Native path.** N3 (`item_sink.rs`) caches one mesh per `ExtrudedKey`. Add a bit "fixed" (and the mask id) to the key, so on / off use
   different meshes and toggling needs no invalidation.

**Key.** `item_model_fix`, label "Item Model Fix", Toggle, **default on** (user 2026-10-23), page Video > Fixes, Both, Live. Hint:
"Held and dropped items are built without the thin gaps along their edges."

**Which pixels change (on vs vanilla).** Only pixels inside the screen footprint of extruded item slabs:
- held items in first and third person;
- dropped items with fancy graphics;
- items in item frames (if they use `draw_extruded`; grep the call sites);
- their glint.

Within that footprint:
- (a) the slit pixels now show the side colour instead of what is behind;
- (b) side faces move by up to 6e-4 units (sub-pixel), so some edge pixels of side faces flip;
- (c) glinted items get glint on their sides.

Nothing else on screen changes: GUI item icons are flat quads (not extruded), and blocks held as items use the block renderer.

**Atlas seams and entity models (checked, no change).**
- Terrain sampling is nearest with the 0.01-texel inset, so 1.6.4 has no atlas bleeding to fix. F5 mipmaps already clamp the footprint to
  the tile (`terrain.wgsl` `tile_clamp`, `atlas_mip.rs`).
- Entity model faces (`Polygon`, `reference/.../model/Polygon.java:18-23`) use a zero inset. Their UVs lie exactly on texel edges, but
  interpolated UVs at pixel centres stay inside the face's UV rectangle, so a seam would need a precision error of ~1e-5 texel. That is not
  seen in the screens goldens.
- If the user reports model-edge seams on mobs later, the fix is a 1/128-texel UV inset in `Polygon` behind its own key (GFXFIX-1b). Do not
  ship it speculatively.

**Screens (default ON vs the vanilla goldens).**
- `tools/scripts/screens.py` `render_rust` sets `MC_OPT_ITEM_MODEL_FIX=off` in the Rust client's environment before applying the scene's
  `env.` lines (the old-style alias until SET-2: `MC_ITEM_MODEL_FIX=0`). Keep it in one dict `VANILLA_LOOK_ENV` at the top of `screens.py`,
  for any future default-on look key. So every parity scene still compares vanilla against vanilla.
- The fix's own scenes set `env.MC_OPT_ITEM_MODEL_FIX=on`.
- **New scene kind `lookmask=`:** a Rust-only scene with `golden=<vanilla scene>` that **is** compared, with `mask=` boxes over the item.
  It passes when every pixel outside the masks is identical. This proves "only the item's pixels change" mechanically. Add the key to
  `screens.py` (`rustonly=1` + `lookmask=1`: listed by `all` and compared with the masks). Use it for `xfix_hand_sword`
  (`golden=hand_sword`), `xfix_hand_bow`, `xfix_ents_items` (`golden=ents_items`) and `xfix_hand_glint`.
- `perf_bench.py` (like-for-like vs the original) sets the same env.

**Proof.**
- **Off** (`item_model_fix=off`): `extruded_batches` is not touched on that path. `screens.py all` 0.000 % (with the env above) and
  `GLTRACE OK`. The VK `n3_*` bench scene's draw count is unchanged.
- **Unit tests** (`crates/client/src/item_model_fix.rs`):
  - every exposed boundary segment of the mask is covered by exactly one side quad, and no quad lies on a non-exposed segment. Brute force
    over random 16x16 masks and over every sprite of the vanilla items atlas (from the test resources the item atlas tests already load);
  - `x_k` maps back through the front face's linear map to the true texel edge within 1 ulp;
  - u / v of each run equal vanilla's strip formula;
  - grown vertices keep the ungrown UVs.
- **Crack count (Vulkan and GL):** Rust-only scenes with a held diamond sword and a dropped iron sword rotated through 36 yaws, on a
  uniform sky. Count the pixels inside the slab's projected convex hull that have the background colour and are 4-connected to item
  pixels on two opposite sides. Expect 0 with the fix, > 0 without.
  - The frames are drawn with the `MC_GFX_DIFF`-style loop: add the key `item_model_fix` to the bool switch list in `gfx_options.rs` if it
    is a gfx key; it is an ext key, so add a tiny `MC_ITEM_CRACKS=N` harness in `main.rs` next to `palette_diff`.
- **Bench:** quads per item mesh (vanilla 66) for every vanilla item sprite: report min / mean / max. `n3_items` on Vulkan: draws and GPU
  `#g_l_entities` unchanged within noise (the native mesh is built once).

**Files:** new `crates/client/src/item_model_fix.rs` (mask cache, run builder, `const EPS`); `entity_render.rs` (`draw_extruded` /
`extruded_batches` gain an optional `&FixedItem` argument; the glint path); `equipment_render.rs` (hand + glint);
`item_sink.rs` (`ExtrudedKey` gains the flag); `atlas.rs` (mask from `Sprite.frames`); `tools/scripts/screens.py` (`VANILLA_LOOK_ENV`,
`lookmask`); registry (`PageId::Fixes` + moves).

**Sonnet brief (GFXFIX-1).**
> Implement the Item Model Fix (spec `docs/research/LOWEND_GFXFIX_SPEC.md` GFXFIX-1; read that section and section 0).
> 1. Registry:
>    - add `PageId::Fixes` (title "Fixes", nav "Fixes...", parent Video);
>    - move `slab_shading_fix`, `rod_fix` and `vk_watertight_seams` to it;
>    - add `item_model_fix` (Toggle "Item Model Fix", default on, Both, Live);
>    - SET-1's page tests must pass.
>
>    If SET-2 has not landed, also wire the key through `ext_options.rs` / `ext_rows.rs` / the launcher.
> 2. New `crates/client/src/item_model_fix.rs`:
>    - a solid mask per sprite (alpha >= 26 in any frame of `Sprite.frames`), cached per (atlas id, sprite index) and cleared on restitch;
>    - the run builder: exposed boundary segments only, merged into runs, planes at the front face's true texel edges `x_k`, `y_k`;
>      vanilla's centre u / v per run; every side quad grown by `EPS = 1.0 / 4096.0` in z and along the run, with ungrown UVs.
> 3. In `entity_render::draw_extruded` / `extruded_batches`, with the option on and a mask, emit vanilla's front and back quads unchanged
>    and the runs in the four side batches (same order, normals, begin/end per batch). Off: the code path is the current one, untouched.
> 4. Glint: with the option on, the glint passes reuse the item's fixed geometry with the glint UVs (the linear 0..1 map of x, y).
>    Pass the item's key from the item draw to `hand_glint` and the dropped-item glint.
> 5. N3: add the flag and the mask id to `ExtrudedKey`.
> 6. `screens.py`: add `VANILLA_LOOK_ENV = {"MC_OPT_ITEM_MODEL_FIX": "off", ...alias}`, applied before the scene's `env.` lines; add
>    `lookmask=1` scenes (Rust-only, compared with masks). New scenes `xfix_hand_sword`, `xfix_hand_bow`, `xfix_ents_items`, `xfix_hand_glint`.
> 7. Tests: the unit tests listed in the spec, `screens.py all` OK, `GLTRACE OK` with the option off, the crack-count harness
>    (0 with the fix, > 0 without), quads per item for all vanilla items.
> 8. Write `docs/decisions/pending/gfxfix-1-item-model-fix.md` and screenshots for the user (`docs/reports/vk-choices/item-model-fix.md`).

### GFXFIX-2 (S): Biome Blend radius

**Vanilla, checked in the decompiled reference** (correcting the task brief, which assumed none). **1.6.4 already blends 3 x 3 for grass,
leaves and water**:
- `GrassBlock.getColorTint` (`reference/.../block/GrassBlock.java:67-82`), `LeavesBlock.getColorTint` (`LeavesBlock.java:64-73`; spruce
  and birch are fixed colours) and `LiquidBlock.getColorTint` (`LiquidBlock.java:44-53`, `waterFogColor`) sum the colours of the 3 x 3
  biome columns round the block per channel and divide each sum by 9 (integer division, `& 0xFF`).
- Tall grass and ferns (`TallPlantBlock.java:52`) and vines (`VineBlock.java:175`) take their own column's biome only. The lily pad and
  stems are fixed.
- The port is `BlockRenderer::color_tint` (`crates/client/src/block_renderer.rs:1240`): ids 2 / 18 / 8|9 through the SOD-3 `TintCache`, and
  31 / 106 per column.
- The block-break particles' tint is `particles/display.rs:38` `color_tint` -> `avg_biomes`.

So the slider is **radius r**, with these labels: 0 "Off", 1 "3x3" (vanilla, the default), 2 "5x5", ... 7 "15x15". These are modern
Minecraft's own words.

**Key.** `biome_blend`, label "Biome Blend", Choice `0..7` with the labels above, default `1`, page Video, Both, Live (remesh).

**Algorithm.**
- **r = 1** takes the current code path, untouched (a branch at the top of the tint read). That is vanilla byte for byte.
- **r != 1**, kinds grass / foliage / water:
  - `avg(x, z) = (sum of channel over the (2r+1)^2 columns round (x, z)) / (2r+1)^2`, integer division per channel, the same form as
    vanilla's /9.
  - r = 0 is the column's own colour.
- **Tall grass, ferns and vines with r != 1** use the same radius (r >= 2 averages them with the grass, so they do not stand out against it;
  r = 0 is their vanilla own-column colour anyway). r = 1 keeps vanilla's own-column colour for them.
- **Particles:** `particles/display.rs` `color_tint` uses the same function and radius, so the chips match the block.
- **Cache (SOD-3 generalised).** `TintCache` keeps, per kind, the colour of each biome column in the window (16 + 2r)^2.
  - A biome's colour is a pure function of the biome (1.6.4 colours by temperature / rainfall per biome, not per position), so memoise
    colour by biome id per kind: a 256-entry table filled lazily.
  - Build a summed-area table per channel over the window (i32 is enough: 900 cells x 255).
  - Each of the 256 section columns is then O(1).
  - The tables live in the SOD-12 per-thread scratch (`block_renderer.rs` `mod scratch`), sized for r = 7: 30 x 30 x 3 channels x 3 kinds.
- **Reach.** The mesher's view has the 3 x 3 chunk window (`level_slice.rs`: the slice copies `MARGIN` = 1 cells of biomes; reads beyond it
  go through the chunk path of the window). r <= 7 < 16 stays inside the window. For column reads outside the slice, use
  `view.biome(x, z)` (the slice's `biome_id` returns None there), as the chunk path does today.
- **Neighbour updates.** A section's border columns depend on biomes up to r = 7 blocks into the neighbouring chunk. That chunk's arrival
  already marks the neighbouring sections dirty (vanilla marks the block range +-1, which touches that section), and the whole section is
  remeshed. No new dirtying is needed.
- **Live:** `biome_blend::set(r)` bumps a generation, and `Game::reload_renderers` remeshes (the LOWEND-1 pattern).

**Proof.**
- r = 1: mesh hashes of the forest / jungle / plains / swamp / river bench worlds (`mesh_bench.rs`, fancy and fast) equal main's. Use the
  same hashing as LOWEND-1's evidence. `screens.py all` OK.
- Unit tests:
  - the summed-area average equals a brute-force average for r in 0..=7, at random columns, inside and outside the section and at
    section / chunk corners, on the synthetic "new biome every few blocks" world (`mesh_bench.rs:595`);
  - r = 1 equals vanilla's `color_tint` for every column;
  - particles and blocks give the same colour.
- Scenes `xfix_blend0`, `xfix_blend7` on a biome border. Use the bench river / swamp world seed and position, or build one with
  `tools/screens/build_world.py`. They need a vanilla scene first: add `biome_border` (plains / swamp edge, grass + water + leaves),
  captured from the oracle with `screens.py oracle biome_border`, then the Rust-only variants with `golden=biome_border`.

**Bench.** `mesh_bench` compile ms per section on the swamp / river / synthetic worlds at r = 1 (baseline), 2, 4, 7. Expected: < 2 % at
r = 7, since the window build is ~900 id reads + adds per kind per section that has a tinted block.

**Sonnet brief (GFXFIX-2).**
> Add the Biome Blend radius (spec `docs/research/LOWEND_GFXFIX_SPEC.md` GFXFIX-2).
> 1. New `crates/client/src/biome_blend.rs`: radius static 0..=7 (default 1) + generation, like `leaf_cull.rs`. Registry row `biome_blend`
>    (Choice 0..7 labelled Off, 3x3, 5x5, ... 15x15; Video; Live). Remesh on change in `Game::reload_renderers`.
> 2. In `block_renderer.rs`, radius 1 keeps today's `TintCache` path exactly. Any other radius uses a generalised cache: per kind, a colour
>    per window column ((16+2r)^2, colour memoised per biome id), a per-channel summed-area table, and `sum / (2r+1)^2` per channel
>    (integer division). Ids 31 (meta != 0) and 106 use the same radius when r != 1. Keep the storage in the SOD-12 scratch.
> 3. `particles/display.rs` `color_tint` uses the same radius and function.
> 4. Tests:
>    - mesh hashes at radius 1 equal main's on the bench worlds;
>    - brute-force equality for r 0..=7;
>    - block vs particle colour;
>    - `screens.py all` OK.
>
>    Add a vanilla scene `biome_border` (oracle capture) and Rust-only `xfix_blend0` / `xfix_blend7`.
> 5. Bench `mesh_bench` compile time at r = 1 / 2 / 4 / 7.

### GFXFIX-3 (M): Dynamic Lights, Vulkan shader path

**What.** Light sources that vanilla only shows as bright models make light around them, client-side only. Off by default. Key
`dynamic_lights`, label "Dynamic Lights", Choice `off` "Off" / `fast` "Fast" / `fancy` "Fancy", default off, page Video, `.vk()`, Live.

**Sources (one table, `crates/client/src/dyn_lights.rs`).**

| source | level |
|---|---|
| A player's held item (own: `inventory.selected`; others: equipment slot 0) or a dropped `ItemEntity`, when it is a block item | that block's light emission: torch 14, glowstone / jack o'lantern / beacon 15, redstone torch 7, lava 15 |
| Same holders, lava bucket | 15 |
| Same holders, any other item | 0 |
| Any entity that `is_on_fire` (`entity_render.rs` `set_entity_light` already detects it; blazes when charging, burning mobs and players, flaming arrows) | 15 |
| `Fireball` / `SmallFireball` | 15 |

Use `mc_core::block::light(id)` (`Block.LIGHT[id]`, `crates/mc-core/src/block.rs:113`) for block items (ids < 256), not new numbers; the lava bucket is item 327. Everything else is 0. Each source's position is its interpolated render
position at the eye height for held items and the box centre otherwise.

**Two approaches, and the choice.**

| | (a) light overlay in the mesher + remesh (LambDynamicLights' way) | (b) per-vertex term in the terrain shader |
|---|---|---|
| look | integrates with smooth lighting and AO | smooth linear falloff; AO stays in the vertex colour |
| latency | 1+ frames (remesh) | none |
| CPU | a moving torch of level 14 touches a 29^3 box = up to 27 sections; ~0.17 ms per section compile (SOD bench: 614 ms / 3600) -> ~2-5 ms per update on a desktop, 2-3x on a laptop; at 20 Hz 4-10 % of a core | ~0 (a per-frame list of <= 32 lights and per-section masks) |
| bytes | each update re-uploads those sections, ~1 MB -> ~20 MB/s at 20 Hz on shared iGPU memory | ~3.5 KB per frame (masks), 0.5 KB UBO |
| GPU | none extra | per vertex in lit sections: ~10 ALU per light; 0 for sections without lights |
| renderers | GL and Vulkan | Vulkan (GL terrain is fixed-function display lists) |

**Choice: (b) for Vulkan (this slice). (a) is GFXFIX-4, only if GL players want it.** (b) costs nothing when no light is near and nothing
on the CPU; (a) costs exactly what an iGPU laptop lacks: CPU and bandwidth.

**Falloff.** `dyn(p) = max over sources i of (L_i - |p - p_i|)`, clamped at 0. That is euclidean, with no occlusion: light passes walls,
as in LambDynamicLights. Vanilla's own block light drops 1 per block of air path, so a torch's dynamic light has the same reach as a placed
torch in the open. The block light used is `max(vertex block light, dyn * 16)` in the lightmap's 0..240 units, so a dynamic light never
darkens anything. Sky light is unchanged.

**Terrain shader** (`crates/render-vk/shaders/terrain.wgsl`).
- `Pass` gains `dyn_lights: array<vec4<f32>, 32>` (xyz camera-relative, w level) and `dyn_count` (in a spare lane, e.g. a new `vec4<u32>`).
- New `@binding(7) var<storage, read> dyn_mask: array<u32>`: one word per section-table slot, bit i set when light i's sphere (radius L_i)
  touches the section's box.
- `place()` computes `rel = vec3<f32>(origin - cam_floor) + local - cam_frac` **separately** from the clip-position code. The three
  existing branches stay bit-identical; the dyn term reads only `rel`. Then:

  ```
  let m = dyn_mask[section];
  if m != 0u {
      var d = 0.0;
      for each set bit i of m: d = max(d, dyn_lights[i].w - length(rel - dyn_lights[i].xyz));
      out.light.x = max(out.light.x, d * 16.0);
  }
  ```

  The lightmap sampler is linear, as GL's lightmap is, so fractional levels give a smooth gradient.
- The translucent (water) pass uses the same vertex shader, so it is lit too.
- Sections without lights pay one load and one branch.

**CPU side, per frame** (`dyn_lights::gather`, in `Game::render_world` before the terrain pass):
1. Walk the entities the renderer already iterates.
2. Keep the sources within render distance + 15 blocks of the camera and inside the frustum grown by L_i.
3. Take the nearest N: Fast = 8, Fancy = 32.
4. **Positions:** Fast uses tick positions, updated at 20 Hz. Fancy uses per-frame interpolated positions.
5. Write the UBO entries.
6. For each light, set its bit in the slots of the sections its sphere touches (<= 27 each). Write these words into `dyn_mask`, a
   host-visible per-slot buffer sized to the section table, and zero the words set last frame (keep that list). That is <= 32 x 27 words
   per frame.
7. The section-table slot of a section comes from the terrain's book (`terrain/book.rs`); expose a lookup.

**Entities, block entities, hand, particles (the CPU lightmap coordinate).**
- `set_entity_light` (`entity_render.rs:546`) becomes: `level = max_block(level, dyn_at(entity centre))`, i.e. the block part
  `level & 0xFFFF` raised to `max(block, round(dyn * 16))` and capped at 240.
- The same hook goes into:
  - the block-entity brightness (grep `set_lightmap_coords` in `block_entity_render.rs`);
  - the first-person hand's brightness (`game/hand.rs`, the player's position);
  - VK12's per-tick particle light cache (`particles/mod.rs` light function: the native path takes the cached value).
- `dyn_at` uses the same list and formula as the shader, so models and terrain agree.
- Under GL the option is greyed and none of these hooks runs (so GL stays exact).

**Proof.**
- **Off is the old frame.** `dyn_count = 0` and an all-zero mask make the shader's output equal to before. Proof: VK renders of the
  look-gate scenes byte-equal to main's, `MC_GFX_RENDERER=vulkan screens.py rust` on both commits. GL: `screens.py all` OK
  (GL code untouched).
- **Unit tests:**
  - `dyn_at` falloff (level, 0 beyond L, max over sources);
  - the source table (block emission via `mc-core`, lava bucket, fire flag);
  - the section-mask builder against brute force (sphere vs box);
  - the nearest-N selection;
  - the CPU and shader formulas agree on sample points (the shader formula duplicated in a Rust test as documented maths).
- **Look scenes, Rust-only:**
  - `xfix_dyn_held_torch` (`golden=night`, the player holding a torch, `hand=50`);
  - `xfix_dyn_dropped` (a dropped glowstone in a dark cave, `golden=sg_cave`);
  - `xfix_dyn_burning` (a burning zombie at night).
  - Each with `env.MC_GFX_RENDERER=vulkan` + the option env. CROSSROADS `vk-dynlight-falloff` (CLIENT_PERF_VULKAN F6): euclidean vs
    Manhattan screenshots for the user.
- Validation clean on lavapipe.

**Bench.**
- 20 dropped torches spread round the camera in `forest` and `occl_caves` (scene entities `e<N>=item ... id=50`), Fast and Fancy vs Off.
- GPU `#g_l_terrain` at 720p / 4K, main-thread `l_terrain` and the gather's own lap `l_dynlight`, bytes written per frame.
- Expected: GPU +2-5 % in lit sections only; CPU < 0.05 ms.

**Files:** new `crates/client/src/dyn_lights.rs`; `crates/render-vk/shaders/terrain.wgsl`; `crates/render-vk/src/terrain/{renderer,pass,book}.rs`
(UBO fields, mask buffer, binding 7, slot lookup); `crates/client/src/{entity_render,block_entity_render,game,vk_terrain}.rs`,
`game/hand.rs`, `particles/mod.rs`; registry.

**Sonnet brief (GFXFIX-3).**
> Implement Dynamic Lights for the Vulkan renderer (spec `docs/research/LOWEND_GFXFIX_SPEC.md` GFXFIX-3; read it whole).
> 1. Registry `dynamic_lights` (off|fast|fancy, "Dynamic Lights", Video, `.vk()`, Live).
> 2. New `crates/client/src/dyn_lights.rs`:
>    - the source table (block items: `mc_core::block::light(id)`; lava bucket (item 327) 15, `is_on_fire` 15, fireballs 15; held by any player or dropped);
>    - `gather` per frame (nearest 8 / 32 in range and frustum; tick positions for fast, interpolated for fancy);
>    - `dyn_at(pos)` = max(L - distance) clamped at 0;
>    - the per-section bit masks (sphere vs section box).
> 3. Terrain:
>    - `Pass` gains 32 light vec4s + a count;
>    - add a host-visible per-slot `dyn_mask` storage buffer (binding 7, one u32 per table slot, words set last frame zeroed);
>    - `terrain.wgsl` `place()` computes `rel` separately from the three exact clip-position branches and, when the slot's mask is non-zero,
>      raises `out.light.x` to `max(light.x, dyn * 16)`.
>
>    The clip-position code must not change.
> 4. CPU lightmap hook: raise the block part of the coordinate with `dyn_at` in `set_entity_light`, the block-entity brightness, the
>    first-person hand and VK12's particle light cache, only when the option is on and the renderer is Vulkan.
> 5. Proof:
>    - VK look-gate renders byte-equal to main's with the option off;
>    - `screens.py all` OK on GL;
>    - the unit tests listed;
>    - Rust-only scenes `xfix_dyn_held_torch`, `xfix_dyn_dropped`, `xfix_dyn_burning`;
>    - lavapipe validation clean.
> 6. Bench 20 dropped torches in forest / occl_caves (GPU terrain, `l_dynlight`, bytes). Write the CROSSROADS `vk-dynlight-falloff` page.

### GFXFIX-4 (M, optional): Dynamic Lights on GL (mesher overlay)

Do this only if the user asks for GL.

**Approach.** `dyn_lights` gives a per-block field `dyn_block(x, y, z) = floor(max(L_i - |cell centre - p_i|))`. The mesher's light read
(`BlockRenderer::light_color` / the SOD-2 `LightCache`) takes `max(block, dyn_block)` for the block part. The overlay is read per query,
like `client_light`'s.

Every update tick, for each light that moved by >= 1 block, or appeared or vanished, mark the sections its old and new spheres touch as
dirty. The mesh-ahead workers rebuild them.

**Update rate:** a sub-option, Fast = every tick (20 Hz), Slow = every 4 ticks. The cost is in the table above: CPU 2-5 ms per update,
~1 MB uploaded. Entities use the same CPU hook as GFXFIX-3.

**Off:** no overlay read, no extra dirtying: mesh hashes equal, `GLTRACE OK`.

Size M. Brief to be written when asked: it reuses GFXFIX-3's `dyn_lights.rs`.

---

## Slice list (for QUEUE)

| id | size | value rank | depends on |
|---|---|---|---|
| LOWEND-2 Render Scale (Vulkan, Nearest / Bilinear) | M | 1 | SET-1 landed (registry) |
| LOWEND-5 Rain radius (= SOD-21) | S | 2 | - |
| GFXFIX-1 Item Model Fix (default on) | S-M | 3 | - |
| LOWEND-4 FSR 1 + sharpened bilinear | S-M | 4 | LOWEND-2 |
| LOWEND-6 Entity Distance 25 % + Entity Shadows | S | 5 | - |
| GFXFIX-2 Biome Blend radius | S | 6 | - |
| GFXFIX-3 Dynamic Lights (Vulkan) | M | 7 | - |
| LOWEND-7 Cloud Style + Vignette | S | 8 | - |
| LOWEND-3 Render Scale on GL | S | 9 | LOWEND-2 |
| LOWEND-8 Particle Distance | S | 10 | - |
| LOWEND-9 Presets... | S | 11 | LOWEND-2..8 |
| LOWEND-10 TAAU (crossroads) | M-L | - | LOWEND-4 + user |
| GFXFIX-4 Dynamic Lights on GL | M | - | GFXFIX-3 + user |

Parallel-safe groups (disjoint files):
- {LOWEND-2}, {LOWEND-5, LOWEND-7}, {GFXFIX-1}, {GFXFIX-2}, {LOWEND-6, LOWEND-8};
- GFXFIX-3 touches `terrain.wgsl` / `terrain/*`, so do not run it beside LOWEND-2 (both edit `emu` / `terrain` readers of the target).
