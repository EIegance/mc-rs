# lod-snow-grass (playtest 0.7.21: far snow shimmers, no tall grass in the near LOD)

## Snow
- Cause found with the jungle RD 32 far-snow camera: the far canopy tops of cold biomes are drawn as a flat clean white (`SNOW_CAP`) next to dark green sides. At a grazing
  view a tier top is under one pixel thick, so it lands as a 1 px white dash that flips from frame to frame. Not texture mips (the tiles already have them), not z-fighting.
- Fix (shader only, no extra pass, a few ALU in the fragment): the top's thickness on the screen `thick` = voxel size x sin(view elevation) / (blocks a pixel spans square to the face).
  Under 0.3 px a cap keeps 15 % of its white and the sides of the voxel take the rest (the region keeps its mean); from 1.3 px up nothing changes. Any other thin bright top
  (snow layers, snow, sand) is dimmed by up to 40 %. Mirrors and tests in `render-vk/src/lod/look.rs` (`snow_thin`, `thin_top_dim`).
- Decision: the constants are tuned on one camera; the user may want them stronger (SNOW_THIN1 2.0) or off (SNOW_THIN_KEEP 1). Real-chunk snow is untouched.

## Tall grass
- Finding: the level-0 cards already exist, but only where the LOD data holds plants: a ring of about 35 blocks past the real chunks in the RD 6 plains shot (debug view 13 draws the cards
  in magenta). Beyond it the LOD ground is bare grass plus the plant-cover tint. Levels >= 1 dropped plants in the mip.
- Added: plant marks at levels 1 and 2 (`mip.rs` rule 12): a group with a card plant over grass stores the plant code in the grass voxel's meta nibble (1 tall grass, 2 dandelion,
  3 poppy), a group of air and plants is the plant; level 3 and up drop them. The mesher gives a marked block / plant voxel two cards (biome byte = base height in 16ths), the shader
  draws them as 1.2 x 1 block tufts (`CARD_COARSE_W/H`). Faces merge as before (`face_state` strips the mark). The existing band (full 64, hashed fade to 96 blocks past the real edge)
  and the level crossfade apply to them unchanged: no birth fade for grass.
- Format: `codec::FORMAT` 7 (stores of 6 are rebuilt), LOD channel `VERSION` 8, `mc_update::COMPAT` 55.
- NOT verified visually: with the rig's data the near LOD beyond the first ring is level 0 without plants (seed / unimported land), so the coarse cards could not be shown in a
  screenshot (a forced level-1 run stayed unbuilt). Unit tests cover the mip rule and the mesher. Open: seed land beyond the first ring still has no plants at level 0
  (`lod_seed.rs plant_grass` covers the near sections only?), the next step for "tall grass in nearby LODs" is to check which levels the user's near ring really uses.
- Debug view 13 (`MC_LOD_DEBUG=13`): the plant cards in magenta.
