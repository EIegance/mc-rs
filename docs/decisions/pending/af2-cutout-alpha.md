## D-pending: anisotropic filtering never averages a cut-out's alpha (AF-2)

**What.** In `terrain.wgsl` the alpha-tested fragment shader (`fs_main`: the opaque layer's cut-out quads and the translucent layer) calls
`atlas_color(uv, cutout = true)`. Where the pixel's footprint is elongated (taps > 1) the N taps still average the *colour*, but weighted by each
tap's alpha (a transparent texel's hidden colour does not count), and the *alpha* is the plain mip chain's: one lookup at the level of the longer edge
vector, exactly what `anisotropic` off draws (`read_taps(.., taps = 1, ..)`). Pixels with one tap are the plain lookup. `fs_solid` (quads whose texels are
all opaque) and every path with the option off are unchanged (`cutout = false`, byte-identical).

**Why.** User report 2026-10-25: AF showed on grass tufts, flowers, torches (halos, stray pixels around them) and thin dark dotted seams between
connected-texture glass blocks looking up. One cause: the alpha test is `> 0.1`, so the *mean* of N taps' alpha passes where a tenth of the taps
hit an opaque texel, and the pass does not blend: every glint of a glass pane, blade of grass or torch pixel is smeared along the footprint's long
axis into full-opacity lines (16 taps: one glint in the long axis is enough for a pixel in line with it). Looking up the footprints are the longest
and run along the block seams: a dotted line of glints along every seam (the connected sides' border columns are transparent, the glints next to
them are not). Not a clamp, wrap or level problem (tested: no clamp / wrap, exact per-level clamp, level 0 only: same dots).
The brief's "skip AF per pass" was not possible: the opaque layer's solid blocks are also drawn by `fs_main` whenever `vk_solid_split` is off or the quad
touches its section's box, so a pass flag would take AF off the ground at section borders.

**Evidence.** `.gib/new-screens/af2/{before,after}/` (gitignored; `af_seam_shots.py --scene af_up_glass,af_up_ctm,af_up_stone,af_up_planks,af_cut_meadow,
af_cut_torches,af_cut_walls`, worlds `afup` / `afcut`): glass ceiling with CTM, AF16 vs the plain chain 1.496 % of pixels -> 0.018 % (colour only; the
shape is identical), plain glass 3.1 % -> 0.5 %, the dotted seams gone; torch halos / stray orange pixels gone. Solid ceilings (stone, planks) AF16
unchanged (8.197 %, 8.868 % from the plain chain, both before and after); af_seams / af_walls `off` and `l4` byte-identical before / after; `off_explicit`
identical to `off` (0.000 %). Tests: `a_cutout_floor_has_the_plain_chains_shape_at_any_anisotropy` (cut-out floor and ceiling at 2/4/8/16: pixel
set equal to the plain chain; fails on the old shader) and `an_opaque_ceiling_shows_no_neighbour_at_any_anisotropy_looking_up`.

**Alternatives.** (1) No AF on the alpha-tested pass: see above; also solid blocks lose AF. (2) Alpha-test per tap and average the passes: the average is
still a smear (a 10 % threshold on the mean). (3) A per-sprite "cut-out" flag (uniform bit mask / texture): plumbing through the client's atlas for the same
look. (4) Pad the mips' border: the dots are not at the border.

**Cost.** One more fetch per elongated pixel of an alpha-tested quad; pixels of a plain footprint cost what they did.

**Not changed / open.** Leaves, glass, grass overlays keep AF colour but the AF-off silhouette. The synthetic scenes of the report (`afup`, `afcut` in
`tools/screens/build_world.py`, scene files `af_up_*`, `af_cut_*`) are Rust-only, no oracle golden. The AWS VM was at 0 GB free (290 GB, 99 %):
tests ran on the Oracle VM.
