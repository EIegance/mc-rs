# WG-F5 for servers: a pack as `worldgen-preset` (builder, 2026-10-30)

Follow-up of wg-f5.md point 7 (the server was a fixed list). Choices the brief did not settle:

1. **Value forms**: a built-in preset id; a bare file name (`rare.mcsp`, `.mcwg` too) looked up in `<server folder>/packs/`; or a path
   (relative to the server folder, or absolute) ending in `.mcsp` / `.mcwg`. Anything else is an error line.
2. **Unknown / bad value**: the server logs `(worldgen) <why>; a new world uses the default preset vanilla` and makes the world as vanilla.
   It is logged only when `worldgen=true`. Host (the lower-level API) still refuses an unknown preset, as before.
3. **Library folder for a server** is `<server folder>/packs/` (the server reads only that). The Server Manager's dropdown also lists
   the manager's library `<app folder>/packs/`; choosing one copies it into the server's `packs/` first (no copy when that file is already
   there), so server.properties only ever holds a file name.
4. **`.mcsp` in `pack:`**: `initial_config` reads an `.mcsp` (its world gen part, ids kept as in a `.mcwg`), so the client's New World
   path could take it too; the client's list still shows `worldgen-packs/*.mcwg` only (unchanged).
5. **Packs without a world gen part** (plain ST-3 content packs) are refused for the preset, with the error line.
6. Not done: `/worldgen upgrade <preset>` and the Manager's Upgrade button still take built-in presets only (a pack there is an error).
