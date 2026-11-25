# lod-colours-0721 (user playtest 0.7.21: L-GRASS, L-WATER + shot 8, L-LIGHT)

- **Grass side tint (done).** Cause: `lod_tables::tint_kind` gave a grass block's sides no tint ("the overlay is not drawn from far away") and the tile was the
  pre-coloured `grass_side`. Now, with fancy graphics (the real renderer draws the overlay quad only then), `build` adds a tile for `grass_side_overlay`, links it from the
  side tile's word 1 (high 16 bits) and the faces get kind 6 (`TINT_GRASS_SIDE`); `lod.wgsl` samples the overlay with the same UV / filter and mixes
  `overlay.rgb * grass clipmap tint` over the side by the overlay's alpha (the second quad of `block_renderer`). Fast graphics and the mean-colour far levels are as before.
  No cache or COMPAT change (tables are rebuilt each start).
- **Light (done, cause by reading, not seen on screen).** `LodClient::light_changed` was ignored without the full detail ring (the default is off), so light that settled after
  a chunk's snapshot (3 s after its packet: the client's own relight, a neighbour arriving, sections that came without a sky array and were taken as sky 15) never reached
  the distant terrain: a chunk that left the real renderer kept its early light (unshaded / too dark among its neighbours). Light changes now note the chunk like block changes (EDIT_QUIET 5 s).
- **Water (partly).** Not reproduced on screen (PC GPU runs were stopped for the user). Found and fixed: a mip group's biome was voted by all eight children, air included, and
  ties went to the upper layer: a lake surface under air of another 3D biome cell took the air's biome at levels >= 1 (a rectangle of another water colour, node sized).
  Now a group that holds blocks votes with its blocks (water groups: their water children). `mc-lod` mip rule 5; old cached sections are re-mipped lazily, no format change.
  The tint clipmap itself was checked: `an_incremental_clipmap_equals_one_built_in_one_go` (moves, surfaces, chunks, partial row budgets vs. one go) passes, so no stale rows.
  Open hypotheses for the straight line of shot 5 (need the rig): the water sprite switches from point to filtered sampling at `frame.ao.w` / `rate <= look.z`
  (a constant-distance line), and the clipmap level 0 -> 1 hand-over at 120 blocks from the window centre (level 1 has no 3 x 3 blend beyond level 0's window).
- Remaining (PC stopped by the coordinator): before / after pictures of the grass sides, the water lake and the light; GPU ms A/B (the shader adds 2 texture reads only on grass side fragments).
  Rig made: bench world at D:/mc-offload/scratch/agent-a345919129ee471ba/bench, exes `before/` and `after1/` (with a rig-only water-tint hack, since reverted), spots in U:/mcwt/reports/lod-colours-rig.
