# CUSTOM-ART A1 (branch worktree-agent-a7033c9057b4d8eed): decisions

Slice A1 = ids, blocks, items, recipes, NBT, creative entries, comparator, strip, the `ca_enabled` row. No channel, no store, no windows (A2..A5).

- **Ids as the plan**: blocks 232 easel / 233 disc writer (meta = facing 0..3), items 2400 custom painting / 2401 blank disc / 2402 custom disc,
  windows 13 / 14 (reserved, unused yet). Checked free on main 2026-11-03 (backports 200..231 / 2300..2399, enchant 8, window 12).
- **COMPAT 10 -> 11** (new blocks and items). VOICE V2 may also want 11: take the next free number at merge time.
- **Switch**: `mc_core::custom_art::set_active` (process flag like `illum`), set by the dedicated server from `ca-enabled` and by the client from
  `ca_enabled` for the integrated server. Off = no recipes, no creative entries; blocks and items that exist stay registered and keep working.
  A client on a remote server uses its own flag for the creative list and the crafting prediction (A2's `Hello` should carry the server's value).
- **Settings page**: only `ca_enabled` exists so far, on Gameplay > World Rules (7 rows of 12). The other nine keys of the plan (uploads, size cap,
  quotas, rates, `ca_show`, `ca_cache_mb` ...) come with the slices that use them, on a Custom Art page then.
- **Placeholder looks** (user answer 1): Easel = birch planks cube, Disc Writer = jukebox with a note block top, art items = painting / record 13
  sprites tinted. No new texture files; the sprite names are in `client/src/custom_art_blocks.rs` for the user's textures to replace.
- **Right-click on the blocks does nothing yet** (windows are A4 / A5). Custom Painting use does nothing (A3). A Custom Disc goes into a jukebox like a
  record (so it can be stored; playing it is A6: the world event 1005 with its id stops the music, nothing plays).
- **Dye cost** (user answer 7, "1-2 dye"): 1 dye for paintings up to 4 blocks of area, 2 above (`custom_art::dye_cost`); the Easel (A4) charges it.
- **Stack sizes**: custom disc 1 (a record), custom painting and blank disc 64; stacks with different art tags stay apart (tags are compared).
- **Pitfall of the plan** ("1.6.4 writes a slot's NBT only when ..."): not present here; our wire (`net_item`) and save (`ItemStack::write_nbt`) always
  carry the tag. Tested: the tag survives the save format.
- **Strip**: pure functions (`custom_art::strip`): easel -> crafting table, writer -> jukebox (the caller must give it a record-player block entity),
  custom disc -> record 13, custom painting item -> vanilla Painting, blank disc -> removed. Not wired into an exporter (none exists for the backports
  either); the painting entity is A3.
- **Tag validation**: hash = 64 lowercase hex, painting size in `SIZES`, disc 1..=900 s, signal clamped 1..=15, titles/authors cleaned (no control or
  section sign, 32 characters). A bad tag reads as "no art", never a panic.
- **Not in the world stamp**: the backports' `bp_blocks_used` mask is 32 bits for 200..=231; the art blocks are always kept on load (ids above the
  oracle probes' range) so they need no stamp.
