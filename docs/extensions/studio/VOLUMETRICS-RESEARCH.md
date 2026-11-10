# Cheap volumetric fog and light for the biome atmospheres - research and plan (2026-11-10)

User decision 11 of `BIOME-ATMOSPHERE-PLAN.md` (ATM): "look up online smart open source solutions to cheap volumetric" before ATM-4 (and
ATM-7 / ATM-8). This file: what the industry and open-source projects do, what each costs on a weak iGPU at 1080p, which fits our
renderer, how it plugs into the `atmosphere/<name>.json` profiles, the slice plan, and the questions for the user. **Vulkan only**; the
OpenGL path stays vanilla (it gets ATM-3's Simple tier at most). Sources and licences: section 7 (ideas only; no code was copied).

## 1. Constraints from our renderer (read 2026-11-10)

- **Forward, per-shader fog.** Fog is applied inside each fragment shader (`shade()` in `terrain.wgsl`, `particle.wgsl`, `emu.wgsl`,
  `lod.wgsl`; the VK-FOG curve is a 16-point table in each). The LOD look plan (LK, `../lod/LOOK-PLAN.md` T7/T8) already wants one shared
  `parts/fog.wgsl`; ATM's code goes there. The sky is drawn through the emulator (`emu/sky.rs`, optionally after the opaque terrain with
  depth-equal), clouds too.
- **Particles write no depth, water is blended.** Any full-screen pass that reconstructs the fog from the depth buffer fogs particles and
  translucent water wrongly (it sees the terrain behind them). Fog that is *looked up in the forward shaders* is right for everything.
- **Depth.** Reverse-Z, dynamic rendering (`cmd_begin_rendering`). The world target's depth is sampleable only when TAAU asks for it
  (`world_target.rs` `need_depth`); at 100 % scale without AA there is no world target at all. A depth-reading pass would force the
  world target on (a cost on its own for iGPUs).
- **Compute exists.** `terrain/gpucull.rs`, `gpuorder.rs`, `lod/gpu.rs` dispatch compute before the passes; a per-frame froxel dispatch
  fits the same pattern. Timings: `gpu_timer.rs` / `MC_GFX_BENCH`.
- **No TAA** (dropped; memory `vulkan-only-features`). There is no jittered projection or history buffer to lean on: any temporal step
  must keep its own history and must not jitter the camera.
- **No shadow map.** Sun shafts the shader-pack way (shadow pass from the sun) would need one.
- **But we have voxels and light values.** The client holds every loaded block and its sky / block light (the mesher reads them; with
  `client_relight` the relit overlay). That is the Minecraft-specific shortcut nobody outside voxel games has: lighting in fog from the
  light engine instead of shadow maps and light lists, and sun visibility by a voxel ray instead of a shadow map.
- **The Deep.** The `depthsuspend` void dust (every Deep air cell) and DEEP-FOG-EDGE's eased void clamp stay as they are unless a pack
  replaces the dust (ATM decision 6). Volumetrics must not thin the dust; the dust particles get the atmosphere's fog like any particle.

## 2. Techniques surveyed

**A. Analytic exponential height fog** (Wenzel, "Real-time atmospheric effects in games", 2006; UE's Exponential Height Fog; Filament's
fog; Flax's `ExponentialHeightFog.hlsl`). Density `d0 * exp(-f (y - b))`; the optical depth along the camera-to-fragment ray has a closed
form, with a series fallback when the ray is near horizontal (Flax switches below `|f dy| <= 0.01`). Common extras, all closed-form or
one `pow`: a **directional in-scatter lobe** (the haze toward the sun takes a warmer colour: `pow(saturate(dot(view, sun)), k)` with its
own start distance, as UE / Flax / Filament do), a **minimum transmittance** clamp, the fog colour from the sky. Inigo Quilez's fog
articles show the same sun-tinted and height fog for shaders. This is what ATM-4 already planned (section 3 of the plan); the survey adds
the sun lobe and the start distance. No shafts, no local light, no pockets.

**B. Low-res scattering LUT ("aerial perspective volume")** (Hillaire, "A Scalable and Production Ready Sky and Atmosphere Rendering
Technique", EGSR 2020; UE's SkyAtmosphere; reference code `sebh/UnrealEngineSkyAtmosphere`, MIT). A 32 x 32 x 32 camera-frustum volume of
in-scattered light + transmittance, ray-marched once per frame by a compute pass; every fragment does one trilinear 3D fetch. The density
along the ray may be anything (noise, layers) because the march is per froxel, not per pixel, so its cost does not grow with the screen.

**C. Froxel volumetric fog** (Wronski, "Volumetric fog: unified compute shader based solution to atmospheric scattering", AC4,
SIGGRAPH 2014; Hillaire, "Physically based and unified volumetric rendering in Frostbite", SIGGRAPH 2015; Godot 4 Forward+; The Last of
Us Part II, Kovalovs 2020; Arm's "clustered volumetric fog" for Mali). Three steps: (1) per froxel, the medium (density from height fog,
noise, local volumes) and the light reaching it (sun x visibility, ambient, local lights) -> in-scatter + extinction; (2) a front-to-back
walk along each froxel column accumulating scattering and transmittance (Frostbite's energy-conserving step
`S_int = (S - S * exp(-sigma_t * dz)) / sigma_t`; the naive sum brightens with slice length); (3) the forward shaders fetch
`(scatter.rgb, T)` at (screen uv, depth) and do `c * T + scatter`. Depth slices are exponential (detail near the camera; Godot's "detail
spread"). Grid sizes: AC4 used about 160 x 90 x 64 on consoles (verify against the slides), Godot's default is a 64 base with 64 depth
slices, Arm works at 1/16 of the screen with 32 slices. **Temporal**: the froxel grid keeps its own history; each frame jitters the
sample depth inside a froxel (blue noise / low-discrepancy sequence) and blends 5-15 % new into the reprojected old value. Godot's docs
state the trade-off: more history = smoother and more ghosting (moving lights leave trails; short-lived lights should not light fog).
Range is finite: past the last slice the fog must come from elsewhere (A or B). Applies correctly to particles and water (forward lookup).

**D. Screen-space ray march, reduced resolution** (Bevy's volumetric fog: a post pass marching in screen space and sampling the
directional light's shadow map; many URP/HDRP assets; Minecraft shader packs: BSL / Complementary march the shadow map along each pixel).
The cheap recipe: half or quarter resolution, 8-16 steps, the start jittered by a 64 x 64 blue-noise tile (banding becomes fine noise),
a depth-aware (bilateral) upsample that fetches full-res depth only at depth edges (tcantenot's gist), a small blur, usually TAA to
average the noise. For us: needs sampled depth (world target forced on), mis-fogs particles / water, wants TAA to hide noise, and has no
shadow source (we have no shadow map). Its strengths (sharp shafts) need the shadow map we lack.

**E. Screen-space light shafts** (Mitchell, "Volumetric light scattering as a post-process", GPU Gems 3 ch. 13; the classic shader-pack
"god rays"). A mask of sky pixels (depth = cleared value) blurred radially toward the sun / moon's screen position with decay and weight,
added over the image; quarter resolution, 32-64 taps. Only works with the light on or near the screen (fade it out by angle), no depth
correctness, but cheap and very "Minecraft shader" in look.

**F. Shadow-map shafts** (Bevy, Iris / OptiFine shader packs, Godot). Need a shadow pass of the terrain from the sun: on an iGPU at render
distance 12+ that is a second terrain draw (millions of vertices), several ms. **Rejected** for the iGPU target.

**G. Voxel-based light in fog** (Minecraft-specific; the idea behind voxel shader packs such as Rethinking Voxels, Bliss, Ebin's
floodfill: a voxel copy of the world near the camera feeds coloured light and ray-traced occlusion). Our version needs no shader-pack
tricks: (1) a **light volume** 3D texture around the camera holding the client's sky light and block light per block (the values the
mesher draws with), sampled by the froxel pass: fog is dark under trees and in caves, bright in the open, glows orange near torches,
lava and glowstone, and vertical light columns appear under holes in a cave ceiling, all from data we already have; (2) an **occupancy
volume** (1 byte or 1 bit per block) and a short DDA toward the sun from each froxel: real directional sun shafts through leaves and
cave mouths at froxel resolution, no shadow map.

## 3. Cost on a weak iGPU at 1080p (estimates)

Basis: UHD 620 class, ~400 GFLOPS fp32, ~12 Gtexel/s trilinear, ~25-35 GB/s shared memory; 1080p = 2.07 M pixels, ~2x fogged overdraw
= ~4 M fragments. To be replaced by ATM-4's RTX numbers and the run on the user's iGPU machine (decision 8).

| option | per-frame work | iGPU estimate | look | complexity | fits our renderer |
|---|---|---|---|---|---|
| A analytic height fog + sun lobe + 1 noise fetch | ~45 ALU + 1 fetch per fragment | 0.3-0.6 ms | smooth haze, valley / swamp fog, sun-tinted horizon | S-M | yes (forward) |
| B 32^3 scattering LUT | compute 32k cells x 32 steps (~0.05 ms) + 1 3D fetch per fragment | 0.3-0.4 ms | A + any density shape (layers, noise along the ray) | M | yes (forward) |
| C froxel, iGPU grid 64 x 36 x 32 (74k cells) | medium + light ~0.05 ms, integrate ~0.05 ms, history ~0.05 ms, apply = 1 fetch per fragment | 0.45-0.6 ms | local pockets, lit / dark fog, torch halos | L | yes (forward) |
| C froxel, discrete grid 160 x 90 x 64 (921k cells) | x12 the grid work | ~1.5-2.5 ms on iGPU; < 0.2 ms on RTX | same, sharper | L | yes |
| D screen march, half res, 16 steps | 8 M steps, 2 fetches each + upsample | 1.5-2.5 ms (+0.3) | sharp shafts *if* a shadow map existed | M-L | poorly (depth, particles, noise without TAA) |
| D quarter res, 12 steps | 1.6 M steps + upsample | 0.5-1.0 ms | noisy without TAA | M-L | poorly |
| E radial shafts, quarter res, 48 taps | 6 M fetches, only when sun / moon is near the view | 0.3-0.5 ms (0 otherwise) | classic god rays | S-M | yes (post, sky mask) |
| F shadow-map shafts | second terrain draw from the sun | 3-8 ms | best shafts | L | no |
| G light volume (128 x 64 x 128 R8G8 = 2 MiB, section updates) | 1-2 fetches per froxel | +0.02 ms GPU; CPU: 4 KiB upload per changed section | lighting in fog from the game's light | M | yes (feeds C) |
| G sun DDA in froxels, 24 steps | 74k x 24 = 1.8 M fetches | +0.15 ms (iGPU grid) | soft directional shafts | M | yes (feeds C) |

Key observation: **froxel cost scales with the grid, not the screen**. At a 64 x 36 x 32 grid the whole volumetric pipeline is about as
cheap as the analytic fog; the per-fragment apply (one trilinear fetch) is the dominant term in both, and it replaces A's ALU rather
than adding to it inside the grid's range.

## 4. Recommendation

1. **ATM-4 stays analytic (A)**, improved from the survey: the sun / moon in-scatter lobe with its own start distance; the near-horizontal
   series fallback; `max_opacity`; one 3D value-noise fetch at the ray mid point, scrolled by wind (as planned); and a **blue-noise dither
   of +-0.5 / 255 on the final colour** (64 x 64 R8 tile, fixed, no temporal): smooth haze gradients band on an 8-bit swapchain
   otherwise. Code in the shared `parts/fog.wgsl` (with LK-8's distance haze, one function). Default tier on every Vulkan GPU, iGPUs
   included: it costs about what LK's own fog costs.
2. **The real volumetric step is a small froxel grid (C) lit by the game's own light (G)**, not a screen-space march (D) and not a shadow
   map (F). Per frame: a compute pass fills a 64 x 36 x 32 (iGPU) or 128 x 72 x 64 (discrete) grid with exponential slices out to 96 /
   160 blocks: density = the profile's height fog + noise + up to 8 local pockets; light = sky light x the day / night sky brightness x
   fog colour + block light x the pack's block colour (+ the sun term below); then the energy-conserving front-to-back integration; the
   forward shaders fetch `(scatter, T)` by (screen uv, view depth). Past the grid's range the analytic fog (A) continues from the last
   slice's transmittance, so there is no seam and no finite-range wall (Godot's limitation). Particles and water are right because the
   lookup is forward (they compute their own depth); the Deep's dust is fogged like any particle.
3. **Temporal: self-contained and optional.** The grid keeps its own history (two 3D images, ping-pong), the froxel sample depth is
   jittered by a blue-noise / R2 sequence over 8 frames, 10 % new per frame, reprojected with last frame's view-projection, history
   rejected outside the grid or when the camera jumps (teleport, dimension change, F5). The camera is never jittered (no TAA). Held torches
   (`dyn_lights`) light fog only through block light already in the light volume, so no fast-moving lights reach the history. A "no
   temporal" mode (twice the slices, no jitter) for anyone who sees ghosting.
4. **Shafts: the voxel sun ray (G) inside the froxel pass**, on the discrete-GPU tier (High) and optional on iGPUs; not shadow maps.
   Screen-space radial shafts (E) only if the user wants shafts on the analytic tier as well (ATM-7, off by default).
5. **Quality ladder, auto by default** (user decision 4: on by default, off where too expensive). Setting `atmos_fog_quality`:
   `auto` / `off` / `simple` / `analytic` / `volume` / `volume_shafts`. `auto` picks by device type at start (integrated -> `analytic`,
   discrete -> `volume_shafts` once ATM-8 exists) and is then checked by a **one-time micro-bench** at the first world load of a GPU
   (fog shader over 4 full-screen quads + one froxel frame into an offscreen target, timed with GPU timestamps): over 0.8 ms for a tier
   -> one tier lower; the result is stored per GPU name, shown in the video settings ("Auto (Analytic)"), the player can override it.
   GL is always `simple`. With no pack, or a pack without fog, every tier is inert and the pictures are bit-identical to today.

Not recommended: D (depth pass + particle errors + needs TAA to look clean), F (shadow pass cost), B on its own (C at a small grid gives
B's flexibility plus local light for about the same cost; B's LUT idea survives as C's coarsest grid).

## 5. How it plugs into the pack format

The profile's `"fog"` block (plan section 3) keeps its fields; new optional groups (older readers ignore them; pack format stays 2):
| group | fields | tiers that use it |
|---|---|---|
| `scatter` | `sun` strength 0-4, `sun_exponent` 1-64, `sun_start` blocks, `moon` share 0-1, `color` (RGB or `sky`) | analytic, volume |
| `volume` | `light`: `sky` 0-1, `block` 0-1, `block_color` RGB, `ambient` 0-1 (floor so caves are not black); `anisotropy` -0.9..0.9 (Henyey-Greenstein / Schlick phase); `shafts` 0-1 | volume, volume_shafts |
| `pockets` (<= 8) | `shape` `box` / `sphere` / `layer`, bounds, `density`, `edge` blocks, `noise` share, `color`; `relative`: `world` or `biome` (only where the profile's biome is) | volume (analytic ignores them; the Studio shows "needs Volume quality") |

Blending at biome borders stays the plan's 2-profile weighted mix of uniforms; in the volume tier the per-froxel density can instead use
the biome of the froxel's cell (a 2D biome-id tile around the camera, the band cells for vertical biomes), so a swamp's mist stops at the
swamp border in space, not when the camera crosses it. Simple tier: `scatter.color` folds into the tint; `volume` and `pockets` ignored.
**The Deep:** a Deep band profile's fog goes through the same tiers; the void clamp still caps the far distance; the light volume makes
Deep fog black away from light and glowing around lava and torches, which the user should see in screenshots before it ships (it changes
the look the user likes only when a pack asks for fog in the Deep).

**Studio** (ATM-5): the Atmosphere page gets a quality drop-down in the 3D preview (preview what an iGPU player sees), the pocket editor
(gizmo boxes / spheres in the 3D view), and the sun-lobe / light sliders. `studio_scene.wgsl` uses the same `parts/fog.wgsl`.

## 6. Slice plan (replaces ATM-4, ATM-7, ATM-8 of the plan)

| id | slice | size | tests |
|---|---|---|---|
| ATM-4a | `parts/fog.wgsl` analytic tier: height fog + series fallback + sun / moon lobe + noise fetch + blue-noise dither; wired into terrain, particle, emu (sky, clouds, entities), LOD; `scatter` group in the format; `atmos_fog_quality` setting (`auto` by device type only); GPU ms table (RTX) and the one-click bench build for the user's iGPU | M | CPU mirror of the integral vs numeric integration (incl. the near-horizontal fallback); uniforms off = shaders' output bit-identical (screens); dither is a fixed pattern (same frame twice = same bytes) |
| ATM-4b | `auto` micro-bench + per-GPU result + "Auto (tier)" in settings | S | the tier choice from fake timings; override wins; GL always simple |
| ATM-8a | Spike: froxel grid compute (medium from height fog + noise, ambient light only), integration, forward apply, analytic continuation past the grid; no temporal | M | GPU ms on RTX and the iGPU -> go / no-go; inside-grid result vs the analytic tier for a pocket-free profile (close match) |
| ATM-8b | Light volume (G): 128 x 64 x 128 sky + block light around the camera, toroidal, section uploads (relit values when `client_relight` is on); `volume.light`, `pockets`, `anisotropy`, per-froxel biome | M-L | volume = the client's light values at sampled cells; upload only on change; pockets' bounds |
| ATM-8c | Temporal history (jitter, reprojection, rejection on jumps) + "no temporal" mode | S-M | static camera converges to the no-temporal result; a teleport clears the history |
| ATM-8d | Occupancy volume + sun DDA = shafts (`volume_shafts`) | M | DDA vs a CPU reference on fixed scenes; GPU ms |
| ATM-7 | Only if wanted: screen-space radial shafts (E) for the analytic tier | S-M | off = identical; fades to 0 when the sun leaves the view |

Order: ATM-4a -> ATM-4b -> user screenshots + iGPU numbers -> (user decision) ATM-8a spike -> 8b -> 8c -> 8d; ATM-7 only on request.

## 7. Sources and licences (ideas only; nothing copied)

| source | what we take | licence |
|---|---|---|
| Wenzel, "Real-time atmospheric effects in games" (Crytek, GDC / SIGGRAPH 2006) | analytic height-fog integral | talk; ideas |
| UE Exponential Height Fog and SkyAtmosphere docs (dev.epicgames.com) | directional in-scatter lobe, start distance, AP-LUT settings | docs; ideas |
| Hillaire 2020 + github.com/sebh/UnrealEngineSkyAtmosphere | 32^3 aerial-perspective LUT | paper; code MIT (not used) |
| Filament fog options (google/filament) | height falloff, in-scattering start / size, fog colour from sky | Apache-2.0 (not used) |
| FlaxEngine `ExponentialHeightFog.hlsl` | series fallback when the ray is near flat, min-opacity clamp | Flax Engine licence (source-available, not open source): ideas only |
| Wronski, SIGGRAPH 2014 (advances.realtimerendering.com/s2014) | froxel pipeline, exponential slices | talk; ideas |
| Hillaire, SIGGRAPH 2015 Frostbite course | energy-conserving integration, temporal froxel history | talk; ideas |
| Godot 4 volumetric fog docs (docs.godotengine.org) | grid / slice knobs, temporal amount vs ghosting, finite range | docs CC BY 3.0; engine MIT (not used) |
| Bevy volumetric fog / FogVolume (bevy_pbr, bevy_light) | screen-space march + shadow map, density textures, fog volumes | MIT OR Apache-2.0 (not used) |
| Arm, "Clustered volumetric fog" (developer.arm.com) | 1/16-res fog, blue-noise jitter per frame, blur vs bilateral upsample | article; ideas |
| Kovalovs, "Volumetric effects of The Last of Us Part II" (SIGGRAPH 2020) | low-res froxels + temporal on console budgets | talk; ideas |
| Mitchell, GPU Gems 3 ch. 13 (developer.nvidia.com/gpugems) | radial-blur light shafts | book; ideas |
| tcantenot gist (gist.github.com/tcantenot) | edge-gated bilateral upsample | no licence stated: ideas only |
| Handmade Network "fast cloudscape through noise and reprojection" | jittered start + noise over time | blog; ideas |
| Complementary Reimagined / Unbound | look reference for VL and fog | Complementary License Agreement (custom, restrictive): ideas only, never code |
| BSL Shaders | look reference | custom licence (not checked in this survey): ideas only |
| Rethinking Voxels, Bliss, Ebin, iris-coloured-lights | voxel floodfill light, voxel ray occlusion | custom / GPLv3 (coloured-lights): ideas only |

Not fetched this session (cited from the talks' known content; to verify if a number matters): the AC4 grid size and ms, Frostbite's tile
size. The Wronski PDF and the Frostbite page did not load as text.

## 8. Open decisions for the user (recommendation first)

1. **ATM-4 extras**: the sun / moon glow lobe in the haze and the anti-banding dither: **both** (cheap, packs opt in to the lobe); or
   plain height fog only.
2. **Default tier on integrated GPUs**: **Auto = analytic, checked by a one-time micro-bench** (drops to simple if it measures slow);
   or always simple on iGPUs.
3. **Real volumetrics (froxel grid lit by the game's sky / block light)**: **spike it (ATM-8a) right after ATM-4's screenshots and GPU
   numbers** (go / no-go on the iGPU ms); or stay analytic only.
4. **Light shafts**: **voxel sun rays inside the froxel grid, High tier, default on discrete GPUs only**; or screen-space radial god rays
   (any tier, only with the sun in view); or none.
5. **Temporal smoothing of the froxel grid**: **on, with a "no temporal" option** (smoother, slight trails on fast fog changes); or never
   temporal (more slices instead).
6. **Fog in the Deep with the volume tier**: when a Deep profile has fog, fog away from light is **dark (lit by the game's light)**, with
   torches and lava glowing through it; or keep the Deep's fog colour as today and add only density.
7. **Local fog pockets** (boxes / spheres / layers in a profile, volume tier only): **yes, up to 8 per profile**; or biome-wide fog only.

## 9. User decisions (2026-11-10)

1. ATM-4 extras: **both** (sun/moon glow lobe + anti-banding dither).
2. iGPU tier: **auto by micro-bench** - user: "Micro bench for many features would be good" -> a shared one-time GPU micro-bench
   that picks tiers for several features (fog, and other costly graphics options), not a fog-only bench.
3. Real volumetrics: **spike ATM-8a** after ATM-4's screenshots and GPU numbers (go / no-go on iGPU ms).
4. Light shafts: **voxel sun rays in the froxel grid**, High tier, default on discrete GPUs only.
5. Temporal smoothing: **"whichever gives the best look"** - choose by side-by-side shots in ATM-8, keep a "no temporal" option.
6. Deep fog with the volume tier: **dark, lit by the game's light** (torches / lava glow through it); void dust stays.
7. Fog pockets: **yes, up to 8 per profile, off by default** for biomes not made for them (a profile turns them on).
8. Update (user, same day): **all graphics features are off by default**; atmosphere, volumes and light shafts start off, and once
   turned on their quality is Auto (micro-bench). Supersedes the "default on discrete GPUs" in decision 4.
