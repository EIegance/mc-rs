# Backport assets: how to fetch them, what goes into builds

The backports use modern Mojang textures and sounds (stained glass, the stonecutter menu, witch sounds, ...). Those files are Mojang's, so they
are never committed. `crates/mc-backports/assets.tsv` (committed) lists every file; `tools/scripts/backport_assets.py` fetches them.

## Fetching (once per PC, or after the manifest changes)

```
python -I tools/scripts/backport_assets.py --dry-run   # what would be fetched and copied (no network, no writes)
python -I tools/scripts/backport_assets.py             # fetch and copy
python -I tools/scripts/backport_assets.py --check     # missing / mismatched files, and the versions they come from (exit 1 if any)
python -I tools/scripts/backport_assets.py --pin       # also write new sha1 values into the manifest (a commit of its own)
python -I tools/scripts/backport_assets.py --find 1.21.7 witch   # look up a path in a version's jar or sound index
```

- The tool **downloads the version jars itself** (1.21.7, 1.13.2, 1.12.2), only from Mojang: `piston-meta.mojang.com/mc/game/version_manifest_v2.json`
  -> the version json -> `downloads.client.url` + `sha1` (checked); sounds through `assetIndex` -> `resources.download.minecraft.net/<hh>/<hash>`
  (the hash is the sha1, checked). The stonecutter's classic full-block textures come from Mojang's `bedrock-samples`, file by file from
  `raw.githubusercontent.com/Mojang/bedrock-samples/<tag>/resource_pack/textures/blocks/stonecutter_*.png` (tag in the manifest).
  Any other host is refused. A jar the official launcher already left in `%APPDATA%\.minecraft` is reused when its sha1 matches
  (`--no-local` always downloads).
- The jars and downloaded objects are kept under `vendor-private/mc-jars/` (gitignored, about 40 MB). Only the manifest's files are read out of
  them (a file over 8 MB is refused), and copied to `vendor-private/backports/<dest>` (about 0.3 MB for 79 files), named as 1.6.4 would
  (`textures/blocks/bp_glass_red.png`, `sound/mob/witch/idle1.ogg`). `vendor-private/backports/extracted.json` lists what is there and right.
- Manifest columns: `dest source version path sha1 fallback setting`; `source` is `jar` (a path inside the client jar), `index` (a sound of
  the version's asset index) or `bedrock` (a bedrock-samples file, `version` = its tag). `fallback` is what the game uses when the file is absent:
  `tint:<colour>:<sprite>`, `sprite:<name>`, `sound:<1.6.4 key>` or `none`. A sha1 mismatch is refused and nothing is written.
- `user` source (2026-11-11): the user's own textures, kept in `vendor-private/textures/` (never committed; a copy of `.gib/Textures/`: `sponge.png`,
  `wet_sponge.png`, `Stained Glass/<colour>_stained_glass{,_opaque,_pane_top}.png`). `version` is `user`, the sha1 stays `-` (the user edits them) and the tool
  re-copies a file whose source changed. They replace the 1.12.2 glass, pane tops and wet sponge, and add the dry sponge (`bp_sponge.png`) and the 16 `_opaque`
  glasses, which Fast graphics draw for stained glass in the solid pass (all 16 must be there; panes and Fancy graphics keep the translucent textures).
  `tinted_glass*.png` has no block in the game yet and no row.
- Versions used: 1.12.2 (glass and panes, wet sponge, inverted detector top: the art that matches 1.6.4), 1.13.2 (the observer, user 2026-10-29), 1.21.7 (wither rose, the
  stonecutter menu, all sounds), bedrock-samples `v1.26.60.5` (stonecutter blocks). No lead knot texture: the old knot stays (user answer 10).

## What goes into builds

- `package_personal.py` adds exactly the files `extracted.json` lists (each checked against its recorded sha1) under
  `MC-RS/vendor-private/backports/`, plus `extracted.json`. Run the tool before a build; without it the package has none and says so.
- `package_friend.py` never ships them (`vendor-private`, `.png`, `.ogg` are forbidden entries there; `test_package_friend.py` asserts it).
- Nothing in `vendor-private/` is ever committed.

## In the game

`vendor-private/backports/` is a resource root below the resource packs (a pack can override a backport texture by its name). Sprites are added
to the atlas only while their setting is on, which keeps the vanilla atlas identical with backports off. A file that is absent uses its
manifest fallback. The launcher's Backports page shows "Backport assets: N of M found" (`mc_backports::assets::status`). The resource root, the
fallbacks and the sound mapping are wired by the slices that use each file. BP-1 wired the sounds: `client/src/backport.rs` finds the folder
(`MC_BACKPORTS`, the jar's `vendor-private/backports`, the game directory, the working directory) and the sound engine reads `<root>/sound/**.ogg` as a
second pool (`backports/sound/...` in a voice's file name); a `bp.*` name without a file plays its manifest `sound:` fallback.
