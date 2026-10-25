# Client performance and graphics track (Vulkan core)

Requirements from the user, 2026-10-18. **Priority (user): this is the FIRST extension we build**, ahead of the mod
system (item 3, M1...) and the other extensions; it ranks right after playtest fixes in `docs/QUEUE.md`. This file is the source of truth for every agent on this track: read it whole
(it is short), then the slice brief you were given. The plan and slices are in section 6 (filled by the architect);
the earlier GL-seam spec is `docs/decisions/pending/item2-renderer-seam.md` (moves to `docs/DECISIONS.md` when landed).

## 1. Spirit (user's words, condensed)

- Everything on this track is **independent of the base game's rendering system** (the vanilla-exact GL renderer).
- **Small differences from vanilla's look are allowed for performance.** The goal is NOT 1:1 with vanilla here; it is to
  keep the **original look and spirit** of the game.
- Fixing vanilla graphical bugs (lighting that is not updated, shading glitches, etc.) is **welcome**.
- What must be avoided: **changing the core look and feel.**
- It is a personal, non-distribution project: the concepts of the projects below may be taken and re-used freely
  (the repo stays private; see memory `repo-private`).

## 2. How this fits the project's hard rules

- The GL renderer stays the vanilla-exact renderer, gated at 0.000 % by the scene screenshots (`screens.py`). Nothing on
  this track may change what the GL renderer draws, unless the user decides it (CLAUDE.md mission: "swappable Vulkan
  renderer (OpenGL stays default)"). Open question Q1 below.
- **The server and the game logic stay bug-for-bug.** Anything that touches game state is out of scope here. In
  particular, a better light engine (Starlight-style) must not change the **server's** light values: they decide mob
  spawning, grass, ice / snow and they are sent in chunk packets. A client-side relight for drawing only is fine. A
  server-side engine would have to be a mod (`docs/decisions/pending/item3-mod-system.md`).
- Every slice keeps the GL scenes at 0.000 % and the oracle tests green (`land.py` verify).

## 3. Requirements

### 3.1 Core
- **Vulkan renderer as the core of this track**, modelled on VulkanMod: https://github.com/xCollateral/VulkanMod.
  Everything in 3.2 and 3.3 is built into our Vulkan implementation, when possible or necessary.
- **Settings**: every variable is customisable, **for now in the launcher only**.
- Later, settings in the in-game menus use a **traditional vanilla style** (the style, not necessarily vanilla's layout),
  and are **not exposed right away**: the user reaches them by going deeper into the menus (e.g. a sub-screen behind
  Video Settings).
- **Build with a future chunk LOD system in mind** (not implemented yet): chunk storage, meshing, culling and draw
  submission must leave room for lower-detail versions of distant chunks.

### 3.2 Additional optimisations (concepts to bring in; verified by VK0, details in `docs/decisions/pending/vk0-research.md`)
| Project | Concept, and what applies here (slice) |
|---|---|
| https://github.com/xCollateral/VulkanMod | A Vulkan backend that **emulates the GL state calls** for most rendering and has a **native terrain renderer**: 128-block areas with one sub-allocated device buffer per layer (frees deferred), compact section-relative vertices, quads bucketed by facing (back-facing buckets skipped), indirect draws, a per-area frustum octree, a fade per section. All of it applies (D1, D2, D4; VK4-VK11, F1) |
| https://github.com/fzzyhmstrs/pc | "Particle Core": particles are frustum-culled before their vertices are built; also a cached light per particle, an async tick for large groups, spawn reduction per type. Here: the culling changes no pixel (1.6.4 draws every particle; VK1); the light cache comes in VK12; spawn reduction is an option (VK-P); the async tick comes later, measured first |
| https://github.com/MoePus/Flerovium | (no README) CPU backface culling of entity cuboids and item quads; GUI items emit only their visible faces; a faster section frustum test; no block-break particles beyond 8 blocks or outside a view cone; a sound tweak and a collision tweak. Applies: the far block-break skip (VK-P) and the section frustum test (VK10). Pointless here: entity / item backface culling (our model parts are compiled lists / static meshes, and the GPU already culls them), the sound and collision tweaks (not graphics) |
| https://github.com/txnimc/Redirected | Not "memory" in general. It redirects Java `Enum.values()` (one array clone per call) to cached arrays, and linear lookups to maps: an allocation / GC fix. Rust needs no equivalent; the idea "no allocation per frame" becomes the optional audit VK-A |
| https://github.com/Harveykang/AsyncParticles | An async particle tick (per-class locks) and **GPU-side billboard expansion** (one record per particle); also a light cache. The GPU part is VK12. The async tick would change the Random order of the port's particles (a look change) for little gain at 20 Hz: later, measured first |
| https://github.com/PaperMC/Starlight | A rewritten light engine: one BFS queue with increase / decrease entries, skips neighbours that are already bright enough, sets sky light from its sources instead of edge checks, never lights unlit chunks. The 1.6.4 dark patches come from population light updates that are skipped when a neighbour chunk is missing (vk0-research 6). Applies as a **client-side relight for drawing only**: an overlay read by the mesher, entity brightness and particles (VK-L) |

### 3.3 Additional graphical features
| Feature | Default | Notes (VK0) |
|---|---|---|
| https://github.com/amiralimollaei/not-enough-vulkan | vanilla | Sodium Extra ported to VulkanMod: fog controls; toggles for sky, stars, sun / moon, clouds, animated textures, particles and render details (name tags, beacon beam, item frames ...); an FPS overlay. Here: the "Details" settings (VK-D) and particle amounts (VK-P) |
| Anti-aliasing: MSAA, SMAA, FXAA, TAA (several, selectable) | **Off** | Off by default (user). MSAA needs alpha-to-coverage for leaves; TAA needs motion vectors and blurs pixel art (F2-F4) |
| Chunk fading (https://github.com/kerudion/chunksfadein) | **"None"** | Fades toward the fog colour or slides up, from a per-section time stamp in the terrain shader; speed configurable (F1) |
| Dynamic lighting (held / dropped light sources) | Off (assumed, Q2) | A light list in the terrain shader, entity brightness on the CPU; fast (F6) |
| Anisotropic filtering | Off (assumed: 1.6.4 had none) | **Does nothing without mipmaps, and 1.6.4 has none.** It comes with an optional mipmapped atlas, a look change (F5) |
| https://github.com/andrewchik0/fishing-rod-fix | On in Vulkan (assumed, Q2) | 1.6.4 starts the line at a fixed view offset in first person (ignores FOV, aspect, bobbing) and at fixed body offsets in third person (ignores sneaking, riding, arm swing). The fix takes the real hand / arm transform (VK-R) |

## 4. Graphical crossroads: the user decides from screenshots

When an agent reaches a choice the user should make (e.g. "is this look difference worth the FPS?", two shading
options, a fix that changes the look, a default value):
1. Do not block: pick the safer option (closest to vanilla's look) as the working default, mark it provisional, and
   keep going with the rest of the slice.
2. Make screenshots the user can decide from: the **same scene and camera** for (a) vanilla GL, (b) each option; plus
   the FPS / frame time of each. Use the scene tooling (`tools/screens/`, `screens.py`) on the PC when it is free; name
   them `docs/reports/vk-choices/<slug>/<option>.png` (keep PNGs out of git if large; `.gitignore` the folder's images
   and list their paths) and write `docs/reports/vk-choices/<slug>.md`: the question in one line, the options, the
   numbers, the agent's recommendation.
3. Say so in the report ("CROSSROADS <slug>"). The coordinator sends the images to the user (SendUserFile), adds a
   QUEUE row "user decision <slug>", and applies the answer later.

## 5. Open questions for the user
- **Q1** (answered 2026-10-18 23:45): Vulkan will be the user's primary renderer, and GL is the 1:1 parity reference. GL stays
  the default of the oracle, screens and tests. The coordinator flips the default of the personal builds once VK7 passes the look gate.
- **Q2**: defaults not stated by the user: dynamic lighting (assumed off), anisotropic filtering (assumed off),
  fishing-rod fix (DECIDED by the user 2026-10-19 from the VK-R screenshots: off in GL, on in Vulkan).
- **What "relight" means (user 2026-10-18: it must not change the vanilla look):** the same vanilla light model, levels and
  shading; only light values vanilla left stale (dark patches it failed to update) become what vanilla itself shows after a
  block update fixes them. No new lighting style.
- **Q3 answered (user 2026-10-18):** the client relight works with BOTH renderers (GL and Vulkan), as a launcher option (`client_relight`, default off: vanilla look; the GL scene gate runs with it off).
- **Server-side light (user 2026-10-18):** if the dark patches come from the SERVER's light (wrong values computed at world
  generation and sent in chunk packets), the real fix is a server-side extension: a Starlight-style light engine as a mod
  (item 3 mod system; off by default; it changes mob spawning / grass / snow, so never in core). VK-L stays client-side so it
  also works on vanilla servers. VK-L's first step: an oracle probe proving where the dark values originate (the original
  server's chunk-packet light vs a full relight of the same chunks), recorded in its note; then a QUEUE row for the server mod.
- **Q3** (VK0): the client relight (Starlight concept) fixes dark patches by changing the light that is drawn. When you switch it on,
  should it also work with the GL renderer, or Vulkan only? (Working default: an option for both renderers, off; GL scenes are gated
  with it off.)
- **Q4** (answered 2026-10-18 23:45): two tiers. Vulkan 1.2 is the baseline fallback, and a modern tier is detected at start and
  can be overridden in the launcher (D5, 6.1b).

## 6. Plan and slices

Architect (VK0), 2026-10-18. Research notes, one per project, are in `docs/decisions/pending/vk0-research.md`. The earlier spec
`docs/decisions/pending/item2-renderer-seam.md` stays the reference for the GL inventory (its section 1), the trace (S0) and the
fixed-function semantics table (2.3). Decisions D1-D6 below replace its sections 3-5 where they disagree.

### 6.1 Architecture (decisions)

- **D1. Vulkan goes in through a generated GL dispatch layer, not a migration of the call sites.** The client keeps calling
  `gl::X(..)` (1938 sites, 94 entry points). S0's generator (`render-gl/build.rs`) already writes one wrapper per GL command for the
  trace. With cargo feature `vulkan` it also writes a `GlApi` trait (one method per command the client uses, raw GL signatures). Each
  wrapper then does `if vk_active() { api().X(..) } else { raw::X(..) }`. `render-vk` implements `GlApi`. The default build and the GL
  path are unchanged by construction, and the trace proves it. This is what VulkanMod does: it emulates `GlStateManager`.
  Vulkan therefore starts right after S0, not after 7 M slices of call-site churn. That churn would also collide with every
  playtest fix in the same 50 files. **The typed seam S1-S6 is parked** as optional cleanup (REVIEW item 9). The trace keeps it cheap
  if it is ever wanted.
  - **What the layer costs:**
    - Each GL call pays one predictable branch and one dynamic call, about 2 ns. At 20-30 k calls a frame that is about
      0.05 ms.
    - The emulator then does the tracking that the GL driver does internally: it stores the state on the CPU, hashes a
      pipeline key at each draw (about 16 bytes, FxHash, then a cache lookup), copies matrices into push constants and
      copies vertices into the ring.
    - All of this exists only in builds with the `vulkan` feature, and only while Vulkan is active.
    - **The GL path is untouched**: with or without the feature, the GL trace is identical (VK4 proves it).
  - **What it blocks while a subsystem is still emulated:**
    - *Instancing:* every GL draw stays one Vulkan draw, in GL order, with state changes in between.
    - *GPU-driven work:* the CPU decides what is drawn.
    - *Batching across textures:* bindless textures do not help, because the binds come one by one.
    - *Deferred effects:* fixed function produces no normals or material output for a G-buffer, so no ray tracing, SSAO or
      dynamic-light shading. There are also no previous transforms, so no motion vectors for TAA or temporal upscalers.
    - *Async overlap:* those passes cannot run on another queue.
    - Hence the retirement plan (6.1a).
- **D2. Where Vulkan emulates fixed function, and where it is native.** Vulkan is the user's **primary** renderer, and GL is the
  parity reference (user, 2026-10-18 23:45). Emulation is a **bootstrap**: it makes Vulkan complete early (VK7). 6.1a then replaces
  it, subsystem by subsystem. In the end state the emulator only covers rare leftovers.
  - *Emulated first (bootstrap):* GUI, text, title, HUD, sky, clouds, weather, entities, block entities, the hand, overlays.
    `render-vk` keeps the GL state on the CPU. A draw turns the state into a pipeline key (few bits; the rest is dynamic state and
    push constants). Immediate mode and `DrawArrays` go into a per-frame ring buffer. Display lists are recorded op lists, replayed
    by `CallList(s)`, and model-part lists become static device buffers.
  - *Native from the start:* **terrain** (VK8-VK11), then **particles** (VK12), then the subsystems of 6.1a.
- **D3. Parity-only parts of the item-2 Vulkan outline are cut.** The cuts: V0 driver probes, the D24 requirement, last-vertex
  provoking vertex, depth-clip control, Bresenham wide lines, logic op as a must, and the 0.5 % tolerance gate. Instead:
  - **Depth:** reverse-Z `D32_SFLOAT` everywhere. The emulator maps GL clip z to reverse-Z and flips the depth compare functions, so
    the emulated passes and native terrain share one depth buffer with far-view precision (LOD).
  - **Flat shading:** CPU-copied attributes.
  - **Lines:** expanded to quads.
  - **Text cursor:** `logicOp` when present, otherwise an invert blend.
- **D4. Native terrain = VulkanMod's design, shaped for LOD** (research section 1):
  - **Regions:** 8 x 8 chunk columns x 16 sections. Each region has one device-local arena per layer, sub-allocated, with frees
    deferred by the frames in flight. Uploads go through a staging ring, one batch per frame.
  - **Compact vertices:** section-relative, 28 bytes (position f32 x 3, uv f32 x 2, colour u8 x 4, light u8 x 2, 2 spare; VKDIFF: position and uv were i16 / u16, which moved texel edges and plants). Workers
    convert them from the mesher's `TessBuffer`.
  - **Section table:** one entry per section on the GPU (origin, `first_drawn` time, `lod` level, facing ranges), not one matrix
    per section.
  - **Draws:** quads bucketed by facing, a shared quad index buffer, `vkCmdDrawIndexedIndirect(Count)`.
  - **Culling:** a CPU region octree first (VK10), then a compute shader (VK11).
  - **LOD:** a coarser mesh is just another section-table entry with `lod > 0` in the same arenas. Nothing here assumes one mesh
    per section.
  - **Order:** vanilla's pass order and translucent section order are kept. The facing-bucket skip only drops quads GL would cull,
    so it is exact.
- **D5. Crates:**
  - **Rendering: `ash` 0.38 + `gpu-allocator` + `ash-window` / `raw-window-handle`** (winit 0.30 stays).
  - **Not wgpu, now for performance rather than parity:** wgpu has no `extended_dynamic_state`, so the emulator's state
    permutations would explode into pipelines. It also tracks resources on every call, the cost of the GUI's many small draws. It
    hides the arena / deferred-free / `DrawIndirectCount` control VulkanMod's design is built on.
  - **Shaders:** WGSL compiled to SPIR-V by `naga` in `build.rs` (pure Rust). VK3 proves it, with checked-in SPIR-V as the fallback.
    Modern-tier stages that naga may not cover (mesh / task shaders, ray queries) are written in GLSL, compiled with `glslangValidator`
    (Vulkan SDK, PC) and checked in as SPIR-V. A test recompiles them when the tool is present.
  - **Two tiers** (user, 2026-10-18; answers Q4):
    - *Baseline tier* (the fallback): Vulkan 1.2 + `VK_KHR_dynamic_rendering` + `VK_EXT_extended_dynamic_state`. That is GTX 900 /
      RX 400 / Intel Gen9 class on current drivers.
    - *Modern tier:* 6.1b.
    - At start, capability detection picks the tier; the launcher setting `vk_tier` overrides it.
    - Missing Vulkan means a message and GL.
- **D6. Settings reach the client through one options file.** The launcher writes `<instance game dir>/rust-graphics.txt`
  (`key=value`) before each Rust launch, from `Settings.graphics`, and passes `--graphics <path>` (env `MC_GRAPHICS`). Any key can be
  overridden by env `MC_GFX_<KEY>` for tests and benches. A missing key takes its default; an unknown key gets one warning. This keeps
  `--uncapped-fps`'s rule ("always set, the launcher's environment never leaks") without 30 variables. The later in-game sub-screen
  (VK-UI) edits the same file, and the launcher reads it back before showing its group. The existing extension options (occlusion
  culling, uncapped, ...) stay where they are.
- **Starlight (doc section 2):** a client-side relight **for drawing only**: an overlay of light values read by the mesher, entity
  brightness and particles. The client `World`'s vanilla light and the server's light are untouched.

### 6.1a Retiring the emulator (native paths, subsystem by subsystem)

- **Hook:** each native path hooks in at a renderer-level sink in the shared client code, as VK8's `TerrainSink` does. The sink is a
  small trait in the subsystem. Its GL impl is today's code (`GLTRACE OK`); its Vulkan impl collects draw records.
- **Order by measured share:** VK6 adds `MC_EMU_PROFILE`. Per frame and per subsystem (the frame log's spans tag the emulator's calls),
  it gives the emulator's CPU ms, GL calls, draws, pipeline binds and uploaded bytes, as frame-log columns and an F3 line. After each N
  slice, re-measure on the bench path and on `occl_open`, a chest room, F3 open and an inventory. The next slice is the largest share
  left.
- **End state:** the emulator counter reads ~0 calls in normal play. The leftovers are the title panorama blur, maps, credits,
  book / sign screens and debug draws.

| id | size | subsystem -> native path | hook | first guess at the share | needs / par |
|---|---|---|---|---|---|
| N1 | M (x2) | **Entities** -> instanced models. Part meshes sit in a device buffer, built at first use as the lists are now. Each instance carries a 3x4 transform, lightmap brightness, overlay colour (hurt, flash) and a texture index. One indirect instanced draw per model kind and texture; armour and glint as passes; shadows and name tags batched | `entity_model.rs` `Part::call_list` / `render_force_transform` (where C1's dry draw already hooks) | largest: entities were 19 % of a flying frame (PERF 8.4); 462 mobs = 6 ms GPU (14.4) | VK7, M1 helps; par: N2, N5 **EP (2026-10-21, `ep-entity-path.md`)**: after N2 / N3 the entity share is the parts themselves (occl_open: 3242 of 3248 entity draws are instanced parts; 19 k calls/frame) and the state switches around shadows / name tags / eye layers (ep_shadows: 63 shadows end 64 of 72 batches). Cheaper switches (no-op state calls keep the epoch, the block before the last is re-bound, kept descriptor sets, merged quads without a vector): emu_profile recording 0.28 -> 0.18 ms, but frame CPU equal within noise (occl_open base / new 1.531 / 1.511 ms, GL 1.226; n1_mobs 1.535 -> 1.418, GL 1.059; ep_shadows 0.879 / 0.942, GL 0.711; 5-7 interleaved rounds, idle PC); look gate 115/116 identical to main (book_gui_tip differs by itself). Exact batching across shadows / eyes / sign text would reorder blended draws (not byte-identical): not done. **EP2 `emu_thread` (option, default off)**: the emulator's work on a worker thread, byte-identical (look gate 300/303, the 3 differ by themselves); main-thread CPU occl_open 2.37 -> 1.72 ms, n1_mobs 2.23 -> 1.73 (flight recorder off: 1.74 -> 1.34, GL 1.22), but the frame still waits for the worker's tail and the bench path loses 4 % fps: next a render thread (the worker submits and presents) |
| N2 | M | **GUI + text** -> one batched quad stream per layer: glyphs, widgets, slots, gradients, with a texture index | `font.rs` glyph emit, `gui.rs` blits, GUI tesselator ends | F3 ~30 k calls, a container 2-3 k | VK7; par: N1, N5. **Done (`gui_path`)**: equal-state draws merged into one triangle list (`emu/merge.rs`), a glyph and a tesselator batch one call each (`gui_sink.rs`, render-gl `set_tess_hook`); 256/257 scenes byte-identical (the other differs by itself). CPU ms/frame emulated -> native (GL): F3 0.194 -> 0.147 (0.101), inventory 0.694 -> 0.671 (0.676); F3 937 -> 33 text draws (`n2-n5-merged-draws.md`) |
| N3 | M | **Items** (held, dropped, GUI, frames) -> cached extruded / block meshes per sprite, instanced as N1, glint pass | `item_render.rs`, `game/hand.rs` | per-vertex tesselator use (PERF 8.4) | N1N1. **Done (`item_path`)**: the extruded slab of a sprite is one entity-path mesh per sprite (`item_sink.rs`), block-item faces are collected between state changes and drawn as one content-keyed mesh, the item code runs in an N1b matrix region, slot sprites and glint are one emulator call (`GuiSink::quad`); 267/268 scenes byte-identical (the other differs by itself); GL call trace identical; CPU ms/frame emulated -> native: 130 dropped items 2.01 -> 1.25 (GL 1.57), item frames 0.655 -> 0.586; GUI slots small (36 block items 0.832 -> 0.815); fps A/B still to do (`n3-items.md`) |
| N4 | M | **Block entities** (chests, signs via N2's font in world space, skulls, beacon beam, pistons, end portal shader, spawner / book via N1) | `block_entity_render.rs` per kind | chest rooms: 20-50 calls each | N1, N2 **Measured (EP, 2026-10-21)**: already native through N1 (parts: chest, sign board, skull, book) and N2 (sign text: 469 of 548 glyphs by the fast path); what is left per kind is one tesselator batch (beacon 2 draws, 0.012 ms) or the switch between a sign's board and its text (sign_rows_a: block entities 0.165 + text 0.146 ms profiled, CPU 0.731 ms vs GL 0.595). No N4 slice of its own pays; the switch cost is the emulator's (see N1 EP) |
| N5 | S-M | **Sky / clouds / weather** -> static sky and star buffers; clouds as a static mesh with the scroll in the shader (vanilla rebuilds them every frame: 0.2 ms, PERF 16.6); rain / snow instanced | `sky_render.rs`, `weather.rs`, `game.rs` clouds | 0.2-0.4 ms | VK7; par: N1, N2. **Done (`sky_path`)**: list draws merged when compiled (sky / void lists 169 -> 1 draw), fancy clouds built once for both passes as one batch (shader scroll not exact: FMA); `l_clouds` 0.185 -> 0.075 ms (GL 0.195); `occl_chests` CPU 0.580 -> 0.421 ms with N2 (GL 0.457); bench path with N2: spin 1311 -> 1521 fps, fly 962 -> 1102 (GL 995 / 782) |
| N6 | S | **Hand and overlays** -> hand via N1, held item via N3, screen overlays (pumpkin, vignette, portal, fire, water) as one overlay pass | `game/hand.rs` | small | N1, N3 |

### 6.1b Modern tier (on top of the baseline; research in `vk0-research.md` section 11)

The user's GPU decides what is measured first: VK3's `vk_info` prints every feature below on the PC. Each row has its own setting
and falls back on baseline hardware.

| id | feature | gain here | cost | baseline fallback |
|---|---|---|---|---|
| M0 | Tier detection, `vk_tier`, Vulkan 1.3 core (dynamic rendering, synchronization2, maintenance4) | simpler paths, fewer barriers | S (after VK5) | KHR / EXT forms on 1.2 |
| M1 | Descriptor indexing (bindless textures) + buffer device address | N1-N4 batch across textures in one draw; vertex pulling from the arenas; required by M4 / M8. Most baseline GPUs have both, so used wherever present | S-M (before N1) | per-texture batches, bound buffers |
| M2 | GPU-driven culling, step 2: **two-phase Hi-Z occlusion** for sections and N1 instances. Phase 1 draws last frame's visible set and builds the depth pyramid; phase 2 tests the rest and draws the newly visible. Nothing pops | hidden caves / rooms cost nothing | M (after VK11) | VK11 frustum-only |
| M3 | Async compute + transfer queues, timeline semaphores (core 1.2) | culling overlaps the raster; chunk uploads from the meshing workers without frame stalls (1 % lows); the relight's big refills on the GPU | M | one queue, serialised |
| M4 | Mesh / task shaders (`VK_EXT_mesh_shader`) for terrain meshlets: per-meshlet culling and LOD choice on the GPU | mainly at far LOD distances; little at view 16 | L (2 M, with LOD) | VK10 / VK11 indirect path over the same arenas |

- **Proposed order:** M0, M1 (feeds N1), M2, M3, M4 (with LOD).
- **Purpose (user 2026-10-18):** the modern tier exists only to use the hardware for more performance, not for features.
  Each M item is built only if a measurement on the user's PC shows an FPS / frame-time gain (or smoother 1 % lows) worth
  its cost; `vk_info` says what the GPU supports, the benches decide what gets built.
- **Not wanted (user 2026-10-18: "none of that is what I'm looking for, at least not for a long time"):** FSR / temporal
  upscalers (DLSS, XeSS), variable rate shading, ray tracing (shadows, AO, reflections). Removed from the plan; do not
  propose them. "Modern hardware" means performance with the SAME look: M0-M4 only. Research kept in vk0-research.md.

### 6.2 Settings (all launcher-only for now; default = vanilla look unless the slice proves no pixel changes)

| key | values (default first) | slice | renderer |
|---|---|---|---|
| `renderer` | `gl`, `vulkan` | VK5 | - |
| `particle_culling` | `on` (pixel-identical), `off` | VK1 | both |
| `client_relight` | `off`, `on` | VK-L | both renderers (Q3, user 2026-10-18) |
| `rod_fix` | `off` in GL, `on` in Vulkan (user decided 2026-10-19) | VK-R | both |
| `slab_shading_fix` | `off`, `on` (default off) | VK-S | both |
| `fog_scale`, `sky`, `stars`, `sun_moon`, `clouds`, `animated_textures`, `name_tags`, `beacon_beam`, `fps_overlay` | vanilla | VK-D | both |
| `particle_amount_<kind>` (0..100 %), `potion_particles`, `far_block_particles` | 100, on, on | VK-P | both |
| `terrain_path` | `native`, `emulated` (debug) | VK9 | Vulkan |
| `gpu_culling` | `on`, `off`; `gpu_occlusion` `on` (M2, two-phase: nothing pops) | VK11, M2 | Vulkan |
| `vk_tier` | `auto`, `baseline`, `modern` | M0 | Vulkan |
| `<subsystem>_path` (`entity_path`, `gui_path`, `sky_path`, `item_path`; later block_entities, hand) | `native`, `emulated` (debug / A-B) | N1-N6 | Vulkan |
| `mesh_shaders` | `auto` | M4 | Vulkan modern |
| `chunk_fade` + `chunk_fade_ms` | `none`, `fade`, `slide`; 400 | F1 | Vulkan |
| `antialiasing` | `off`, `msaa2/4/8`, `fxaa` (F2); `smaa`, `taa` later (F3, F4) | F2-F4 | Vulkan |
| `mipmap_levels` + `anisotropic` | `0` (vanilla), 1-4; `off`, 2 / 4 / 8 / 16 (only with levels) | F5 | Vulkan (native terrain) |
| `dynamic_lights` (+ `held`, `dropped`, `burning`) | `off`, `fast`, `fancy` | F6 | Vulkan |

### 6.3 Slices (S <= 1 day of a porter, M <= 3)

Columns: **GPU** = needs the user's PC (screens, Vulkan on real hardware, benches); everything else runs on GCP. "par:" = can run in
parallel with the slices listed (files disjoint).

| id | size | goal | files | test | GPU | needs / par |
|---|---|---|---|---|---|---|
| **VK1** | M | Options file + launcher group (D6), `MC_GFX_BENCH` / `MC_GFX_DIFF` for any boolean key, **particle frustum culling** (pc; exact) | `client/src/gfx_options.rs` (new), `main.rs` (args, bench), `particles/mod.rs`, `launcher/src/{game,main}.rs` | screens part_* / rain / ents at 0.000 % on and off; `MC_GFX_DIFF` identical; `MC_GFX_BENCH` medians | yes (end) | - ; par: VK2, VK3 |
| **VK2** (=S0) | S-M | GL call trace; its generator is the base of VK4 | `render-gl/build.rs`, `render-gl/src/lib.rs`, `gltrace.py` | determinism, sensitivity, `GLTRACE OK` | no (llvmpipe), fallback PC | - ; par: VK1, VK3 |
| **VK3** | S | `render-vk` skeleton: instance, device pick, capability probe, headless triangle + readback, validation | `crates/render-vk/**` (new) | lavapipe on GCP: pixel test, 0 validation errors; `vk_info` on the PC | short (`vk_info`) | - ; par: all |
| VK-L | M | Client relight for drawing (Starlight algorithm), overlay + mesher / entity / particle light hook, edge seeding, block-change updates | `client/src/client_light.rs` (new), `block_renderer.rs` light read, `net_client/chunks.rs` hook | unit tests (BFS vs brute force); GL scenes 0.000 % with it off; before / after look | yes (look) | VK1 ; par: VK2-VK11 |
| VK-R | S | Fishing-line fix (rod tip from the real hand / arm transform) | `entity_render.rs` (bobber), `game/hand.rs` (export the tip) | `fish_*` scenes 0.000 % off; look on | yes | VK1 ; par: all but VK-D |
| VK-D | M | "Details" toggles (not-enough-vulkan / Sodium Extra concepts) | `sky_render.rs`, `weather.rs`, `game.rs` (fog, clouds), `atlas.rs` (animation), `entity_render.rs` (name tags) | defaults 0.000 %; each toggle one look scene | yes | VK1 ; after VK-R |
| VK-P | S | Particle amount per kind, potion particles, far block-break skip (Flerovium); the particle is still constructed, so the Random streams are vanilla's | `particles/{mod,events}.rs` | defaults 0.000 %; unit tests | short | VK1 |
| VK-S | S-M | Slab / half-block smooth-lighting fix (user 2026-10-18, screenshot `.gib/vk-reports/slab-corner-shadow.png`): slabs in ceiling / wall corners cast a harsh dark band (the AO / smooth light of the neighbouring faces treats the slab as a full opaque cell). Option `slab_shading_fix`, off = vanilla exact; on = sample light / AO as a fixed vanilla would (same light model, no new style) | `block_renderer.rs` (smooth light / AO for slabs and other partial blocks: stairs, snow layers, carpets?) | GL scenes 0.000 % off; before / after look (crossroads `slab-shading`) | yes | after VK-L (same file) |
| **VK4** | M | GL dispatch layer (D1): `GlApi` trait of the used commands, feature `vulkan`, registration; a `ForwardApi` test backend | `render-gl/build.rs`, `render-gl/src/lib.rs`, client `Cargo.toml` | trace through `ForwardApi` = trace of raw GL (`GLTRACE OK`): every used command dispatches; default build `.text` within 0.5 % | no | VK2 |
| **VK5** | M | `renderer=vulkan` in the client: window surface, swapchain, present modes (vsync FIFO, off MAILBOX, uncapped IMMEDIATE, bg fps), resize, frame loop, offscreen target + readback for `--scene --screenshot`, GPU timestamps for `MC_GPU_TIMER`; GL fallback | `main.rs` (device split), `render-vk/src/{device,frame}.rs` | GL trace identical; VK window clears and presents; lavapipe headless scene runs | yes | VK3, VK4 |
| **VK6** | M | Emulator core: state, matrices, immediate mode, `DrawArrays`, textures / samplers / uploads, pipeline cache + dynamic state, uber shader (texture x colour x lightmap, alpha test, fog linear / exp / radial), reverse-Z, mid-frame clears; the `MC_EMU_PROFILE` counter (6.1a) | `render-vk/src/emu/**` | GUI / HUD / title scenes vs vanilla goldens: look gate (6.4); validation-clean on lavapipe | yes | VK5 |
| **VK7** | M | Emulator complete: display lists (record / replay, part lists as static meshes), lighting + colour material, normalize, texture matrices, texgen, polygon offset, colour-mask passes, lines as quads, logic op, `CopyTexSubImage2D`, `Get*` from state. **Vulkan is playable** | `render-vk/src/emu/**` | `screens.py --renderer vulkan all`: look gate; validation-clean | yes | VK6 ; CROSSROADS `vk-fixed-function-look` likely |
| **VK8** | S | Terrain sink in `render_world.rs`: `TerrainSink` trait (upload section / remove / draw pass with visibility); GL impl = today's display lists | `render_world.rs`, upload site in `main.rs` / `game.rs` | `GLTRACE OK` (GL byte-identical) | no | VK2 ; par: VK4-VK7 |
| **VK9** | M | Native terrain v1 (D4): regions, arenas, compact vertices converted on the meshing workers, staging, per-section draws with the section table, vanilla pass / translucent order | `render-vk/src/terrain/**`, worker hook in `mesh_ahead.rs` / `render_world.rs` compile path | look gate on terrain scenes; **perf_bench spin / fly GL vs VK** (first FPS row) | yes | VK7, VK8 |
| **VK10** | M | Indirect multi-draw, facing buckets, region octree frustum, draw stats in F3 | `render-vk/src/terrain/**` | look gate identical to VK9's; perf_bench + `MC_GFX_BENCH=terrain_path` | yes | VK9 |
| **VK11** | M | GPU-driven culling (compute writes commands + count), LOD-ready section table (occlusion: M2 in 6.1b) | `render-vk/src/terrain/**`, shaders | as VK10 | yes | VK10 |
| VK12 | M | Native particles: instanced billboards (AsyncParticles), per-tick light cache (pc) | `render-vk/src/particles.rs`, `particles/mod.rs` (export instances) | look gate part_*; bench with `part_storm` | yes | VK7, VK1 |
| F1 | S | Chunk fade / slide (chunksfadein) from `first_drawn` | terrain shader, section table | look; default `none` = VK10's frames | yes | VK10 |
| F2 | M | MSAA (+ alpha-to-coverage for cut-outs) and FXAA | `render-vk/src/post/**`, targets | look; frame time per mode | yes | VK7 ; CROSSROADS `vk-aa` |
| F3 | S | SMAA | `render-vk/src/post/**` | as F2 | yes | F2 |
| F4 | M | TAA (jitter, camera reprojection, entity motion vectors) | `post/**`, emulator (velocity) | as F2 | yes | F2 ; CROSSROADS `vk-taa` |
| F5 | M | Mipmapped atlas (padding, alpha-preserving) + anisotropic filtering | `atlas.rs` (mip build), `render-vk` samplers | look; CROSSROADS `vk-mipmaps` | yes | VK7 |
| F6 | M | Dynamic lights: light list in the terrain shader (block-light falloff, max with the vertex's block light), entity brightness on the CPU | terrain shader, `entity_render.rs` brightness hook | look; bench with 20 lights; CROSSROADS `vk-dynlight-falloff` | yes | VK10 |
| VK-UI | M | In-game settings for this whole track (user 2026-10-19: built AFTER the Vulkan core; the user must go at least one level deeper than Video Settings before seeing any of it: Options > Video Settings > a button, e.g. "Rust graphics...", opening sub-screens per group: renderer, performance, details, lighting, frame rate), vanilla style (not necessarily vanilla layout), edits `rust-graphics.txt` (the launcher reads it back) | `options_screens.rs` + new screens | GUI scenes with it closed 0.000 % (Video Settings itself unchanged except the one entry button: crossroads screenshot of where it sits); look | yes | after VK7 and the frame limiter |
| VK-F | S-M | Frame rate slider + smooth frame limiter (user 2026-10-19: vanilla capping feels bad, uneven frame times; wants an OptiFine / modern-MC style FPS slider and an NVIDIA / RTSS style limiter with flat frame times). Keys: `fps_limit` (10..260 step 10, `unlimited`), `frame_limiter` = `vanilla` | `smooth` (default `smooth`: no pixel change, so allowed by 6.2), `limiter_point` = `before_present` (DEFAULT, user 2026-10-19: flattest frame times) | `before_input` (fresher input, RTSS async style) | `after_present`. Smooth = absolute-deadline pacing (next = last deadline + period, resync when a frame is late), Windows high-resolution waitable timer for the bulk + a short spin for the last ~0.5 ms (timeBeginPeriod(1) fallback), the vanilla Performance setting maps to an initial `fps_limit`; vsync interplay (cap below refresh). Vulkan later: present-wait / FIFO-relaxed (VK5 present modes) | `main.rs` frame loop / `uncapped.rs` / new `frame_limiter.rs`, launcher | frame-time logs (`frame_log.rs`): stddev, p99, 1 % lows, vanilla vs smooth at 60 / 120 / 144 caps on the PC; frame-time charts for the user (section 4 style); GL scenes unaffected | yes | VK1 ; par: all |
| VK-FOG | M | Fog control (user 2026-10-19): OptiFine-1.6.4-style fog start presets (`fog_start` = off / 0.8 / 0.6 / 0.4 / 0.2; the user's favourite is 0.2, the thickest) and a custom FOG CURVE: points (x = distance from the player to the end of the render distance, 0..1; y = fog amount 0 = none .. 1 = full), evaluated in the Vulkan shaders (terrain, emulator uber shader, particles, entities) from a small 1D lookup texture; `fog_mode` = vanilla / preset / curve, default vanilla. GL keeps vanilla fog (fixed function). Launcher fields now; the graphical Minecraft-style curve editor (drag / add / remove points, live preview) is a VK-UI page | render-vk shaders + fog LUT, `gfx_options.rs`, launcher | GL 0.000 %; look: crossroads screenshots of the presets and a sample curve | yes | VK11 |
| VK-RD | M | Render distance (user 2026-10-19): with Vulkan, a modern-Minecraft slider (any integer 2..32, not the 4 vanilla presets). Single player: the integrated server follows it. On a remote server the client never shows more than the server sends (it does not override the server's view distance). GL keeps the vanilla presets | `gfx_options.rs`, launcher, client chunk window / render_world sizes, integrated server view distance | GL 0.000 %; Vulkan FPS at 16 / 24 / 32 | yes | VK11 |
| VK-A | S | Optional: allocation audit (Redirected's idea): counting allocator `MC_ALLOC_COUNT`, remove per-frame allocations found | per finding | screens 0.000 %; counts before / after | short | par: all |

Order and waves:
- **Wave 1, now, in parallel:** VK1, VK2, VK3.
- **Wave 2:** VK4 and VK8 (after VK2); VK-L, VK-R and VK-P (after VK1).
- **Wave 3:** VK5, VK6, VK7, in sequence.
- **Wave 4:** VK9, VK10, VK11, in sequence.
- **Features (F1-F6, VK12) after VK10:** F2-F5 touch `post/` and `atlas.rs`, so they are parallel with F1 / F6 / VK12.
- **Retirement (6.1a) after VK7, in parallel with wave 4:** M1 first, then N1 + N2 + N5 in parallel, then N3, N4, N6.
- **Modern tier (6.1b):** M0 after VK5, M2 after VK11, the rest by the PC's `vk_info` and measurements.

First measurable gains on the user's PC:
- **VK1:** particle-heavy scenes, GL, default on.
- **VK9:** the first GL-vs-Vulkan terrain row. VK10 and VK11 bring the main gains.

Honest expectation: since Q19 the GL path is ahead of the original (800 / 638 fps spin / fly, PERF 16.4). The Vulkan terrain path
pays off in CPU per frame (one indirect draw per region instead of one `CallList` per section), in 1 % lows, and in view distance.
That is the room LOD needs.

### 6.4 How it is tested

- **GL never changes:**
  - Every slice: `screens.py all` at 0.000 % with default options. VK1 runs it once with particle culling off too.
  - The trace (`gltrace.py diff`) for every slice that touches `render-gl` or the dispatch.
  - `land.py` verify as usual.
- **Exact features** (particle culling, facing buckets): `MC_GFX_DIFF=<key>:N:seed` draws N random cameras with the key off and on
  and compares the framebuffers byte for byte (C1's `MC_OCC_DIFF`, generalised by VK1).
- **Vulkan look gate:** `screens.py --renderer vulkan`, against the vanilla goldens. It reports the share of differing pixels and the
  largest 4-connected cluster per scene. It fails on a cluster over a per-class bound (missing faces, z-fighting bands, wrong
  textures); the bounds are set in VK7 from the measured numbers. Small shading differences pass and are listed. On GCP the same run
  on lavapipe with `VK_LAYER_KHRONOS_validation` must report **0 validation errors**: a hard gate on every Vulkan slice.
- **Perf:**
  - `MC_GFX_BENCH=<key>:200:7`: alternating rounds, medians (C1's `MC_OCC_BENCH`, generalised).
  - `perf_bench.py run rust <exe> --tag ...` with `MC_GFX_RENDERER=gl|vulkan`, interleaved rounds, `perf_ab.py` medians: spin / fly
    average fps, 1 % low, main-thread CPU ms.
  - GPU time: `MC_GPU_TIMER` (GL queries; Vulkan timestamps from VK5).
  - Numbers go into a new PERF.md section per wave.
- **Crossroads** (section 4) expected at:
  - `vk-fixed-function-look`: per-fragment fog and lighting shade differently from the driver's.
  - `vk-relight`: caves lighter or darker than the server's light.
  - `vk-aa`, `vk-taa`: blur of the pixel-art textures.
  - `vk-mipmaps`: distant textures soften.
  - `vk-dynlight-falloff`: stepped like block light, or smooth.
  - `rod-fix`: the look of the fixed line.

### 6.5 Briefs for wave 1

#### Brief VK1: graphics options file and particle frustum culling

First read `.claude/agents/porter.md` and follow it: it is your role definition.
[worktree] First `python -I tools/scripts/worktree.py link`, then `git merge --ff-only main`; never edit `U:\Minecraft Rewrite\`
itself; commit in your worktree. Read `docs/CLIENT_PERF_VULKAN.md` sections 1, 2, 6.1 (D6) and 6.4.

**What exists.**
- **Launcher:** `crates/launcher/src/game.rs` has `Settings` (serde, `#[serde(default)]`) and the Rust command builder (about
  lines 170-225: each extension sets a flag and / or an env var, always). The occlusion-culling checkbox
  (`crates/launcher/src/main.rs` about line 305) is the UI pattern.
- **Client:** `crates/client/src/main.rs` parses its args near line 2855 (`uncapped::parse`: flag + env). `MC_OCC_BENCH` /
  `MC_OCC_DIFF` are at 1936-1950 and 2355-2500.
- **Particles:** `crates/client/src/particles/mod.rs` `render` draws layers 0-2 as one tesselator batch each
  (`kinds::light_level`, `kinds::render` per particle); `render_lit` draws layer 3. Vanilla `ParticleManager.render`
  (`reference/src/client/net/minecraft/client/ParticleManager.java` 59-104) draws every particle: no frustum test.
- **Frustum:** `crates/client/src/frustum.rs` `Frustum::current()` (CPU matrices within 1e-7 of GL's).

**Behaviour.**
1. `crates/client/src/gfx_options.rs`: `GfxOptions`, read once at start (`OnceLock`) from `--graphics <path>` / `MC_GRAPHICS`.
   - Per-key env override `MC_GFX_<KEY>`.
   - Unknown keys: one warning each. Missing file: defaults.
   - Keys: `renderer=gl` (anything else warns and falls back to `gl`), `particle_culling=on`.
2. Launcher: `Settings.graphics: GraphicsSettings` (nested, serde default). On each Rust launch, write it to `<game dir>/rust-graphics.txt`
   and pass `--graphics`. Add a "Graphics (Rust client)" group with the particle-culling checkbox (hover text: pixel-identical,
   saves frame time with many particles).
3. Culling: in layers 0-2, skip a particle whose billboard lies wholly outside the frustum (no light lookup, no vertices).
   - Bounds: the interpolated position `kinds::render` uses, a radius covering the quad's corners for that kind, and a 1/16-block
     margin.
   - Never cull a kind whose render has side effects or draws anything but billboard quads (list them in the note).
   - Layer 3 stays untouched.
4. `MC_GFX_BENCH=<key>:N[:rounds]` and `MC_GFX_DIFF=<key>:N[:seed[:radius[:vradius]]]`: MC_OCC_BENCH / DIFF generalised to any
   boolean key. Keep the old names working for occlusion culling.

**Pitfalls.**
- `kinds::render` takes `&mut`: keep any mutation for culled particles.
- The per-layer GL calls and `begin` / `end` stay even when everything is culled.
- Tesselator state after the layer.

**Test.**
- `screens.py` on every `part_*`, `rain*` and `ents_*` scene with `MC_GFX_PARTICLE_CULLING=1` and `=0`: 0.000 %. `screens.py all`
  once.
- `MC_GFX_DIFF=particle_culling:300` on part_explode, part_break, rain, and a dense Rust-only scene `part_storm` (no golden
  needed): all identical.
- `MC_GFX_BENCH` medians on `part_storm` and part_explode.
- Unit tests: parse (file, env, unknown), launcher default and round trip, bound encloses the corners.

**Where.** Build, tests, clippy and mutants on GCP. Screens, diff and bench on the PC (GPU).

**Files you own.**
- Client: `gfx_options.rs`, the `main.rs` arg and bench lines, `particles/{mod,kinds}.rs`.
- Launcher: `game.rs`, `main.rs`.
- `tools/screens/scenes/part_storm.txt`.
- Note: `docs/decisions/pending/vk1-gfx-options.md`.

**Done.** porter.md's list: clippy `CLIPPY OK`; one commit `feat(client): graphics options file, particle frustum culling (VK1)`;
mutants on the bound and the parser; the bench numbers; report <= 200 words.

#### Brief VK2: the GL call trace (= seam slice S0)

Reuse **Brief S0** in `docs/decisions/pending/item2-renderer-seam.md` (section 5) unchanged, with these deltas:
1. The generator is built for a second wrapper mode (VK4's `vulkan` dispatch): the registry walk, the list of commands the client
   uses (emit `OUT_DIR/gl_used.txt`) and the per-command signature emission are one reusable function.
2. Where: the PC is free again (playtest ended 2026-10-18 04:50 UTC), but heavy runs stay on GCP. Try the VM first (Linux build,
   Xvfb + llvmpipe). The PC is the fallback for the trace runs (about 1 s per scene).
3. Commit: `feat(render): GL call trace (VK2 / S0)`; note: `docs/decisions/pending/s0-gl-trace.md`.

#### Brief VK3: `render-vk` skeleton (headless)

First read `.claude/agents/porter.md` and follow it: it is your role definition. [worktree as in VK1.] Read
`docs/CLIENT_PERF_VULKAN.md` 6.1 (D3-D5).

**What exists.** No Vulkan code. The workspace `Cargo.toml` lists `crates/*`. winit 0.30.13 lives in the client (not needed here).

**Behaviour.**
1. New crate `crates/render-vk` with `ash` 0.38 (`loaded` feature: `Entry::load`, so a machine without `vulkan-1.dll` gets an
   `Err`, never a panic) and `gpu-allocator`.
2. `Instance::new(validation: bool)`:
   - The debug-utils messenger counts errors and warnings.
   - The device pick prefers discrete, overridable by `MC_VK_DEVICE=<index>`.
3. `Caps`, the probe:
   - API version, driver.
   - Features: `multiDrawIndirect`, `drawIndirectCount`, `dynamicRendering`, `extendedDynamicState` 1 / 2 / 3, `samplerAnisotropy`,
     `wideLines`, `logicOp`, `depthClipControl`, `timestampComputeAndGraphics`.
   - `D32_SFLOAT` and `B8G8R8A8_UNORM` support.
   - Memory heaps, including a device-local host-visible (ReBAR) heap.
   - Modern tier (6.1b): API 1.3, `descriptorIndexing` (+ runtime arrays, update-after-bind), `bufferDeviceAddress`,
     `timelineSemaphore`, `synchronization2`, `VK_EXT_mesh_shader` (task / mesh, limits), `VK_KHR_acceleration_structure` +
     `VK_KHR_ray_query`, `VK_KHR_fragment_shading_rate`, the queue families (a dedicated compute / transfer queue), subgroup size.
   - `minimum_met()` per D5, and `tier()`: `Baseline` | `Modern`.
4. `Headless`:
   - An `R8G8B8A8_UNORM` colour target + `D32_SFLOAT` (reverse-Z: clear 0, compare GREATER), dynamic rendering.
   - One pipeline from WGSL compiled to SPIR-V by `naga` in `build.rs`, with a push constant.
   - Draws two overlapping triangles at different depths, reads back the image.
5. Example `vk_info` prints `Caps` as JSON.

**Test.**
- Unit / integration test on GCP with Mesa lavapipe (`mesa-vulkan-drivers`, `vulkan-validationlayers`): the readback has the
  expected colours at chosen pixels (the nearer triangle wins), and validation reports **0 errors, 0 warnings**.
- `vk_info` once on the PC (RTX 4060 Ti, a few seconds of GPU): record the JSON in the note.
- If the VM cannot install the packages, say so and run the test on the PC.

**May panic.** Nothing; all errors are `Result`.

**Files you own.** `crates/render-vk/**`, the workspace `Cargo.toml` member line if needed; note `docs/decisions/pending/vk3-render-vk.md`
(shader toolchain verdict, lavapipe setup, PC caps).

**Done.** Test pass line (GCP), `CLIPPY OK`, one commit `feat(render-vk): headless Vulkan skeleton and capability probe (VK3)`,
mutants: not applicable (say so), report <= 200 words.
