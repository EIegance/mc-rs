# studio-parts: World Studio part export / import (`.mcpart`)

Coordinator decisions (binding): one file type `.mcpart` (zip: `part.json` + referenced files), dependencies pulled in on export and listed with
checkboxes, import shows the contents and lets you tick items, biomes get the next free id from 40 (never reused), other kinds by name, clashes
renamed, one undo step, invalid things reported in Problems, versioned format. Code: `crates/world-studio/src/parts.rs` (format, catalogue,
import plan, tests) and `parts_ui.rs` (windows).

What the brief left open, and what was picked:
- **Rename style.** File-name stems (entities, structures, loot, textures, biome registry names) only allow `a-z 0-9 _ -`, so a clash becomes
  `name_2` (stamps `name-2`). Titles / labels (a biome title, an entity name, a structure title) get the "(2)" form of the brief.
- **Items.** biome, tree (one custom tree; goes into the biome picked in the import window, or into its own biome when that comes along),
  formation, region, shore variant, custom feature, ore (only entries not in the vanilla list), stamp, structure (+ schematic), entity variant,
  spawn rule, loot table, entity texture. Decorators are not a list item (a biome's decorator row is part of the biome); custom blocks do not exist yet.
- **Placement rows** (export option, default on): the rows of `layers.placements / rare_variants / sub_biomes / biome_sizes / biome_rivers`
  that name the biome by id, and the `bands` rules that name it by name. Ids in them are remapped; an id of a biome that did not come along stays
  and the validator reports it in Problems.
- **Dependencies:** biome -> stamps and the biomes it names; formation -> biomes, regions (by name), stamps; region / shore variant / feature ->
  biomes; structure -> loot table and biomes; entity -> texture and loot table; spawn rule -> entity and biomes; loot -> nested loot tables.
  A dependency can be unticked on export (the import then says what is missing). References to the pack's own loot tables are written bare in the
  file (portable) and get the importing pack's id as prefix on import.
- **Strict vs. "warn about the rest".** A file of the same format with an unknown key or kind is refused (crate convention); a file with a higher
  `version` is read as far as this Studio knows it, the rest is skipped with a warning.
- **"One undo step".** The world gen edit is one `Op::Many` (Ctrl+Z). The content pages (entities, structures, loot) have no undo, so the
  "Parts imported" window has "Undo this import": it undoes the edit (if nothing was edited after it) and removes what the import added.
- **Invalid pieces.** A world gen piece that does not fit the config types is left out and listed (import window, result window, Problems as
  "part import"); a piece that is only out of range goes in and the usual validator Problems show it. Problems of the last import stay until the
  next import or an undo.
- **Stamps** import into the Studio's own stamp folder (saved), under a free name; the same content already saved is not saved twice.
- **No `mc_update::COMPAT` bump:** a Studio-only file format, no block / item id, packet or world format change.
- Drag and drop: a `.mcpart` dropped on the window opens the import window (works where winit reports the dropped path).
