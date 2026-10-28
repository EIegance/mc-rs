# WG-F4: per-biome decoration, spawn lists, colours and structures of custom biomes (decisions the spec left open)

Code: `mc-worldgen-config/src/decoration.rs` (types), `validate.rs` (`decoration_ext`), `mc-core/src/populate.rs` (`pick_mixed`, `run_feature_rules`), `structure/mod.rs` (`CustomStarts`) +
`village.rs`, `mc-net/src/biome_channel.rs` (v2), `client/src/sky.rs` (`BandSky.fog`, `target_at`), `world-studio/src/decoration_ui.rs`, `mesh.rs` / `voxel.rs` (tints). Tests:
`mc-core/tests/wg_f4_decoration.rs`, `structure/f4_tests.rs`, `mc-worldgen-config/tests/f4_decoration.rs`, studio `decoration_ui::tests`, `mesh::a_custom_biome_tints_*`, the exactness fuzz
(shaped cases carry a mix, rules and flags), client `a_custom_column_biome_tints_*` and `sky::tests`. Screenshots: `docs/extensions/worldgen/img/f4_test_bed.png`, `f4_editor.png`.

1. **Two optional keys on `BandBiome`**: `decoration { trees, features }` and `structures {villages, desert_temple, jungle_temple, witch_hut, strongholds}`, plus `colors.fog`. Absent / empty / all false
   leave the document and the hash alone (vanilla `15e51225ee32624c`; `wg_f4_decoration::a_config_without_f4_fields_decorates_as_before` pins the decorated chunks with the hash taken on 30a42092).
2. **Tree mix** = weighted entries, one `nextInt(total)` draw per tree attempt (replaces the class's `pickTree`; empty = class). It also applies to band cells of a band biome (its own mix).
3. **Feature rules** run after the biome's own decoration, in list order, only for the CHUNK's biome (a surface biome); a band cell does not run its band's rules (kept simple). 21 vanilla features
   (trees, grass, ferns, dandelions, roses, mushrooms, huge mushrooms, sugar cane, cactus, pumpkins, lily pads, dead bushes, sand / clay / gravel patches, ore veins, water / lava lakes and springs).
   Each attempt draws x, z (+8 like the decorator; ores without) and, for a feature that draws a height, y (`y` range, else the config's `decoration.*_y`); ground features (trees, huge mushrooms, patches)
   use `y` as a limit on the ground height. `place`: anywhere / surface (top of the column is dry) / underwater (top is water), judged after the draws, so a skipped attempt does not shift the stream
   of the attempts after it, but a skipped placement does not draw the feature's own numbers (counts of neighbouring configs are not comparable one to one). The gravel rule places real gravel
   (vanilla's gravel patch places sand, a kept bug).
4. **Limits**: 9 trees, 24 rules, 256 attempts per rule, ore size 1..64, patch size <= 9, y 0..256 (the validator's `MAX_Y`).
5. **Spawn lists**: already complete since WG-E1/F1 (four lists, weight, min / max, used by the spawner at the column biome of a surface biome, and by the initial animals); F4 only adds the Studio rows
   to the surface page (shared editor). No server change.
6. **Fog**: `colors.fog` (absent = the sky colour, as WG-E2). Channel `MCRS|Biomes` is now version 2 (`Defs` carry the fog as a fifth colour); a client of version 1 ignores the payload.
7. **Client sky and fog**: a custom SURFACE biome now gives the camera its sky and fog colour (it was the temperature's), faded in over a second like a band. Grass, leaves, vines and water tint was
   already right in the game's mesher since F1 (test added); the Studio's 3D atlas tint was plains for a custom biome and is now the definition's (also inside a band cell).
8. **Structures**: a custom biome starts none unless flagged. Villages may start in / be built over a flagged biome (desert-class biomes get the sandstone look); temples: with several temple flags on, a
   start takes one by a hash of its chunk (no `Random` draw); strongholds: the position search accepts a flagged biome. A witch hut's witch comes from the existing hut rule.
9. **Studio**: sections "Tree mix", "Feature rules" and "Structures" under the decoration counts of the biome editor (Surface and Vertical pages), a fog row in the colours; the 3D pop key includes the new
   fields, so an edit remakes the decoration only and shows in the test bed / slice. `MC_STUDIO_OPEN=1` opens the collapsed sections (screenshot hook).
10. **Left**: rules for a band cell of a band biome, a per-biome "ore list replaces the global one", a sky / fog preview swatch in the editor, per-rule preview of one feature alone.
