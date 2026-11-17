# Content packs (`.mcsp`) - where they go and what is in them

A **content pack** is one file, `something.mcsp`, that carries what you made in the World Studio: today the world generation (the whole
config and its custom biomes), later (slices ST-4 to ST-6) entities, spawns, loot tables, structures and textures. Packs hold data only; nothing
in a pack is ever run. Old `.mcwg` world gen packs still work: they are read as packs with only a world gen part.

The setting is **Content Packs** (`content-packs`, Gameplay page; on by default). It does nothing for a world without packs. Off, the game
ignores every `content` folder and sends nothing to players.

## Folders

```
<game folder>/packs/                  the library: packs you made or downloaded (the old worldgen-packs/ is listed too)
<game folder>/cache/content/          packs a server sent you, kept by hash (a rejoin downloads nothing)
<world>/content/
    packs/10-villages-plus.mcsp       the packs this world uses, applied in file name order (a later pack wins on the same id)
    packs/20-deep-mobs.mcsp
    lock.json                         per pack: name, id, sha256, version, on/off; the numbers this world gave the packs' content
    backups/0001-add/ ...             the packs and lock as they were before a change (the newest 10; "Restore previous")
<server folder>/<level-name>/content/ the same, for a server's world
```

## Adding a pack to a world

| Where | How |
|---|---|
| Single player, new world | Create World > **Content Packs...** (first page): pick packs from the library, `Add >`, order with Up / Down. They are copied into the new world before its first chunk. |
| Single player, existing world | Singleplayer > select the world > Edit > **Content packs...** (the world must be closed). Changes are made at once, a backup first. |
| World Studio, a world folder | Open the world, sidebar **Pack**: *Apply to this world* (builds a pack from the editor and its texts), *Add a pack file...*, order / on-off / remove, *Restore previous*. |
| World Studio, a running server | Connect to the server, sidebar **Pack**: *Publish to server* (the server stores it, uses the world gen at once for new chunks and offers it to joining players). |
| Server Manager | The **Content** tab: add from the library (`packs/` next to the manager), add a file, order, on/off, remove. A running server reads the folder when it starts. |
| By hand | Copy the `.mcsp` into `<world>/content/packs/` (make the folders). The next start adds it to `lock.json`. |

A pack's **world gen part** becomes a new version of the world's world gen config (blending into existing chunks as always) the first time the
world starts with it, or at once from the Studio. The pack switches custom world gen on for that world, like the World Generation setting.
If several packs have a world gen part, the last one wins. Chunks that were already generated keep their terrain.

**Removing a pack is always safe**: packs only use 1.6.4 blocks and items. What the world built or filled stays; the Studio, the game and the
Server Manager say what a removal means before they do it. The world gen settings a pack brought stay as a version (use *Activate previous*
in the Studio to go back).

## Players joining a server

A Rust client announces the `MCRS|Content` channel; the server offers the hashes of its packs, the client asks for the ones its cache lacks,
and they arrive in chunks of 30 KB (about 1 MB/s per player). At most 32 MiB of packs are offered; a bigger set is not sent (the server log says
so). Everything is checked against its hash and read before it is cached. Vanilla clients never see any of this.

## The format

A zip, deterministic (sorted entries, fixed time stamps), read with limits (pack 64 MiB, 1024 entries, per entry below) and refused on a
`../` or absolute entry name. Pack format `2`; a newer one is refused with a message. Reading and writing a pack gives the same bytes.

| Entry | Content | Limit |
|---|---|---|
| `manifest.json` | `pack_format`, `id` (`a-z 0-9 _`, the namespace of the content: `villages_plus:tower`), `name`, `author`, `description`, `version`, `engine`, `needs` (other pack ids), `created_by`, `content_hash`, `worldgen` {`config_format`, `config_hash`} | 64 KiB |
| `worldgen/config.json`, `worldgen/biomes.json` | the world gen config and its custom biomes (as in a `.mcwg`) | 8 MiB, 1 MiB |
| `entities/<name>.json`, `spawns.json`, `loot/<name>.json`, `structures/<name>.json` + `.schematic`, `textures/entity/<name>.png` | the later slices' types: checked (JSON / PNG, textures at most 256 x 256) and carried | 64 KiB, 1 MiB, 256 KiB, 64 KiB + 4 MiB, 1 MiB each |
| `preview.png` | optional picture | 4 MiB |
| anything else | an **unknown section**: kept as it is and reported as a warning | 1 MiB |

`lock.json` gives every named thing a pack defines a whole number per world and kind (`entity`, `structure`, `loot`), counting up from 1 and
never reused: a pack that is removed and added back, or updated, gets its numbers again.

## Structures (ST-4)

`structures/<name>.schematic` is an MCEdit schematic exactly as imported (gzip NBT: `Width` / `Height` / `Length`, `Blocks`, `AddBlocks`, `Data`,
`TileEntities`; 1.6.4 block ids 0 to 173 only) and `structures/<name>.json` says where and how it is placed. Both files together are a
**structure**, called `pack_id:name` in the world. Entities in a schematic are not placed; chests, signs, spawners and the other block entities
are (a chest keeps the items of the file, or starts empty when the JSON names a `loot_table`, which ST-6 fills).

The JSON (every key optional; unknown keys are ignored; `format` 1):

| Key | Meaning |
|---|---|
| `kind` | `village` (a house of the village generator) or `standalone` |
| `entrance` | `north` (default), `east`, `south`, `west`: the face of the schematic with the front door. North is the low z index. A village road meets this face; a standalone structure turns around it |
| `air` | `clear` (default: air blocks remove what is there) or `keep` (air leaves the terrain) |
| `fit` | `foundation` (true), `foundation_block` (4), `clear_above` (true), `sink` (layers below the ground, 0) |
| `village` | `weight` (10), `max_min` / `max_max` (1 / 3: the most per village, a random number in the range), `replaces` (a vanilla piece: `small_house`, `church`, `library`, `farmer_house`, `butcher_shop`, `double_farm`, `farm`, `smithy`, `large_house`; empty = an extra house), `villagers` (1), `profession`, `desert_swap` (true) |
| `standalone` | `rarity` (`grid`: `spacing` 24 / `separation` 6 chunks like temples, at most one per region, times `chance`; or `chance`: that chance per chunk), `biomes` (ids; empty = any), `y_mode` (`surface`, `sea_level`, `underground` with `y_min` / `y_max`), `rotation` (`random` / `fixed`), `mirror` |
| `loot_table` | empty = chests keep the schematic's items; a table name (see [LOOT.md](LOOT.md)): the chests start empty and are filled from it |

A village house is placed like the vanilla pieces: it takes part in the weighted pick of `generateNextBuildingPiece` with its weight and a random
maximum drawn after the vanilla ones, faces the road (the entrance towards it), settles on the average ground height of its footprint and gets
its foundation and a cleared top. A world without custom village houses draws exactly what vanilla draws. Standalone structures are one extra
structure feature (`data/McsCustom.dat`); the first structure in pack order whose grid / chance / biome fits a chunk starts there.

Removing a pack: structures already built stay (vanilla blocks); saved starts of a structure that is gone place nothing any more.
A pack publish applies to chunks that are not generated yet.

World Studio: the **Structures** page (sidebar, Content) imports `.schematic` files, edits these fields with tooltips, shows a turntable of the
piece, and the preview dock's **Structures** tab shows it placed by the server's own code: a village with the house forced in (plains or desert)
or the structure at the middle of the area. *Export a region of the world* saves a box of an opened world as a `.schematic`.

## Entity variants, spawns and textures (ST-5)

A **variant** is a vanilla 1.6.4 mob with your texture, size, attributes, AI preset, drops and sounds (no new models until the mod system). It is
called `pack_id:name` in the world. `entities/<name>.json` is the variant, `textures/entity/<texture>.png` its sheet, `spawns.json` the rules that
make variants spawn. Removing a pack is safe: a mob saved as a variant loads as the plain base mob (its numbers are taken off; the tag stays, so
adding the pack back brings the variant back).

`entities/<name>.json` (every key optional except `name`; unknown keys are ignored; `format` 1):

| Key | Meaning |
|---|---|
| `name` | the name in death messages and tooltips ("Cave Zombie was slain by ...") |
| `base` | the vanilla mob: `pig cow sheep chicken mooshroom wolf ocelot horse squid bat zombie zombie_pigman skeleton creeper spider cave_spider silverfish witch slime magma_cube ghast blaze enderman villager iron_golem snow_golem` |
| `texture` | file name (no extension) of `textures/entity/<texture>.png`; empty = the base mob's own. The sheet has the base mob's shape (zombie 64x64, pig 64x32 ...) at 1x, 2x or 4x, at most 256x256 |
| `scale` | 0.5 to 2: render size and hitbox (slimes keep their own sizes) |
| `attributes` | `health`, `damage`, `speed`, `follow_range`: multipliers on the total (operation 2, stacks with Dynamic Mob Difficulty and the biome `mobs` modifiers); `health_value` > 0: exact maximum health instead; `knockback_resistance`: added amount 0 to 1 |
| `ai` | `default`, `passive` (never picks a target), `neutral` (fights back only) |
| `daylight` | `default`, `burns`, `safe` |
| `drops`, `replace_drops` | `{item, damage, min, max, chance}` (item ids of 1.6.4), in addition to the base mob's drops or instead |
| `xp` | -1 = the base mob's, else the experience points |
| `sounds` | `idle`, `hurt`, `death`: `""` the base mob's, `none`, or one of the 1.6.4 sounds the Studio lists |

`spawns.json`: `{"format":1,"rules":[...]}`; a rule has `mob` (`name` of this pack or `pack_id:name`), `list` (`monster`, `creature`, `ambient`, `water`;
absent = the base mob's own), `weight` (10), `group` (4: the most of this kind one spawn group makes), `biomes` (ids; the column's biome, or the band biome
where the spot is in one; empty = all), `light_min` / `light_max` (block light at the spot), `y_min` / `y_max`, `time` (`any`, `day`, `night`),
`dimension` (0, -1, 1), `enabled`. A rule adds the variant to the vanilla list of that biome; the biome's own mobs stay, the base mob's own spawn
rules (light, floor) still apply, and a biome's `mobs` modifiers (WG-G2) multiply on top of the variant's. The mob caps count a variant in its list's cap.
Villagers and golems cannot spawn naturally (only `/summon`).

`/summon pack:name [x y z]` (operators, level 2) makes one. The variant key is saved in the mob's NBT (`McsVariant`); the server tells our clients in synced
data slot 30, and the client draws the base model with the variant's texture (a texture of the synced pack, in the OpenGL and the Vulkan renderer) and scale.

World Studio: the **Entities** page makes a variant from a base mob (texture import with a size check against the base's sheet, size, attributes with
the resulting numbers, AI, daylight, drops, sounds); the **Spawns** page is one table of rules (each row: mob, list, weight, group, light, height, time,
dimension, biomes) with a by-biome summary; the **Textures** page lists the pack's sheets (import, replace, remove, save). There is no model turntable
in the Studio (the model code is the client's): the texture sheet is shown magnified.

## Parts: share one biome, structure or loot table (`.mcpart`)

User 2026-11-16: "we need to be able to import and export biomes and other features made, so someone could make a biome then add it to a pack".
A **part** is a zip with `part.json` (`kind` "mcpart", `version`, `studio`, texts, `items`) and the files the items refer to (the `.mcsp` layout:
`structures/`, `entities/`, `loot/`, `textures/entity/`, `worldgen/stamps/`). Items: biomes (with their placement rows as an option), custom trees,
formations, regions, shore variants, custom features, ores, stamps, structures, entity variants, spawn rules, loot tables, entity textures.
- **Export** ("Export..." next to an item, "Export parts..." on the Pack page and in the File menu): a tree to pick items; what they need is added and
  listed with checkboxes (a biome's stamps and biomes, a structure's loot table, an entity's texture and loot table ...).
- **Import** ("Import parts..." in the File menu and on the Pack page, or drop the file on the window): shows what the file holds, tick items; biomes
  get the next free id from 40 (never reused), other kinds are matched by name and a clash is renamed (`name_2`, titles "(2)"); references between
  the imported pieces follow. The world gen edit is one undo step; the result window has "Undo this import". Anything invalid goes to Problems.
- A file of a newer format is read as far as this Studio knows it, with a warning; an unknown key in the same format is refused.
Code: `crates/world-studio/src/parts.rs`, `parts_ui.rs`; decisions: `docs/decisions/pending/studio-parts.md`.
