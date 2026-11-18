# Studio audit slice B (biome lifecycle, save, selection): decisions

- Ctrl+S / File > Save: a world source runs "Apply to this world", a live source runs Publish (not activate), a pack saves in place. "Save as"
  on a world or server writes a JSON copy and keeps the source (the draft stays unsaved against the world). Ctrl+S on a draft with problems says
  "Not applied" and writes nothing.
- Registry: `Cx.reg_ids` became `Cx.reg_names` (custom (name, id) pairs of the world's `biome_ids.json`), re-read after every apply, content apply
  and server publish (`live::Out::Done`). `unique_name` and `next_band_id` skip registered names and ids (a deleted biome's name is the world's).
  A name or id of the document that clashes with the registry is an issue on `band_biomes[i].name` (shown in the editor and the Problems panel,
  not part of the validator, so it does not block the Apply button; the apply still refuses with the registry's message).
- Remove biome = `biome_refs::removal_edits`: an entry that names the biome goes; an id list loses the id; an entry whose id list becomes empty
  goes too (an empty list would mean "everywhere"); a region whose ring / ridge band / only table row is the biome goes, and so does its name in
  the formations' region filters (a formation left with no region goes). No confirm dialog: the Remove tooltip lists what is repaired, Undo is one step.
- Reset page: the Vertical page removes only biomes without `base_height`, the Surface page only those with it; the references of the removed
  ones are repaired the same way. The Surface page's reset still empties `layers.shore_variants` / regions / river lists (it did before).
- Own shape off removes layers, graph, stamps and strata as well (not only terms and surface rules); the tooltip says so and Undo restores.
- Builder: follows the biome open in the editor (selection index kept in egui memory under `band-biome-sel`); a manual pick holds until the
  editor's selection changes; MC_STUDIO_BUILDER `biome=` still wins the first frame.
- New biome colours: a 10-colour green palette cycled by id (id 40 keeps the plains green), no new config key (a Studio-only `map_color` would
  change the hash/format).
- Decoration page: "vanilla biomes" wording plus a link to the Surface page (`Op::Focus("goto:surface")`).
