# WG-F3: the builder UI (curve editors, height profiles, test bed, isometric slice) - decisions the spec left open

Code: `mc-worldgen-config/src/types.rs` (`ForceBiome`, `LayerConfig::test_bed`), `mc-core/src/biome_layer.rs` (`Kind::Force`), `world-studio/src/builder.rs`
(the tab), `view3d.rs` (`Force`, area limits), `curve_ui.rs` (graph editor), `profile.rs` (1D height profile worker + chart), `shaping_ui.rs` (rows),
`mesh.rs` (overlay colour). Tests: `mc-core/tests/wg_f3_testbed.rs`, `mc-worldgen-config/tests/f3_testbed.rs`, studio `gen3d::tests::a_test_bed_*`, `builder::`, `curve_ui::`,
`profile::`, `mesh::the_biome_overlay_paints_a_custom_column_biome_with_its_colour`. Screenshots: `docs/extensions/worldgen/img/f3_*.png`.

1. **The hook** is a `#[serde(skip)] LayerConfig::test_bed: Option<ForceBiome { biome, cx, cz, radius }>`: when set (never by a server or a saved world; it is not in the
   document, the hash or the canonical text) `Layer::init_config` puts a `Force` layer on top of both stacks (the 1/4-resolution noise grid and the grid under the Voronoi
   zoom), so the terrain blend, the surface, the decoration biome and the climate readers all see the forced biome. `radius <= 0` builds the plain stack. Cells are judged on
   their centre (block 4c + 2); the disc edge is as ragged as the Voronoi zoom makes any biome edge. The studio adds the field to the 3D base cache key by itself (it is not
   serialised with the layers).
2. **Exactness outside the disc.** Test bed with no forced biome = the server, byte for byte (tested through the whole preview, raw and decorated). With a forced disc, terrain,
   caves and biomes beyond disc + 56 blocks are the server's. Decoration: a population writes into its +x / +z neighbours, so a changed chunk can change the trees of every chunk after it
   in the load order (measured: chains of 5+ chunks), exactly as on a server. The test therefore checks decoration only upstream (-x / -z) of the disc. Villages and temples ask
   the biome they stand in, so a disc can remove or add one (the test switches them off).
3. **Two modes, one 3D view.** The Biome builder tab is a second `View3d` (own area, camera, cut, seed, X / Z; the same debounce, worker pool and epoch cancel as the 3D tab).
   *Test bed*: area 9..17 chunks (13), disc radius 1..8 chunks (3), centred on the middle chunk. *Isometric slice*: the biome everywhere (radius 1<<24) in 4..16 chunks (8),
   isometric camera (also the test bed's start camera, zoom 0.95), the 3D view's own Y cut and X / Z planes do the cut-away. Seed: follows the seed map until one is typed or
   "Another seed" is pressed. Biome list: the document's custom biomes, then the 23 vanilla ones; starts on the first surface biome (one with a base height).
4. **Curve graph** (height curve): drag a point (snapped to 0.01 / 1 block, offset 0.5; it cannot pass a neighbour), double-click empty space adds, double-click or right-click a
   point removes (the last point stays), a too steep y segment is red. Every change is an `Op::Set` of the point (or the list), so a drag is one undo step. The numeric rows stay.
5. **"Visual editors" for terraces / cliffs / noise terms** are the height profiles, not drag handles: a chart under each term shows a 512-block line of the ground the real
   generator makes with the biome over the whole stretch, grey = the biome without terms, green = this term alone (the chart on top: all terms). Made by `generate_base` with the biome
   forced everywhere (no neighbours, so no blend radius), on one worker thread; a request for a key that is still waiting replaces the old one, the old picture stays (marked
   "updating") until the new one is in. The cut is along x at z 8 of the preview seed.
6. **F1 follow-up**: the 3D biome-colour overlay paints a custom column biome with its definition's grass colour (was grey). The atlas tint (grass / foliage / water colour of the
   blocks themselves) still treats a custom column biome as plains.
7. **Left**: drag handles on the profile charts, a profile of a biome next to a chosen neighbour (the test bed shows the blend), decoration shown differently in the slice,
   structures forced by the disc (a village in a forced biome is judged by the real rules).
