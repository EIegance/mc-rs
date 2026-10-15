## D-pending: held and dropped items sample the stitched atlas (the last three scene pixels)

**What.** `ents_invisible`, `hand_bow_pull2` and `hand_pickaxe` each differed from the original by one pixel
(max channel difference 38 / 47 / 50; `screens.py` printed `0.000 %` before it failed on any pixel). Pre-existing: the
same three pixels at aeec7ca (rendered in a scratch worktree), so not a regression. The pixel is a stair of the
sprite's alpha-tested front face: an opaque texel in one picture, a transparent one (the extruded slab behind it shows)
in the other.

**Why.** The port bound every item sprite as a texture of its own (16 x 16, coordinates pulled in by `0.01 / 16`),
the original samples the stitched 512 x 256 items atlas (`uMin = x / 512 + 0.01 / 512` ...). The two agree to ~3e-5
texel, but a pixel centre that lies that close to a texel edge flips with the rounding of the interpolated coordinate.
The sampled texel depends on the exact floats the GPU interpolates, so only the same texture size and the same
coordinates reproduce it.

**Fix.** `Ctx::bind_atlas_sprite(atlas, name)` binds the stitched atlas (blocks: the world's `Atlas::stitch`; items:
new `Atlas::stitch_items` over `item_atlas_table::ITEM_ATLAS_SPRITES`, 206 names + `missingno`, 512 x 256) and returns
`[uMin, uMax, vMin, vMax]` from `TextureAtlasSprite.init`. Used by the extruded held item (`item_in_hand`: the hand and
every mob / player), the dropped item (fancy extrusion and the flat billboard). The compass and clock frames are
patched into the atlas image and `tick_special_sprites` updates their region with `glTexSubImage2D`.
Other `bind_sprite` users (GUI items, particles, vehicles, projectiles) keep the sprite textures; they have no pixel
difference in the 140 scenes, but the same tie can occur there (list: `item_render.rs` GUI items, `particles/mod.rs`,
`vehicle_render.rs`, `entity_render.rs` potion / fireball).

**Evidence.** The three scenes exact (`max 0`); `screens.py all` = `SCREENS OK 140/140`;
`atlas::tests::items_layout_matches_captured_atlas` checks the stitched layout and frame counts against the original's
`atlas_items.txt`. `SceneShot.java` now also writes `atlas_items.txt`; the capture of `hand_pickaxe` was redone and its
`vanilla.png` is byte-identical to the old golden (deterministic).

**Alternatives.** Loosen the gate (`--tol`): refused. Perturb the sprite UVs until the pixel matches: a special case.
