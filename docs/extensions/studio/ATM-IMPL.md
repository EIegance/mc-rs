# Biome atmosphere - implementation plan for builders, ATM-2..ATM-6 (+ ATM-8a spike) (2026-11-10)

How builder agents implement the biome atmosphere slices. Inputs: `BIOME-ATMOSPHERE-PLAN.md` (the design, user decisions in section 7),
`VOLUMETRICS-RESEARCH.md` (sections 4-9, the user's decisions in 9; on branch `worktree-agent-a86caa0d8202f87cd` when this was written) and
ATM-1's code (`crates/mc-content/src/atmos/`, branch `worktree-agent-a6572af91146a8cb2`, commit `15ee82589`, not landed when this was written:
**re-check the names below against the landed ATM-1 before briefing**). Vulkan only for every new GPU feature; the OpenGL path draws vanilla
plus at most the CPU-only Simple fog (decision 3). World Studio is the authoring tool.

**Hard rules for every slice** (put them in each brief):
1. No pack, or `biome_atmosphere` off (**the default**, user 2026-11-10: graphics features start off) = the picture, the particle draws and
   every vanilla Random sequence are bit-identical to before. A slice that cannot show this with the existing screens / particle tests is not
   done. Tests and shots of the feature itself set `MC_GFX_BIOME_ATMOSPHERE=1`.
2. The Deep's `depthsuspend` void dust (every Deep air cell, `particles/display.rs:92`) and DEEP-FOG-EDGE's eased void clamp
   (`depth_fog.rs`, `Game::setup_fog` ~3857) stay exactly as they are. The only exception: a profile with `replaces_void_dust: true`
   whose particles are actually drawn (ATM-2 section 2.5). The atmosphere never raises the far distance above the void clamp.
3. Nothing of vanilla's randomness is drawn from: the atmosphere has its own `SplitMix64` (ATM-1 `rng.rs`) and its tick runs after the vanilla
   particle tick.
4. Every visual is behind a setting row in `crates/mc-settings/src/registry.rs` (live apply, vanilla-style label, description, cost); regenerate
   `docs/ref/SETTINGS.md` with `python -I tools/scripts/gen_settings_doc.py`.
5. Decisions not obvious from this file go to `docs/decisions/pending/atm-<n>.md`.

## 1. What ATM-1 provides (real types; `mc_content::atmos`)

| item | what the later slices use |
|---|---|
| `pack::Section::{Particles, Atmosphere, ParticleTextures}`, `classify` limits, `ContentPack` warnings | the entries ride in `.mcsp` over `MCRS|Content` unchanged; `Section::client_facing()` is true for all three (ATM-6 changes this) |
| `AtmosSet::from_packs(packs)` / `from_content(&WorldContent)`; `resolve_biomes(lookup: FnMut(&str) -> Option<u32>)`; `profile_for_biome(id)`; `replaces_void_dust(id)`; `is_empty()`; `problems` | the client and Studio registries; names are compared via `def::normalize_biome_name` (lower case, spaces as `_`: vanilla `Swampland` = `swampland`) |
| `EmitterEntry { key, def: EmitterDef, texture: Option<Vec<u8>> }`, `def.sprite_ref() -> SpriteRef::{Vanilla(n), Pack(stem)}`, `def.frames`, `def.max_half_size()` | the content atlas (ATM-2) |
| `Profile { key, def: ProfileDef, emitters, biome_ids }`, `ProfileDef { biomes, emitters, fog: Option<FogDef>, replaces_void_dust }` | profiles |
| `blend::target_weights(set, world, cam) -> Targets`, `BlendState::{snap, step, weights}` (5 x 5 grid of 4-block cells, 2 profiles, 1/20 per tick) | per tick on the client and in the Studio |
| `sim::AtmosWorld` trait (`cell`, `biome`, `light`, `height`, `cold`), `sim::Cell`, `sim::Env { time, weather, dimension, wind, cold, biome_fog }` | adapters: client (ATM-2), Studio (ATM-5) |
| `sim::AtmosSim::{new(seed, Quality), tick(set, weights, env, world, cam), instances(set, partial) -> Vec<Instance>, set_quality, set_rate_scale, clear, stats}` | the particle simulation; `Instance { pos: [f64;3] (world), half_size (<= 0.5), color RGBA (fades applied), frame, rot, emitter, tint, additive, emissive }` |
| `sim::Quality::{Off, Low, Medium, High}.budget()` (0/512/1024/2048 alive, 0/16/32/64 spawns per tick, 8 emitters); `CpuGuard::observe(ms) -> scale` (0.25 ms limit, caller times) | `atmos_particles` |
| `fog::FogBlender::update(set, weights, env, dt) -> Option<FogParams>`; `FogParams { color, density, base_y, falloff, start, noise_amount, noise_scale, noise_speed, noise_wind, sky_tint, max_opacity }` | both fog tiers |
| `presets::all()` / `get(id)`, `Preset::{pack_entries(biomes), validate}` (six presets, all `vanilla:0`) | Studio (ATM-5) |
| `atmos::pack_entries(name, profile, emitters, textures)`, `check_strip`, `read_entries` | Studio export / import |

ATM-1 decisions that bind later slices (`docs/decisions/pending/atm-1.md`): unknown JSON fields are errors (`deny_unknown_fields`), newer
`format` refused by number; one profile per biome id, the later wins; time of day bands day 0..12000, dusk ..13800, night ..22200, dawn ..24000.

## 2. Data flow (end state after ATM-6)

```
.mcsp (particles/, atmosphere/, textures/particle/)
  server: world content/ -> ServerOffer -> MCRS|Content (unchanged)   |  Studio: AtmosPage -> pack_entries -> Export / Apply / Publish (ATM-5/6)
  client: net_client::content_message -> content_packs -> atmos_client::set_packs(&packs)        (next to content_entities::set_packs)
     AtmosSet::from_packs -> resolve_biomes(client biome names)  -> AtmosClient { set, blend, sim, fog_blender, atlas, guard }
  per client tick (after particles::client_tick):  blend.step(target_weights(ClientAtmosWorld)) ; sim.tick(...) ; fog = fog_blender.update(...)
  per frame:
     particles  sim.instances(partial) -> tint / light / uv -> ParticleSink::draw_content -> render-vk ParticlePass (TextureSlot::Content / Sheet, additive pipeline)
     fog Simple (CPU, GL + Vulkan)  FogParams -> fog::simple_tier -> setup_clear_color (colour mix) / setup_fog (far) / SkyEnv (sky tint)
     fog Full   (Vulkan, ATM-4)     FogParams + camera -> AtmosUniform (160 B) -> terrain / particle / LOD uniform tails + emu Call::AtmosFrame
                                    -> shaders/parts/atmos.wgsl `atmos_apply` before the vanilla / curve fog
```

New files (owner slice): `crates/client/src/atmos_client.rs` (ATM-2; the client registry, adapter, tick, draw list, F3), `crates/client/src/atmos_fog.rs`
(ATM-3; Simple tier glue; ATM-4 adds the uniform builder), `crates/render-vk/src/atmos.rs` (ATM-4; noise / blue-noise images, uniform layout),
`crates/render-vk/shaders/parts/atmos.wgsl` (ATM-4), `crates/world-studio/src/atmos_ui.rs` + `atmos_preview.rs` (ATM-5),
`crates/mc-server/tests/atmos_scene.rs` + `tools/scripts/atmos_shots.py` + `tools/scripts/atmos_bench.py` (ATM-2, extended by later slices).

## 3. Settings (all client, Live, page Graphics unless said)

**User decision 2026-11-10 (supersedes ATM decision 1): every graphics feature is OFF by default** (lossless perf features stay on). Biome
atmosphere, fog volumes and light shafts start off; once the player turns one on, its quality tier defaults to **Auto**, resolved by the shared
GPU micro-bench (`docs/extensions/perf/GPU-MICROBENCH-PLAN.md`, slices MB-0..MB-4, branch `worktree-agent-a7c464132738fc075` when this was
written: `mc_settings::gpu_tiers::TIER_RULES`, `client/src/gpu_bench.rs` `gpu_bench::word(key)`, `<game dir>/gpu-profile.txt`). Until MB-0..MB-2
have landed, `auto` resolves to the micro-bench plan's device-type fallback (discrete / integrated / GL columns of its section 3 table).

| key | label | values | default | slice | notes |
|---|---|---|---|---|---|
| `biome_atmosphere` | Biome Atmosphere | on / off | **`off`** | ATM-2 | master: off = the client builds no `AtmosSet` (nothing ticked, nothing drawn, no fog change, the Deep dust never replaced); category "Particles" or a new "Atmosphere" category row. Description says a world's packs may bring particles and haze when on |
| `atmos_particles` | Atmosphere Particles | `auto` / `off` / `low` / `medium` / `high` | `auto` | ATM-2 | only read when the master is on. `auto` = `gpu_bench::word("atmos_particles")` (rule registered in ATM-4b); fallback Medium discrete, Low integrated (`render_vk::caps` `device_type`), Off on CPU / unknown and on the GL path. Label "Auto (Low)" via MB-3's `value_text` |
| `atmos_fog_quality` | Atmosphere Fog | `auto` / `off` / `simple` / `analytic` (ATM-4a adds `analytic`) | `auto` | ATM-3 | only read when the master is on. `auto` = `simple` until ATM-4a; then the micro-bench rule (`analytic` if Fog(px) <= 0.8 ms, else `simple`; fallback `analytic` / `analytic` / GL `simple`). The rule's `volume` / `volume_shafts` rungs are capped by the two switches below |
| `atmos_fog_volume` | Fog Volumes | on / off | **`off`** | ATM-8a (after the go) | froxel volumes; when on, Auto picks the grid (64x36x32 / 128x72x64) from the `froxel_s` / `froxel_l` tests; off = the ladder stops at `analytic` |
| `atmos_light_shafts` | Light Shafts | on / off | **`off`** | ATM-8d | voxel sun shafts in the froxel grid; needs Fog Volumes; when on, Auto allows `volume_shafts` (research decision 9.4's "default on discrete" becomes "Auto picks it on a discrete GPU once the player turns shafts on") |
| `atmos_fog_dither` | (no row) | - | - | ATM-4a | the anti-banding dither is part of `analytic` (decision 9.1), no own row |

Consequence to record: a server's atmosphere pack is invisible to a player until they turn Biome Atmosphere on (the pack still downloads and
caches). The join message may say so once (an off-by-default hint option, per the vanilla-text rule) - not in ATM-2's scope.

Env names: `MC_OPT_<KEY>` works for every key; also add `MC_GFX_BIOME_ATMOSPHERE`, `MC_GFX_ATMOS_PARTICLES`, `MC_GFX_ATMOS_FOG_QUALITY` (the
bench / shots scripts use them). Test-only: `MC_ATMOS_SEED=<u64>` pins the sim seed (shots, benches); without it the seed is per client
(`std::time` nanos ^ the player's entity id), decision 10.

## 4. ATM-2 - client particles (M)

Depends on ATM-1 landed. Touches the client particle path and render-vk particles; nothing in fog.

**2.1 Registry and resolution** (`atmos_client.rs`).
- `pub fn set_packs(packs: &[(String, ContentPack)])`: called beside `crate::content_entities::set_packs` at both sites in
  `net_client/mod.rs` (~928, ~942). Builds `AtmosSet::from_packs(packs.iter().map(|p| &p.1))`, logs `problems` once (client log, not chat),
  bumps a `generation: u64`. Store in a `static RwLock<Option<Arc<ClientAtmos>>>` like `content_entities::registry()`. Clear on disconnect.
- Biome resolution, lazily on the first tick after `set_packs` and again when the band list changes (`mc_core::client_bands::set` must bump a
  generation counter: add `pub fn generation() -> u64` there): the lookup builds a `BTreeMap<String, u32>` of `normalize_biome_name(name)` for
  ids 0..=255 through `World::biome_for_id(id)` (vanilla table, custom surface biomes, band biomes the server sent) - first id wins for a
  duplicate name - plus the custom biome's `pack:name` form when the `MCRS|Biomes` definition carries one (check `ClientBand`/`biome_channel.rs`
  for the name; add it to `ClientBand` if only the title is kept).
- Single player: check that the integrated server sends `MCRS|Content` (`integrated_start.rs` passes `content_packs`); if it does not, call
  `set_packs` from the integrated start with the world's active packs.

**2.2 The world adapter** `struct ClientAtmosWorld<'a> { w: &'a World }` implementing `sim::AtmosWorld`:
- `cell`: `None` if `w.chunks` lacks `(x >> 4, z >> 4)` or y outside the world's bounds; block 0 -> `Air`; 8/9 -> `Water`; 18 (and the
  backport leaf ids, `backport_blocks.rs`) -> `Leaves`; `Block::is_opaque_cube`/`blocks_movement` -> `Solid`; else `Other`.
- `biome`: `w.band_id_at(x, y, z).map(u32::from)` else the column byte (`chunk.biome_array[(z & 15) << 4 | (x & 15)]`). Same id space as
  `biome_for_id`.
- `light`: the saved sky and block light of the cell (the values the mesher reads; with `client_relight` the relit overlay - use the same
  accessor `Game::light_color` uses, unpacked to `(sky, block)`).
- `height`: the chunk heightmap (`get_height_value`), `None` when unloaded. `cold`: `biome.temperature < 0.15` (vanilla's snow test,
  `World.canSnowAt` without the light check).

**2.3 Tick** (`atmos_client::tick(&mut AtmosClient, w: &World, cam, env)`), called in `particles::client_tick` *after* `pm.tick(w, body)` (so the
vanilla order is untouched) - or right after `client_tick` at both call sites in `game/remote.rs` (~1865, ~3723); pick the one that keeps
`ParticleManager` free of atmosphere state.
- `Env`: `time = world_time % 24000`; `weather` from the client world's rain / thunder strength (`> 0.2` rain, thunder `> 0.9` as vanilla's
  `isThundering`); `dimension`; `cold` at the camera; `biome_fog` = the biome fog colour at the camera (`ClientBand.fog` or the sky's vanilla fog
  colour); `wind = wind(world_time, weather)`: a pure function, no RNG, e.g. `0.02 * [cos(t / 2400), sin(t / 3100)]` blocks/tick, x2 in rain,
  x3 in thunder (decision to record).
- `blend.step(&target_weights(set, &adapter, cam))`; `snap` on the first tick of a world, after a dimension change and after a move of more
  than 32 blocks in one tick (teleport); `sim.clear()` on the same events and on `set_packs`.
- Quality: `sim.set_quality(resolve(atmos_particles))` (`auto` -> the device-type stub until ATM-4b switches it to `gpu_bench::word`); `Off`
  when `biome_atmosphere` is off (the default: then nothing else in this section runs), and also when `!vk_backend::particles_native()` (the GL / emulated particle sink
  draws no content particles: Vulkan-only feature, a deviation from plan section 2's "GL texture", record it).
- CPU guard: time `sim.tick` with `Instant`, `sim.set_rate_scale(guard.observe(ms))`.
- Fog: `fog_blender.update(set, blend.weights(), &env, 0.05)` stored for ATM-3 (ATM-2 may already compute it; nothing reads it yet).

**2.4 Draw.**
- `render-vk/src/particles/data.rs`: `TextureSlot::Content = 5` (`COUNT = 6`, `ALL` updated). `Run` gets `blend: RunBlend { Alpha, Additive }`;
  `Batch::push` keeps its signature (Alpha), new `push_blend(texture, blend, inst)` splits runs on a blend change. Instance flag
  `FLAG_ROTATED = 4` with the angle in bits 16..31 (`(rot / TAU).fract() * 65536` as u16); vanilla particles never set it.
- `particle.wgsl` `vs_main`: when `flags & 4`, rotate the two corner vectors in the billboard plane by the angle (cos/sin of the decoded angle).
  Vanilla particles take the old path: their output stays bit-identical (test 3 below).
- `render-vk/src/particles/mod.rs`: a second pipeline `pipeline_additive` (same layout; colour blend `SRC_ALPHA, ONE`, alpha `ZERO, ONE`), chosen
  per run in `record`. Depth test on, depth write off (as the alpha pipeline).
- Content atlas (`atmos_client::Atlas`): built on `set_packs`: decode each `EmitterEntry.texture` strip (the PNG decoder the client already uses
  for `content_entities` textures), shelf-pack frames (8..32 px) into a 512 x 512 RGBA8 image, `frame_uv[emitter][frame] = [uA, uB, vA, vB]`; a
  strip that does not fit is left out with a problem line. `vanilla:<n>` sprites use `TextureSlot::Sheet` (`particles.png`, 16 x 16 grid of 8 px
  cells: frame `n + f` -> u = (i % 16) / 16, v = (i / 16) / 16) and need no atlas space. Upload through `vk_sink::upload_in_stream(shared,
  TextureSlot::Content, 512, 512, rgba, None)` when `generation` changes (nearest filter, no mips).
- `sink::ParticleSink` gets `fn draw_content(&mut self, _ctx: &mut Ctx, _batch: &ContentBatch) {}` (default no-op: the GL sink draws nothing);
  `NativeParticleSink` pushes the instances. Call it from `Game::render_particles` (game.rs ~3562) after `pm.render(...)`: content particles draw
  after vanilla layers 0..2, alpha runs first, additive runs last.
- Per instance (CPU, per frame, at most 2048): `pos - cam` as f32; half size from the sim; colour = `Instance.color` x tint (`Tint::BiomeGrass/
  Foliage/Water` = the biome colour at the particle's column through the game's colormaps, with a per-frame cache keyed by `(x >> 2, z >> 2)`;
  `BiomeFog` = `env.biome_fog`), to RGBA bytes; light: `emissive` -> `FLAG_HAS_LIGHT` with `0x00F0_00F0`, else the cell's packed light as
  vanilla particles get it (`render_particles`' `light` closure). Frustum-cull with `crate::frustum::Frustum::current()` when `particle_culling`
  is on (no pixel change).

**2.5 The Deep dust replacement** (decision 6). In `display.rs:92`, after the three `wrnd.next_float()` draws and before `try_add(.."depthsuspend"..)`:
`if atmos_client::replaces_dust_at(world, x, y, z) { continue-equivalent (skip try_add) }`. `replaces_dust_at` is `false` at once unless the
registry has a profile with `replaces_void_dust` (precomputed bool) **and** that profile's particles are drawn (master on - it is off by
default, so by default the dust is never touched - quality not Off, native sink);
then it looks up the cell's biome. `wrnd` keeps its draws (the cell loop is unchanged); the manager's `rnd` loses the draws of the skipped
`depthsuspend` constructors - only in a replaced biome, acceptable (record it). Without such a pack this is one predictable branch.

**2.6 F3.** One line in the modern F3 (and the vanilla F3 when `modern_f3` is off, as other extensions do): `Atmos: <profile key> 0.62 /
<key> 0.38 | 812/1024 (+3 -0) x1.00 | fog simple`. Nothing when the set is empty.

**Tests** (client unless said; all `--no-goldens`):
1. `atmos_client` adapter on a hand-built `World`: cell kinds, band biome before column, unloaded = `None`, heightmap, light.
2. With a pack loaded and the camera in its biome for 200 ticks: `ParticleManager`'s `rnd` / `wrnd` / `math` states and the 4 layers' contents are
   identical to a run without the pack (extend `void_tests.rs` / `source_tests.rs` style); the Deep dust count in a no-replace pack = without pack.
3. `render-vk/tests/particles.rs`: an existing vanilla scene's bytes are unchanged (the rotation branch, the new slot, the additive pipeline
   unused); a rotated instance's corners match a CPU reference; an additive run blends `src * a + dst`.
4. Budget: alive never above the quality's cap, additive counts double (ATM-1 has the sim side; here: `Off` when not native, `auto` mapping
   from a fake `device_type`).
5. `replaces_dust_at`: false without the flag; true only in the profile's biome; false when quality Off.
6. Existing particle tests + `screens.py` all unchanged (the land gate).

**Screenshot scene** (`crates/mc-server/tests/atmos_scene.rs`, `#[ignore]`, run with `WG_ATM_SCENE_DIR=<dir>`, prints coordinates): reuse
`deep_view_scene.rs`'s world (a Deep) and add a content pack with the six presets attached (swamp mist -> `swampland`, spore forest -> `forest`,
ash wasteland -> `desert`, snow flurry -> `taiga`, falling leaves -> `extreme_hills`, deep dust -> the Deep band, one copy with
`replaces_void_dust: true` in a second pack variant). `tools/scripts/atmos_shots.py --exe EXE --world DIR --out DIR` (pattern of
`deep_view_shots.py`: `MC_BENCH_SPEC` pinned eye, background process, `MC_ATMOS_SEED=1`, SETTLE 40 ticks): per place `<place>-before.png`
(the defaults: atmosphere off) and `-after.png` (`MC_GFX_BIOME_ATMOSPHERE=1`, quality pinned per run, never `auto`, so the shots do not
depend on the PC's bench result); places: swamp inside, forest night (additive glow), taiga in rain, the forest/swamp border, the
Deep without replacement (after == before is the check), the Deep with replacement. **GPU ms**: `atmos_bench.py` (pattern of `fog_bench.py`,
`MC_GPU_PASS=1`, `MC_SCENE_FBO=1`, 1080p and 3840x2160 as the iGPU stand-in, RD 12/16/24/32, variants `off` / `low` / `medium` / `high`
interleaved): the particle lap's GPU ms and the client tick's `t_atmos` span; targets: Medium < 0.05 ms RTX at 1080p, sim < 0.25 ms per tick.

## 5. ATM-3 - Fog Simple (M; CPU only, GL and Vulkan)

Depends on ATM-2 (uses `AtmosClient` and its `FogParams`). No shader change.

**3.1 The math, pure, in `mc_content::atmos::fog`** (so the Studio and tests share it):
```rust
pub struct SimpleFog { pub color: [f32; 3], pub mix: f32, pub far: f32, pub sky_tint: f32 }
/// cam_y: the camera's y; far: the fog end the game computed (after the void clamp, depth_fog, fog_scale).
pub fn simple_tier(p: &FogParams, cam_y: f32, far: f32) -> SimpleFog {
    let rho = (p.density * (-(p.falloff * (cam_y - p.base_y)).clamp(-80.0, 80.0)).exp()).min(1.0); // density at the eye
    let l = -(1.0 - p.max_opacity.min(0.999)).ln();                                              // optical depth at max opacity
    let far_atm = p.start + l / rho.max(1e-6);
    let mix = p.max_opacity * (1.0 - (-rho * (far - p.start).max(0.0)).exp());
    SimpleFog { color: p.color, mix, far: far.min(far_atm), sky_tint: p.sky_tint }
}
```
Record in the pending file: Simple uses the density at the eye only (a fog layer below the camera does not show from above in Simple; Full
shows it).

**3.2 Hooks** (`atmos_fog.rs`, read by `game.rs`; every hook is a no-op returning the input when `atmos_client::simple_fog()` is `None`:
master off, no pack, no `FogParams`, quality `off`, or the Full tier active on Vulkan):
- `Game::setup_clear_color` (game.rs ~3662): after the liquid branch (~3715) and only when the camera is not in a liquid and not blind:
  `[r, g, b] = mix([r, g, b], s.color, s.mix)`; then vanilla's brightness, depth darkening (`depth_fog::darken`, so the Deep still darkens the
  tinted colour), darkness, night vision follow unchanged.
- `Game::setup_fog` (~3792), only in the render-distance branch (not blindness, not water / lava): right after
  `var10 = scaled_fog(...)` (~3879): `var10 = s.far.min(var10)` - with `s` computed from the **unclamped** `normal_far`? No: from `var10` itself,
  so `far = min(void clamp eased, profile far)` holds by construction (rule 2). The sky's mode -1 and the fog plan (preset / curve) then follow
  from the shortened `var10` as today. The thick-fog dimensions take it the same way.
- Sky tint: `SkyEnv` gets `atmos: Option<([f32; 3], f32)>` (set where the frame's `SkyEnv` is built, game.rs ~4694); `sky_color()` returns
  `mix(sky, color, sky_tint * w)` when set; `fog_color()` is left alone (3.2's first hook tints it).
- The fog culling (`fog_cull.rs`, `region_cull.rs`) reads the far distance: a shorter far culls more chunks; fine (they are hidden), but check
  that nothing caches the far across frames without the atmosphere term.

**Tests**: `simple_tier` (falloff 0 = uniform; camera above a layer -> mix ~0, far unchanged; `max_opacity` 1.0 finite; far never above the input);
the hooks with `simple_fog() == None` return their inputs bit for bit (unit test of each helper); Deep: with a Deep profile, `var10 <=` the
eased void clamp for a sweep of y (headless `Game` test or a pure helper that takes `(normal_far, void_far, s)`); GL and Vulkan scene with no
pack = `screens.py` identical. **Shots**: `atmos_shots.py --fog simple`: swamp inside, swamp from a hill above (shows Simple's limit), Deep
with a Deep fog profile vs without. **GPU**: none expected; one `fog_bench.py` run confirms 0 ms delta.

## 6. ATM-4a - Fog Full / analytic tier (M; Vulkan)

Depends on ATM-3. Uses the research recommendation (section 4.1) and decisions 9.1 (sun / moon lobe + dither).

**4.1 Format.** `FogDef` gets `scatter: Option<Scatter>` (`sun` 0..4, `sun_exponent` 1..64, `sun_start` 0..512 blocks, `moon` 0..1, `color`
RGB or `"sky"`). Because ATM-1 readers deny unknown fields, bump `def::FORMAT` to 2 and make `to_json` write `format: 1` when no format-2 field
is used, `2` otherwise (an older client then refuses only the profiles that use the new group, with "made by a newer version"). `FogParams`
gains the blended scatter (weights like the colour); `FogBlender` blends it.

**4.2 Shader include.** naga has no `#include`. In `render-vk/build.rs`, before `compile`, expand lines `//#include "parts/<x>.wgsl"` with the
file's text (one level, `rerun-if-changed` per part). LOD-LOOK LK-7 wants the same for `parts/fog.wgsl`: whoever lands first adds the
mechanism; the other reuses it. Put the atmosphere code in `parts/atmos.wgsl` (if LK-7's `parts/fog.wgsl` exists by then, `atmos.wgsl` is
included from it).

**4.3 Uniform** (`render-vk/src/atmos.rs`, `AtmosUniform([f32; 40])`, std140, 160 bytes; a layout test against the WGSL struct like
`the_uniform_block_layout_matches_the_shader`):
```wgsl
struct Atmos {
    haze: vec4<f32>,   // rgb haze colour, a = density at base_y (0 = off: the shaders skip everything)
    shape: vec4<f32>,  // base_y, falloff, start, t_min = 1 - max_opacity
    noise: vec4<f32>,  // offset xyz in noise cells (CPU-wrapped), amount
    misc: vec4<f32>,   // cells per block (1 / scale), camera y, sky distance (blocks), flags (bit 0 dither, bit 1 scatter)
    e2w0: vec4<f32>,   // eye -> world rotation rows (the transpose of the world modelview's 3x3); w = camera position in noise cells, wrapped
    e2w1: vec4<f32>,
    e2w2: vec4<f32>,
    sun: vec4<f32>,    // world direction to the sun (or the moon at night), strength (moon share folded in on the CPU)
    scat: vec4<f32>,   // rgb in-scatter colour, exponent
    scat2: vec4<f32>,  // sun_start, 0, 0, 0
}
```
The CPU builder (`atmos_fog::uniform(p: &FogParams, cam: [f64; 3], mv: &[f32; 16], world_time: f64, sun_dir, sky_dist) -> AtmosUniform`):
noise offset = `(speed * t + wind * noise_wind * t) * cells_per_block` with `t = world ticks + partial` / 20 (world time, not wall clock: shots and
benches stay deterministic); every position term wrapped modulo the 32-cell period in f64 before the f32 cast. `e2w` from
`cam_matrix::matrices().1` (the world modelview; vertices are camera-relative, so its 3x3 is the view rotation incl. bobbing).

**4.4 `parts/atmos.wgsl`** (functions take the uniform and the images as parameters, so each shader keeps its own bindings):
```wgsl
fn atmos_tau(a: Atmos, rel: vec3<f32>) -> f32 {          // optical depth from the eye along rel (world axes, camera-relative)
    let len = length(rel);
    let s0 = min(a.shape.z, len);
    let l = len - s0;
    if (l <= 0.0) { return 0.0; }
    let dir = rel / max(len, 1e-4);
    let ya = a.misc.y + dir.y * s0;                       // where the haze starts
    let ea = exp(clamp(-a.shape.y * (ya - a.shape.x), -80.0, 80.0));
    let x = a.shape.y * dir.y * l;                         // f * dy
    var g = 1.0 - 0.5 * x + x * x / 6.0;                  // (1 - e^-x) / x near x = 0
    if (abs(x) > 0.01) { g = (1.0 - exp(clamp(-x, -80.0, 80.0))) / x; }
    return a.haze.a * l * ea * g;
}
fn atmos_apply(a: Atmos, nz: texture_3d<f32>, bn: texture_2d<f32>, s: sampler, rel_in: vec3<f32>, frag: vec2<f32>, c: vec3<f32>, sky: bool) -> vec3<f32> {
    if (a.haze.a <= 0.0) { return c; }
    var rel = rel_in;
    if (sky) { rel = normalize(rel_in) * a.misc.z; }      // sky fragments: the ray to the fog end
    let cam = vec3<f32>(a.e2w0.w, a.e2w1.w, a.e2w2.w);
    let n = textureSampleLevel(nz, s, (cam + rel * 0.5 * a.misc.x + a.noise.xyz) / 32.0, 0.0).r;
    let tau = atmos_tau(a, rel) * max(0.0, 1.0 + a.noise.w * (2.0 * n - 1.0));
    let t = max(exp(-tau), a.shape.w);
    var haze = a.haze.rgb;
    let flags = u32(a.misc.w + 0.5);
    if ((flags & 2u) != 0u) {
        let len = length(rel);
        let lobe = a.sun.w * pow(max(dot(rel / max(len, 1e-4), a.sun.xyz), 0.0), a.scat.w) * smoothstep(a.scat2.x, a.scat2.x * 2.0 + 1.0, len);
        haze = haze + a.scat.rgb * lobe;
    }
    var o = mix(haze, c, t);
    if ((flags & 1u) != 0u) {
        let d = textureLoad(bn, vec2<i32>(frag) % vec2<i32>(64, 64), 0).r;
        o = o + (d - 0.5) / 255.0;
    }
    return o;
}
```
Composition (fixed): texture x colour x light -> `atmos_apply` -> the vanilla / preset / curve fog of the pass, unchanged. Not applied when the
camera is in water / lava or blind (`haze.a = 0` from the CPU), nor in the GUI.

**4.5 Wiring per pass** (each pass adds a varying `@location(k) atm_rel: vec3<f32>` = `(e2w * eye).xyz` in the vertex stage, or the
camera-relative world position where the stage already has it, e.g. particles' corner position):
| pass | uniform | images (noise 3D 32^3 R8 repeat-linear, blue noise 64^2 R8) | role |
|---|---|---|---|
| `terrain.wgsl` (`shade()`) | append `atm: Atmos` to `Pass` (group 0 binding 5) | group 0, two new bindings after 9 + one sampler | world |
| `particle.wgsl` (`fs_main`) | append to `Frame` (`FrameState::uniform_bytes`, new `UNIFORM_OFF_ATMOS`) | group 0 bindings 1..3 | world (the Deep dust is fogged like any particle) |
| `lod.wgsl` (`fs_main` ~207) | append to `Frame` | group 0, after binding 5 | world |
| `emu.wgsl` (`finish()`) | new per-frame `UNIFORM_BUFFER` binding 1 in set 0 (the dynamic `Ub` stays per draw; do not grow it) | set 0 bindings 2..4 (there are only 4 descriptor sets, the bindless tier uses set 3) | `FLAG_ATMOS` bit 27 (world) / `FLAG_ATMOS_SKY` bit 28 |

- Emu role: the client sets it through a private GL enum (the VK-FOG pattern, `glenum.rs::FOG_CURVE`): in `setup_fog`, when
  `vk_backend::active()` and the analytic tier is on, `gl::Fogi(ATMOS_ROLE_PRIVATE, 1 for mode >= 0 | 2 for mode < 0)`; `GlState` keeps it;
  `GlState::flags` sets bit 27 / 28 only with fog enabled. Never call the private enum on the GL backend.
- Per-frame data to the emu: `Call::AtmosFrame(Box<AtmosUniform>)` recorded once per frame before the world draws (emu `calls.rs`), written into
  a per-frame-slot buffer when replayed, so it matches the frame's command stream (EMU-RT2 records asynchronously). The native terrain /
  particle / LOD passes take the same `AtmosUniform` with their camera: `terrain_sink::ViewState` gets `atmos: Option<AtmosUniform>` (terrain and
  particles), the LOD frame builder gets it beside its fog. With `snapshot_camera` the terrain reads it at the same point of the stream as its
  matrices.
- `AtmosGpu` (owned next to `fog_curve`'s users, created once per device): the 32^3 tileable value-noise image (generated on the CPU from a
  fixed seed with ATM-1's `rng::mix64`, 32 KiB) and the 64^2 blue-noise tile (generated by a void-and-cluster pass at build time or stored as a
  generated constant; no third-party file), uploaded once.
- Uniform "off" (density 0) = the shaders return before any texture fetch; the screens with no pack stay identical (rule 1).

**4.6 `atmos_fog_quality=analytic`**: with the master on, `auto` resolves to `analytic` on Vulkan (device-type stub; the micro-bench rule
from ATM-4b on); when it is active, ATM-3's Simple hooks return their inputs
(no double fog) except the sky tint (CPU, both tiers).

**Tests**: (1) `mc_content::atmos::fog::optical_depth(p, cam_y, rel)` - the CPU mirror of `atmos_tau` with the same f32 operations - vs a
1e5-step f64 numeric integral: relative error < 1e-3 over a grid of falloff (0, 0.01, 0.25, 2), dy (-300..300, incl. |x| = 0.0099 and 0.0101,
continuity across the switch), start beyond the fragment, clamp cases (camera 600 blocks under base_y with falloff 2). (2) Headless Vulkan
(`render-vk/tests`, the `particles.rs` / `terrain.rs` pattern): a quad at known `rel` per pass type, read back, within 2/255 of
`mix(haze, c, T)` from the CPU mirror (noise amount 0, dither off). (3) Uniform off: the existing headless scenes byte-identical. (4) Dither
deterministic: the same frame twice = same bytes. (5) Uniform layout tests for the four blocks. (6) Format: a profile with `scatter` writes
`format: 2`, without it `format: 1`; an ATM-1 reader refuses `format: 2` with the newer-version message.
**Shots**: `atmos_shots.py --fog simple|analytic`: swamp inside, swamp valley from a hill (the layer shows in analytic), sunset with the lobe,
the Deep with a Deep fog profile, the Deep with no pack (= before). Side by side for the user (graphics crossroads rule).
**GPU ms**: `atmos_bench.py --fog off,simple,analytic` at 1080p and 4K, RD 12/16/24/32, interleaved, the laps `#g_terrain`, `#g_particles`,
`#g_lod`, `#g_emu`: target analytic - simple < 0.05 ms RTX at 1080p (estimate 0.3-0.6 ms UHD 620). Decision 8: `atmos_bench.py --package
DIR` makes the one-click iGPU bench: the client exe, the scene world + pack, `run-atmos-bench.bat` (runs the variants, writes
`atmos-bench-results.txt` with the GPU name), built like `package_personal.py` with the user's own assets (none committed).

## 7. ATM-4b - the atmosphere's rules in the shared GPU micro-bench (S)

Decision 9.2 ("micro bench for many features") is now its own plan, `docs/extensions/perf/GPU-MICROBENCH-PLAN.md`; ATM-4b does **not** build a
bench. It depends on MB-0 (resolver, `TIER_RULES`), MB-1 (bench), MB-2 (client wiring), MB-3 (`auto` labels). ATM-4b:
- Replaces MB-1's `fog` proxy pass by the real `parts/atmos.wgsl` `atmos_apply` over 4 full-target quads (`render-vk/src/microbench/passes.rs`)
  and bumps the `fog` test version (only that test re-runs on the next start).
- Checks the `atmos_fog_quality` rule in `gpu_tiers.rs` (MB plan section 3: `analytic` if Fog(px) <= 0.8 ms, else `simple`; fallback `analytic`
  / `analytic` / GL `simple`) and adds the `atmos_particles` rule: `high` if Blend(px) predicts <= 0.3 ms for 2048 half-block sprites (~3 % of
  the screen each 1000, additive counted double), `medium` <= 0.3 ms for 1024, `low` <= 0.3 ms for 512, else `off`; fallback `medium` /
  `low` / GL `off`. Both rows keep `Fixed("auto")` as default; the master `biome_atmosphere` stays `Fixed("off")`.
- Consumers (`atmos_client`, `atmos_fog`) call `gpu_bench::word(key)` instead of their ATM-2 / ATM-3 device-type stubs.
- Tests: the MB-0 golden table gains both keys x every fake profile (`RTX_4060_TI`, `UHD_620`, `IRIS_XE`, `LAVAPIPE`, `NO_TIMESTAMPS`, ...);
  monotonic; a file word beats Auto; GL resolves to the fallback; the master off means neither row is consulted (no GPU work).
If MB-0..MB-2 are not landed when ATM-4a is, ATM-4b waits; the device-type stubs keep working meanwhile.

## 8. ATM-5 - Studio Atmosphere page (L; split 5a / 5b)

Depends on ATM-1 (5a) and ATM-2 + ATM-3 (5b; ATM-4a for the analytic preview, which can come later as a toggle).

**5a - page, editors, export** (`crates/world-studio/src/atmos_ui.rs`, pattern of `loot_ui.rs`):
- `shell.rs`: `ATMOSPHERE_ENTRY = 7`, a `Coming { title: "Atmosphere", slice: "ATM-5", .. }` entry, `is_page` includes it. `main.rs`: field
  `atmos: atmos_ui::AtmosPage` (initialised at the three `LootPage::default()` sites), the page's `show`, and `structures.extend(this.atmos.pack_entries()?)`
  in `run_pack_action`'s `build` (~736); `Action::Publish` -> `PackAction::Publish` as Loot does.
- `AtmosPage { profiles: Vec<(String, ProfileDef)>, emitters: Vec<(String, EmitterDef)>, textures: BTreeMap<String, Vec<u8>>, sel, problems }`;
  `pack_entries()` = the union of `atmos::pack_entries(name, profile, ..)` for every profile (errors name the profile); `load_from_world(folder)`
  reads the world's packs with `atmos::read_pack`.
- Editors: a list (profiles, emitters under them); every field of `EmitterDef` / `FogDef` with units and tooltips (plan section 2 table),
  reset-to-default per field; `color_over_life` with `gradient.rs` (max 4 keys), `size_over_life` with `curve_ui.rs` (max 4 keys); `when`
  conditions as combo boxes; validation on every change through `EmitterDef::validate` / `ProfileDef::validate` shown inline.
- Sprites: import a PNG strip (`rfd`), checked with `atmos::check_strip` and `MAX_STRIP_BYTES`, a frames preview (egui texture); or a vanilla
  frame picker (the game's `particles.png` from the user's jar via the Studio's existing asset loader, 16 x 16 grid; `vanilla:<n>`).
- Biomes: a picker of vanilla names (`mc_core::biome` table), the open config's custom and band biomes, and **regions**: `region_pick.rs` picks
  a region, the page writes its interior biome names into `biomes` (decision 2; shown as "from region X"). Unknown names are a warning.
- Presets: "Add from preset..." lists `presets::all()` (title, description); `Preset::pack_entries(&biomes)` copies its files into the page
  (renaming on a clash). None is attached by default (decision 5).
- `replaces_void_dust` shown only for a profile that lists a band biome below y 0 ("Replace the Deep's void dust").
- Tests: page -> `pack_entries` -> `mc_content::pack::read` -> `read_entries` round trip equal; a preset added and exported validates; a region
  pick expands to its biome names; a bad strip is refused with the size message.

**5b - live preview** (`atmos_preview.rs` + render-vk studio):
- `StudioAtmosWorld` implements `AtmosWorld` over the 3D test bed (`voxel.rs` `ChunkBlocks`: `id`, `band_at`; the generator's column biomes the
  mesher tints with): light approximated as sky 15 above the column height and 0 below, block light 15 only in emitting blocks (no propagation;
  the UI says "light conditions are approximate in the preview").
- The preview runs `AtmosSim` (seed fixed per session, `Quality` from a combo), `BlendState`, `FogBlender` on the camera; time-of-day slider
  (0..24000), weather combo, wind slider; readout "particles alive / budget, refused, emitters active, blend weights".
- Drawing: `ParticlePass` in the Studio host needs the Studio's forward depth (`studio/util.rs` uses `LESS_OR_EQUAL`, the game reverse-Z): add a
  constructor option `DepthMode::Forward` (vertex entry `vs_forward` without the reverse-Z mapping, compare `LESS_OR_EQUAL`); same instance
  format, the content atlas uploaded into `TextureSlot::Content`, `particles.png` into `Sheet`. Recorded after the scene, before `studio_post`.
- Fog: `studio_scene.wgsl` includes `parts/atmos.wgsl` (needs ATM-4a's include); while a profile is previewed its haze replaces the Studio's
  smoothstep haze (`look.fog`); `SceneParams` gets `atmos: Option<AtmosUniform>`. Before ATM-4a lands: preview the Simple tier only (colour mix and
  far into the existing haze `fog: (start, end)` and `fog_color`). A quality combo "Simple / Analytic" previews what GL / iGPU players see.
- Fly-through: `flythrough.rs` path across a biome border; a button "Cross border" places the camera 20 blocks before the nearest border.
- Tests: **preview sim = client sim**: load one test-bed chunk area into both adapters (`ChunkBlocks` -> a `mc_core` `World` via `from_chunk` /
  `with_deep`), same seed, same camera path, 200 ticks: identical `particles`; `StudioAtmosWorld` answers like `ClientAtmosWorld` for cell,
  biome, height. Studio bench (`studio_bench.py`): the preview adds < 0.5 ms per frame at Medium.

## 9. ATM-6 - live apply (S)

Depends on ATM-2, ATM-3, ATM-5a. **No new packet.** Today's flow already re-offers: `Host::publish_content` (mc-server `host.rs` ~275) ->
`offer_content` -> `NetServer::content_tick` sees a changed `ServerOffer` (`same_as`) for every connected player and sends the new offer; the
client's `content_message` downloads what its cache lacks and calls `set_packs`.
- `mc_content::pack`: split `Section::client_facing()` into `needs_restart()` (Entities, Textures) and `client_live()` (Particles, Atmosphere,
  ParticleTextures); `ContentPack::client_facing()` and `world.rs` `pending_restart` use `needs_restart()`. A pack whose client part is only
  atmosphere is not "pending restart"; `ContentPublish` notes say "atmosphere applied live".
- Client: `atmos_client::set_packs` on a re-offer swaps the registry atomically: new `AtmosSet`, re-resolve biomes, rebuild and re-upload the
  atlas (new `generation`), `sim.clear()`, `blend` re-snapped, `FogBlender` reset (the fog fades in from 0 over the profile's `fade`, no pop
  to full).
- Small re-offers: the Studio's "Live" toggle publishes a separate small pack `studio-live-atmosphere` (manifest id fixed, ordered last, only the
  three atmosphere sections, a few KiB) 1 s after the last edit; later pack wins per biome, so it overrides the main pack's profiles. Apply /
  Export merge it into the real pack and remove the live pack (record this decision). Big world packs are never re-sent per slider move.
- Single player: works where the admin socket runs (`worldgen_admin.rs`: started by the shells for worlds with a `worldgen/` folder); check
  that the integrated server starts it; if not, the Studio says "rejoin to see changes" for that world.
- Compat: no `mc_update::COMPAT` bump (an older client handles a second `Offer` already). Tests: `content_net.rs` test - publish an atmosphere-only
  pack while a player is connected: a new offer is sent, `pending_restart` false; client: a second `set_packs` replaces profiles without a rejoin
  (the Content atlas generation changes, old particles gone, fog fades from 0).

## 10. ATM-8a - froxel spike outline (M; only after the user's go on ATM-4a's shots and GPU ms, decision 9.3)

Goal: GPU ms go / no-go on RTX and the user's iGPU. Files: `render-vk/src/atmos/froxel.rs` (move `atmos.rs` into `atmos/mod.rs`),
`shaders/atmos_froxel.wgsl` (compute), `parts/atmos.wgsl` + `atmos_volume_apply`.
- Grid 64 x 36 x 32 (iGPU) / 128 x 72 x 64 (discrete), RGBA16F 3D images, exponential depth slices out to 96 / 160 blocks
  (`z_i = near * (far / near)^(i / n)`).
- `cs_medium` (8x8x1 groups): per froxel centre, world position via the inverse view-projection; density = the analytic profile's height fog x
  noise (same 3D noise); light = ambient only in 8a (sky brightness x haze colour; 8b adds the light volume, 8d the sun DDA); writes
  `(sigma_s * L, sigma_t)`.
- `cs_integrate` (per column, front to back): Frostbite's energy-conserving step `S_int = (S - S * exp(-sigma_t dz)) / sigma_t`, writes
  `(scatter.rgb, T)`.
- Apply in the forward shaders: `uvw = (frag.xy / target size, slice(view depth))`, one trilinear fetch: `c * T + scatter`; past the last slice the
  analytic `atmos_tau` continues from the grid end with the grid's T (no wall). No depth buffer read, so particles and water stay right.
- Dispatched before the world passes (pattern of `terrain/gpucull.rs`), laps `#g_atm_froxel` in `MC_GPU_PASS`. No temporal in 8a.
- Setting value `volume` hidden behind `MC_GFX_ATMOS_FOG_QUALITY=volume` until the go. After the go: the `atmos_fog_volume` row (default
  off, section 3) and MB-1's `froxel_s` / `froxel_l` tests (this spike's compute + apply pass is their representative pass) feed the Auto
  ladder's `volume` rung; `atmos_light_shafts` (default off) gates `volume_shafts` in 8d.
- Measure: `atmos_bench.py --fog analytic,volume` 1080p / 4K, RD 12..32, plus the packaged iGPU bench. Go if the iGPU total (compute + apply) is
  <= 0.6 ms at 1080p and an in-grid vs analytic comparison for a pocket-free profile differs by <= 3/255 (headless). Report the numbers and
  side-by-side shots to the user; 8b (light volume, Deep fog dark and lit by the game's light, decision 9.6), 8c (temporal, chosen by shots,
  decision 9.5), 8d (voxel sun shafts, discrete default, decision 9.4), pockets (decision 9.7) follow only after the go.

## 11. Network and compatibility rules

- ATM-2..6 add **no packet and no channel**: profiles, emitters and strips ride in the `.mcsp` over `MCRS|Content`; biome names come from
  `MCRS|Biomes` v2. The pack format stays 2 (new sections are "unknown" to older readers: kept, warned).
- The atmosphere file format (`def::FORMAT`) is the versioning knob: a slice that adds fields bumps it and writes the lowest version that holds
  the fields used (ATM-4a: `scatter` -> 2; ATM-8b: `volume`, `pockets` -> 3). Older readers drop only those profiles, with a message.
- Bump `mc_update::COMPAT` (and the channel's version byte) only when a slice adds a packet kind or changes a payload layout of ours, or when an
  older client would misbehave on a server message it already understands. None of ATM-2..6 / 8a does; a design that needs a "swap now"
  message would (avoid it: the re-offer covers ATM-6).
- The simulation is client-side per client (decision 10): no seeds or particles are synced.

## 12. Order, dependencies, agents

```
ATM-1 (landing) -> ATM-2 -> ATM-3 -> ATM-4a -> ATM-4b (needs GPU-MICROBENCH MB-0..MB-3) -> user build: shots + RTX/iGPU numbers
                -> (user) ATM-8a -> 8b -> 8c -> 8d
                \-> ATM-5a (parallel with ATM-2: other crate) -> ATM-5b (after ATM-3; analytic preview toggle after ATM-4a)
                                                    ATM-6 after ATM-2 + ATM-3 + ATM-5a
```
- At most 2 builders at once (pace rule): ATM-2 with ATM-5a, then ATM-3 with ATM-5b, then ATM-4a alone (it touches four shaders, `build.rs`
  and the emu; no other shader slice in parallel - LOD-LOOK LK-2..LK-7 also edit `lod.wgsl` / `terrain.wgsl`: serialise with them, and agree the
  include mechanism with LK-7).
- Conflict points: `registry.rs` key lists (one settings slice at a time, or land via one integration branch), `particle.wgsl` (ATM-2 and
  ATM-4a), `game.rs` `setup_fog` / `setup_clear_color` (ATM-3 and ATM-4a), `net_client/mod.rs` content sites (ATM-2 and ATM-6).
- Every slice: builder runs `preland.py --quick` (VM); the coordinator lands with `land.py`; the build gate's `land.py --full` screenshot pass
  is the no-pack bit-identical check. Shots and GPU benches run on the PC GPU (the user decides look trade-offs from the side-by-side pictures).
- Sizes: ATM-2 M, ATM-3 M, ATM-4a M, ATM-4b S, ATM-5a M, ATM-5b M, ATM-6 S, ATM-8a M.
