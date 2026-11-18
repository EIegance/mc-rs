# World Studio as the all-in-one modding tool - plan (2026-10-28)

User request (2026-10-28): World Studio becomes "an all in one sort of modification tool": new entities based on existing ones (own
textures, where and when they spawn), new biomes with spawns / palettes / modifiers, structures imported from schematic files (a new
village house with its odds, seen in the preview), loot tables and textures. Plus a UI refresh ("feels really clunky ... better
organisation, tool tips") and a cleaner 3D preview ("often has some rendering errors ... very noisy").
User (2026-10-28, later): rush it. UI refresh and preview fixes first, then the content foundation, aiming at a user build soon. Light
testing (the user tests): a few core tests per slice, large slices.

Plan only. Rules: CLAUDE.md (extension behind a setting, our client + server only, offline, no game assets committed). Queued before
this: WG-G1 / WG-G2 (worldgen PLAN section 13). Screenshots of today's Studio: `img/` (seed 12345, release build of `4715bd81`).

## 1. Getting changes into worlds and servers (the user's question: "is there a folder ...?")

**Yes: one folder per world, `<world>/content/`, and one library folder per game, `<game dir>/packs/`.** Built on what exists: the
per-world `worldgen/` folder (versions, `active.txt`, backup + "Apply to this world"), `.mcwg` packs (PACKS.md), the Server Manager's
World Gen page and its "World Studio" button, the admin socket's Publish + Activate, and `<game dir>/worldgen-packs/` in Create World.

```
<game dir>/packs/                      the library: .mcsp packs made or downloaded (worldgen-packs/*.mcwg still listed)
<world>/content/
  packs/10-villages-plus.mcsp          the packs this world uses, applied in number order (a later pack wins on the same id)
  packs/20-deep-mobs.mcsp
  lock.json                            per pack: name, sha256, version, enabled; the ids this world gave its content (section 2.2)
  backups/                             the previous lock + packs of each change (undo = "Restore previous", like "Activate previous")
<world>/worldgen/                      unchanged: a pack's world gen part is applied as a new worldgen version (blending as today)
```

| Where | How a pack gets in |
|---|---|
| World Studio, a world opened (closed in the game) | **Apply to this world**: backup zip (as today), pack written to `content/packs/`, `lock.json` updated, its worldgen part becomes a new version. |
| World Studio, connected to a running server | **Publish**: the server stores the pack the same way and applies what is live-safe at once (table below); the rest on the next start. The Studio says which. |
| Game: Create World / Edit World | A **Content packs...** button (World Generation extension on): pick from the library, order, remove. Edit makes a backup first. |
| Server Manager | A **Content** page next to World Gen: the world's packs, add from the library, order, enable / remove, "World Studio" button. |
| Clients | Nothing to do: on join the server sends the packs the client does not have (`MCRS|Content`, section 2.6), cached by hash in `<game dir>/cache/content/`. |

**Live vs restart.** Live (server-only data, takes effect for what happens next): loot tables, spawn rules and weights, structure odds
and new structure kinds (new chunks only), world gen (as today), entity attributes / drops of mobs spawned from then on. Restart (or
all clients rejoin): anything a client draws or must know before the world shows - entity textures and looks, new entity variants,
biome colours of new biomes. Rule in code: a pack diff is split by kind; the client-facing part is marked "pending restart" in `lock.json`.

**Removing a pack whose content the world already uses** is always safe, because content packs only use 1.6.4 blocks and items
(section 2.1). The Studio / Server Manager show a usage note first (entities counted when loaded, structures from the saved starts):
- Entities: every custom entity *is* a vanilla entity with a `Variant` tag. Without its pack it loads as the plain base mob (the tag is
  kept, inert; adding the pack back restores it). Attributes from the pack were applied as modifiers with fixed UUIDs and are removed on load.
- Placed structures: their blocks are vanilla blocks and stay. Saved starts that name a removed piece stop extending (unknown piece ids
  are skipped, as unknown ids in "Features" are today); no new ones generate.
- Loot: 1.6.4 fills chests when the structure is generated, so filled chests keep their items; new chests and mob drops are vanilla again.
- Biomes: the existing worldgen rules (biome ids stay in chunks, the registry keeps the name).

## 2. Content architecture

### 2.1 Principles
- **Data only, variants of vanilla.** Until the mod system (M5-M7 of `docs/decisions/pending/item3-mod-system.md`) there are no new
  block or item ids. New content is vanilla things with other data: an entity variant of a vanilla mob, a structure made of 1.6.4
  blocks, a loot table of 1.6.4 items, a biome (exists). That is why removing a pack is safe and why no client code per pack is needed.
- **Namespaced ids** `pack:name` (as the mod system's `modid:name`), numeric ids allocated per world in `lock.json`, never chosen by
  the pack (the biome registry's rule, ids from 40, generalised).
- **Vanilla unchanged without packs**: a world without `content/` (or with the `content-packs` setting off) runs today's code paths and
  Random draws; every golden stays identical. With packs, vanilla draw order may change (no seed parity, as in the worldgen plan).
- **Same code in Studio and server**: a new crate `mc-content` (serde types, validation, pack read/write, schematic reader, loot roll,
  placement rules), linked by mc-core, mc-server, client, world-studio, server-manager (like `mc-worldgen-config`).
- **Future mod system**: the pack loader becomes M12 ("data packs: a built-in mod that reads JSON"). Mods later add what data cannot:
  new blocks / items, models, AI goals, attacks; packs reference them by name (`ai: "mymod:leap"`), and a pack that needs a missing
  mod is refused with a plain message.

### 2.2 Pack format: `.mcsp` (Studio pack), the superset of `.mcwg`
Same zip rules as PACKS.md (deterministic, sorted, size limits per entry, zip-slip refusal, nothing extracted to disk, newer formats
refused, `format` migrations). `pack_format` 2; a `.mcwg` (format 1) is read as a pack with only world gen.

| Entry | Content | Limit |
|---|---|---|
| `manifest.json` | name, author, description, version, `pack_format`, `engine`, content hash, needs (other packs, later mods) | 64 KiB |
| `worldgen/config.json`, `worldgen/biomes.json` | as `.mcwg` today (optional) | 8 MiB |
| `entities/<name>.json` | entity variants (2.3) | 64 KiB each |
| `spawns.json` | spawn rules: per biome / band biome / the Deep, vanilla mobs and variants | 1 MiB |
| `loot/<name>.json` | loot tables (2.5) and which vanilla tables they replace | 256 KiB each |
| `structures/<name>.schematic` + `structures/<name>.json` | the blocks (MCEdit format) + placement / village rules (2.6) | 4 MiB each |
| `textures/entity/<name>.png` | entity sheets (2.4) | 1 MiB each, 16 MiB per pack |
| `preview.png` | optional | 4 MiB |

Pack at most 64 MiB, 1024 entries. `lock.json` in the world: per pack the sha256 and the id table (`"villages_plus:tower" -> 3`,
`"deep_mobs:cave_zombie" -> 1`); ids are never reused within a world.

### 2.3 Entity variants ("based on existing ones")
| Data (pack) | Code (mod system later) |
|---|---|
| `base`: any vanilla living mob (zombie, skeleton, spider, creeper, slime, cow, pig, wolf, villager ...); its model, AI and sounds | new models / animations |
| `name` (death messages, name plate off), `texture` (a sheet in the base's layout, 1x / 2x / 4x its size) | new AI goals, attacks, projectiles |
| `scale` 0.5-2.0 (hitbox and render; the base's `setSize` times scale) | new behaviours on interaction |
| attributes: health, speed, damage, follow range, knockback resistance (modifiers with fixed UUIDs, the DMD 2.2 mechanism) | new items in hands beyond 1.6.4 ones |
| flags the base already has in code: burns in daylight, can pick up items, child chance, equipment chances, held item / armour | |
| `drops`: a loot table (replaces or adds to the base's), xp | |
| sounds: pick vanilla sounds + pitch for idle / hurt / death | |
| spawn rules (in `spawns.json`): biomes, weight, group size, light range, y range, day/night, surface / caves, dimension; WG-G2's biome modifiers stack | |

Server: `Entity` keeps its vanilla kind; `EntityBase` gets `variant: Option<u16>` (NBT `Variant` = the namespaced name, so ids may
change between worlds), applied at spawn (attributes, size, equipment) and read by drops / sounds. Wire: the vanilla spawn packet with
the base type, plus the variant in a free DataWatcher slot (to verify in the porter brief; else an `MCRS|Content` message after the
spawn). Client: the base's renderer with the variant's texture (a dynamic texture key `content:<pack>/<file>`, uploaded once per
join, GL and Vulkan) and a scale; no atlas involved (entity textures are separate textures in 1.6.4).

### 2.4 Textures
Import PNG in the Studio: checked for size (the base sheet times 1/2/4, at most 256 x 256), converted to RGBA8, stored in the pack. The
Studio shows the sheet over the base's UV layout and the mob on a turntable (2.7). Block / item retextures are a resource pack thing the
client already supports (`resources.rs`); a "world resource pack" sent by the server is question 6 (it would need the block atlas
rebuilt at join: the existing resource pack reload path). Sync size limit: 32 MiB of packs per world by default (server setting).

### 2.5 Loot tables
Own JSON close to 1.6.4's `WeightedRandomChestContent` (`LootEntry { item, damage, min, max, weight }` exists in `mc-core::item`):
`{ "rolls": [min, max], "entries": [{ "item": "iron_ingot", "damage": 0, "count": [1, 5], "weight": 10 }] }`, item names from the
generated tables (1.6.4 items only), plus `"enchant": {levels}` for books / gear. Hooks: every vanilla chest table (dungeon, mineshaft,
stronghold corridor / crossing / library, desert and jungle temple, village blacksmith, bonus chest), mob drops per vanilla mob or
variant (replace or add), fishing (1.6.4 always gives a raw fish: a table makes it a real one), custom structures' chests. The Studio
shows every vanilla table as the default (vanilla values in the tooltips) and a **roll simulator** ("100 chests": items, mean counts).
A world without overrides keeps today's code and draws.

### 2.6 Structures from schematic files
- **Reader**: MCEdit `.schematic` (NBT: `Width`, `Height`, `Length`, `Materials = "Alpha"`, `Blocks`, `AddBlocks` optional, `Data`,
  `TileEntities`, `Entities`; index `(y * Length + z) * Width + x`). Ids above 173 or unknown are listed and refused (or mapped to air on
  request). Tile entities kept: chests (items or a loot table name), signs, spawners (vanilla mob or variant), flower pots, command blocks
  off. Entities: paintings, item frames, villagers optional. Air in the schematic = "keep terrain" or "clear" (per structure).
- **Rotation**: 4 facings with a metadata rotation table for 1.6.4's directional blocks (stairs, doors, torches, ladders, logs, rails,
  levers, buttons, beds, pistons, signs, vines ...), one tested table.
- **Village pieces**: a new piece kind `Custom(id)` in `piece_weights` (`structure/village.rs`): weight, random max per village (as
  vanilla's `VillagePieceWeight`), its size from the schematic, the entrance (the side and offset the road meets, picked in the Studio),
  ground fitting as vanilla (`update_height` average, footing filled down), villagers (count, profession), the desert block swap. Saved
  in "Features" by id; unknown ids skipped (section 1). **Replacing a vanilla piece**: the same slot (weight, max) with a schematic instead
  of the vanilla builder; "Export vanilla piece as schematic" in the Studio gives the starting point for MCEdit.
- **Standalone structures**: temple-like grid placement (spacing, separation, salt), biomes, y mode (surface, sea floor, underground
  range, the Deep), random rotation, max slope, saved as a structure start so it survives restarts.
- **Studio preview**: the 3D test bed places the structure at the centre (or generates a village with the custom piece forced in) on
  the chosen seed; odds are checked with a "villages in N chunks" counter.

### 2.7 Studio pages for content
Entities (list, base picker, texture import, numbers with vanilla values, turntable: a small box renderer over the base's model
parts, ported from `client/src/entity_model.rs` shapes), Spawns (per biome table, with the WG-G2 modifiers), Structures (import, entrance,
odds, preview), Loot (tables, simulator), Textures (all images in the pack, replace / export), Pack (manifest, contents, Export, Apply /
Publish, usage note).

## 3. UI refresh (audit of `4715bd81`, window 1280 x 780)

Findings (screenshots `img/a_*.png`, `img/p_*.png`):
1. Vertical space: a 50 px "MINECRAFT 1.6.4 REMAKE" banner plus two toolbar rows: ~170 of 780 px before any content.
2. Toolbar mixes file, edit, play and pack actions in two rows, no menus; "Keep world" floats next to "Fly through".
3. Three columns whose widths jump per tab (the preview starts at x 516, 640 or 860 px); on the map pages the preview runs off the right edge
   ("Follow the p...", map and legend cut, `a_biomes_map.png`); row buttons cut ("Re", `a_surface_builder.png`).
4. The 3D viewport is ~735 x 280 px under five rows of controls; preview stats ("2680165 faces, 1426 draw calls ...") in the main UI.
5. One flat list of 11 pages mixing vanilla tweaks and the builder ("Surface biomes", "Vertical biomes", "Below bedrock").
6. Long raw numeric rows: Decoration has 10 "(1 in N)" numbers then heights; Ores 7 rows x 9 ores in one scroll; no units, no sliders
   for small ranges, vanilla value and range as trailing text that wraps (`a_decoration.png`).
7. Tooltips exist on labels (schema `tip`) but not on values; many preview controls have none (`on_hover_text` appears 1-18 times per UI file); nothing says what a field does
   to the preview; no search, no "changed only" filter, undo has no history list, no help overlay.
8. Controls differ per view: "off", "Reset", "Origin" as small / normal buttons; the 3D tab and the builder tab repeat the same controls.

Proposal (same colours, fonts, Minecraft-style headings):
- **Layout**: slim header (app name small, document name + source, Apply / Publish, problems badge); menu bar File / Edit / View /
  World / Help; left **sidebar with groups** - World gen (Biomes, Terrain, Sea level, Caves, Ores, Decoration, Lakes & dungeons,
  Structure spacing, Below bedrock, Vertical bands), Biome builder (one entry per custom biome + "New"), Entities, Spawns, Structures,
  Loot, Textures, Pack; centre the page; right a **resizable preview dock** (splitter, min width, can float big) with a compact icon toolbar;
  stats behind an "i" toggle in the status bar.
- **One row widget** for every parameter: label | control (slider when the range is small, drag value otherwise) | unit | a dot when
  changed | reset icon. **Tooltip on the whole row**: what it does, vanilla value, range, unit, what the preview redoes. Schema `Spec`
  gets `unit` and `effect`; a test fails when a field has no tip.
- **Search** (Ctrl+F) over every row of every page (jumps to the page and flashes the row), **Changed only** filter, **undo history**
  list (Edit menu), F1 help overlay with the shortcuts.
- **Shortcuts**: Ctrl+S / Ctrl+Shift+S, Ctrl+Z / Ctrl+Y, Ctrl+F, Ctrl+E export, Ctrl+1..9 sidebar groups, F5 redo preview, 1/2/3
  surface / x-ray / ores, C camera mode, R reset camera, Tab next preview tab.

## 4. 3D preview: errors, causes, fixes

Found in code and screenshots (`img/p_*.png`, `img/q_*.png`):

| # | What the user sees | Cause | Fix |
|---|---|---|---|
| E1 | Chunks vanish / pop at the screen edges when orbiting tall terrain, and with the deep layer on | frustum test uses a box `y 0..128` for every chunk (`gl3d.rs:298`) while rows go to 640 (tall + deep bias 128: the whole surface is above row 128) | per-chunk real y bounds from the mesh |
| E2 | Shimmering speckle ("noise") on snow, leaves, grass, stone at 16-48 chunk views (`p_orbit_far`, `p_tall_far`); crawling edges | atlas sampled `NEAREST` with no mipmaps (`gl3d.rs:220`): a block is 1-3 px, so 16 texels fight per pixel; no MSAA (`main.rs:80`) | per-tile mip chain with alpha coverage (reuse the pure functions of `client/src/atlas_mip.rs`), atlas as a texture array, trilinear + 8x anisotropic; 4x MSAA |
| E3 | Ore view is a mush with chunk-shaped brightness steps; water / ice brightness changes per chunk and flickers after edits (`p_ores`) | see-through pass not sorted: chunks in `HashMap` order, faces unsorted, depth writes off (`gl3d.rs:292`); the ore view draws the whole world at alpha 66 | sort chunks back to front each frame; ore view: dimmed world drawn once into depth (opaque, darkened) plus a fresnel-ish ghost, ores on top |
| E4 | Snow layers, rails, carpets, lily pads and shorelines flicker far away on big / tall previews | perspective near plane 0.3, far 6000, 24-bit depth (`camera.rs:130`): ~0.08 block at 650 blocks, 0.2 at 1000 | near = clamp(dist / 200, 0.3, 8), far fitted to the area |
| E5 | Slits in flowing water down slopes | side face between two water blocks of different levels culled as "same family" (`mesh.rs` fluid faces) | emit the part above the lower neighbour |
| E6 | Tall / deep presets: the orbit camera starts below the terrain (`q_deep`), the isometric test bed crops peaks (`a_surface_builder`) | fixed framing heuristics (`Camera::lift`, `drop_for_deep`) | frame the meshed area's real bounding box |
| E7 | Everything looks noisier than needed | the viewport is ~735 x 280 px (section 3, item 4) | the UI refresh's preview dock |

(E1, E4, E5 are from reading the code with the trigger described; E2, E3, E6, E7 are visible in the screenshots. The screenshot hook
ignores `MC_STUDIO_SIZE` - every capture is 1280 x 780; fix with the refresh.)

**Post-processing, most for the least** (cost estimates for a 1280 x 720 viewport on a weak iGPU): render the preview into its own
framebuffer (4x MSAA colour + depth, resolved), then one fullscreen pass, then into the egui rect.

| Effect | Gain | Cost | Plan |
|---|---|---|---|
| Mipmaps + anisotropic (E2) | the biggest: removes most "noise" | ~0, build of mips on load | yes |
| 4x MSAA | clean edges while orbiting | ~0.3-0.6 ms | yes (option) |
| Distance fog / aerial haze to the sky colour | depth, hides far-field aliasing, nicer horizon | ~0 (in the terrain shader) | yes |
| Sky gradient + soft sun direction (hemispheric light on the baked face shade + AO) | less flat | ~0 | yes |
| Colour grade (contrast, saturation, slight vignette) | "looks finished" | ~0.1 ms | yes, mild |
| Depth edge outline (iso / builder views) | diorama look, slice reads clearly | ~0.2 ms | yes, iso only by default |
| SSAO | little on top of the baked voxel AO | 1-2 ms | no |
| Shadow maps | nice, expensive, many artefacts | 2-4 ms + work | no |

All behind View menu toggles (defaults on; the Studio is a tool, not the game, so no vanilla setting is involved).

## 5. Slices (large; few core tests each; S < 1 day, M 1-3, L more)

| id | slice | size | needs | core tests |
|---|---|---|---|---|
| ST-1 | **UI refresh**: header + menus, sidebar groups, resizable preview dock, row widget with units / tooltips / reset, search, changed-only, undo history, shortcuts, help overlay, stats to the status bar, `MC_STUDIO_SIZE` fix | L | - | every field has tip + unit; existing studio tests pass; screenshot set for the user |
| ST-2 | **Preview fixes + look**: E1-E6, own framebuffer with MSAA, texture-array atlas with mips + anisotropic, sorted see-through pass, new ore view, fog, sky, grade, iso outline, View toggles | M | - | chunk bounds; back-to-front order; mips never mix two tiles |
| ST-3 | **Content foundation**: crate `mc-content` (`.mcsp` read/write, `.mcwg` as format 1, lock + ids, validation), `<world>/content/` + `<game dir>/packs/`, server loads at start, `MCRS|Content` sync + client cache, `content-packs` setting, Studio Pack page (Export / Apply / Publish), Create / Edit World picker, Server Manager Content page | L | ST-1 | pack round trip byte-identical; world without `content/` = goldens identical; join sync of a 2-pack world |
| ST-4 | **Structures**: schematic reader, rotation table, standalone placement, village custom pieces + vanilla piece replacement + export, Studio Structures page with test-bed / village preview | L | ST-3 | schematic round trip; a rotated known piece; vanilla villages unchanged; Studio placement = server placement for one seed |
| ST-5 | **Entity variants + spawns + textures**: variant data, spawn rules (with WG-G2 modifiers), server spawn / NBT / drops / sounds, client render (GL + Vulkan) with texture and scale, Studio Entities / Spawns / Textures pages with turntable | L | ST-3, WG-G2 | variant NBT round trip; a variant spawns with its attributes; removing the pack loads the base mob |
| ST-6 | **Loot tables**: format, vanilla tables exported as defaults, chest / mob / fishing hooks, Studio Loot page + simulator, live publish of loot / spawns / odds | M | ST-3 | vanilla tables reproduce vanilla draws; round trip |

Order (recommended): WG-G1, WG-G2 (queued) -> **ST-1 and ST-2 in parallel** (ST-2 keeps to `gl3d.rs`, `mesh.rs`, `camera.rs`,
`atlas3d.rs`; ST-1 to the layout files; `view3d.rs` controls merge by hand) -> **user build** -> ST-3 -> ST-4 (the user's village house
example) -> ST-5 -> ST-6 -> user build. ST-6 is the smallest content slice and can move before ST-4 if wanted.

## 6. Questions for the user (recommendation first)

1. **Pack format**: one new `.mcsp` "Studio pack" that also holds world gen and still reads `.mcwg` (recommended), or keep the `.mcwg` name for everything.
2. **Entity models**: custom entities = a vanilla base model + your texture + scale until the mod system (recommended); a simple box-model editor later (M) if wanted.
3. **Structure files**: MCEdit `.schematic` first (1.6.4-era, exact ids; recommended); Sponge `.schem` (newer editors, needs a name map to 1.6.4 blocks) next; 1.10+ `.nbt` structure files only on request.
4. **Loot format**: our own JSON close to 1.6.4 chest contents (recommended), or a subset of modern Minecraft loot tables (conditions / functions) for familiarity.
5. **Sending content**: the server sends packs to joining clients automatically, cached by hash, 32 MiB cap (recommended), or players install packs by hand.
6. **World resource pack** (block / item retextures carried by a world's pack, applied while connected): later (recommended), or in ST-3.
7. **Removing a used pack**: allowed with a usage note, content falls back to vanilla (recommended), or refused while used.
8. **Live publish**: loot, spawns, structure odds and world gen live; entity looks / textures after a restart (recommended), or everything only at restart (simpler).
9. **Defaults**: `content-packs` setting on by default (it does nothing without packs; recommended) - your call, as for every extension.

## 7. User answers (2026-10-28)

1. Pack format: the new `.mcsp` (reads `.mcwg` as format 1) - as recommended.
2. Custom entities: a vanilla base mob + texture / scale / attributes / AI preset / drops / sounds / spawns; no new models
   until the mod system - as recommended.
3. Structures: MCEdit `.schematic` first, Sponge `.schem` in a later slice - as recommended.
4. **Loot tables: modern Minecraft style** (pools with rolls, entries with weights, conditions and functions), NOT the
   recommended 1.6.4-shaped JSON. Hard requirement: the vanilla default tables must roll exactly like 1.6.4 (same random
   draws, same order, same results for the same seed) - test it against the 1.6.4 behaviour (chest contents of dungeons,
   temples, strongholds, mineshafts, villages' blacksmith, bonus chest; mob drops; fishing).
5. Servers send packs to our clients on join, cached by hash, 32 MiB cap - as recommended.
6. A world resource pack (vanilla texture overrides): a later slice, after ST-6 - as recommended.
7. Removing a pack that a world uses: allowed and safe (base-mob fallback, structures and items stay, backup first).
8. Live vs restart split as in section 1 - as recommended.
9. The `content-packs` setting: on by default.


## 8. Per-biome settings (Studio audit slice C, user answers 2026-11-16)
- YES: caves and ravines per biome (a cave amount and a ravine amount, 0 = none, unset = the world's; the biome editor lists the extra
  carvers whose biome list names the biome, with links); a per-biome Surface Ruins switch; a Rock strata (mesa bands) editor in the biome editor.
- NO (not now): per-biome ore multipliers, a player spawn switch, a shore choice.
- Built as `decorators[].cave_amount` / `ravine_amount` / `surface_ruins` (also in a custom biome's `decorator`), config format 3;
  details in `docs/decisions/pending/studio-audit-c.md`.
