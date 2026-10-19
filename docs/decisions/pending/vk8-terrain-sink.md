## D-pending: the terrain sink (VK8)

**What.** `crates/client/src/terrain_sink.rs` holds `trait TerrainSink` with three calls, and `GlTerrainSink`, the vanilla path.
`WorldRenderer` (`render_world.rs`) keeps everything that decides *what* is drawn: the slot window, `sort_chunks` /
`sort_by_distance`, the `visible` predicate (frustum + C1 occlusion), the C1 face masks, the F3 counts, the C2 recycling. It
owns a `Box<dyn TerrainSink>` (`WorldRenderer::new` = `with_sink(.., GlTerrainSink)`).
- `upload_section(&SectionUpload { key, lod, layers: [Option<&TessBuffer>; 2] }) -> SectionHandle([u32; 2])`: GL = `make_list`
  per layer (`GenLists`, `NewList`, matrix, `buf.draw()`, `EndList`: moved unchanged). The handle is opaque to the renderer; the
  slots keep a copy per layer exactly as they kept the list names (0 = layer drew nothing).
- `remove_section(key, handle)`: GL = `DeleteLists` of the non-zero names. `replace` calls it before the upload (as before),
  `clear_world` and `Drop` call it for every section (same map order as before).
- `draw_pass(&PassDraw { layer, cam, atlas, sections: &[SectionDraw { handle, origin, lod }] })`: the sections of one layer,
  visible only, in `sorted` order. GL = bind the atlas, group by render origin (`origin & !1023`, first-seen order), per group
  `PushMatrix`, `Translatef`, `CallLists`, `PopMatrix`: the code of the old `render_pass` tail, byte for byte the same calls.
  `render_pass` still returns the count and reuses one scratch `Vec<SectionDraw>` across frames (the old code allocated a group
  `Vec` per frame; the grouping allocation stays, now inside the GL sink).

**Shape for VK9 (D4), nothing implemented.** `lod: u8` is on the upload and on the draw record (section table level field,
always 0). `SectionDraw::origin` carries the section position, so a native sink derives the 8 x 8 x 16 region itself; the handle
is free for a section-table index. A later "flush staged uploads once per frame" hook would be a fourth default method; not
added (YAGNI until VK9 shows its shape). The occlusion `Source` impl and `chunk_counts` read only the slot handles, never GL.

**Why this seam.** The brief's "renderer-level sink" (CLIENT_PERF_VULKAN 6.1a, Hook): the trait is small, the GL impl is today's
code, and the Vulkan impl can collect draw records. Alternative rejected: moving the sort/window into the sink: the order logic
(C1, C2) must stay shared so both renderers draw the same sections in the same order.

**Evidence.**
- `gltrace.py diff` main (0972f868, `gl-trace` build) vs this build, GCP, Xvfb + llvmpipe, 40 scenes: `GLTRACE OK 40/40`
  (two independent recordings of each; base vs new twice, new vs new). Caveat: `inv_items_atlas`, `rain`, `sunset`, `occl_open` showed
  a startup-state race in frame 1 (a hotbar frame with 306 calls instead of 592) in some recordings of EITHER build (base vs base
  also differed); it is the existing scene-timing flake under load, not this change. Gate by re-recording when a pair fails there.
- `screens.py all` plains forest explore water view_water occl_open occl_caves occl_glass occl_corner occl_window tnt_cave
  forest_noao water_noao: `SCREENS OK 13/13`, 0.000 % each.
- `MC_OCC_BENCH=200:7`, 4 interleaved rounds base/new, PC GPU, ms to GPU idle (off): occl_open base 5.74/5.47/5.84/5.78 vs new
  5.65/6.14/5.89/5.75; explore base 2.25/2.24/2.32/2.27 vs new 2.19/2.22/2.25/2.29 (CPU `calls`: 1.49-1.64 vs 1.49-1.66 and 0.34-0.37
  vs 0.34-0.37). Drift between rounds is larger than any base/new gap.
- Unit tests (7): `render_world.rs` with a recording sink, `terrain_sink.rs`. Mutants (`tests/mutants/vk8.py`, 17, oracle VM): 11
  killed, 6 survive: `lod: 1` (the field is reserved, never read: equivalent), the `Drop` removal and the `upload_section` call
  (need a GL context / a `TessBuffer`; the trace covers the lists they make), `l != 0` / `DeleteLists` in the GL sink (GL only), and
  `& 1022` in `render_origin` (killed since by the `(1, 5, 1)` assert).
