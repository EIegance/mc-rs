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
