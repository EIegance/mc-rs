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
