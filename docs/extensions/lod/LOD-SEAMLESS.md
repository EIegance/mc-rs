# Making the real -> LOD transition visually seamless (2026-11-16, read-only, ~25 min)

Read: `lod-seam-diagnosis.md`, `lod-tech-hardened.md`, `v21-shots.md` (head), branch `lod-seam` 27f19e117 (`lod.wgsl` whole fragment + `place`, `mip.rs`
reduce rule, diff), `terrain.wgsl` (grep level), `parts/lod_fog.wgsl`, `lod_draw.rs` mask code (grep level), the user's shots 60-63.
**Nothing compiled or run. Costs are estimates, code is uncompiled sketch.** Not read (check before coding): the pass order in the frame, what
`frame.misc.z` (LOD water alpha) is set to, the terrain's water path, `select.rs`. `lk7-shots.md` not opened (time).

## 0. The principle

`lod-seam` closes the hole. What is left is that **two different renderers meet on a line**, so anything they do differently shows as a line, and as a
pop when the line moves (it moves 16 blocks every chunk the player walks). Three rules remove that class instead of chasing each case:
1. **Level 0 at the seam, always.** Level 0 geometry is block-exact, so heights, silhouettes, overhangs and shorelines match by construction. Every
   geometric rounding (water 63.0, ground up to 2^L - 1 high, fat trunks) only exists at L >= 1. Today the selection can accept L1 from ~385 blocks
   (1080p / 70 deg), and the user's seam at RD 32 is at 512; in shot 60 the line was L >= 2 (the diagnosis' own maths).
2. **One formula on both sides for whatever is not geometry** (fog, water colour, light, filter): shared WGSL in `shaders/parts/`, included by
   `terrain.wgsl` and `lod.wgsl`, with a test "same inputs -> same colour" (the pattern `lod_fog.wgsl` already uses).
3. **Ramp what cannot be shared** inside the last chunk of real terrain (a 16-block band, weight `w` from the ring rectangle), never on the line.

## 1. Ranked by what the shots show (after `lod-seam` lands)

| # | Aspect | Seen in | Still differs | Cost |
|---|---|---|---|---|
| 1 | Coarse level at the seam (geometry, shore, terraces) | 60, 62 | L1-L4 voxels beside real blocks | S, + ~5-10 % L0 sections (to measure) |
| 2 | Level-border cracks (white slivers) | 61 (x~695 y~650-720, x~1620 y~540, x~1650 y~620) | no skirts in main | S-M (V2-1 code exists) |
| 3 | Water: pale shallows, fat shores, colour | 63 far band, 60 shore | floor rounded up under water; flat light; separate formula | M, FORMAT bump (already bumped on the branch) |
| 4 | Fog on big quads | 63 top-left rectangles (hypothesis) | per-vertex fog over quads up to 32 x 2^L blocks | XS, shader only |
| 5 | Trees and caves at L >= 1 | 61 (dark stubs, thick trunks, black holes) | "opaque wins": trunks eat canopies; cave air lit 0 | S-M, mip rule |
| 6 | Plants vanish at the seam | not in these shots (sand / ocean); plains will show it | LOD has no plants at any level | S (tint) or M (real plants) |
| 7 | Smooth light / AO vs flat per-quad light | subtle in 61 | LOD: one light a quad + bit AO to L2 | S (ramp) .. L (T3 bricks) |
| 8 | Texture filter / grain | not visible at this zoom | atlas (own aniso, mips optional) vs tile array trilinear + noise | S |
| 9 | Temporal: column pop, mask lag, FOV breathing | n/a (stills) | mask every 5 ticks without the ring; no fade | S |
| 10 | Draw order / depth across the line | n/a | unverified | check only |

## 2. Each item: what differs, the fix, the check

### 1. Level 0 at the seam (biggest win, makes 3 and 5 invisible near the player)
- Differs: rule E (`accepted(l, d) = 2^l <= sel.x * d`) knows nothing of the cover window. Every mip rounding the diagnosis lists is an L >= 1 effect.
- Fix: in `select.rs` and its mirror `lod_cull.wgsl:120`, a node whose box is within `SEAM_L0 = 32` blocks (Chebyshev) of the drawn-cover rectangle
  is never accepted above level 0: `accepted = l == 0 || (2^l <= sel.x * d && cheb_to_cover(node) > 32.0 * f32(1 << (l - 1)))`: the second term gives
  a level staircase 0, 1, 2 over 32 / 64 / 128 blocks instead of a jump. Queue priority: these nodes first (they are what the player compares).
  Keep the branch's 8/9 snap and cut walls: they are the fallback while L0 is not resident yet.
- Check: `MC_LOD_DEBUG=1` on the HO camera: the band touching the real ring is one colour (L0). Headless: rig asserts 0 pixels of level > 0 within
  32 blocks of the mask edge once `waiting == 0`. Cost: count L0 sections resident before / after at RD 32 and 12; accept <= +10 % quads.

### 2. Level-border cracks
- Differs: fact F of the hardened report: no skirts in main; T-junctions between levels leak the clear colour (the white vertical slivers in 61).
- Fix: land V2-1's `skirts()` alone (not its fluid-wall discard: the diagnosis shows that part is wrong for ring mode), with the diagnosis' correction:
  `skirt_open` must stay open when the neighbour is a different level, resident or not.
- Check: the planned "sky pixels inside the terrain silhouette" metric on FS / DS = 0 after settle; shot 61's camera.

### 3. Water
- Differs after the branch: (a) at L >= 1 a group with any opaque child in its top layer is land (`use_water` needs no opaque in 4..8), and any opaque
  child in the bottom layer is floor: shores grow outward and floors rise by up to 2^L - 1, so shallows are wider and paler than real even with the
  new bottom-layer light; (b) light is one value a quad, real water is vertex-lit; (c) colour comes from two formulas (atlas texel x vertex colour
  vs tile mean / texel x clip tint x `misc.z`).
- Fix (a), `mip.rs`, only for groups that hold water (dry land keeps "opaque wins", so no holes over caves): decide per column pair, by majority.
  ```rust
  // columns c in 0..4: top child 4 + c, bottom child c. Only when (0..8).any(|i| water[i]).
  let wet_top = (0..4).filter(|&c| water[4 + c]).count();
  let dry_top = (0..4).filter(|&c| cls[4 + c] == Class::Opaque).count();
  let use_water = wet_top > 0 && wet_top >= dry_top;            // was: no opaque at all in the top layer
  // a group with water above it (the caller knows the up neighbour) is floor only when >= 2 of its 4 columns are opaque
  ```
  Unbiased shoreline and depth: a floor at mean depth d stays at ~d at every level. Property test: mean floor depth of random heightfields under water
  within 0.5 voxel of level 0 at L1..L4; no group that was all-opaque becomes water.
- Fix (b + c): `parts/water_shade.wgsl` = `fn water_rgba(texel, tint, lm, alpha_k)`; both shaders call it. In `terrain.wgsl` the translucent pass
  mixes its vertex light toward the face's flat light by `w` in the last 16 blocks (T6 fix 2, "cross-shade", one layer). Check first that `misc.z`
  times the tile alpha equals the real water's alpha: if not, that alone is a visible step.
- Check: HO camera, per-row mean colour 8 px either side of the seam over water: dE <= 1 (noise floor from two truth shots). `MC_LOD_DEBUG=2`: floor
  light continuous. Shot 63's far band: shore width in pixels LOD vs truth within 1 px.

### 4. Fog (cheap, do it with slice 1)
- Differs: `fog_coord` is made per vertex (`lod.wgsl:208-211`) and interpolated across quads up to 32 voxels x 2^L blocks. `length()` is not linear:
  a 512-block ocean quad seen at 540 blocks gets ~10 % too much fog in its middle, and each quad differently: rectangular haze patches. This fits the
  pale rectangles at the top-left of 63 and part of its "paler far water" (hypothesis; the diagnosis attributes the band to light: both can be true).
- Fix: per fragment, free for radial fog because `in.rel` is already interpolated and camera-relative:
  ```wgsl
  let eye_z = dot(vec3<f32>(frame.mv[0].z, frame.mv[1].z, frame.mv[2].z), in.rel) + frame.mv[3].z;   // third row of mv
  let fd = select(abs(eye_z), length(in.rel), frame.misc.x != 0.0);
  ```
  Use `fd` in `fog_keep` and debug 6; drop the `fog_coord` varying.
- Check: `MC_LOD_DEBUG=6` before the change shows quad-shaped steps, after it smooth rings. T6's test: fog factor either side of the seam <= 1/255.

### 5. Trees and caves at L >= 1 (what makes 61's far land look unlike the near land)
- Differs: class order makes one log child turn a whole 2^L voxel into log: canopies become dark trunks-blobs; enclosed cave air keeps sky 0, so every
  cave mouth is a pure black hole from far away, where the real game would show it a few pixels wide.
- Fix: (a) in a group with leaves, leaves win unless opaque children >= 4 (trunk hides inside the canopy; a bare trunk column stays log).
  (b) "cave sealing" from L2: an air child with sky light 0 and block light 0 counts as opaque for the class vote (takes the majority opaque state
  of the group). Surface overhangs keep sky > 0 and are untouched. Both are mip-only; they ride the FORMAT bump the branch already makes.
- Check: 61's camera: count of pixels darker than 8/255 inside the terrain mask, LOD vs truth (today much higher); canopy green fraction of FS at
  level sweep 1 / 2 / 3 within 10 % of level 0.

### 6. Plants
- Differs: `mesh.rs:248` gives plants no faces at any level. In plains the real side has ~20-30 % tall-grass cover, the LOD side bare grass: a tone
  and texture step, and plants pop in on the line while walking.
- Fix, cheap (T5): cover tint on LOD grass tops from the per-section cover map, plus in `terrain.wgsl` nothing. Fix, exact: at L0 only, plants as "+"
  cards: 4 axis-aligned quads through the cell middle using free bit 30 (non-leaf faces) = "shift half a voxel along the normal", cut-out tile, no AO,
  in a second face range drawn only for sections within 96 blocks of the cover (the walk already has the distance). ~+1200 quads on a plains surface
  section, only in that ring. See question 1.
- Check: PL scene across the seam, dE <= 1.5 (T5's target); pan video: no pop line.

### 7. Light and AO
- Differs: real = vanilla smooth light (4 corner means, interpolated); LOD = one light a quad, AO from occupancy bits to L2. Open ground under the
  sky is 15 on both sides (no step); the step shows under trees, on cliffs, at night near torches.
- Fix now (rule 3, no new data): in `terrain.wgsl` solid passes, `light = mix(light_smooth, light_flat, w)` in the last 16 blocks; the flat value is
  the provoking vertex's (`@interpolate(flat)` copy of the same attribute, +1 varying). The seam then joins flat to flat; the smooth -> flat change
  is spread over a chunk at >= 100 blocks distance. Later, T3 half-res bricks make the LOD side smooth and `w` goes away.
- Check: debug 2 on both renderers (terrain needs the same light-only view), per-row luminance step across the seam <= noise floor at noon and night.

### 8. Texture filter and grain
- Differs: the terrain picks its filter from the atlas mip setting and its own anisotropic taps; the LOD from `look.x / look.z` (tier A point sample
  when `rate <= look.z`, else trilinear + noise). At the seam the same block can be point-sampled on one side and filtered on the other.
- Fix: derive `look.x` / `look.z` from the terrain's settings so the tier decision at the seam distance equals the terrain's (mips off -> tier A up to
  the seam's rate; mips on -> same bias). Grain (tier C) must not start inside 2 x seam distance. T4 later.
- Check: std-dev ratio of a 64 x 64 px same-material patch either side = 1.0 +- 0.1; pan shimmer equal.

### 9. Temporal
- Differs: without the ring the mask is rebuilt every 5 ticks (`lod_draw.rs:53, 272`): up to 250 ms of double draw or a hole when a real mesh goes;
  a covered column switches in one frame; `sel` follows the dynamic FOV (T1 fix 6).
- Fix: rebuild the mask on every mesh add / remove event (dirty flag), not on a timer; order rule "mask bit set only in the frame the real mesh
  first draws, cleared one frame after it stops" (LOD under real is hidden by depth, a hole is not); `sel` from the settings FOV. With items 1-8 the
  switch has nothing left to pop except plants and smooth light, both ramped. A dither cross-fade is then unnecessary; add LK-7 (b) only if a pan
  video still shows the line.
- Check: frame-diff metric on a 10 s straight walk: no frame whose changed-pixel count along the seam row band exceeds the median x 3.

### 10. Order and depth (verify, probably no change)
Confirm in `lod/mod.rs` / the frame graph: LOD solid before the real translucent pass; LOD water before real water (real water is nearer and must
blend over it); both passes share one projection and reverse-Z depth (a different near plane would break the cut walls against real depth). Cut walls
are coplanar with real boundary faces that face away (culled), so no z-fight expected: the branch's lavapipe test covers one direction; add the
view from the LOD side looking in (wall must be hidden by the real terrain's depth, not blended over real water).

## 3. Slices (biggest visible win first)

1. Land `lod-seam` (in progress) + **L0-at-seam selection rule** + **per-fragment fog** + mask-on-event. Shader / select only, no format change.
2. Skirts from V2-1 (alone, with the `skirt_open` correction) -> 61's slivers.
3. Mip rules in one FORMAT step (the branch's bump, before anyone builds caches on it): unbiased wet groups, leaves-over-trunk, cave sealing.
4. Shared `water_shade` + flat-light ramp in the last real chunk (`terrain.wgsl`, behind the `lod` extension, off = byte-identical output).
5. Filter matching (`look` from the terrain settings); plants per question 1.
6. Later, as planned: T1 morph (level borders), T3 bricks (drops the light ramp), T4 grain.
Rig for all: the HO camera + a moving capture (10 s walk) and the level-colour assert; without the `settle` key no A/B is valid (diagnosis 6).

## 4. Questions for the user

1. Plants past the seam: **(a, recommended) real plants in the first ~96 blocks of LOD + grass tint beyond**; (b) tint only (cheapest, slight tone
   match, no blades); (c) leave bare.
2. Far caves: **(a, recommended) seal unlit caves from L2 (no black holes far away; mouths appear when you get close)**; (b) keep them (true to the
   world, black dots at distance).
3. Last chunk of real terrain: **(a, recommended) may ramp to flat light / LOD water shading over 16 blocks (seam invisible; a slight softening at
   >= RD - 1 chunks)**; (b) real terrain stays untouched (seam needs T3 bricks first: later and +80 MB VRAM).
