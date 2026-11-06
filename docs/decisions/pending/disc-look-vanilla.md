# DISC-LOOK-VANILLA + ART-UI-VANILLA (branch worktree-agent-a28255634be47c2ff, user 2026-11-06)

Choices where the brief left room:

1. **Label detection** (`disc_texture::is_label_pixel`): opaque pixels inside a zone of radius 2.6 (16 px units) round the hole pixel that are not the vinyl's dark grey:
   a colour (saturation >= 0.2 and value >= 0.3), bright (value >= 0.55: white, yellow) or black (value < 0.06: stal, 11). Hue/saturation alone misses the white,
   yellow-white and black labels, so geometry plus value is used. The dark navy of "wait"'s hole pixel stays vinyl. Works at any texture size (the zone scales).
2. **Two colours from one label**: the label's pixels are split in two groups by tone (1-D two-means on luma; the darker tone is A, the lighter B). A pixel is its
   group's colour times its shade (its luma over the brightest pixel of its group), so the vanilla shading stays. A one-tone label (blocks, stal, strad, 11) has no
   tone to split by: it is split along the diagonal (top left A, bottom right B) so B shows too.
   Why not a true A-to-B ramp by luminance: the item is drawn as two layers (2D GUI, hand, dropped item, frame) that can only be multiplied by one tint each and
   alpha blending is not on in every path; groups keep it exact in all of them. Layer 0 is the record with colour A baked in (12 x 16 small sprites in the items atlas,
   untinted so the vinyl is exactly vanilla), layer 1 the B group in greys tinted by B.
3. **Old discs**: no `LookV` key = the LATHE-COLORS look (five invented patterns). They keep ColorA / ColorB and get pattern 0 ("13"); re-saving writes `LookV` 2.
   The packet is unchanged (pattern byte, clamped to 0..12); `mc_update::COMPAT` 19 -> 20 (the tag meaning changed).
4. **Disc Lathe layout**: twelve cells in one row (18 x 18, the disc in a 1 px frame) replace the 5 cells + big preview (the selected cell, drawn in the chosen colours,
   is the preview). The waveform is 24 tall (was 32) so the top part ends above vanilla's 96 inventory rows. The pattern's name is right of the colour rows and in the hover line.
5. **Panels are 240 tall** (the Easel was 226): vanilla's 96 rows need a 144 row top part; 240 is the shortest GUI height. The Easel's inventory is centred like vanilla's
   (x = 20, it was 12). The panel's corners are now vanilla's rounded ones (the top part too), cut from `generic_54.png` and stretched, no extra texture.
6. No game asset is committed: the records come from the loaded resources; without them (tests) a generic stand-in disc is used.
