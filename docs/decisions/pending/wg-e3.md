# WG-E3: World Studio band editor + side view (decisions)

Code: `world-studio/src/vertical.rs` (page), `side.rs` (cut engine), `side_ui.rs` (tab), small hooks in `voxel.rs` / `mesh.rs` / `view3d.rs` / `gen3d.rs`.

1. **Page "Vertical biomes"** (10th page): two sections, no generated rows (the two lists are empty in vanilla). Rules and band biomes are edited as whole JSON
   values (`bands[i]` / `band_biomes[i].<field>` / the lists), so an absent `below` / `above` needs no special path; every change is one undo step (a drag merges as
   usual). The page badge counts entries and problems; the validator's messages show under the rule / field they name; "Go to" works (`page_of_issue`).
2. **Rules**: biome picker (the document's band biomes + "New band biome..." which creates one with the next free id and points the rule at it), checkboxes for
   `below` / `above` / `where_surface_above` (+ number), parents as a 23-biome multi-select ("Any column biome" clears), Up / Down / Remove, "Add rule" (new rule =
   first biome, `below: 0`, because a rule needs a height), and "Add Deep Caverns / Add Frozen Peaks" buttons that add the example biome + rule.
3. **Ids** come from the document (lowest free from 40) and from the opened world's / server's `worldgen/biome_ids.json` (ids once given are never reused, even by a removed
   biome). Read when the source is opened, so a pack / preset starts from 40. The id is shown, not editable. Removing a biome also removes the rules that name it (one undo
   step); renaming updates the rules.
4. **No fog colour**: `BiomeColors` has grass / foliage / water / sky; WG-E2 derives the fog base from the sky colour. The editor says so on the sky row. A separate fog colour
   would be a config-format change (hash) plus a client change: not done.
5. **Map colour of a band biome** (side view, 3D overlay, legend) = its grass colour. Fixed rule, no extra field.
6. **Side view** = a third preview tab: one block row `z`, a window of 8..48 chunks, y -128 .. preview top. Chunks are made by `generate_stages` (+ the deep generator), the cells by
   `band_cells::evaluate` on the generator's own column biomes and stage-0 surface heights; biome = band cell else column biome, exactly `World::biome_at`
   (test `the_side_view_reads_the_servers_biome_at`: 64 x 384 blocks against a world loaded through the server's path). The deep band is always drawn (as in a world
   that reaches -128); its solid / air comes from `DeepGenerator`, so it is air where the deep layer is switched off.
7. **Stage awareness**: kept chunks under a shape key (seed, terrain, surface, layers, carvers, deep, and per band biome name/id/class/temperature/top/filler: what the
   surface stage reads). Edits of rules, parents, colours, titles, spawns, decoration counts remake nothing: cells are evaluated again from the kept columns. Material
   (solid/air/water) ignores the effect of a band's surface blocks on the shape except through that key (a changed top block remakes the cut).
8. **3D view**: `Keys` (gen3d) now only sees the generation-relevant part of a band biome (base: rules + surface key; population: decoration counts, snowy/rainy/rainfall), so a
   colour or spawn edit remakes nothing there either. The biome-colour overlay paints a band cell with the band's map colour at the block's own y (`ChunkBlocks.cells` + `y0`,
   colour table in the mesher; `MeshOptions.bands` makes a colour edit re-mesh).
9. Left: sky/fog preview swatch in the editor, a "test bed" (force a band), per-band statistics (share of the cut is in the legend), vertical zoom.
