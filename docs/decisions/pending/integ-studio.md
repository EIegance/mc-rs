# integ-studio (merge of studio-audit-c, feature-preview, studio-parts, fix-tree-t1, fix-feature-builder, biome-presets-23, fix-formations)

Merge order as briefed; alpine-grand skipped (only `wip:` commits, no report). One textual conflict (use line of `custom_feature.rs`: both `Replace` and
`MixEntry`). COMPAT stays 39 (biome-presets-23's; no other branch moved it). Fixes of the first compile / test pass:
- clippy: `carve_amounts` hex grouping + redundant guard, `strata_widget` salt needs `Debug`, borrow in a `parts_ui` test, collapsible if
  (`undo_parts`), `from_ref`.
- `extra_carvers::carves_tests`: sand over a cut cell is now held up as sandstone (fix-formations #15), the test allows SANDSTONE.
- `wg_presets_e::a_sinkhole_beside_the_sea_or_a_river_is_refused`: sea 72 leaves no ground for a sinkhole (the water check refuses all); the test
  now uses sea 66 and reads the water at row 65. Probe: sea 66 gives 8-12 sinkhole sites in 12 x 12 chunks, sea 70+ none.
- `custom_features::floating_sand_and_gravel_are_held_up`: the 4 x 4 chunk area held no floating site; it uses 20 x 20 chunks.
- `formations_ui` test counted 6 formation kinds, there are 9 (`FormationKind::ALL.len()`).
- `parts` tests (audit D): a piece that names a biome that is not imported is left out and reported twice (file lacks the biome + unmapped id), so
  the expected problem counts are 2 / 4 and the formation is not added; `parts_ui` undo test's first edit (63) was the default, now 61.
- Blessed: `worldgen_frozen.txt` one row, `1 windcut-steppe+windcut_steppe 0` (extra carvers under sand: fix-formations #15). No vanilla row and
  no other preset row changed; `worldgen_digest` unchanged.
