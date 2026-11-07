# NEWWORLD-DEEP-TALL (user 2026-11-06): decisions

Spec: Create World gets a Deep and Tall choice, and a way to import content packs from any folder.

1. **How a deep + tall world is made today.** `worldgen/bounds.txt` in the world folder (`WorldBounds::TALL`, -128..512), written by
   `WorldGenSetup::create_with_bounds` (server key `worldgen-height=tall`) or by the one-way upgrade on Edit World. The integrated server opens a
   world that has the folder with those bounds whatever the `world_gen` setting says (WG-QUICK rule). The new button uses the same path in
   `world_load::create` (`start_with_bounds`, the first chunks are saved with their bands). No packet, id or format change: COMPAT not bumped.
2. **Default OFF.** New worlds are as today unless "Deep and Tall: ON" is picked. The existing default for new single-player worlds is
   vanilla (0..256), so nothing to keep.
3. **Where the button is.** More World Options, next to "World Gen:", and only when the World Generation extension (`world_gen`, default off)
   is on and the type is not Superflat. Reason: vanilla screens (the Create World scenes of the screen gate) stay unchanged with the extension
   off, like the World Gen button and the Edit World upgrade button. With both buttons shown, World Gen sits 12 px lower and the cheats / bonus
   row 2 px lower to make room; with the extension off nothing moves. No new registry row: the button is the choice per world.
4. **Preset.** Deep and Tall with no World Gen preset chosen uses the `vanilla` preset (the Deep biome rule is added, as for a server world).
5. **Content pack import.** Not a second pack store: the new "Import from folder..." button on the Content Packs screen (Create World and Edit
   World) opens `content_import.rs`. Checked packs join the pick list of the new world (copied into `content/packs/` by the existing
   `install_picked` at creation, so the copy rules, limits and the first-chunk timing are the same as for library packs) or, on Edit World,
   are added at once with the usual backup.
6. **Browse.** The client already ships `rfd` (Disc Lathe, Easel), so "Browse..." opens the OS folder picker on a worker thread. The text
   field and "Recent folder" (cycles the remembered folders) work without it.
7. **Last folder.** The registry has no text control, so the remembered folders (8, newest first) are in `<game dir>/content-import-folders.txt`,
   not in `options.txt` / `rust-extensions.txt`. A folder is remembered when it listed at least one pack or when an import was made from it.
8. **Listing.** Packs are the direct children `*.mcsp` / `*.mcwg` of the folder (no recursion), at most 200; unreadable ones are counted in
   the message, not listed. A bad folder shows an empty list with a message.
