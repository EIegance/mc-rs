# SHINE - implementation plan for the remaining slices (E2, T1, T2, B1, B2)

Design and slice 1: `PLAN.md` (this folder). Slice 1 (emissive glow on Vulkan terrain, XP orbs, redstone particles) landed as 242f7ed84 / 3036f1840
(`shine_emissive` off, `shine_glow` 100). This file says **how** builders implement the rest, mapped onto the real code (2026-11-10). Vulkan only
(memory `vulkan-only-features`): on OpenGL every new path is a no-op and the hints say "needs Vulkan". Every option is **off by default in code**; the
user decides defaults (section 8). No packet, world or COMPAT change in any slice.

**Prerequisite (all slices touching `terrain.wgsl`).** Branch `worktree-agent-a129fa26a131a4a18` (5e140b488 + 7d0d2c689, not on main yet) changes the
emissive mask sampler to NEAREST inside a level (`renderer.rs` `emis_sampler`, `min_filter NEAREST`) and rewrites `read_taps` / adds `tap_level` in
`terrain.wgsl`. Land it first; T1 and B1 branch from a main that has it. Consequences used below: the terrain mask never bleeds across sprites, so the
same tap can drive the lightmap lift (slice 1), the bloom weight (B1) and nothing else needs a margin. The emu masks of E2 are single-level and sampled
NEAREST by construction (emu images have one level, `emu/gpu.rs` samplers `max_lod 0`), so E2 follows the same rule without a mip chain.

| slice | what | size | depends on | main files |
|---|---|---|---|---|
| E2 | emissive mask on everything the emulator draws with an atlas: dropped / held / framed items, block items, mob-rendered blocks (falling, enderman, minecart furnace, moving pistons), XP orb texture | M | mask fix landed | `render-vk/shaders/emu.wgsl`, `emu/{gpu,rec,api,draw,state}.rs`, `client/src/{shine,main}.rs` |
| T1 | coloured block light on terrain: per-section tint field in the mesher, tint in the vertex, lightmap tint in `terrain.wgsl` | M-L | mask fix | `client/src/{shine,render_world,vk_terrain,game}.rs`, `client/src/tess*` (TessBuffer), `render-vk/src/terrain/{vertex,gpu,renderer,pass}.rs`, `terrain.wgsl`, `build.rs` |
| B1 | masked bloom: emissive weight in the world target's alpha, dual-filter chain, composite | M-L | E2 (items bloom), T1 not needed | new `render-vk/src/post/bloom.rs` + `shaders/bloom.wgsl`; `emu/world_target.rs`, `emu/pipeline.rs`, `terrain/renderer.rs`, `particles/mod.rs`, `lod/mod.rs`, `upscale.wgsl` |
| B2 | bloom quality from the GPU micro-bench (`auto`) | S | B1 + GPU-MICROBENCH MB-0..MB-3 | `mc-settings/src/gpu_tiers.rs`, `client/src/gpu_bench*` (MB-5 row) |
| T2 | (optional, decision D4) the tint on entities, particles, the hand | S-M | T1 | `client/src/{entity_render,particles/*}.rs`, `emu.wgsl`, `particle.wgsl` |

Order: mask fix -> **E2** and **T1** in parallel (E2 lives in `emu*`, T1 in `terrain*` + mesher; the only shared file is `shine.rs`, add rows in different
sections) -> **B1** (touches `terrain.wgsl` after T1; rebase on it) -> **B2** when the micro-bench's MB-3 is on main -> T2 if the user wants it.

---

## 1. Slice E2 - emissive on items, entity-drawn blocks and entity textures

### 1.1 What glows (data)

Everything the emulator draws samples one GL texture on unit 0 and the lightmap on unit 1 (`emu.wgsl` `fs_main`: `c * t0 * t1`). E2 gives a GL texture
an optional **companion mask** (R8, same size, one level) and lifts the lightmap sample by it, exactly as slice 1 does for terrain.

| texture (client) | where it is made | mask source |
|---|---|---|
| blocks atlas for items (`Ctx.atlases[0]`) | `client/src/main.rs` `Ctx::bind_atlas_sprite` (line ~665, `Texture::upload(&img)`) | `shine::emissive_mask(&a).levels[0]` (the existing rules: torch / redstone torch items, glowstone, jack o'lantern, lit furnace in a minecart, lava / fire in falling or moving blocks) |
| items atlas (`Ctx.atlases[1]`, `Atlas::stitch_items_game`) | same function, `i == 1` | new `shine::item_rule_of(name)` table below, same `Rule` enum, new `shine::item_mask(&Atlas) -> Vec<u8>` (base level only) |
| entity textures bound by path (`Ctx::bind`, `main.rs:513`) | `Texture::upload` of a resource path | new `shine::entity_rule_of(path) -> Option<(Rule, u8)>`; v1 rows: `textures/entity/experience_orb.png` (Whole, 255; needed so orbs bloom in B1). More only per decision D6 |

Item rules (`item_rule_of`, 1.6.4 sprite names checked in `reference/.../item/Item.java`); the builder pins texel counts from the jar in a test like
`the_real_sprites_of_the_jar_glow_where_the_rules_say`, and adjusts a rule (never the table's intent) if a count is 0 or the whole sprite:

| sprite | rule, strength | why |
|---|---|---|
| `glowstone_dust`, `blaze_rod`, `blaze_powder`, `nether_star` | Whole, 200 | the item is light itself |
| `redstone_dust` | Red, 200 | the dust, not the outline |
| `fireball` (fire charge), `bucket_lava` | Fire, 255 | fire / lava texels, not the iron bucket (blue > 60) |
| `magma_cream` | Fire, 180 | the orange core |
| `ender_eye` | Green, 200 | the pupil ring |
| `experience_bottle` | none (decision D5) | the bottle is glass |

Lit/unlit twins stay as in slice 1 (only lit sprites named). GUI items do not change: the inventory draws with the lightmap off (unit 1 = the 1x1 white
texel), so `mix(lm, 1, m)` is `1` either way - no GUI code needed, but a test pins it.

### 1.2 Render-vk changes

1. **Texture state** (`emu/texture.rs` `Texture`): add `mask: Option<TexImage>` (R8_UNORM image, created like `new_image` but one byte per texel) and
   `mask_generation`. A `glDeleteTextures` / a `glTexImage2D` that changes the size drops the mask (the client re-sends it with every atlas build).
2. **API** (`emu/api.rs`, the pattern of `world_target::taau_dynamic`: a free function that queues an op on the emu thread): `pub fn tex_emissive(name: u32,
   width: u32, height: u32, bytes: Vec<u8>)` -> `Op::TexEmissive` -> `calls.rs` stores it on the texture (upload through the existing staging path of
   `glTexSubImage2D`; the dry / list recorders (`dry.rs`, `list.rs`) record it as a no-op so display lists stay valid).
3. **Descriptor set** (`emu/gpu.rs`): `set_layout_tex` gains **binding 2: SAMPLED_IMAGE** (the mask; sampled with the unit's own sampler at binding 1,
   nearest for both atlases). `texture_set(name)` writes binding 2 with the texture's mask view or a shared **1x1 zero** R8 image (made next to `white`).
   The pool sizes in `alloc_set` already count 512 sampled images per pool: raise to 1024. Unit 1 (lightmap) sets get the zero image (same layout).
4. **Push constants** (`emu/draw.rs`, `PUSH_SIZE = 64`; `Pc` uses 56 bytes): add `shine: f32` at byte 56 (the glow 0..1; **0 = the old shader path**)
   and reserve `bloom: f32` at 60 for B1 (0 until B1). `state.rs` builds the push block: `shine = glow / 100` only when the bound unit-0 texture has a
   mask **and** the lightmap unit is on, else 0 - so a maskless draw costs nothing and the merged-draw comparison (`emu/merge.rs`) still merges equal
   draws. The glow comes from `shine::glow()` through a new `emu::set_glow(percent)` call (client `vk_backend::apply_glow` already exists: add it there).
5. **Shader** (`emu.wgsl`): declare `@group(1) @binding(2) var t0_mask: texture_2d<f32>;` and in `fs_main` / `fs_main_ms` replace the lightmap read by

```wgsl
fn lit_map(uv1: vec4<f32>, p0: vec2<f32>) -> vec4<f32> {
    var lm = textureSampleLevel(t1, s1, project(uv1), 0.0);
    if pc.shine > 0.0 {                      // uniform per draw: the old code path when 0
        let m = textureSampleLevel(t0_mask, s0, p0, 0.0).r * pc.shine;
        lm = vec4<f32>(mix(lm.rgb, vec3<f32>(1.0), m), lm.a);
    }
    return lm;
}
```
   (`p0` = the same projected uv0 the colour is read at; in `fs_main_ms` the per-sample loop reuses one `lm`, as today.) The diffuse shading of
   `FLAG_LIGHTING` (block items, mobs) is kept: a glowing block item still has a darker side, like vanilla's full-bright mobs.
6. **Bindless entity batches** (`parts/emu_bindless.wgsl`, `bindless.rs`): only if decision D6 adds mob textures (the instanced batches draw mob models;
   items and RenderBlocks quads are not instanced). Then: set 4 binding 2 `bl_mask: binding_array<texture_2d<f32>, 256>` indexed by the same image index,
   written by `bindless_texture` with the mask or the zero image. With D6 = "XP orb only", skip this (the orb is drawn through the tessellator).

### 1.3 Client changes

- `shine.rs`: `item_rule_of`, `entity_rule_of`, `item_mask(&Atlas) -> Vec<u8>` (share the texel loop of `emissive_mask` through a helper taking a rule
  function), tests.
- `main.rs` `Ctx::bind_atlas_sprite`: after `Texture::upload(&img)`, `vk_backend::tex_emissive(tex.name(), w, h, mask)` for i = 0 (`emissive_mask(&a)
  .levels[0]`) and i = 1 (`item_mask(&a)`), skipped when the mask is all zero. `Ctx::bind` resource-path branch: the same for `entity_rule_of(path)`.
  Resource-pack reloads rebuild the atlases through the same code, so the masks follow.
- `vk_backend.rs` `apply_glow`: also `render_vk::emu::set_glow(o.strength())`.
- The XP orb keeps slice 1's light-level lift (`glow_block_light`); the mask is for B1's bloom only, so the orb does not get brighter twice
  (mask lift and light lift both target white - harmless, but the test pins the orb's pixels unchanged by E2).

### 1.4 Tests (E2)

| test | where |
|---|---|
| item / entity rules: texel counts from the 1.6.4 jar (skip without jar); unlit twins absent; GUI-only sprites absent | `shine.rs` |
| `item_mask` places a sprite's lit texels at the atlas position, zero elsewhere | `shine.rs` |
| emu headless (lavapipe): a textured quad with a dark lightmap and a mask -> masked texels at `t * 1.0`, others unchanged; `shine = 0` and a texture without mask are **byte-identical** to before; lightmap unit off (GUI) unchanged with glow 100; MSAA entry point same result per sample | `render-vk/tests/emu.rs` (new cases) |
| `glDeleteTextures` / resize drops the mask (no stale glow on a re-stitched atlas) | `emu` unit test in `calls.rs` |
| push block: `shine` set only with mask + lightmap on; two equal draws still merge | `state.rs` / `merge.rs` tests |

### 1.5 Screens and budget (E2)

New scene `tools/screens/scenes/shine_items.txt` (world `shine`, night, the hall): `e*=item` entities on the floor (ids 50 torch, 76 redstone torch, 89
glowstone, 348 glowstone dust, 331 redstone, 369 blaze rod, 327 lava bucket, 378 magma cream, 385 fire charge, 399 nether star, 381 eye of ender, 1 stone
as control), `e*=zombie ... held=50`, `e*=minecart ... variant=2` (furnace; lit if the scene can set fuel, else note it), `hand=50`, plus a
`hotbar=` variant to prove the GUI is unchanged. `shine_shots.py` gains `--scene shine_items` (variants off / on / half as today).
GPU: one R8 tap per fragment of a **masked** draw only; budget **<= +0.02 ms** at 1440p on the PC in `shine_items` (shine_bench.py, which already exists),
0 with the option off (pixel test). Memory: items atlas mask 64-256 KB.

---

## 2. Slice T1 - coloured block light on terrain ("vanilla style")

### 2.1 Look rule

Vanilla's lightmap stays the light: the hue only colours the part of the light that **block** light adds over sky light. With `lm = L(b, s)` (the lightmap
sample the shader already makes), `lm_sky = L(0, s)` (one more tap of the 16 x 16 lightmap, always in cache) and `t^` = the vertex tint normalised to
luminance 1:

```
lm' = min(lm_sky + (lm - lm_sky) * mix(1, t^, S), 1)        S = shine_tint_strength / 100
```

At noon `lm == lm_sky` (the lightmap saturates): no tint, the day looks vanilla. In a cave (`s = 0`) the whole visible light is block light and takes
the hue. At night outdoors the moonlight stays vanilla-blue and only the torch's addition is coloured. Night vision, gamma and the torch flicker all
live in the lightmap, so they keep working. `t = white` (no emitter) leaves `lm` exact. The emissive lift (slice 1) runs **after** the tint, so glowing
texels still go to white.

### 2.2 Light-colour source per block (`shine::light_tint(id, meta) -> Option<[u8; 3]>`)

Emission levels are vanilla's (`Block.setLight`, `reference/.../block/Block.java`; in Rust `mc_core::block::light(id)`, plus
`mc_core::bp_ext::blocks::light(id)` for backport ids). Colours are sRGB, normalised in the shader:

| block (id) | level | tint | note |
|---|---|---|---|
| torch (50) | 14 | (255, 224, 180) mild warm | decision D2 (vanilla's lightmap is already warm) |
| fire (51), lava (10, 11) | 15 | (255, 130, 50) | orange |
| glowstone (89), lit redstone lamp (124) | 15 | (255, 205, 140) | warm yellow |
| jack o'lantern (91) | 15 | (255, 180, 80) | |
| lit furnace (62) | 13 | (255, 150, 70) | |
| redstone torch (76) | 7 | (255, 50, 35) | red |
| powered repeater (94), powered comparator (150), lit redstone ore (74) | 9 | (255, 60, 45) | red |
| nether portal (90) | 11 | (165, 80, 255) | purple |
| end portal (119), beacon (138) | 15 | (170, 235, 255) | cool |
| ender chest (130) | 7 | (110, 230, 190) | teal |
| dragon egg (122) | 1 | (190, 110, 255) | |
| brown mushroom (39), brewing stand (117), end portal frame (120), locked chest (95) | 1 / 1 / 1 / 15 | none (white) | |
| any other emitter (incl. backport blocks) | - | none (white) | a new emitter is a one-line row |

### 2.3 Which emitter lights a cell: the uphill walk (CPU, meshing worker)

Block light in 1.6.4 is `max(neighbour) - max(1, opacity)` flooded from emitters, so from any lit cell the brightest neighbour leads back to the emitter
that wins there (vanilla's light is a max, not a sum: a redstone torch inside a torch's brighter area correctly loses). Per cell `c` with raw block light
`L = view.light(false, c)` (0..15, through the `LevelSlice`, `level_slice.rs`):

```
cell_tint(c):
  L == 0                                  -> NONE
  e = emission(id(c)); e > 0 && e >= L    -> light_tint(id, meta) or WHITE      (the emitter's own cell: torch, glowstone, lava ... all hold L = e)
  n = the neighbour with the largest block light > L, ties in the order D, U, N, S, W, E
  none                                    -> NONE (stale light; no guess)
  else                                    -> cell_tint(n)
```

Memoised per compile in a thread-local flat array over the reachable box: field cells `[-2, 17]^3` plus at most 14 steps -> `[-16, 31]^3` relative to
the section (48^3 = 110 592 entries of `u32 stamp | u16 tint`, ~660 KB per worker, reused by stamp). That box is exactly the view's window (3 x 3 columns,
sections `sy - 1 ..= sy + 1`, `level_slice.rs` header), so every read is answered and two neighbouring sections compute the same tint for a shared cell
(no seams). The walk is iterative with an explicit path stack (no recursion).

**Corner field.** `TintField`: 19^3 corners (`-1..=17` on each axis) of `u16` RGB565, `0` = no tint. Corner tint = the mean of the 8 cells round the
corner weighted by their block light `L` (opaque cells hold 0 and drop out, so a wall does not pass the hue through); all weights 0 -> 0. A section whose
cells in `[-2, 17]^3` all have block light 0 gets **no field** (`None`: most surface sections by day cost one scan).

### 2.4 Mesher and vertex

- `render_world.rs` `compile_view`: after the two layers are meshed and when `shine_tint` is on (a live atomic in `shine.rs`, like `GLOW`), build the
  field with the view and store `Option<Arc<TintField>>` **on each `TessBuffer`** (new field `light_tint`). The tint is looked up from the vertex position
  at conversion time, so nothing has to follow quads through the facing sort (`compact_layer`), the water mirror (`mirror_up_quads_from`) or the
  translucent re-sorts (`vk_terrain.rs` `resort_translucent` calls `compact_batch(1, buf)` again with the same buffer): order-free by construction.
- `render-vk/src/terrain/vertex.rs`: `compact(...)` and `encode_palette(...)` take `tint: Option<&TintField>` (the type lives in render-vk:
  `pub struct TintField { pub corners: Vec<u16> }` with `fn at(&self, x: f32, y: f32, z: f32) -> u16` = nearest corner, clamped). Section-relative
  positions are what the TessBuffer holds (`tess.offset(-ox, -oy, -oz)`).
  - 28-byte vertex: bytes 14..16 (zero today) = tint `u16` RGB565. Stride unchanged.
  - palette vertex: **20 bytes in tint mode** (bytes 16..18 tint, 18..20 zero); 16 bytes as today with the option off. `PALETTE_VERTEX_SIZE` becomes
    `palette_vertex_size(tint: bool)`; the raw form (`PALETTE_RAW`) carries it the same way.
- `terrain/gpu.rs`: `vertex_bindings(palette, tint)`, `vertex_attributes()` gains location 4 `R16_UINT` at 14, `palette_vertex_attributes(tint)` gains
  location 4 at 16 in tint mode.
- Toggling `shine_tint` re-meshes everything (vertex size and values change), the same mechanism `vk_vertex_palette` uses when switched live; the
  strength slider is a pass constant (no re-mesh). GL renderer: the field is not built (no cost).
- **Equal-level emitter swaps.** Vanilla re-meshes where light changes; replacing an emitter by another of the same level (glowstone -> lava, lamp ->
  jack o'lantern) changes no light, so far cells would keep the old hue. In the client world's block-set path that pushes `dirty` (grep `dirty.push`;
  consumed by `game.rs` `collect_dirty`), when `shine_tint` is on and `light(old) == light(new) > 0` and their tints differ, also push the sections within
  `light(new)` blocks (a box). Light-changing swaps (redstone clocks toggling 76 <-> 75) are already covered by vanilla's light dirt: no extra work.

### 2.5 Shader (`terrain.wgsl`)

Off must stay the old code path (slice 1's rule). Use a **build-time variant** rather than a runtime varying: `build.rs` already assembles modules
(`emu` + `parts/emu_bindless.wgsl`); make `terrain_tint.spv` from `terrain.wgsl` with a textual switch (lines tagged `//@tint` kept, `//@notint` dropped),
so the plain module has no extra varying. The tint pipelines (`renderer.rs` pipeline key gains bit `0x20`) use it.

```wgsl
// VertexIn / PaletteIn:          @location(4) tint: u32,                      //@tint
// VertexOut:                     @location(5) @interpolate(perspective, centroid) tint: vec3<f32>,  //@tint
fn unpack565(t: u32) -> vec3<f32> {                       // 0 = no tint -> white
    if t == 0u { return vec3<f32>(1.0); }
    return vec3<f32>(f32(t >> 11u) / 31.0, f32((t >> 5u) & 63u) / 63.0, f32(t & 31u) / 31.0);
}
fn tinted(lm: vec4<f32>, light: vec2<f32>, tint: vec3<f32>) -> vec4<f32> {
    let s = f32(pass_u.dyn_count.w & 0xffu) * 0.01;      // shine_tint_strength; the lane is 0 with the option off
    let sky = textureSampleLevel(light_tex, light_sampler, (vec2<f32>(0.0, light.y) + vec2<f32>(8.0)) * (1.0 / 256.0), 0.0).rgb;
    let y = dot(tint, vec3<f32>(0.299, 0.587, 0.114));
    let k = mix(vec3<f32>(1.0), tint / max(y, 0.05), s);
    return vec4<f32>(min(sky + (lm.rgb - sky) * k, vec3<f32>(1.0)), lm.a);
}
// in fs_main / fs_ms / fs_solid / fs_solid_fade, between the lightmap read and `glowed`:
//     lm = tinted(lm, f.light, f.tint);                    //@tint
```
`dyn_count.w` is free today (x lights, y glow, z mask levels): its low byte = tint strength, its second byte = bloom (B1); written by
`pass.rs` next to `set_glow_lanes`. The tint is interpolated per vertex (corner tints blend across a face like smooth lighting). `f.light.x` includes the
dynamic lights' raise (GFXFIX-3), which therefore shows the static hue of the place - acceptable, noted in the hint text only if the user asks.

### 2.6 Tests (T1)

| test | where |
|---|---|
| walk: torch in a closed room -> torch hue everywhere lit; lava + torch -> each side its own, the boundary cell by tie order; a wall with a one-block gap: the far side's hue comes through the gap, not the wall; stale light (no brighter neighbour) -> none; redstone torch inside a torch area -> torch | `shine.rs` (a `ChunkMapView` over test chunks, as the mesher tests build them) |
| field: corners weighted by L, opaque cells excluded, all-dark section -> `None`; two neighbouring sections give identical tints on their shared face | `shine.rs` |
| RGB565 round trip; `TintField::at` nearest / clamped | `vertex.rs` |
| `compact` and `encode_palette` with a field write the tint at 14 / 16 and the 20-byte stride; without a field byte-identical to today (all existing vertex tests unchanged) | `vertex.rs` |
| the facing sort and a translucent re-sort keep each vertex's tint (lookup by position) | `vk_terrain.rs` |
| pixel (lavapipe): strength 0 or no field -> byte-identical to the non-tint pipeline; `s = 15` with a saturated lightmap -> within 1/255 of untinted; `s = 0`, lava tint -> red > green > blue; glow after tint still reaches white | new `render-vk/tests/terrain_tint.rs` (pattern of `terrain_glow.rs`) |
| equal-level swap marks the sections in reach; a level-changing swap adds nothing | client world test |
| mesher cost: `mesh_bench` in a torch-lit cave and a lava lake, tint on vs off | report in the branch notes |

### 2.7 Screens and budget (T1)

New world `shine_tint` in `tools/screens/build_world.py` (Rust-only, sealed stone rooms side by side, ~9 blocks apart: torches; lava pool; glowstone
ceiling; redstone torches + powered repeaters; a lit nether portal; jack o'lanterns; one room with torch + lava meeting), and an **open** courtyard of
the same blocks under the sky. Scenes: `shine_tint` (night 18000, rooms), `shine_tint_out` (night, courtyard: moonlight stays vanilla),
`shine_tint_day` (6000, courtyard: must look like `off`), plus the existing `shine_dark`. `shine_shots.py` variants `tint` (`SHINE_TINT=on`, strength
60) and `tint100`. Report the per-scene share of changed pixels (day should be ~0).
GPU: +1 lightmap tap, +1 vec3 varying, ~12 ALU per terrain fragment with the option on: budget **<= +0.05 ms at 1440p RD 16 on the PC**, 0 off.
Memory: palette vertex +25 % of the terrain vertex arena with the option on (28-byte vertex: 0). CPU: field + walk **<= 10 %** of a section's compile in
the torch cave (measure; the all-dark early-out makes surface sections ~free).

---

## 3. Slice B1 - masked bloom

### 3.1 Where the emissive weight comes from: the world target's alpha

The world target is the swapchain format (`B8G8R8A8_UNORM` / `R8G8B8A8_UNORM`, `present.rs`), composite alpha `OPAQUE` first: its alpha channel is
written but never read (FXAA/SMAA compute luma from RGB; TAAU uses RGB). B1 stores **`a = 1 - e`** there, `e` = the pixel's bloom weight, so **no extra
attachment** and no MRT pipeline variants (the cost an iGPU would feel most):

- the world scope clears alpha to 1 (`rec.rs` `begin_rendering_ops` already clears `[0, 0, 0, 1]`; `calls.rs` `c_clear_color` forces `a = 1` while a bloom
  world scope is open - the sky's `glClearColor(.., 0)` would otherwise make the whole sky "emissive");
- **bloom-aware opaque draws** (blend off) output `a = 1 - e`:
  - terrain `fs_main`, `fs_ms`, `fs_solid`, `fs_solid_fade` in the opaque / cut-out passes: `e = m * glow * k_fog * day` with `m` the **same** mask tap
    slice 1 already makes (refactor `glowed` into `glow_mask(uv, gx, gy) -> f32` + the lift), `k_fog` the fog factor of `shade` (a glow deep in fog
    blooms as little as it shows), `day` per decision D7. A per-pass bit (`dyn_count.w` bit 16, set by the CPU for passes 0 and solid only) selects it;
    the translucent pass keeps `c.a` (its blend factor);
  - emu `fs_main`, `fs_main_ms`, `fs_inst_b`, `fs_inst_b_ms` with blend off: `a = 1 - (mask * pc.bloom)` (E2's mask; `pc.bloom` = push byte 60..64,
    > 0 only in a bloom world scope and blend off). Every other blend-off emu draw (sky dome, mobs, block entities, the hand) writes `a = 1`, so an
    opaque thing in front of a glow hides its bloom;
- **every blended world pipeline drops alpha from its colour write mask** in bloom mode (pipeline key bit): terrain translucent variants
  (`renderer.rs` ~2464), emu blended draws (`emu/pipeline.rs` `write_mask_flags`, key gains `bloom_world`), particles (`particles/mod.rs:187`), LOD
  fade (`lod/mod.rs:791`), clouds and rain (emu). Glow seen through water, glass, clouds or rain therefore still blooms (as light through glass would).
- Consequence (decision D9): **blended emitters do not bloom** in v1 - the nether portal (translucent pass), redstone dust particles, and anything drawn
  with blending. XP orbs (no blend in `ExperienceOrbRenderer`) and all terrain glow do. The alternative is a second R8 attachment (MRT) in every world
  pipeline: +1 byte/pixel of writes and a variant of every pipeline - not worth it for the portal.

### 3.2 The chain (`render-vk/src/post/bloom.rs`, `shaders/bloom.wgsl`)

Dual filtering (Bjorge, ARM 2015: the bandwidth-cheapest good bloom on mobile / iGPU), images in `B10G11R11_UFLOAT_PACK32` (no banding in faint halos;
`R16G16B16A16_SFLOAT` when the device lacks colour-attachment support for it - check `vkGetPhysicalDeviceFormatProperties` in `caps.rs`). One chain
shared by the frames in flight (barriers as `MsaaTargets` does), made at the world size, ~2.7 MB at 1080p (high tier).

| pass | from -> to | taps | note |
|---|---|---|---|
| `fs_prefilter` | world colour (full) -> L0 (1/2 high, 1/4 low) | 4 `textureGather` per channel pair (16 texels), `sum(rgb * (1 - a)) / 16` | the weight must be applied per texel before filtering: no bilinear shortcut. No luminance threshold: the mask is the threshold |
| `fs_down` x (n - 1) | Lk -> Lk+1 | 5 bilinear (centre x4 + 4 diagonal half-texel) | dual-Kawase down |
| `fs_up` x (n - 1) | Lk+1 -> Lk, blend ONE ONE onto Lk | 8 bilinear | dual-Kawase up; radius grows with n |
| composite | L0 -> world colour | 1 bilinear + strength | see 3.3 |

Tiers: **low** = L0 at 1/4, n = 3 (radius ~30 px at 1080p); **high** = L0 at 1/2, n = 5 (~100 px). Push constants: texel size, strength
(`shine_bloom_strength / 100`).

```wgsl
@fragment fn fs_prefilter(in: Fs) -> @location(0) vec4<f32> {
    // the 4 x 4 (low) or 2 x 2 (high) source texels under this output texel, each weighted by its own emissive share (1 - alpha)
    var acc = vec3<f32>(0.0);
    for (var i = 0u; i < pc.taps; i = i + 1u) {             // 1 (high) or 4 (low) gathers of 2 x 2
        let p = in.uv + pc.offs[i];
        let r = textureGather(0, src, smp, p); let g = textureGather(1, src, smp, p);
        let b = textureGather(2, src, smp, p); let a = textureGather(3, src, smp, p);
        let w = vec4<f32>(1.0) - a;
        acc = acc + vec3<f32>(dot(r, w), dot(g, w), dot(b, w));
    }
    return vec4<f32>(acc / f32(4u * pc.taps), 1.0);
}
```

### 3.3 Where it sits in the frame graph (`emu/world_target.rs`)

- `Inner::world_begin` (line ~508): `let swap = percent < 100 || post || temporal || bloom;` - bloom forces the world target (it must read the world as a
  texture). The client must call `vk_backend::world_begin` whenever bloom is on, even at 100 % with AA off (check the caller's skip condition).
  A new `world_target::set_bloom(Option<BloomParams { quality, strength }>)` (same pattern as `taau_camera`) is called by the client each frame; terrain
  gets the bit and the day factor through `Terrain::set_bloom` (next to `set_glow`).
- `Inner::world_end` (line ~643): after `frame.end_rendering` (an MSAA world is resolved) and the barrier to `SHADER_READ_ONLY_OPTIMAL` (line ~687),
  record prefilter / down / up **before** the TAAU and post branches. Then:
  - **plain upscale path** (no post AA, not temporal, no FSR; the only reason for the world target is bloom or the render scale): **fold** the composite
    into `upscale.wgsl` (its set gains the L0 view; `out = world + strength * bloom`, `a = 1`). No extra full-screen pass.
  - **every other path** (FXAA, SMAA, TAAU, FSR, MSAA into a world target): one additive composite pass into the world colour target (barrier back to
    `COLOR_ATTACHMENT_OPTIMAL`, blend ONE ONE, write mask RGB, then back to `SHADER_READ_ONLY_OPTIMAL`), then the existing branch runs unchanged. TAAU then
    accumulates the bloom with the picture (stable halos).
  - every pass that writes the **frame** image in bloom mode outputs `a = 1` (upscale, FXAA, SMAA blend, RCAS): the swapchain never sees `1 - e` (matters
    only for `INHERIT` / `PRE_MULTIPLIED` composite alpha, but costs nothing).
- GL renderer: nothing (the option's hint says Vulkan).

### 3.4 Cost (estimates to measure; 1080p unless said)

| | weak iGPU (UHD 620 class, ~20 GB/s) low / high | PC (RTX 4060 Ti, 1440p) high |
|---|---|---|
| world target forced (only when nothing else forced it: copy 2 x 8.3 MB) | ~0.7 ms | ~0.03 ms |
| prefilter (reads 8.3 MB) | ~0.45 / 0.5 ms | ~0.03 ms |
| down + up | ~0.1 / 0.25 ms | ~0.03 ms |
| composite folded / separate (RMW 16.6 MB) | ~0.05 / ~0.7 ms | ~0.01 / 0.04 ms |
| **total** (no AA) | **~1.3 / 1.5 ms** | **~0.1 ms** |

The forced copy dominates on an iGPU; it is why the bench (B2) may keep weak GPUs on `low`, and why the composite folds into the upscale. A later,
optional optimisation (B3, only if numbers demand): a sparse composite drawing only 64 x 64 tiles whose L0 is non-zero (a tiny compute pass writes an
indirect draw), and reading the swapchain image directly (SAMPLED usage) instead of forcing the world target.

### 3.5 Tests (B1)

| test | where |
|---|---|
| a target with one pixel `a = 0` (emissive) and one pure white pixel `a = 1`: the chain lights a halo round the first only (the "mask only" threshold) | new `render-vk/tests/bloom.rs` (lavapipe) |
| bloom off: every existing frame test byte-identical (no world scope forced, no pipeline key change) | existing `aa.rs`, `terrain_glow.rs`, `emu.rs` |
| terrain opaque pass writes `a = 1 - m * glow`; translucent pass leaves alpha as the blend made it with the RGB mask; fogged glow scaled by `k_fog` | `terrain_glow.rs` new cases |
| emu: blend-off draw writes `a = 1` without mask, `1 - m * bloom` with; blended draw does not touch alpha; sky clear alpha forced to 1 | `emu.rs` |
| the frame image's alpha is 1 after every path (off, FXAA, SMAA, TAAU, MSAA4, 50 % scale, FSR) with bloom on; no validation error in each combination | `bloom.rs` |
| chain sizes per tier and world size; format fallback when B10G11R11 is not a colour attachment | `bloom.rs` unit |

### 3.6 Screens (B1)

`shine_dark`, `shine_items`, `shine_tint` (night) with `bloom_low` / `bloom_high` / off; `shine_bloom_day` (glowstone, lava and a snow field + white wool in
full sun: proves white non-emissive surfaces do not bloom, and shows D7's day rule); one each with FXAA, TAAU and 50 % render scale to show the composite
in every path. Shots go beside the off picture for the user (memory `graphics-crossroads-screenshots`).

---

## 4. Slice B2 - bloom quality from the GPU micro-bench

Follows `docs/extensions/perf/GPU-MICROBENCH-PLAN.md` (branch `worktree-agent-a7c464132738fc075`), its MB-5 "Shine adds bloom's rule":

- **Bench test** `bloom` (test version v1): the real B1 pipelines on a fixed 1920 x 1080 RGBA8 image (noise, 2 % of pixels with `a = 0`), timed per tier:
  `bloom_low`, `bloom_high` in ms at the reference size, both **including** the forced copy and a separate composite (the worst path).
- **Rule** in `mc-settings/src/gpu_tiers.rs` for the new key `shine_bloom_quality` (Choice `auto` / `low` / `high`, default `auto`, `.needs("shine_bloom")`):
  ladder `[("high", PassMs { pass: BloomHigh, scales_with_pixels: true, budget_ms: 0.6 }), ("low", Always)]`, `no_bench_discrete = "high"`,
  `no_bench_integrated = "low"`, `gl = "low"` (unused: bloom is Vulkan only). Replaces the placeholder row `shine_bloom: on if Blend >= 20 Gpix/s` of the
  bench plan's table: **the on/off switch stays the player's**; the bench only picks the quality (brief: features default off, tier from the bench).
- Until MB-3 lands, B1 resolves `auto` by device type (`Caps` `device_type`): integrated -> low, else high.
- Tests: the rule under fake profiles (UHD 620-like -> low, RTX -> high, none -> by device type); the label `Auto (Low)`.

---

## 5. Slice T2 (optional, decision D4) - tint on entities, particles and the hand

Without it a mob in a lava cave is lit warm-white (vanilla's lightmap) between orange walls. Design: the client computes `cell_tint` at the entity's
block (the T1 walk run on the client world for one cell, memoised per frame in a small map) when it sets the entity's light (`entity_render.rs`
`set_entity_light` path, where slice 1 put `glow_block_light`) and passes it to the emulator as a per-draw value: the uniform block `Ub` gains
`shine_tint: vec4<f32>` (rgb + strength; `UB_SIZE` 720 -> 736), and the instanced batches carry it per instance (`Inst` gains one packed `u32`; the
bindless entry points read it). `emu.wgsl` applies the same `tinted()` formula to its lightmap sample (`lm_sky` = the lightmap at `(8/256, uv1.y)` after
the texture matrix). Particles: `particle.wgsl` per-particle tint from the particle's cell (the particle replay already carries a light value). Budget:
one more lightmap tap per entity fragment, a hash lookup per entity per frame on the CPU.

---

## 6. Settings (registry rows, `crates/mc-settings/src/registry.rs` ~778; `shine.rs` `KEYS`, `resolve`, `entries`)

| key | control | default | slice | notes |
|---|---|---|---|---|
| `shine_emissive` | toggle | off | 1 (exists) | E2 extends what it covers; hint gains "items" |
| `shine_glow` | slider 0..100 % | 100 | 1 (exists) | E2 uses it too |
| `shine_tint` | toggle | off | T1: `Shown::FileOnly` -> `Everywhere` | re-mesh on change; `.vk()` |
| `shine_tint_strength` | slider 0..100 % step 5 | 60 | T1 | `.needs("shine_tint")`, pass constant (live, no re-mesh); env `MC_GFX_SHINE_TINT_STRENGTH` |
| `shine_bloom` | toggle | off | B1: -> `Everywhere` | `.needs("shine_emissive")` (decision D11), `.vk()`, `MediumCost` |
| `shine_bloom_strength` | slider 0..100 % | 50 | B1 | `.needs("shine_bloom")` |
| `shine_bloom_quality` | choice auto / low / high | auto | B1 (auto by device type), B2 (bench) | `.needs("shine_bloom")` |

Each slice keeps the file-order test (`the_entries_follow_the_key_order`) and the registry tests green; hints read like vanilla options (memory
`extensions-vanilla-text`). In-game Graphics > Shine applies live (memory `ingame-settings-live`).

## 7. GPU-ms budgets (gate for "default on" proposals; measured with `tools/scripts/shine_bench.py`, interleaved A/B, PC at 1440p RD 16, and the
clock-locked RTX as the iGPU stand-in per GPU-PLAN D1)

| slice | off | on, PC 1440p | on, iGPU stand-in 1080p |
|---|---|---|---|
| E2 | 0 (byte-identical) | <= +0.02 ms | <= +0.1 ms |
| T1 | 0 | <= +0.05 ms | <= +0.25 ms; CPU compile <= +10 % |
| B1 low / high | 0 | high <= 0.15 ms | low <= 1.0 ms excl. the forced copy |
| T2 | 0 | <= +0.02 ms | <= +0.1 ms |

A slice that misses its budget stays on its branch until it meets it (memory `dont-land-what-isnt-good`).

## 8. Open user decisions (recommendation first)

| id | question | recommendation | alternatives |
|---|---|---|---|
| D1 | Defaults of the new switches | all **off** (standing rule for graphics features); revisit after the A/B shots | E2 rides on `shine_emissive` (already off) |
| D2 | Torch colour | **mild warm** (255, 224, 180): vanilla's lightmap is already warm, so torches stay familiar and lava / redstone / portals stand out | neutral white; strong amber |
| D3 | Tint strength default | **60 %** | 40 % subtle, 100 % full |
| D4 | Tint entities, particles and the hand too (T2) | **yes, after the T1 shots** (mobs between orange walls look pasted in otherwise) | terrain only |
| D5 | Which items glow | the **item table of 1.4** (no XP bottle) | add the XP bottle; only block items |
| D6 | Mob textures with glowing parts | **none beyond vanilla's full-bright mobs**; the XP orb texture gets a mask for bloom only | add the ghast's shooting face, the wither's eyes (needs the bindless mask array, +S) |
| D7 | Bloom in daylight | **weaker by day**: `e *= 1 - 0.75 * luminance(lightmap at the texel)`, so glow blooms in the dark and a lava lake at noon only softly | same bloom day and night |
| D8 | Bloom strength default | **50 %** | 30 %, 80 % |
| D9 | Blended emitters (nether portal, redstone particles) do not bloom | **accept** (the alpha trick costs no attachment) | second R8 attachment in every world pipeline (+bandwidth, +pipeline variants) |
| D10 | Bloom quality | **Auto from the micro-bench** (low on weak iGPUs), player can pick low / high | a single fixed quality |
| D11 | Bloom requires Emissive Glow on | **yes** (bloom without the glow looks wrong) | independent switches |

## 9. Risks

- **Alpha conventions.** Any future world pipeline that writes alpha with blend off and is not bloom-aware would add fake bloom; B1 adds a test that
  renders a bloom-on frame of `shine_bloom_day` and asserts the halo is only round masked pixels. Builders of new world pipelines: write mask RGB in bloom
  mode, or output `a = 1`.
- **Tint seams.** Two sections must compute identical corner tints; the walk's box equals the view's window by the arithmetic of 2.3 - the
  neighbouring-section test pins it. A change of `MARGIN` or of the window in `level_slice.rs` must keep `[-16, 31]` readable.
- **Vertex memory with tint on** (+25 % of the palette arena): watch `lod_cache`-style budgets on 2 GB iGPUs; the 28-byte path needs no growth.
- **Display lists / dry recorder** (`emu/list.rs`, `dry.rs`): the new op and push fields must replay identically, or a list recorded with glow off
  replays wrong after a toggle - the existing list tests extended with a glow toggle.
