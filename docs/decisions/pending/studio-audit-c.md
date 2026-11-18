# Studio audit slice C (per-biome caves, ravines, surface ruins, rock strata editor): decisions

User answers 2026-11-16 (audit report finding 13, 14 (b)(e)): caves/ravines per biome, a ruins switch per biome, a strata editor. Not now:
ore multipliers, player spawn switch, shore choice.

- Keys: `cave_amount`, `ravine_amount` (`Option<f64>`, 0..=4) and `surface_ruins` (`Option<bool>`) on `BiomeDecorator`, so they exist for the
  vanilla biomes (`decorators[]`, Decoration page) and for custom biomes (`band_biomes[].decorator`, biome editor), like the lake chances.
  Absent = the world's / the ruins' own lists; skipped when absent, so every existing config keeps its text and pinned hash.
- Amount semantics: a multiple of the world's carvers (`carvers.caves` / `carvers.ravines`), not a replacement. World caves switched off =
  no caves anywhere, whatever a biome says (a biome cannot bring caves back). 0 = none, 0.5 = half the cave systems, 2 = twice as many.
- How it carves (`mc-core/src/overworld/carve_amounts.rs`): passes. Pass 0 is the vanilla carver with the vanilla seeds and draws; passes
  1.. are extra starts from a pass seed (world seed xor a salted hash), so they never touch a pass-0 draw. Each start gets a bar
  `pass + u`, `u` from a SplitMix hash of its start seed (no Random draw); a column keeps the start's cells only where its biome amount is
  above the bar. The mask only skips writes in `carve_ellipsoid`; the water test, the room's early stop and every draw are the unmasked
  carver's, so an unset column next to a set one is the vanilla column byte for byte (tested). A cave crossing into a biome with a lower
  amount ends at the biome border (a wall), the same as the extra carvers' biome lists.
- Vanilla path: `CarveAmounts::of` is `None` when no row sets an amount, and a chunk whose 256 columns all have amount 1 also takes the
  untouched carver. Lookup of a biome id follows `GenConfig::decorator` (vanilla row, then custom biome, then plains' row).
- Blending (`carve_chunk_mixed`): each config (new and old stamps) uses its own amounts on this chunk's columns; passes run as many as the
  largest config needs. Not covered by a test of its own (the vanilla path of that function is unchanged when no config sets amounts).
- Deep band and Beta 1.7.3 mode: amounts are not read (the deep band has no column biome; beta has its own cave code).
- Surface ruins: a biome's switch replaces the built-in surface ruins' biome lists for that biome only (`StructureFeature::ruin_biomes`,
  built from the config in `ChunkSource::apply_custom_structures`); packs' structures keep their own lists. The world switch
  `structures.surface_ruins` still has to be on. Custom biomes: the editor shows a checkbox in Structures (on = `true`, off = key absent =
  none, as before); vanilla biomes: Default (yes/no from the lists) / Yes / No on the Decoration page.
- Format: `FORMAT_VERSION` 3 (identity migration 2 -> 3). A config is written as 3 only when a row sets one of the three keys, so a
  format-2 build says "written by a newer version" instead of "unknown key"; lakes alone stay 2, everything else 1.
- Strata editor (`world-studio/src/strata_ui.rs`): one widget for a formation's "Strata (bands)" material and a surface biome's `strata`
  (band list with block / meta / thickness, move / remove / add, lean x/z, shuffle, optional from/to y for a biome). Presets: mesa (the
  formations' `mesa_bands`) and sandstone (new: sandstone, smooth, chiseled, one hardened clay line). The biome section edits the whole
  list per change and keeps keys it does not show (wobble). Shown for surface biomes only, like layers and stamps.
- Links: "Caves here" lists the extra carvers whose `biomes` names the biome (`vertical::carvers_naming`); a link is
  `Op::Focus("goto:carvers.extra[i]")` (Caves page + that carver's 3D handles) or `goto:caves`.
- Previews: the 3D view carves with the amounts (`carve_chunk_amounts`) and its carve key, and the side view's shape key, include
  `carve_amounts_key`.
- Not done: the exactness fuzz does not draw the new keys (adding draws would reshuffle its existing cases).
