## D-pending: GFXFIX-1 - Item Model Fix (`item_model_fix`, default ON, page Video > Fixes)

What: held items (first and third person), dropped items with fancy graphics, items in frames and their glint are built without the thin
gaps 1.6.4 shows along their edges. Not vanilla, Rust-only, both renderers (the emulated Vulkan path draws the same tesselator batches; the
native `item_path` meshes are keyed by the fix). Live: `Live::ItemModelFix`, read at every item draw. Off is `extruded_batches` untouched.

Design (`crates/client/src/item_model_fix.rs`; spec `docs/research/LOWEND_GFXFIX_SPEC.md` GFXFIX-1):
- mask = texels with alpha >= 26 in any frame of the sprite, cached per (atlas, sprite) in `Ctx::item_masks`, dropped when the atlas is stitched
  again; the mask resamples to the caller's 16 x 16 grid for an HD pack.
- front and back quads are vanilla's. Only the exposed boundary segments get a side quad, merged into runs; the plane of a boundary is the true
  texel edge mapped through the front face's linear map (f64); the run's u (or v) is vanilla's centre-of-texel formula; every quad is grown by
  `EPS = 2^-12` in z and along the run with the ungrown corner's coordinates.
- the glint draws the item's own fixed geometry (same positions) with the linear map of x and y as coordinates: `GL_EQUAL` matches on the sides.
- `ExtrudedKey` gains the geometry id + mode (0 = vanilla), so on / off use different native meshes and toggling needs no invalidation.

Deviation from the spec text (found by looking at the pixels): **the outermost planes (k = 0 and k = w, j = 0 and j = h) are clamped to 0 and 1**,
the front face's own edges. The sprite's coordinates are inset by 0.01 texel, so the true outer texel edge lies 6e-4 outside the front quad,
where it has no pixels; a wall there left a half pixel gap between the face and the outer wall (a dotted diagonal of background pixels along the
tip of a sword at a slant, 1708 x 960). The spec's EPS (2^-12) cannot cover it; 4e-3 did, but bloats the item. Also tried and dropped: interior
walls between solid texels (vanilla's egg crate) and a 1/32 texel inset of the run ends: neither changed a pixel.

Registry: new `PageId::Fixes` (Video > Fixes) with Slab Shading Fix, Fishing Line Fix and Watertight Seams moved from Video (file keys
unchanged) and the new row `item_model_fix` (Toggle, "Item Model Fix", on, Live). Video: 8 controls + Fog, Details, Fixes. `ExtOptions` carries
the key (`KEYS`, get / set, `Live`); `MC_OPT_ITEM_MODEL_FIX` (alias `MC_ITEM_MODEL_FIX`) overrides it. The old Extensions screen got a row too
(`ext_rows.rs`) until SET-3 builds the screens from the registry.

Screens: `screens.py` runs every Rust scene with `VANILLA_LOOK_ENV` (`MC_OPT_ITEM_MODEL_FIX=off`, alias `MC_ITEM_MODEL_FIX=0`) before the
scene's own `env.` lines, so the parity scenes still compare vanilla with vanilla (`perf_bench.py` too). New scene kind `lookmask=1` (with
`rustonly=1`, `golden=<scene>`): in the default list, compared with the golden scene's frame, passes when every pixel outside its `mask=`
boxes is identical. Scenes `xfix_hand_sword`, `xfix_hand_bow`, `xfix_ents_items` (the masks are boxes of margin 4 round the differing pixels:
1.1 %, 20.5 % and 0.1 % of the frame); `xfix_hand_glint` (+ `_off`) are Rust-only pictures (the held glint scrolls with the real clock).

Evidence: see the report (screens 0.000 % with the option off on the item scenes; `lookmask` scenes OK; `check_item_cracks.py`: 199 slit pixels
closed against 50 opened over 111 held / dropped views; quads per slab over the 207 vanilla item sprites: min 2, mean 38.3, max 92, vanilla 66).
Alternatives: a hull-based crack count as the spec words it (a silhouette's own wedge tips and sprite holes are slits too, so the harness counts
the pixels that change between off and on); GFXFIX-1b (model-edge seams of mobs) not needed, no evidence.
