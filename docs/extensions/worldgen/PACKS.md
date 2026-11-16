# World gen packs (`.mcwg`, WG-F5)

A pack is a zip file with a world gen config and the custom biomes it needs, for sharing. **Data only**: nothing in it is ever run, and
nothing is extracted to disk (the entries are read into memory). Code: `crates/mc-worldgen-config/src/pack.rs`.

## Layout

| Entry | What | Limit (inflated) |
|---|---|---|
| `manifest.json` | `pack_format` (1), `name`, `author`, `description`, `config_format`, `engine`, `config_hash` (SHA-256, 64 hex), `created_by` (app + version) | 64 KiB |
| `config.json` | the canonical config JSON (`WorldgenConfig::pretty_json`; `format` migrations apply) | 8 MiB |
| `biomes.json` | `{"format": 1, "biomes": [{"name", "id", "title"}]}`, sorted by id; must list exactly the config's `band_biomes` (the full definitions live in `config.json`) | 1 MiB |
| `preview.png` | optional, the Studio's 2D map at export time, at most 512 px (read: at most 1024 x 1024) | 4 MiB |

The zip is **deterministic**: entries sorted by name, timestamps 1980-01-01, deflate level 6 (the PNG stored), no extra fields. One config
and one set of texts always give the same bytes. The manifest holds no export time for that reason.

A content pack (`.mcsp`, ST-3) holds the same config and biomes as `worldgen/config.json` and `worldgen/biomes.json`, and carries the sculpted
stamps the config names as `worldgen/stamps/<name>.stamp` (read: registered in the stamp library; a name nobody carries is a warning and the
carvers that use it make nothing).

## Reading (what import checks)

* Pack file at most 16 MiB, at most 32 entries, every known entry within its limit even when the zip header lies (the stream is cut at the
  limit). Entry names must be plain relative paths: `..`, a leading `/`, `\`, `:` or control characters refuse the **whole** pack (zip-slip).
  Directory entries are skipped; any other unknown file is ignored with a warning ("ignored the file ...").
* `pack_format` newer than 1, `engine` newer than this game's, or a config `format` newer than this game's: refused with a plain message.
* `config_format` in the manifest must equal `config.json`'s `format`. An older config format runs the `format` migrations
  (`document::MIGRATIONS`) and a note says so; a config that does not load or validate is refused with the validator's paths
  (`terrain.sea_level: ...`). A `config_hash` that does not match is only a warning (the pack was edited), except for upgraded packs.
* A custom biome named like a vanilla biome is refused.

## Applying to a world (id mapping by NAME)

A chunk stores biome ids, so a pack's ids cannot simply be copied into a world. `plan_import(pack, world_registry)`:
1. a biome whose **name** the world already has keeps the world's id (the pack's definition replaces its settings);
2. a new name keeps the pack's id when the world does not use it;
3. the rest get the lowest free id from 40.

Every reference in the config is rewritten at once (`band_biomes[].id` and `.decorator.biome`, `decorators`, the biome table, cold keep /
fallback, placements, rare variants with parents / neighbours / shore, sub-biome rules, band rule parents), the result is validated again,
and the world's registry must accept it. A world with no free id left refuses the pack. A world without custom biomes gives the identity
mapping, so the config hash survives export -> import.

## In the app

* **World Studio**, second toolbar row: **Export pack ...** (name, author, description, "include a picture of the map") and **Import pack ...**.
  Import shows a summary first: who made it, the biomes (new / already there / remapped, with ids), the differences to the open config, notes.
  **Load into the editor** puts the (remapped) config into the editor as one undoable step; for an opened world, **Apply to this world**
  then makes it a new version through the usual path (checks, frontier, "Activate previous" undo).
* **New world**: with the World Generation extension on, `.mcwg` files in `<game folder>/worldgen-packs/` are added after the built-in
  presets in the "World Gen:" button of More World Options (valid packs only). The world starts with the pack's config; its biome ids are the pack's own.
* **Server** (WG-F5 for servers): `worldgen-preset` in server.properties names a pack by file name (`my-pack.mcsp` or `.mcwg`, looked up in
  `<server folder>/packs/`) or by a path. A new world takes the pack's world gen config; an unknown name logs an error line and the world
  uses `vanilla`. The Server Manager's World Gen dropdown lists the built-in presets and the packs (a library pack is copied into
  the server's `packs/` when chosen). Decisions: `docs/decisions/pending/wg-f5-server.md`.
* Test hooks: `MC_STUDIO_IMPORT_PACK=<file>`, `MC_STUDIO_EXPORT_PACK=1`, `MC_STUDIO_EXPORT_TO=<file>`.

Screenshot: `img/f5_import_summary.png` (a pack of the Tall Mountains preset imported into a world that already has `frozen_peaks` at id 40
and `moss_forest` at 41).


## Changing packs over time (user decision 2026-11-14, PACK-AUTO-FRONTIER)

"Being able to change out packs over time and have it all blend" is the point of chunk blending, so it needs no manual step: whenever the active
world gen config becomes another version (a pack added, disabled, removed down to an earlier pack, or updated, at a server / single-player start; a
live pack publish; a Studio apply or "Activate previous"), the frontier of the new version is taken by itself from the chunks the world already has
(region file headers only, a few milliseconds for a world of 900 region files; it happens before the world opens, off the tick thread). A -> B -> A
takes a new frontier at every switch (A's second frontier replaces its first: the chunks that exist now are old). A version that is active already
but has no usable frontier file when a pack is applied gets one too (`WorldGenStore::ensure_frontier`). The manual "re-take the frontier" of the
managers stays. No setting: blending is part of the World Generation extension and the frontier is world data, not a behaviour switch.
Not done: disabling the only pack with a world gen part leaves the active config as it is (a config published by hand is never undone by a start).

## Pack swaps over a long-lived world: the Deep is pinned (user-delegated decision 2026-11-15, audit 1115 #5a)

The Deep's pristine sections are regenerated on load, so they must come from a config that never changes under a chunk. A stamped chunk follows its
stamp's version; an unstamped (pre-extension) chunk is pinned to the version active at its first load (`MCRS.DeepCfg` in the chunk, versioned).
Later pack swaps never re-roll the Deep under existing chunks; new chunks use the active config. Details: `docs/decisions/pending/worldgen-blend-1115.md`.
