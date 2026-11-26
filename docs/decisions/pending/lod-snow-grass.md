# lod-snow-grass (playtest 0.7.21: far snow shimmers, no tall grass in the near LOD)

## Snow
- Cause found with the jungle RD 32 far-snow camera: the far canopy tops of cold biomes are drawn as a flat clean white (`SNOW_CAP`) next to dark green sides. At a grazing
  view a tier top is under one pixel thick, so it lands as a 1 px white dash that flips from frame to frame. Not texture mips (the tiles already have them), not z-fighting.
- Fix (shader only, no extra pass, a few ALU in the fragment): the top's thickness on the screen `thick` = voxel size x sin(view elevation) / (blocks a pixel spans square to the face).
  Under 0.4 px a cap keeps 15 % of its white and the sides of the voxel take the rest (the region keeps its mean); from 2 px up nothing changes. Any other thin bright top
  (snow layers, snow, sand) is dimmed by up to 60 %. Mirrors and tests in `render-vk/src/lod/look.rs` (`snow_thin`, `thin_top_dim`).
- Decision: the constants are tuned on one camera; the user may want them stronger (SNOW_THIN1 3.0) or off (SNOW_THIN_KEEP 1). Real-chunk snow is untouched.

## Tall grass
- Finding: the level-0 cards already exist, but only where the LOD data holds plants: a ring of about 35 blocks past the real chunks in the RD 6 plains shot (debug view 13 draws the cards
  in magenta). Beyond it the LOD ground is bare grass plus the plant-cover tint. Levels >= 1 dropped plants in the mip.
- Added: plant marks at levels 1 and 2 (`mip.rs` rule 12): a group with a card plant over grass stores the plant code in the grass voxel's meta nibble (1 tall grass, 2 dandelion,
  3 poppy), a group of air and plants is the plant; level 3 and up drop them. The mesher gives a marked block / plant voxel two cards (biome byte = base height in 16ths), the shader
  draws them as 1.2 x 1 block tufts (`CARD_COARSE_W/H`). Faces merge as before (`face_state` strips the mark). The existing band (full 64, hashed fade to 96 blocks past the real edge)
  and the level crossfade apply to them unchanged: no birth fade for grass.
- Format: `codec::FORMAT` 7 (stores of 6 are rebuilt), LOD channel `VERSION` 8, `mc_update::COMPAT` 55.
- User 2026-11-25: "in near lods its probably cheap enough just to render the whole tall grass" (V2-PLAN.md). The level-0 cards already are vanilla's two crossed quads with the plant texture, tint and
  jitter, so the change is the reach: the plants' band is 128 / 160 blocks past the real edge (was 64 / 96). Levels 1 and 2 keep the tufts (one per marked voxel) where a plant is under a few pixels.
- Verified (rig: plains, `lod_ring=on;lod_ring_chunks=2` so the LOD draws the area whose data the client has; `MC_LL2_EXTRA`): old band vs 160 band shots, and a forced level 1 / 2 run
  (`MC_LOD_DEBUG_LEVEL=1` / `2`, a DEBUG run: 2 / 4 block voxels next to the camera, which is why its terrace edges look off the block grid: it is not what play shows) show the tufts.
  Finding that cost a day: in the plain rig the land beyond the real chunks has no plant data at all (world80's far chunks), so there only the ring over the loaded chunks shows cards; the
  level of the near LOD is 0 up to a few hundred blocks (the seam staircase is not the level rule), levels 1 and 2 matter only for quality Fast or a very long real radius.
- Cost (GPU ms, whole frame, MC_GPU_TIMER, fast PC, 2 runs each, the ring rig = worst case: the LOD draws every plant of RD 16 / 32): RD 16 2.18, 2.62 -> 2.70, 2.65 (+0.28 ms, +12 %); RD 32
  2.18, 2.32 -> 2.48, 2.38 (+0.18 ms, +8 %). Cards are two 1 x 1 alpha-tested quads a plant, culled by distance per section. Off-ring (normal play) the extra band is 64 blocks of LOD only.
- Debug view 13 and `MC_LOD_LOG` (lists the sections with card quads) are the tools for the next step: plants for land without data (seed populate) are not part of this slice.
