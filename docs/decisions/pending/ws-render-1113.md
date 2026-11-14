# WS-RENDER-1113: workstation block render / collision fixes (user playtest of 0.7.11, 2026-11-13)

Decisions made without a spec answer (closest to the spec; change freely):

1. **Kiln item = the placed model.** The slot, hand and dropped item all draw one `BlockGui` (`vox_blocks::entries`); it is now render type 24
   (`item_render::render_as_item_quads`, a new arm): the cube (cauldron bottom and sides, the user's flat top), the four inner walls 1/8 in, the
   cauldron floor and the animated lava 1/16 under the rim, exactly the calls of `BlockRenderer::tesselate_cauldron`.
2. **Kiln collision = a full cube** (`World::collision_box`: `vox_blocks::KILN` joins the full-cube arm; its row is not `is_cube`, so the generic
   extension-block arm gave no box). The hollow is not walkable (the user's "full-cube (or its proper)").
3. **Front texture on front AND back** for the grindstone (the user's call), and by the same rule for the butcher block and the smithing table (their
   32x32 maps have the same "side A (front) / side B" layout; modern's smithing table also has its front on both ends). Side B on the two sides.
   The loom keeps front / side-on-the-back (modern), the fletching table front on both ends, the cartography table its own north / south textures.
4. **Loom top turns with the facing** (`vox_blocks::top_rotation`, mesher code 0..3): the texture's upper edge (where the threads end) lies at the
   front face. No other block turns its top (the butcher / grindstone / smithing / fletching / cartography tops are near-symmetric or were not reported;
   the maps' "TOP (Facing Player)" note could mean they should turn too: open, one-line change in `top_rotation`).
5. **Composter**: the user's new `composter.png` is a 32x32 map (top-left sides, top-right top, bottom-left bottom). A third manifest row
   `vox_composter_bottom.png` (`Composter/composter.bl.png`) and the sprite is in `backport_blocks::SPRITES` (78 now); the png itself stays in
   `vendor-private/textures/Composter/` (gitignored, copied there from `.gib/Textures/Composter/`; `backport_assets.py --only bp_vox_blocks` re-cuts the faces).
