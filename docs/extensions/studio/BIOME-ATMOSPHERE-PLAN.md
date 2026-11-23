# Biome atmosphere: custom particles and fast volumetrics per biome - plan (2026-11-10)

User, 2026-11-10: "what would be interesting in the world studio would be a way to create custom particles or even fast volumetric
systems per biome". Plan only: no engine code yet. Short name **ATM**. Builds on the content packs (`PLAN.md` 2, ST-3) and the
vertical biomes (`../worldgen/PLAN.md` 4). Rules that shape it: a world without an atmosphere pack draws the same picture as today
(bit for bit); every visual is behind a setting; weak iGPUs are the target; the Deep's dust and eased fog stay exactly as they are.

## 1. What exists (read 2026-11-10)

**Particles** (`crates/client/src/particles/`). `ParticleManager` (`mod.rs`) is vanilla's `EffectRenderer`: 4 layers (0 `particles.png`,
1 blocks atlas, 2 items, 3 lit, drawn after the entities), at most `MAX_PER_LAYER` = 4000 each, the oldest dropped at the cap. Ticked at
20 Hz, drawn interpolated. Sources: `events.rs` (world events, entity statuses), `display.rs` (`random_display_ticks`: 1000 random cells
within 16 blocks of the player per tick, each block's `randomDisplayTick`), `rain.rs`, `fireworks.rs`. Draws come from the manager's own
`JavaRandom` plus `wrnd` for the display ticks (vanilla order; tests pin it). `try_make` maps a vanilla name to a kind (`kinds.rs`).
Drawing goes through `sink::ParticleSink`: GL = the vanilla tesselator path, Vulkan (`vk_sink.rs` -> `render-vk/src/particles`) = one
instanced draw per layer of 44-byte records (pos, half size, uv rect, colour, light, shape), 5 texture slots (`Sheet`, `Blocks`, `Items`,
`Explosion`, `Footprint`); `particle.wgsl` does texture x colour x lightmap, alpha test, fog. Extensions already there: culling
(`particle_culling`), per-group amounts (`particle_amount_*`, VK-P), `far_block_particles`, `potion_particles`, `particle_path`.

**Fog.** `Game::setup_fog` (`game.rs` ~3792) is `GameRenderer.setupFog`: blindness, water/lava EXP fog, else linear render-distance fog
with the void clamp near the world bottom, then `depth_fog::fog_far` (EXT-DEPTHFOG) and `fog_scale` (VK-D). `fog_options.rs` (VK-FOG):
`fog_mode=vanilla|preset|curve`; the curve (16 points, `render-vk/src/fog_curve.rs`) is evaluated per fragment in `terrain.wgsl`,
`particle.wgsl`, `emu.wgsl` (Vulkan only; GL draws it as vanilla). Fog colour: `sky.rs` (`fog_color`), with WG-F4's per-biome fog base
colour for custom and band biomes (`ClientBand.fog`); vanilla biomes give none. No biome blending of sky/fog colour (as 1.6.4).

**The Deep** (must stay). `display.rs`: in a world with a Deep, `nextInt(8) > y` holds in every air cell below y 0, so every Deep air
cell can spawn `depthsuspend` (vanilla's aura particle; user 2026-11-10: "I specifically like the void dust down there").
`depth_fog.rs`: DEEP-FOG-EDGE eases vanilla's void clamp (`min(far, 100 v^2)`) over `EASE_BLOCKS` = 12 blocks and `EASE_SECS` = 1.5 s;
the colour darkening by depth is untouched. `deep_view` setting / `MC_DEEP_VIEW`.

**Biome data on the client.** Column biome bytes come with the chunk. `MCRS|Biomes` v2 (`mc-net/src/biome_channel.rs`) sends the custom
and band biome definitions (id, name, title, climate, flags, grass/foliage/water/sky/fog colours) and the band cells (64 ids per
section, 4x4x4); `mc_core::client_bands` holds them, `World::band_id_at` / `biome_for_id` resolve them. Regions (`regions.rs`) only
replace the biome map: the client sees their interior biomes, not the region. Content packs (`.mcsp`) reach our clients over
`MCRS|Content` (cached by sha256, 32 MiB cap); `mc_content::pack::classify` gives each entry its section and size limit (unknown
entries: 1 MiB, kept). `content_entities.rs` shows the pattern: a registry filled from the join sync, empty = vanilla path.

**Studio.** `vk3d.rs` + `render-vk/src/studio` draw the 3D test bed; `studio_scene.wgsl` has a smoothstep haze toward the sky colour
(`look.fog`). Reusable widgets: `gradient.rs` (colour bands), `curve_ui.rs` (curves), `flythrough.rs` (camera paths).

## 2. Custom particles per biome

**Pack entries** (new sections in `classify`, pack format stays 2: older readers keep them as unknown):
- `particles/<name>.json` (32 KiB): one emitter. `textures/particle/<name>.png` (64 KiB, 1 MiB per pack): a horizontal strip of 1-16
  square frames, 8-32 px. A sprite may instead name a vanilla `particles.png` frame (`"sprite": "vanilla:0"`, the frame `depthsuspend` uses).
- `atmosphere/<name>.json` (64 KiB): a profile = where it applies + its emitters + its fog volume (section 3).

**Emitter fields** (all optional with defaults; units in the Studio tooltips):
| group | fields |
|---|---|
| look | `sprite`, `frames` (`random` fixed per particle, or `over_life` with fps), `size` [min,max] blocks (max 1.0), `size_over_life` curve (<= 4 keys), `color_over_life` gradient RGBA (<= 4 keys), `tint` (`none`, `biome_grass`, `biome_foliage`, `biome_water`, `biome_fog`), `blend` (`alpha`, `additive`), `emissive` (full-bright lightmap, as vanilla's lit layer) |
| life | `lifetime` [min,max] ticks (<= 600), `fade_in` / `fade_out` ticks |
| spawn | `rate` per second at full weight, `area`: `air` (random air cells in `radius` <= 32 around the camera, as `randomDisplayTick`), `surface` (top of the column via the heightmap, + `offset`), `ceiling` (air cell with a solid block <= 4 above: spores, drips), `water` (water cells), `leaves` (under leaf blocks: falling leaves), `sky` (a slab `height` above the camera: flurries, ash fall); `light` [min,max] of the cell (sky/block) |
| motion | `velocity` [min,max] xyz, `gravity` (blocks/tick^2), `drag` (per tick multiplier, vanilla's 0.98 style), `wind` (share of the shared wind vector), `turbulence` {strength, scale, speed} (3D value noise gradient, CPU), `spin`, `collide`: `none` / `die` (cell test, cheap) |
| when | `time` (`any`, `day`, `night`, `dusk_dawn`), `weather` (`any`, `clear`, `rain`, `thunder`, `snow` = rain where the biome is cold), `y` [min,max] absolute, `depth_below_surface` [min,max], `dimension` |

**Attachment.** A profile lists `biomes` by name: vanilla names (`swamp`), custom ones (`pack:name`), band biomes (the Deep's included).
Names resolve to ids through the world's biome registry at join; an unknown name is a warning, not an error. The camera's biome (band
cell first, then column) picks the profile for the fog; each spawn cell's biome decides whether that emitter may spawn there, so a spore
band above a swamp spawns only inside its cells. Regions attach by their interior biomes (the Studio expands a region pick into its
biome list; decision 2). Blending at borders: each profile's weight = its share of a 5 x 5 grid of 4-block cells around the camera,
eased over 1 s (the `depth_fog::ease_step` idea); an emitter's rate is scaled by the weight, at most 2 profiles at once.

**Sync.** None new: the entries ride in the `.mcsp` over `MCRS|Content`, cached by hash. Single player takes the same pack load. The
simulation is client-only and seeded per client (like vanilla's ambient particles); players see similar, not identical, particles.

**Engine.** The simulation lives in `mc-content::atmos` (pure data + sim over a small `AtmosWorld` trait: block, biome, light, height
at a cell) so the client and the Studio preview run the same code. On the client: a fifth layer `Content` in `ParticleManager`, its own
cap and its own `SplitMix64`/`JavaRandom` instance. **Nothing of vanilla is drawn from**: `wrnd` and the manager's Random keep their
sequences, the 4 vanilla layers keep their 4000 caps and oldest-first drop, `random_display_ticks` (and so the Deep's `depthsuspend`) is
not touched. Sprites are packed at join into one content atlas (512 x 512 RGBA8, mips off): a GL texture and a new Vulkan
`TextureSlot::Content`; the existing instance format, sink and `particle.wgsl` draw them (additive blend = a second pipeline state).

**Hard budget** (setting `atmos_particles`: Off / Low / Medium / High): alive 0 / 512 / 1024 / 2048; spawns per tick (all emitters)
0 / 16 / 32 / 64; active emitters <= 8; at the cap new spawns are refused (not oldest-dropped, so no popping). Fill guard: a particle's
projected size is capped (half size <= 0.5 block) and additive sprites count double toward the alive cap. CPU guard: the sim tick is
timed; over 0.25 ms the spawn rate is scaled down for the next second (an extension, so adaptive is allowed; logged in F3).

## 3. Fast volumetrics per biome

**Profile fog block** (`"fog": {...}` in `atmosphere/<name>.json`): `color` (RGB, or `biome_fog`), `density` (per block at the base),
`base_y` and `falloff` (exponential height falloff: density x exp(-falloff x (y - base_y)); falloff 0 = uniform haze), `start` (blocks
of clear air before the haze), `noise` {amount 0-1, scale blocks, speed blocks/s, wind share}, `sky_tint` 0-1 (how far the sky's
horizon takes the haze colour), `when` (same conditions as emitters, with a fade time), `max_opacity` (never fully opaque, default 0.9).

**Tier Simple (both renderers; the GL fallback).** Per frame on the CPU: the blended profile turns into a fog colour tint and a far
distance multiplier on the existing linear fog (and the sky's fog colour). No shader change; GL's fixed-function fog draws it.

**Tier Full (Vulkan).** One shared WGSL part `parts/atmos.wgsl`, called where `fog_curve_amount` is called today (terrain, particle,
emu, LOD, sky): closed-form optical depth of the exponential height fog along the camera->fragment ray
(`d0 * L * (e^{-f(ya-b)} - e^{-f(yb-b)}) / (f (yb - ya))`, the uniform case when `|yb - ya|` is tiny), modulated by one sample of a
tileable 32^3 R8 value-noise 3D texture at the ray's mid point, scrolled by time and wind; transmittance `T = exp(-tau)`, clamped by
`max_opacity`. About 25 ALU + 1 texture fetch per fragment, no extra pass, no depth read, so translucent water and particles are fogged
correctly (a full-screen post pass on depth would mis-fog particles, which write no depth). Sky fragments use the ray to the fog end
(upward rays converge when falloff > 0). Light shafts are **not** in this tier: we have no shadow map; screen-space shafts are slice
ATM-7, optional. A froxel grid (local fog pockets, torch halos) is ATM-8, only if the user asks after seeing ATM-4.

**Composition** (fixed order, both tiers): fragment colour -> atmosphere `mix(haze, c, T)` -> vanilla/curve fog `mix(fog, c', k)`.
The vanilla fog, the fog curve, `depth_fog`, `fog_scale`, blindness, water/lava fog are computed as today and applied after; inside a
liquid or under blindness the atmosphere is off. **The Deep:** the void clamp (eased by DEEP-FOG-EDGE) stays the limit
(`far = min(void_eased, profile far)`), the depth darkening of the colour is applied after the tint, and a Deep band profile can only
add on top of the vanilla dust and fog (decision 6). With no profile at the camera the uniforms say "off" and the shader skips the part.

## 4. Studio side

New Content page **Atmosphere** (beside Entities / Spawns / Loot): a list of profiles and emitters; editors with units, tooltips,
reset, the `gradient.rs` colour-over-life bar, `curve_ui.rs` size curve, sprite import (PNG strip, checked size, frames preview) or a
vanilla frame picker; biome / band / region picker (regions expand to their biomes, shown as such). **Live preview** in the 3D view:
the same `mc-content::atmos` sim over the test bed's blocks and biomes, drawn by the `render-vk` particle pipeline with the Studio camera;
fog through the same `atmos.wgsl` in `studio_scene.wgsl` (replaces the Studio haze while a profile is previewed). Time-of-day and
weather sliders, a "particles alive / budget" readout, a fly-through across a biome border to check blending. **Presets** (data
shipped in `mc-content`, copied into the pack on use; none applied to any biome by default): "Deep dust" (the vanilla aura sprite and
motion of `depthsuspend`, for other biomes), "spore forest" (green-white motes rising slowly, additive, night glow), "ash wasteland"
(grey flakes falling + low brown haze), "snow flurry" (sky-area flakes with wind, cold biomes, any weather), "swamp mist" (dense low
height fog, falloff 0.25, slow noise, few drifting motes), "falling leaves" (leaves area, foliage tint). Import / export: the pack's
`particles/`, `atmosphere/`, `textures/particle/` entries; Export Pack / Apply / Publish as for the other content; live apply to a
running world is ATM-6.

## 5. Performance budget and measurement

Targets (GPU ms from the Vulkan timestamps of `gpu_timer.rs`, `MC_GFX_BENCH` runs, RD 12/16/24/32 tables per the perf rules):
| item | RTX (measure) | weak iGPU (estimate, UHD 620 class, 1080p) |
|---|---|---|
| Content particles, Medium (1024 small sprites) | < 0.05 ms | ~0.3 ms (fill-bound; 0.6 ms at High) |
| Fog Simple | 0 (uniforms only) | 0 |
| Fog Full (atmos.wgsl in every fogged fragment, ~2x overdraw) | < 0.05 ms | ~0.3-0.5 ms |
| CPU sim, High (2048 alive, turbulence on) | < 0.25 ms per tick, capped by the guard | same CPU |
Estimate basis: ~4 M fragments x ~30 ops / ~400 GFLOPS; particle fill at ~1-3 % of the screen per 1000 sprites. Measurement: a bench
world with a pack of the six presets, fixed camera paths across two borders and into the Deep; on/off A/B of each setting interleaved;
counts (alive, refused, guard scale) in F3 and `MC_GFX_BENCH`. Gate: with no pack (and with the settings at any value) the screenshot
set is bit-identical to before; with a pack, side-by-side screenshots + GPU ms for the user. A real iGPU run if one is available (decision 8).

## 6. Slices, tests, open decisions

| id | slice | size | tests |
|---|---|---|---|
| ATM-1 | Format + validation (`particles/`, `atmosphere/`, `textures/particle/` in `classify`), `mc-content::atmos` sim core (own RNG, budget, conditions, blend weights), the six presets as data | M | pack round trip; limits refused; sim determinism for a seed; budget caps; blend weights sum to 1 |
| ATM-2 | Client particles: `Content` layer, content atlas (GL + Vulkan slot), additive state, spawn areas over the real world (band cells), settings `biome_atmosphere` + `atmos_particles` | M | vanilla Random sequences and the 4 layers unchanged with a pack loaded; no pack = existing particle tests + screenshots identical; caps hold |
| ATM-3 | Fog Simple (both renderers): tint + far multiplier + sky tint, 2-profile blend with ease, composition with depth fog / the Deep, setting `atmos_fog` | M | blend math; Deep far never above the void clamp; no profile = fog values bit-identical |
| ATM-4 | Fog Full (Vulkan): `parts/atmos.wgsl` in terrain / particle / emu / LOD / sky, 3D noise texture, GL falls back to Simple; GPU ms table | M | CPU mirror of the shader integral vs numeric integration; uniforms "off" = shaders' output unchanged (screens) |
| ATM-5 | Studio Atmosphere page: editors, sprite import, presets, biome / region picker, 3D preview with the shared sim and `atmos.wgsl`, time / weather sliders, export | L | preview sim = client sim for one seed and scene; export round trip |
| ATM-6 | Live apply from the Studio to a running world / server (re-offer the changed pack, clients swap the registry) | S | a re-offer replaces profiles without a rejoin |
| ATM-7 | Optional: screen-space light shafts (Vulkan, quarter res, radial blur from the sun / moon masked by sky depth), off by default | M | off = identical; GPU ms on RTX + estimate |
| ATM-8 | Only on request: low-res froxel volumes (local fog pockets, lights in fog) | L | spike first: GPU ms go / no-go |

Order: ATM-1 -> ATM-2 -> ATM-3 -> ATM-5 (the user can build atmospheres now) -> ATM-4 -> user build with screenshots -> ATM-6, ATM-7.

**Open decisions for the user (recommendation first):**
1. Master switch `biome_atmosphere`: **on** by default (it does nothing without a pack, so the picture stays vanilla), or off.
2. Attachment: **biomes (column and band) by name, regions expanded to their biomes in the Studio**; or real region ids sent to clients (+M, a region map on the client).
3. Fog tier on Vulkan when a pack asks for fog: **Full** (height fog + noise), or Simple everywhere.
4. Particle quality default: **Medium** (1024 alive, 32 spawns/tick); Low 512, High 2048, Off.
5. Vanilla biomes: **no built-in profiles** (presets only in the Studio, added to a pack by you); or ship a default "atmosphere pack" for vanilla biomes, off by default.
6. The Deep: **the vanilla `depthsuspend` dust and the eased fog stay untouched; Deep profiles only add on top**; or let a pack replace the Deep dust.
7. Light shafts / froxels: **after ATM-4, from its screenshots and GPU ms**; or now.
8. A weak-iGPU measurement: **estimate from the RTX numbers + one run on a real iGPU machine if you have one** (the build-gate PC has none); or estimates only.
9. Sprites: **pack PNG strips + vanilla `particles.png` frames**; or vanilla frames only in the first slice.
10. Particle randomness in multiplayer: **client-side per client** (as vanilla ambient particles); or synced seeds (identical particles for all players, more traffic, little gain).

## 7. User decisions (2026-11-10, questionnaire)
1. `biome_atmosphere` master switch: **on** by default (inert without a pack).
2. Attach by **biome name** (vertical biomes too); a region expands to its biomes. No region ids sent.
3. **Full fog on Vulkan** when a pack asks for fog; OpenGL gets Simple.
4. Particle quality: **on by default, but off where it is too expensive for weaker systems** (user: "You can figure that out"): pick the default from the detected GPU / a quick measured budget - Medium on capable GPUs, Low or Off on weak integrated GPUs; the player can always change it.
5. **No built-in atmospheres** for vanilla biomes; presets only in World Studio.
6. In the Deep a pack **may replace the void dust** (the default dust and eased fog stay exactly as today when no pack replaces them; see memory deep-look-keep).
7. Light shafts / froxel volumes: decide **after ATM-4's GPU numbers**.
8. Weak-GPU numbers: **RTX estimate plus a real run on the user's integrated-graphics machine** (prepare a one-click bench build for it).
9. Sprites: **pack PNG strips plus vanilla particles.png frames**.
10. Particle randomness: **separate per client** (no synced seeds).
11. (User 2026-11-10) Before ATM-4 (and ATM-7/8): research open-source cheap volumetric techniques online and pick the best fit for weak iGPUs (e.g. analytic exponential height fog with noise, low-res froxel/clustered volumes with temporal reprojection, ray-marched fog at quarter resolution with blue-noise jitter + bilateral upsample, Shadertoy-style tricks, shader packs' fog for Minecraft such as Complementary/BSL/Iris ideas, engine write-ups (Frostbite, UE, Godot volumetric fog, Bevy)); record sources and their licences in docs/research/, take ideas only unless the code is permissively licensed and the licence is kept.
    **Done 2026-11-10: `VOLUMETRICS-RESEARCH.md`** (survey, iGPU costs, sources + licences in its section 7). It refines ATM-4 (analytic +
    sun lobe + dither, `auto` quality tier) and replaces ATM-7 / ATM-8 with ATM-8a..d (small froxel grid lit by the game's own sky / block
    light, voxel sun rays); its section 8 holds the new user decisions.
12. (User 2026-11-21, answers to ATM-5's questions) **The Studio test-bed lighting follows the Time slider** (darker at dusk and night, like the game's sky: the
    terrain, far field, sky and haze take the game's night blue). **The preview's particles are drawn by a GPU pass now** (the game's `ParticlePass` in a forward-depth mode
    over the Studio's scene), not painted by egui. **"Add from preset" stays empty**: a preset is copied in with no biomes attached (decision 5 stands). Done in ATM-5
    (`docs/decisions/pending/atm-5.md`).
13. (User 2026-11-21, fog) **"Most opaque" (`fog.max_opacity`) is the maximum fog thickness**: 0.2 = an always see-through haze, 1.0 = the haze can fully hide distant land. **The
    distance is set by the Density, not by this.** Done in STUDIO-ATM-FIX (`docs/decisions/pending/studio-atm-fix.md`): `simple_tier` puts the fog end where the optical depth
    reaches 3 (`start + 3 / density`) and caps the haze share at `max_opacity`; the game's linear fog hides what lies past its end, so a low cap also keeps the end near the game's own.
14. (2026-11-23) **ATM-6 done: live apply.** The Studio's Publish re-offers the changed pack to every client in the game (no rejoin, no kick; an older client keeps its 
    profiles); an unchanged atmosphere is a no-op on the client; the last pack removed sends an empty offer that clears the atmosphere. `docs/decisions/pending/atm-6.md`.
