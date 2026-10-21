## D-pending: N2 (GUI + text) and N5 (sky) native paths: merged draws, whole glyphs / tesselator batches, merged list draws, clouds built once

**What.** Two options of the Vulkan renderer (`gfx_options.rs`, launcher, VK-UI rows), `native` (default) / `emulated` (A-B, debugging). The
doc's `native_<subsystem>` key is spelled as N1 spelled it (`entity_path`): `gui_path`, `sky_path`.
- `gui_path=native` (N2). (a) `render-vk/src/emu/merge.rs`: a draw whose bound state equals the batch in progress (pipeline key, dynamic state,
  the 720-byte uniform block, textures, viewport, push constants byte for byte with the fields the shader does not read zeroed:
  `canonical_push`) joins it as triangles in Vulkan's assembly order (quads by the quad index pattern, strips by `i, i+1+i%2, i+2-i%2`); the
  batch is one non-indexed triangle list recorded before anything else is recorded (every `flush_entities` site is now `flush_batches`; an
  entity part flushes it). Not joined: lines, logic-op passes, list meshes, fans, draws over 1024 vertices. (b) `gui_sink.rs` (trait
  `GuiSink`, GL impl = the font's `glBindTexture` + `glBegin` .. `glEnd`) / `vk_gui_sink.rs`: a glyph is one call `Emu::gui_glyph` (a fast
  path appends it without building the state while the epoch, modelview, colour and unit-1 coordinate are the batch's). (c) render-gl
  `set_tess_hook`: `TessBuffer::draw` is one call `Emu::tess_draw`, which runs the same command functions in the same order.
  (d) `glBindTexture` of the bound texture no longer bumps the epoch (the font binds its page before every glyph).
- `sky_path=native` (N5). (a) `DisplayList::push_draw` merges a quads / triangles draw into the one before it when nothing lies between and
  the attributes are the same (bit for bit): the sky / void lists' 169 tiles are one draw each. (b) `sky_render.rs` fancy clouds: both passes
  draw the same vertices and every cell's batch has the same flags, so the 64 cells are built once into one batch and each pass draws it
  (the GL renderer keeps vanilla's 2 x 64 batches; the flag is set by `vk_backend` only).
**Why.** `MC_EMU_PROFILE` (PC, before): F3 text 10.3 k calls / 937 draws per frame; the sky 1747 calls / 304 draws in every scene with
clouds (`l_clouds` 0.19 ms, a third of `occl_chests`' frame CPU); a creative inventory 1.5 k GUI calls / 97 draws.
**Alternatives.** Clouds as a static mesh scrolled in the shader (the doc's first idea): the positions / texture coordinates are `f32` sums
and products the shader may contract into FMAs, so not byte-identical; not done. A quad batch kept indexed (no 1.5x copy): small gain for
the GUI sizes, not done. Rain / snow instancing: the weather is a few tesselator batches already (rain: 4 draws after merging).
**Evidence.** Look gate `tools/scripts/n2_look.py` (PC RTX 4060 Ti, both off vs both on, PNG byte compare, 257 scenes with a vanilla golden):
256 identical; `book_gui_tip` differs 0.15 % (glint box) and differs as much between two emulated runs (time-driven glint): not this
change. The same 256 / 257 again on the final build (N5's clouds included). GLTRACE (PC, real GL, `gl-trace` build of main 9af97406 vs
this branch's `gl-trace,vulkan` with GL selected, the 40 default scenes): 39 identical; `ents_end` differs at frame 53 call 8 (an
animated-texture upload's pixels), the wall-clock difference the N1 / N1b notes record between two recordings of one build. Unit tests `merge::*`, lavapipe `tests/merge.rs` (glyphs, tesselator batches, a
merged list: the picture of the GL calls byte for byte, 141 -> < 40 draws, 44 -> 3, 44 -> 4); `render-vk` + `client` + `launcher`
(feature `vulkan`, Oracle VM, lavapipe + validation): 1417 passed, 0 failed. clippy: `remote.py clippy` CLIPPY OK; the vulkan pass has only
main's `screen.rs` large-enum-variant warning. Bench `tools/scripts/n2_bench.py`, CPU ms
per frame, medians of 5 interleaved rounds (gl / emulated / gui / sky / both): `alloc_f3` (F3) 0.101 / 0.194 / 0.147 / 0.192 / 0.146;
`inv_creative_tab` 0.676 / 0.694 / 0.671 / 0.563 / 0.524; `occl_chests` 0.457 / 0.580 / 0.563 / 0.433 / 0.421 (Vulkan now under GL);
`occl_open` 0.965 / 1.610 / 1.594 / 1.484 / 1.473; `l_clouds` 0.185 -> 0.075 ms (GL 0.195). The bench path (`perf_ab.py`, 1280 x 720,
view 10, fancy clouds, 3 interleaved rounds, median avg fps / 1 % low): spin GL 995 / 223, emulated 1311 / 300, native 1521 / 325 (+16 %);
fly 782 / 188, 962 / 255, 1102 / 265 (+14.5 %). No other game or build on the PC during the runs.
**Open.** The entity share stays the largest in mob scenes (`occl_open` 1.7 ms profiled). `NOT_PORTED`: none.
