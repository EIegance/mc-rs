## D-pending: GFXFIX-3 Dynamic Lights (Vulkan, per-vertex shader term)

**What.** Option `dynamic_lights` = off (default) / fast / fancy, Video page, `.vk()`, Live, env `MC_GFX_DYNAMIC_LIGHTS`. Held items (the own hand
stack; other players' selected slot), dropped items, burning entities and fireballs light the world around them, client-side only.
Source table in `crates/client/src/dyn_lights.rs`: a block item gives `Block.LIGHT[id]` (torch 14, glowstone 15, redstone torch 7, ...),
lava bucket (327) 15, any other item 0, `is_on_fire` 15, `Fireball` 15. The light at a point is `max over sources (L - euclidean distance)`, clamped
at 0, no occlusion; the block light becomes `max(vertex block light, dyn * 16)`, so it never darkens; sky light is untouched.

**How (spec choice b, no remeshing).**
- `terrain.wgsl` `place()`: when `pass_u.dyn_count.x != 0`, `dyn_block_light` reads `dyn_mask[section]` (binding 7, one word per
  section-table slot, bit i = light i's sphere touches the section) and raises `out.light.x`. `rel` is computed apart from the three
  clip-position branches, which are untouched. Sections without a light cost one load and one branch; no lights = count 0 = nothing read.
- `render-vk/src/terrain/dynlight.rs`: `DynLights` (<= 32 lights, camera-relative `pack`, `touched_sections` = the <= 27 cells a sphere reaches,
  open ball), the pass uniform block grows by 528 bytes (`UNIFORM_STRIDE` 1024 -> 2048), a per-frame-slot host-visible mask buffer is rebuilt
  whole at the frame's transfers (zero + <= 32 x 27 bit sets) only while the frame has lights.
- CPU hooks (the same list and formula): entity light closure of `Game::render_entities`, block entities, first-person hand, pickup flight,
  the particles' cell light (kept per tick by VK12's cache). Fast = tick positions, nearest 8; Fancy = interpolated, nearest 32.
- Under GL or `terrain_path=emulated` nothing is gathered and every hook is the identity (GL stays exact). GL mesher overlay stays GFXFIX-4.

**Why not the remesh overlay.** 2-5 ms CPU and ~1 MB of uploads per moving light (up to 27 sections) is what an iGPU laptop lacks.

**Evidence.** See the final report: `MC_GFX_DIFF=dynamic_lights` (option on with one light far outside the world, shader path running, 0 sections
touched) identical to off over N random cameras; `render-vk/tests/terrain_dynlight.rs` (lavapipe, validation clean); cost table
(`tools/scripts/dyn_lights_bench.py`, "user game running"); screenshots `.gib/new-screens/gfxfix3/` (gitignored).

**Left / notes.** Vertex-level lighting: a very large quad close to a light interpolates between its corners (vanilla's terrain is meshed per
block, so only huge LOD quads would show it). The particles' light cache keeps a cell's dynamic term for a tick. Mobs holding items (zombie
with a torch) are not sources (the spec lists players only).
