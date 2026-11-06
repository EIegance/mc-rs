# CTM-EDGE and PANE-TOP-SEAM (builder, 2026-11-05)

## PANE-TOP-SEAM (fixed)
Cause: the top / bottom strips of the pane post (`bp_pane_post`, clear pane and iron bars: special.rs) and of every stained pane
(stained_pane.rs) lie 0.005 / 0.01 beyond the block (so they do not fight the strip of a pane above or below), but the walls ended at
exactly y + 1 / y: a 0.005 / 0.01 gap between the strip and the sides. Fix: the walls reach up to the strip's height whenever the strip
is drawn (same vertices, texture v unchanged). Always on, no option.
Decision: the vanilla cross of a lone pane (`bp_pane_post` off) keeps 1.6.4's own 0.005 / 0.01 offsets (it is the oracle's mesh; the
screen gate compares it). Say so if the seam should close there too.

## CTM-EDGE (not reproduced, nothing changed in the maths)
Checked with tests: every glass face lays its texture out as `ctm_face_axes` assumes (all six faces, u_min on the `left` side, v_min on
the `up` side); the generated tiles (`ctm::make_variant`, `make_variant_filled`) are mirror-symmetric left/right and top/bottom for all
47 keys, 16 and 32 px, plain and filled; no joined-side border texel is left (b = w/16); `Sprite::init` insets 0.01 texel on both ends.
Renders of the CTM scenes (GL and Vulkan) with the stand-in stained textures show no extra border texel on the right of a joined face.
Open: needs the user's screenshot / the real `bp_glass_*` texture (a second border-coloured column inside the 1 px ring would stay,
the filled tile copies the pixel beside the ring) or the resource pack's CTM tiles if one is active.

## CTM-EDGE (cause found 2026-11-06, with the user's screenshot and the REAL textures)
Cause: the 1.12 stained glass textures (`vendor-private/backports/textures/blocks/bp_glass_*.png`, all 16 alike) are a flat translucent background
(alpha 102) with a few lighter streak pixels, two of them in the column next to the right border (x 14, y 9 and 10: alpha 131 / 114), one in the
column next to the left border (x 1, y 11), and in the row next to the top (x 10, 11) and bottom border (x 5). The stand-in textures of the earlier
attempt had a flat interior, so it never showed. `make_variant_filled` (a joined border pixel takes the pixel beside it inside the border) copied those
streak pixels into the ring: on a joined side the streak pixel was two pixels wide ("two pixels too opaque" on the bottom right of the tile).
Fix (always on, stained glass only): a joined border pixel of a filled tint is the sprite's flat background (the value most of the interior has, when
that is at least half of it: `ctm::flat_background`); a tint without a flat background (a pack's gradient) still copies the nearest pixel.
Clear glass, panes (they use the stained glass tiles) and iron bars: clear glass and bars go through `make_variant` (the joined pixel is transparent,
nothing is copied), so they never had this.
Decision: the streak pixel that stays inside the border (x 14, y 9..10) is the texture's own and stays; say so if the joined edge should be flat too.
Evidence: `U:/mcwt/reports/ctm-edge/` (`tiles_before_after.png` a row of 4 joined white blocks as flat tiles, old above, new below; `before_*` /
`after_*` and `compare_*` are the scene shots, `tools/scripts/ctm_edge_shots.py`). Tests: `ctm::tests::a_joined_border_pixel_is_the_background_not_a_copy_of_a_streak_pixel`
(stand-in, pins the rule at 16 and 32 px) and `the_real_stained_glass_tiles_have_the_flat_background_on_every_joined_side` (the 16 real colours x 47 tiles, skipped
without the assets; `CTM_DUMP=<dir>` writes the alpha of every tile).
