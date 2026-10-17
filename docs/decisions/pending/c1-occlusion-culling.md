## D-pending: C1 occlusion culling that changes no pixel (client; on by default; launcher checkbox)

**What.** `crates/client/src/occlusion.rs` (+ `occlusion_audit.rs`; hooks in `render_world.rs`, `game.rs` `render_entities`,
`block_entity_render.rs`, `entity_model.rs`, `frustum.rs`, `main.rs`, launcher `game.rs` / `main.rs`). An entity or block entity
whose model parts are certainly behind terrain this frame draws is drawn **dry**: its renderer runs completely, only the model
parts' lists are not called (`entity_model::with_dry`). `--occlusion-culling on|off` / `MC_OCCLUSION_CULLING` (default on in a
`perf-layer` build, off in the faithful one); launcher "Occlusion culling (invisible-only)", `Settings.occlusion_culling`, true.

**Research (ideas only; the algorithm is written from scratch; sources and licences are in the module header).**
- tr7zw/EntityCulling (mod, "tr7zw Protective License": jars not redistributable) + library LogisticsCraft/OcclusionCulling (**MIT**,
  master b3b6fdd, `OcclusionCullingInstance.java`): grid rays eye -> sample points of the target box, per-cell cache, a thread,
  whitelists. Adopted: the idea. **Rejected as is**: approximate (a gap between sample rays hides a visible sliver, rays may start in
  walls, `float` casts) - not "no visible effect".
- FxMorin/MoreCulling (**GPL-3.0**, features only): aggressive block-state, leaves, item-frame back / 3-face / map, painting, sign
  text, cloud, rain / snow, end gateway, beacon beam, powder snow culls. **All rejected**: each removes or changes faces / objects the
  original draws (fancy leaves, frame and painting backs seen from the side, rain / clouds / beams composition).

**Design (exact).** Terrain is drawn first. Eye = inverse of the frame's model-view (third person, bobbing, wobble). If an integer plane
between the eye (>= 0.5: near plane) and the parts' bounds (depth margin) has its whole footprint of the bounds covered by drawn,
whole-cell, opaque, eye-facing quads, the parts are behind them. The quads are read from each section's own layer-0 vertex buffer
when its list is made (`FaceMasks::scan`: winding, unit square, sprite opaque in every frame), so stale / unmeshed / out-of-window
sections, glass, leaves, slabs, cut-outs never count; a 1024-block render-region seam is not trusted. A box no plane covers is cut
where the best plane ends, 6 levels, 3000 probes; anything not proven is drawn. No threads, no cache: ~1 us per object per frame.

**Dry, not skipped (found by the differential test).** Skipping a draw and replicating the GL state it leaves was not exact: the
renderers keep **model poses in shared structs** (a roosting bat's pose feeds the next flying bat; an attacking zombie's arm offsets the
next zombie) - vanilla's behaviour. Dry keeps every Rust and GL side effect, drops only `Part::call_list`, sets the normal / texcoord
the list leaves; shadow, fire, name tag, lead, held items are drawn as before. Dried: mobs (not the dragon), bats, chests, ender chests,
signs, skulls. Always drawn whole: items, orbs, players, vehicles, projectiles, frames, paintings, tables, spawners, beacons.

**Proofs** (numbers: docs/PERF.md section 14). All 214 scenes 0.000 % with the culling on (12 new stress scenes with goldens from the
original: window, corner, glass / leaves / fence / slab / stairs / bars / pane, chests + sign, F5, shadow, names, 480-mob caves, open,
two zoos; the zoos mask 4 boxes of existing port-vs-original gaps, identical on / off). `MC_OCC_DIFF`: 1810 random cameras, byte-identical
on / off, 37 990 objects dried. `MC_OCC_AUDIT=all`: GL state after dry == after real draw, 98 scenes. Unit + launcher tests, clippy OK.

**Measured** (GPU-bound PC): 480 mobs under a slab 3.91 -> 1.45 ms/frame (2.7x); 462 visible mobs 5.97 -> 6.19 ms (+3.7 %, the test).
**Alternatives rejected**: skip + replicate state; async ray thread with cached results; a per-voxel opacity grid (needs staleness and
exposed-face reasoning that mesh-derived faces avoid). **Next**: players, tables, spawners, items / orbs (tessellator-level dry).
