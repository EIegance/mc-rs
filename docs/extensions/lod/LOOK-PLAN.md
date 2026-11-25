# LOD look plan (QUEUE `LOD-LOOK`, 2026-11-10)

User 2026-11-10: "All the LOD's look bad right now". Roadmap: after perf, "create the best looking LODs possible". Goal: distant terrain that reads as the
same Minecraft as the real chunks beside it (vanilla 1.6.4 look: fancy graphics, smooth lighting max, biome blend), with no visible seam, on Vulkan only
(GL keeps the far ring, vanilla). Docs only; slices in section 5, user decisions in section 6. Inputs: `PLAN.md` (sections 5, 13), `docs/decisions/pending/lod-l1.md`,
`lod-ring.md`, `lod-server-cache.md`, `gp8-mesh-shader.md`, `crates/mc-lod/src/{mesh,mip}.rs`, `crates/client/src/{lod_tables,lod_render}.rs`,
`crates/render-vk/shaders/lod.wgsl`, `crates/render-vk/src/lod/mod.rs`, the seam shots `U:/mcwt/reports/lod-ring-2/` (+ `zoom/`).

## 1. Diagnosis (what the shots show, and why)

Seen in `lod-ring-2/zoom` (top = real chunks, bottom = ring N = 8 with LOD beyond): jungle/oak canopies become solid flat-green blobs, spruce turns
near-black masses, plains are a flat olive sheet without speckle, desert hills lose all texture and their terrace shading, grass hillsides read brown, a dark
line runs along the far water edge. Causes, by file:

| # | symptom | cause in our code |
|---|---|---|
| D1 | flat tile colours, no texture detail | `lod.wgsl` `fs_main`: `textureLoad` level 0, then `mix(texel, avg, (rate - 1) * 0.5)`: fully the tile average at 3 texels a pixel. At the N = 8 seam a block is ~6 px at 1080p (rate ~2.7), so the LOD is already ~85 % flat where the real chunks (vanilla: no mipmaps, `mipmap_levels` 0, point sampled) still sparkle with texel contrast. No mip chain exists for the LOD. |
| D2 | leaves lose cut-outs, canopies solid and darker | same shader: cut-out alpha is faded to 1 with `rate`; `lod_tables::average` averages only texels with alpha >= 128, so the solid blob has the leaf colour without the background showing through (vanilla fancy leaves: ~40 % holes). Spruce (fixed tint 0x619961, dark texture) becomes black. At L >= 1 the mip rule (`mip.rs` `reduce_group`) keeps leaves for a group with any leaf voxel: canopies grow solid and fat. |
| D3 | flatter shading, mountains without depth | no smooth lighting / AO at all (vanilla default `ambientOcclusion = 2`, `GameOptions.java:42`): one light value per quad (the single voxel in front, `mesh.rs` `mesh_section`), so terrace steps, inner corners and the forest floor lose their darkening; greedy quads spread one value over many blocks. Mips keep the *max* light of a group (`mip.rs`), brightening shaded spots further. |
| D4 | hillsides brown, plains plain | `lod_tables::tint_kind`: grass is tinted on the top only, the fancy side overlay is dropped; `mesh.rs`: plants (tall grass, flowers, ferns) have no faces at any level (the PLAN's "tinted top at L0" was never built), so the ground loses the speckle vanilla's tall grass gives. |
| D5 | hard biome borders, more quads | the tint is per voxel biome (`tints[biome * 8 + kind]`), no blend; vanilla averages 3 x 3 columns (`GrassBlock.getColorTint`, our `biome_blend` setting widens it); mips take the most frequent biome. The biome also splits greedy merges of tinted faces. |
| D6 | water darker / banded far away | `lod_tables::average` returns alpha 255 for every tile: as `rate` passes 1..3 the water's texel alpha (~0.7) is replaced by 1.0, so far water gets more opaque and darker in a band; the same for any translucent tile. |
| D7 | dark streaks on water / shore | (ranked hypotheses, LK-0 confirms with debug views) (a) the water pipeline (`lod/mod.rs` ~785) has `cull NONE`, no depth write, sorts per section only: side and back faces seen through a top face blend twice; (b) an absent neighbour section counts as open (`mesh.rs` `OPEN_LIGHT`): water gets walls at the edge of what is ingested, drawn through the surface as lines; (c) water tops at L >= 1 sit at the voxel top (sea level water reaches 64.0, vanilla 62.89; `FLAG_WATER_TOP` is level 0 only and only with the ring on): a step and shore overlap at every L0/L1 border; (d) sand under shallow water is lit by the water voxel (sky 12, 9 ...) with flat light, no smooth gradient. |
| D8 | seam visible | hard switch at the cover mask (one bit a column), no crossfade; L4 left the refine fade-in and `lod_fade` undone; level borders have no skirts: a fine section hides faces against a same-level neighbour that is not drawn (a coarser node is), so quantized heights leave slits; the fog curve mode (`fog.x == 4`) is drawn linear. All of D1-D6 also change at the seam at once. |

## 2. Techniques (each fixes a D; all keep vanilla's look as the target, none adds a non-vanilla effect unless marked "extra")

**T1 Mip-correct block textures (D1, D6).** A separate LOD texture array, one layer per atlas sprite (16 x 16 in vanilla, the sprite's size in packs),
`REPEAT`, full mip chain built on the CPU: gamma-correct box filter for colour, alpha mips that *preserve coverage* at the cut-out reference (Castano's
alpha-mip method: scale each level's alpha so the fraction above 0.1 equals level 0's). The shader samples it with `textureGrad` from the world-space
`uvb` derivatives (no bleeding: each tile wraps in its own layer, unlike the atlas). Matching the real chunks: with `mipmap_levels` 0 (vanilla) the
fragment point-samples level 0 up to `rate` 2 (exactly what the real chunks show near the seam) and goes to the mip only beyond, with an optional
contrast keep (scale the deviation from the tile mean so 8 x 8 luminance variance matches level 0's, tuned by the LK-0 metrics); with mipmaps on it follows
the terrain's own mip / anisotropy lanes (`terrain.wgsl` `atlas_color_g`). Average alpha becomes the tile's real mean alpha (water stays 0.7, D6).
Animated tiles (water, lava, fire): their layer is re-uploaded with the current frame (a handful of layers a tick). Sources: standard mip practice; idea of
textured LODs from Voxy (ideas only).

**T2 Foliage that stays see-through (D2).** (a) Hashed alpha testing (Wyman & McGuire 2017): the cut-out test compares the coverage-preserving mip alpha
with a hash of the *world-space texel* (block x, y, z, texel u, v, level), not of the pixel: holes stay put under motion, the mean coverage equals the
texture's, no sorting. With MSAA on, alpha-to-coverage instead (the terrain does that in F2). (b) Coverage at coarse levels: the mip stores how many of
the 8 children were leaves in the leaf voxel's meta bits 2-3 (decay flags, invisible) as a quartile; the shader multiplies coverage by it. Thin canopy
edges then thin out with distance like the real trees (Voxy's issue tracker shows leaves are its weak point too; this is our own fix). (c) Leaf average
over all texels for the lit colour (holes count as the background), not only opaque ones.

**T3 Smooth lighting and AO (D3).** Per resident section an occupancy bitmap with a 1-voxel apron (34^3 bits, 4.9 KB; built by the mesh job, which already
reads the six neighbours) in a storage buffer indexed by the section-table slot. The fragment shader evaluates vanilla's corner rule for its face (for each
of the 4 corners: both sides solid -> darkest, else 3 - count of the side/side/corner voxels) and interpolates by the fragment's position in the voxel,
so it is smooth like `renderStandardBlockWithAmbientOcclusion` without splitting greedy quads (the 0fps per-vertex AO needs merges by equal AO: 2-4x quads).
Strength follows the Smooth Lighting option (off = none, min, max). Light: the face light keeps the neighbour voxel's value; mips take the light of the
group's air voxels above the representative surface, not the max of all 8 (keeps forest floors and overhangs dark). Smooth *light* interpolation (4-voxel
light averages) needs a light grid (19 KB a section): only L0/L1 near the seam, later, if LK-0 metrics still show steps.

**T4 Grass sides and ground cover (D4).** Faces table gets an overlay tile: grass sides draw the side tile plus the biome-tinted `grass_side_overlay` (fancy
graphics) on the top block row of the voxel only; lower rows of a coarse voxel use the dirt tile (a 4-block voxel side shows one fringe, as the real hill
does). Plants: the L0 mesher sets quad flag bit 29 on a grass/sand/dirt top with a plant above; mips store plant cover (quartile) and kind (grass / flower)
in grass's unused meta; the shader mixes the top with the plant's coverage-weighted average colour (tall grass ~30 % of a top seen from above). No plant
geometry (cost), the colour statistics match.

**T5 Biome tint clipmap (D5).** CPU builds, per level, a 2D texture window (256 x 256 texels round the camera, a texel = one column at L0, 2^L blocks at L)
holding the blended grass / foliage / water colours from the columns' surface biomes, blended with the `biome_blend` radius (3 x 3 = vanilla). Toroidal
update when the window moves (geometry-clipmap layout, Losasso & Hoppe 2004). The shader samples it bilinearly in world xz: smooth borders like vanilla,
and the biome leaves the merge key (fewer quads, it pays for itself). Memory ~5 MB. The alpha channel holds T9's sky visibility.

**T6 Water (D6, D7).** Mean alpha from T1; back faces culled; an absent neighbour counts as water for water faces (no walls at the ingest edge; solids stay
open); one front-most surface (water quads are tops plus real drops; sides only against air of the same level, never double-blended); every still surface
lowered to 8/9 at L0 (ring or not); at L >= 1 the mip writes the water's fill height in 16ths of the voxel into the water meta and the vertex shader puts
the top there (sea level oceans at 62.89 at every level, no step at level borders, no shore overlap). Optional shallow tint from the floor depth (the
floor is in the depth buffer before the water pass): vanilla's look of see-through shallows at distance.

**T7 Seams and transitions (D8).** (a) Real <-> LOD: the cover mask becomes R8 (0 = LOD, 255 = real, between = a 1-chunk fade band at the ring edge); both
renderers draw the band and discard by the same screen-space blue-noise threshold (complementary dither, resolved by TAAU / SMAA when on); the real side
reuses the `chunk_fade_in` plumbing. (b) LOD refine fade-in (`lod_fade`, 0.5 s): keep the replaced node until the new one has dithered in (L4's open item).
(c) Level-border skirts: the mesher also emits, per section side, the faces it hid against its same-level neighbour (a skirt list, usually tiny); the GPU
walk sets a side flag when that neighbour's area is drawn at a coarser level and only then are the skirts drawn. (d) One shared `parts/fog.wgsl` for terrain
and LOD (curve mode exact; ATM-4's height fog plugs in there later).

**T8 Sky and fog.** LOD fog = the terrain's fog function on the same values, moved to the LOD distance (PLAN 5); Smooth Skies (L11) and ATM-4's fog own the
horizon. Extra (off by default): aerial perspective beyond vanilla's fog start (a slight desaturation and blend to the fog colour by distance), which DH and
shader packs use to make depth read; only if the user wants it after LK-0's shots.

**T9 Large-scale darkening (extra, off by default).** At L >= 2 the small darkenings vanish (one voxel = 4+ blocks). Sky visibility per column from the
clipmap heights (horizon angle over 8 directions out to 32 blocks, CPU, cached with T5): valleys, ravines and forest interiors darken a little, like the
sum of the vanilla AO / skylight they replace. Vanilla has no shadows: this is not a sun shadow and stays an option.

## 3. Scope and cost (Vulkan only; GL unchanged)

All in `lod.wgsl` / `render-vk/src/lod` / `mc-lod` / client tables; GL draws no LOD. Budget (PLAN 8): LOD pass <= 4 ms on a weak iGPU at 1080p; the look
work may add at most +0.8 ms there (+20 %) and +0.1 ms on the RTX 4060 Ti (LOD pass today 0.32-0.40 ms, `gp8-mesh-shader.md`). Estimates per fragment:
T1 one trilinear `textureGrad` (replaces a load + mix), T2 a hash (ALU), T3 4-8 bit reads from one 4.9 KB buffer, T5 one bilinear sample (and fewer quads),
T7 one mask read already there. Memory: tile array ~0.6 MB (vanilla), occupancy ~10 MB at 2000 sections, clipmap ~5 MB. Each slice is gated with
`gpu_gate.py` (GP-0's per-pass `lod` column, `--proxy 4k` as the weak-GPU stand-in) A/B before/after; over budget -> the piece drops to "Fast" quality only.
Formats: T2b, T4, T6 reuse invisible meta bits at L >= 1 (no voxel format change) but change mip content: bump the LOD format (`lod/version.txt`, client cache
version) so caches rebuild (they are caches).

## 4. Acceptance: screenshots and numbers at the same spots

New `tools/scripts/lod_look_shots.py` (grows from `lod_seam_shots.py`, same bench world, bgproc, no focus), noon, clear, clouds off, entities hidden:
- **Truth** T: `lod` off, render distance 32 (real chunks to 512 blocks). **Test** L: render distance 32, ring on, N = 4 (LOD from 64 blocks). A debug
  setting `lod_debug_level` forces the finest drawn level to L0 / L1 / L2 / L3 (a "level sweep"), so every level is compared with real chunks inside 512.
- Scenes: the 4 compass cameras + 6 fixed biome cameras on fixed seeds (jungle/forest, desert hills, ocean + beach, extreme hills, swamp border, snowy taiga),
  and a 9-frame pan per scene for shimmer.
- Masks: distance bands 64-128 / 128-256 / 256-512 (from a depth dump of the debug build) and classes (terrain / foliage / water / sky, from a debug ID view).
- Metrics per band and class: mean CIELAB dE of 8 x 8 px block means (colour, brightness, biome tint); 8 x 8 luminance std ratio L/T (texture detail, target
  0.8-1.25); SSIM at half size (structure, shading); sky-through-canopy fraction (cut-outs, within +-25 % of T); seam step = mean |dL| across the ring line
  against lines beside it; streak count (1-3 px dark lines in the water mask); temporal: mean |d| between pan frames in the LOD band <= T's.
- Noise floor: T against a rerun of T (leaf flicker, ~3 % pixels today); a metric passes at <= 1.5 x its floor. Baseline numbers of today's LOD go in LK-0.
- Output: `U:/mcwt/reports/lod-look/<slice>/` side-by-side contact sheet (T | L | heat) + `numbers.txt`. The user judges the sheet (`graphics-crossroads`);
  the numbers stop regressions between slices.
- Unit / headless (lavapipe on the VM): mesh and mip tests in `mc-lod`; `render-vk` headless scenes per technique (AO corners on a stair, leaf coverage,
  no double water layer, no slit at a level border, tint continuity across a biome edge).

## 5. Slices (builder, Vulkan; feature lane: own tests + `preland.py --quick`, screenshots by `lod_look_shots.py` on the PC GPU)

| id | what | size | tests / acceptance |
|---|---|---|---|
| LK-0 | Rig + diagnosis: `lod_debug` views (level colour, light only, face id, quad edges, AO), `lod_debug_level`, depth/ID dumps, `lod_look_shots.py` with metrics + noise floor; baseline numbers; confirm D7's cause | M | metric self-test on synthetic images; baseline sheet for the user |
| LK-1 | Water: real mean alpha, back-face cull, absent neighbour = water, L0 top always lowered, fill height in meta at L >= 1, format bump | S | mesh units (no walls, fill meta, levels agree on 62.89); streak count 0; water dE |
| LK-2 | Textures: LOD tile array with coverage-preserving mips, `textureGrad`, point band to rate 2 when mipmaps off, animated layers | M | mip coverage unit; std ratio 0.8-1.25 in all bands; pan shimmer <= T |
| LK-3 | Foliage: hashed alpha in texel space, A2C with MSAA, leaf fill quartile at mips, leaf average with holes | S-M | mip fill unit; canopy sky fraction within 25 %; pan shimmer <= T |
| LK-4 | Biome tint clipmap (with `biome_blend`), biome out of the merge key | M | blend == `GrassBlock` 3 x 3 on a known biome edge; quad count drops; tint dE |
| LK-5 | AO from occupancy buffers, follows Smooth Lighting; mip light from the surface's air | M | CPU mirror of the corner rule vs shader (headless); SSIM up in hills; GPU ms in budget |
| LK-6 | Grass side overlay (top row only), plant cover tint (L0 flag, meta at mips) | S-M | units for flags / meta; plains and hillside dE |
| LK-7 | Seams: R8 cover with dithered fade band (real side via `chunk_fade_in`), node refine fade-in, level skirts, shared fog include | M | headless no-slit scene; seam step <= floor; pans show no pop |
| LK-8 | Extras (off by default): aerial perspective, sky-visibility darkening; final tuning; user build with the contact sheets | S-M | off = byte-identical pictures; GPU ms |

Order: LK-0 -> LK-1 (the reported streaks, cheapest) -> LK-2 -> LK-3 -> LK-4 -> LK-5 -> LK-6 -> LK-7 -> LK-8. LK-2..LK-6 touch `lod.wgsl` each: one builder
at a time (no parallel shader conflicts). After LK-7, LOD-BALANCED (quality px) is judged again with these pictures.

## 6. Decisions for the user (recommendation first)

1. **Texture at distance:** (a) real textures mip-filtered, vanilla's point-sampled look kept near the seam (b) vanilla point sampling everywhere (exact, but
   far land sparkles when you move) (c) flat tile colours (today).
2. **Far leaves:** (a) stable dithered holes (hashed alpha), thinning with distance (b) solid canopies (today).
3. **AO in the distant terrain:** (a) on, follows the Smooth Lighting option (b) off.
4. **Seam with real chunks:** (a) 1-chunk dithered crossfade (b) hard cut (today, cheapest).
5. **Plants at distance:** (a) tint the ground by plant cover (b) leave them out (today).
6. **Non-vanilla extras (aerial perspective, valley darkening):** (a) build, off by default, two toggles on Distant Terrain (b) on with LOD (c) don't build.
7. **Switches for the fixes themselves:** (a) none: they are how `lod` looks (it is already a switch, default off) (b) one "Distant Terrain Detail" switch
   (c) a switch per technique.

## 7. References (ideas only; nothing copied)

Voxy (MCRcortex, all rights reserved: public descriptions and its issue tracker only, e.g. #24 "lack of AO on LODs makes the transition very obvious");
Distant Horizons (LGPL-3.0: SSAO with a fade distance, LOD noise texture, brightness / saturation multipliers, flowers tinting the grass beneath,
overdraw-prevention radius, vanilla/LOD fading; we take the shading-match and fade ideas, not its flat colours); Bobby and Nvidium (LGPL-3.0 per their
repositories, re-check before any reading: they draw real chunk meshes, so they set the look target rather than a technique); Wyman & McGuire, "Hashed
Alpha Testing" (2017); Castano, "Computing Alpha Mipmaps" (2010); Lysenko (0fps), "Ambient occlusion for Minecraft-like worlds" (2013); Losasso & Hoppe,
"Geometry Clipmaps" (2004); dithered LOD crossfade as in common engines.

## User decisions (2026-11-10, questionnaire; 4 of 7 so far)
1. Texture at distance: **filtered real textures** (mipmaps for far terrain, vanilla look near the seam).
2. Far leaves: **stable dithered holes** that thin with distance.
3. AO in distant terrain: **on, following Smooth Lighting**.
4. Seam: **1-chunk dithered crossfade**.
5. Plants at distance: **balanced by distance** (user: "far terrain tint, near terrain renders it or an impostor, farthest idk, just balance it"): near LOD draws plants (real or impostor cards), mid LOD tints the ground by plant cover, farthest whatever looks best for the cost.
6. Non-vanilla extras (distance haze, valley darkening): **build them, ON with LOD**.
7. Switches for the look fixes: **none** - they are simply how LOD looks.
8. Overall direction (user 2026-11-10): "take a lot from how Voxy and DH does it. Heavy on the GPU like Voxy, seamless like DH, full textures on the nearby area like Voxy, and coloured noise texture on far distant like DH" - GPU-heavy LOD (Voxy), seamless transitions (DH), real textures on the near rings (Voxy), averaged colour + subtle coloured noise on the far rings (DH). Ideas only (DH LGPL-3.0; Voxy all rights reserved).
   User follow-up: "idk how it works exactly, it's up to you to make it look and perform great" - the techniques are ours to choose, judged by real-vs-LOD shots and GPU ms.
9. **LOD ambient occlusion default (user decision 2026-11-14): ON.** The distant-terrain AO (LK-5) has no switch of its own: it follows the vanilla Smooth Lighting option (`options.rs` `ambient_occlusion`, default 2 = Maximum), so it is on by default. Turning Smooth Lighting Off turns it off. No new registry row; `MC_LOD_AO=0` stays a development knob only.

## Native 80 truth (one-time reference set, 2026-11-13)
The LOD target is 80 chunks, so the truth for it is the game itself at native render distance 80 (`render_distance=80`, `lod` off; the
RD-80 slice, `docs/decisions/pending/native-rd-80.md`). One-time set, not a recurring benchmark: `U:/mcwt/reports/lod-look/native80/<scene>-rd80-w2400-T.png`
(scenes S / E / N / W, the cameras of `lod_look_shots.py`: the bench world's spawn, 100 blocks up, 1920x1080, picture at tick 2390 of a standing camera), made by
`tools/scripts/native80_truth.py` on a copy of the bench world whose 80-chunk window had been generated and saved first (`rd_extreme_bench.py gen`). Same seed
and spawn as the LK-0..LK-4 truth at 32, so a view is comparable with `truth/<scene>-rd32-*-T.png` and with the L pictures.

## User answers 2026-11-18 (playtest 0.7.16; diagnosis `U:/mcwt/reports/lod-look-cache-diagnosis.md`)
1. **Far faces (levels >= 1): one stretched texture per voxel face (Voxy-like)**, not flat colour: the block's texture is mapped once over the whole voxel face
   (UV scaled by 1 / voxel size, not repeated per block) and sampled from the mip level matching its screen size, so it does not shimmer.
2. **Variation on far faces: subtle DH-style ~5 % colour variation**, fixed (no new setting; env var `MC_LOD_VARIATION` for tuning), fading with distance. User:
   "the point of it is more for distant terrain and performance": keep it cheap, far levels only. (Built: luminance only, 4 steps per voxel face, fades out as the
   voxel shrinks under 1..4 px.)
3. **Level 0 (next to the real chunks, one voxel per block): real block textures (per block, as before), NO noise / grain at all.**
4. **Coarse leaves: opaque far leaves** instead of the hashed-alpha speckle, if it looks right.
5. (cache slice) **Client-built LOD on servers without the LOD service: keep on disk per server + seed stamp, regenerate only stale.**
6. **(2026-11-19, load-in; SUPERSEDED 2026-11-25 by the stand-in decision in V2-PLAN.md: a node with unready children draws its finest ready ancestor at any level) Nearby LODs are invisible until they are resolved to more detail than the big blocks; the big blocks are for further away.** User:
   "otherwise the illusion is broken." While the fine meshes of a near node load, nothing is drawn there (sky / fog; the real chunks or the far ring still draw). A coarse
   ancestor may stand in for missing children only where it is the right size for the ground: at most ONE level coarser than the distance allows and itself level 3 or
   more (`render-vk` `CullPass::too_coarse`, mirrored in `lod_cull.wgsl`); levels 0 to 2 never stand in. Loading order: the near ground first (the mesh queue orders the
   ancestors with the leaves by distance; 128 uploads a tick), so the hidden area fills in fast. (`docs/decisions/pending/lod-loadin.md`)

Cache (lod-keep-cache), details of answer 5:

- **Client-built LOD on servers without the LOD service (cache):** kept on disk per server and world, "like Distant Horizons / Voxy: built once, loaded from disk next
  time; regenerate only what is stale". Folder `lodcache/<server>/client-built-<seed+bounds hash>/`; a new sampler or engine version marks the seed-made sections stale
  (they stay drawn until the replacement is ready). (`docs/decisions/pending/lod-keep-cache.md`)
- **Disk use of the cache (2026-11-18, on the review of the above):** "This is actually fine, as long as it is clear to the user." No tight per-server cap. The launcher
  (Profiles tab, "Terrain cache") lists the cache with sizes per server and world, deletes one entry or all, and prunes the entries the game has not opened for N days
  (`lod_cache_prune_days`, default 30, 0 = never) when it starts. The 2 GB budget per cache folder stays, with the files around the player deleted last.
- **Seed-made sections and worldgen changes:** "cache of purely seed-generated chunks should be wiped when a server makes any world gen changes, like a content pack; this keeps it
  accurate and trims space." A changed generator config (content pack, worldgen version, seed or bounds) detected on connect wipes the seed-made sections of the cache; sections
  ingested from real chunks are kept (and only marked stale as for a sampler bump).

## User answers 2026-11-19
- **Far snowy forests match the real trees:** leaf-coloured sides, white-flecked tops (supersedes "full white far" of the 2026-11-10 / 2026-11-18 answers). Built in `lod.wgsl` (lod-look-2): a cold far leaf top is a flat white (cap 0.65), its sides keep the leaf's own dark green. The grey-white mass seen in far snow crops is seed-frozen ground (item 3), not leaves.
