# lod-fix4 (audit lows L8, L9; ground snow retry). Docs only: no code ships from this branch.

1. **L9 (neighbour trunk ground), measured, no change.** Tried carrying the trunk's ground out from the chunk edge along the mean slope of the last 3-8 columns
   (branch `lod-fix4-l9`, be0e89dea + grid commits). Against the generator's real ground in the trunk's own chunk (1766 trunks on soil, 3 worlds, hilly and flat),
   the old nearest-column rule is already the best simple predictor: exact 1037/1766, error sum 1374; slope gain 1.0 gave exact 865 / error 1490, gain 0.5 exact 964 /
   1359, best variant (span 4, gain 0.25) error 1326 but exact 1020. A 3 % lower error sum for 2 % fewer exact hits is not worth a SAMPLER_VERSION bump. The exact fix
   would generate the neighbour chunk (x3 level-0 sampling cost): not done. The documented approximation stays.
2. **L8 (morph weight not affine across x = +-z), not changed.** The audit's fix (one weight per quad, at its centre) makes two neighbouring top quads of equal rise and
   height take different weights, which opens a crack between them (the morph walls only cover differing rises); that trades a ~0.4 px sparkle for visible cracks.
   Any non-linear weight is non-affine along some quad edge; only splitting quads at the kinks would fix it (mesh cost). Left as is until a playtest shows the sparkle.
3. **Ground snow flag on far plains, dropped.** lod-forest2-gsnow re-applied on main (branch `lod-fix4-gsnow` c61b9f8a9; 236 mc-lod / mc-core lod tests pass). Shots on an
   ice-plains field (seed 31, around (0, -320), fast quality, level 1+ in the upper half): `U:/mcwt/reports/lodfix4-shots/gsnow-plains-{before,after}.png`. Before, the
   mips' snow cubes make the far field clean white; after, the tops are white but terrace sides keep the dirt texture and show brown bands the near chunks lack. Not
   visibly better, so it stays on its branch (user rule: land only what is visibly better). A variant that whitens the sides of snowy voxels would be needed to match.
