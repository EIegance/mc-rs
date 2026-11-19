# wg-size-fix: "the Size option has no effect" (user 2026-11-18, build 0.7.16)

User: Size next to the biome weight seemed to do nothing until the preview seed was changed. Generation is fine (user confirmed).

Checked, end to end, headless (test `surface::tests::a_size_edit_remakes_the_map_and_the_3d_view`, passes):
- The Size column writes `layers.biome_sizes` (`surface::set_size`) for the row's biome id; the editor's content hash changes.
- `gen3d::Keys` (3D view, far field) change -> `Everything`; `MapEngine::set_inputs` -> `Change::All` (the same path a seed change takes);
  the generator then makes other biome ids. Same for placements, rare variants, sub-biomes, regions, `zoom_count`.
- No cache keyed without `layers`: map workers rebuild per spec id; farfield / 3D keys / outlines read `cfg.layers`.

No invalidation bug found in code; the test now pins it. Not reproduced in the GUI (no window run here). Remaining suspects if it
happens again: the preview freezes while the document has any validation problem (`MapInput.valid`; the map shows a note), and a
rare biome (weight 0.2) may have no patch in the viewport after the edit (the grow rule moves patches, it keeps no old ones).
