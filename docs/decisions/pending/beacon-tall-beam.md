# BEACON-TALL-BEAM (2026-11-09)

Row: `bp_beacon_tall_beam` ("Tall Beacon Beam"), Backports > New Blocks, default on, live, client only.
On: the beam reaches 1024 blocks above the beacon (the growth scale `var9` is unchanged); off: vanilla's 256.
The Deep's bedrock ceiling still ends the beam.

Checks:
- (a) V: the top of a 1024 beam is V of about 2560 (inner beam, 2.5 repeats a block). A double goes to GL and an
  `f32` has a step of 2.4e-4 repeats there, a fraction of a texel. No wrap added; a test keeps V < 4096 and the `f32` error small.
- (b) Culling: block entities are not frustum-tested in `render_all`, and occlusion never judges a beacon
  (`block_entity_eligible`), so a beacon whose block is off screen still draws its beam. Unchanged.
- (c) Far plane: the part beyond it is clipped, as asked. Unchanged.

Open (not changed): a beacon's beam is still only drawn within 256 blocks of the camera (vanilla's
`BlockEntity.getSquaredViewDistance` 65536). With the tall beam a beam can be seen from further than its beacon is
drawn. Raising that distance for beacons is a separate decision for the user.
