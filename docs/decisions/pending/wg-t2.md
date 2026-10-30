# WG-T2 node graph: decisions made while building (2026-10-30)

Spec: `docs/extensions/worldgen/DESIGN-TOOLS.md` section 1. All of these are defaults; change on request.

1. **Parameters are a number map, enums are indices.** `p` is `{key: f64}` (shape 0/1/2, easing index, 0/1 flags); the table of kinds, sockets,
   ranges and tooltips is `NodeKind::spec()` in `mc-worldgen-config/src/graph.rs`, read by the validator, the compiler and the Studio rows. The
   design doc's `"type": "ridged"` string became `"shape": 1`. 28 node kinds (a few wrap one classic term so the conversion is exact:
   `rise`, `peak`, `terrace` "classic", `cliff`, the noise shapes).
2. **Output semantics.** `out_ground.height` is an offset in blocks by default (`mode` 0) or the absolute ground height (`mode` 1, the
   Studio default for new graphs). Optional sockets: `gap` (peak shortfall: 30 % of it becomes roughness, the rest is lifted by `peak`),
   `damp` (0..1, 0.9 x of the terrain noise removed, as terraces), `overhang`. Terrain graphs are 2D (per ground column); there is no 3D
   `density` / `overhang` volume socket in v1, and the `y` position is cave-only. The y height warp (classic Y curve) is the output node's curve.
3. **Cave graphs run on the CAVES2 grid** in f32, 16 blocks (one cell row) per instruction dispatch; per-cell interval bounds skip cells
   (tested: skipping never hides a carved cell on random graphs). `subtract` is `a - max(b, 0)` in caves, `a - b` in terrain.
4. **Biome with a graph:** `shaping` may keep only `blend_radius`; peak height and interior rise are nodes. `interior_distance` has a `cap`
   (the interior field's cap is the largest of the rises' `full` and the graphs' caps). A graph needs no new setting (under the worldgen extension).
5. **Seeds:** a noise node's seed variant defaults to `1000 + node id` (hash of biome id and variant for terrain, the layer index for caves);
   the converter sets the classic variants (ridged 1, billow 2, curve 3, cliffs 4, summit 5; layer index) so converted graphs generate the same chunks.
6. **Conversion is exact by construction and tested**: random classic shapings (all terms) and recipes (all combine ops, ridge, warp, fades,
   the built-in kinds' layers) give identical chunks / cells. "Back to panels" is offered while the graph's nodes equal the conversion
   made in the session (undo also works); it is not rediscovered after a restart.
7. **Studio:** a "Terrain graph (nodes)" section under the surface biome rows (the fixed rows are replaced by a note while a graph exists) and
   the "Recipe graph" under a recipe carver, rather than a tab strip (the biome rows live in one grid). Edits are `Op::Set` of the owning
   object (undo, validator, hash as usual). Thumbnails are 24 x 24 samples computed on the UI thread (at most every 150 ms), not a worker
   pool. The **eye** swaps the graph's output for the node in the config the 3D view generates (terrain values are shown as blocks
   x the eye gain; caves show the carved field), so the real generator draws it. Terrain thumbnails use a synthetic column (the biome's
   own height and roughness, half the interior cap).
8. **Not done:** WG-T1 gizmo bindings to node parameters (WG-T1 had not landed in this branch), the smooth-curve option of the curve node
   (the curve node uses the piecewise-linear curve; `smooth` can join with WG-T1), a worker pool for thumbnails, a stamp `scatter` node (WG-T3).
9. **COMPAT not bumped:** graphs are server-side config (the client only gets band biome definitions); no block, packet or world format change.
