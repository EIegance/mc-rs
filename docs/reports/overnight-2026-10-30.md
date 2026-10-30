# Overnight report, 2026-10-30

**Build: `dist/mc164-rust-personal-v0.6.24-be115346.zip`** (+ `update-0.6.24-be115346.mcu`). It is signed with your key:
install it on the server PC and start the server - players on v0.6.23 get it automatically when they join; on your own
PC it can come through the server too, or install the zip by hand.
Checks: every slice passed its own check on Azure; the full gate (tests) passed at 850c4b88; the screenshot pass's one
vanilla-mode miss (a flower pot showing a wither rose with backports OFF) is fixed in this build. **Update compat is now 2**:
v0.6.23 players are prompted to update when they join a server running this build (an earlier v0.6.24 zip from a174761d
had compat 1 - ignore that one).
Usage: windows ended at ~12 % and ~11 %, paced evenly.

## New since v0.6.23 (all backports in the launcher's Backports page, on by default)

- **Modern boats:** smooth and fast (W/S, A/D), never break on collisions (only player hits; drop the boat item), the
  1.6.4 look with no paddles, one rider (player or an animal/villager), no ice gliding, the driver's view follows the boat
  within 105 degrees (easy to remove if you dislike it). **The seat:** it is 1.6.4's offset in code; the agent could not
  see why you sit "at the back" without the game - if it still looks wrong, tell me what you see.
- **Modern leads:** smooth rope (pulls past ~6 blocks, breaks past 12), leash and tow boats, tie boats to fence knots.
- **Sponge:** soaks water (6 blocks, 64 water), wet sponge dries in a furnace (bucket fills) or in the Nether.
- **Modern fishing:** floating bobber, the water trail before a bite, Lure / Luck of the Sea (enchanting table, books,
  creative), fish / junk / treasure (treasure only in open water), XP; the odds are a loot table you can edit in the Studio.
- **New blocks (craftable + in creative):** inverted daylight detector (right-click a detector), stained glass and panes
  (16 colours, 1.12.2 textures), wither roses (from wither kills; Wither II to mobs in them; black dye; flower pots),
  observers (1.13 textures; pulse out the back; clocks; pistons move them), stonecutter (Bedrock full-block look, modern
  screen with 28 cuts; iron ingot over 3 stone).
- **World Studio:** deep cave builder (cheese caverns, noodles, sheets, tube networks, rifts, crystal rooms, fluid zones,
  a noise-layer recipe editor with a live slice, cave surface rules, caves that tag a deep biome, 3 deep presets); entity
  variants now show their real model on a turntable; pick an export region in the 3D view; .schem imports keep chest
  items, sign text, spawner mobs, note pitches.
- **Servers:** `worldgen-preset` can name a pack in the server's `packs/` folder (Server Manager lists them).
- **Enchanting rework:** hoes repair at the anvil, combine, and take Efficiency / Unbreaking / Fortune / Silk Touch.
- **Loot tables (landing now):** rare drops, equipment drops, XP and the creeper's music disc are part of the tables too
  (vanilla still exact: 23 mob kinds and 67 oracle tests compared).

## Open / worth knowing
- A wither rose in a flower pot does not show yet even with the switch on - fix running.
- Turning the Backports **master** switch fully off erases placed stonecutters (and other new blocks) when a world loads;
  per-feature switches are fine. Fix queued: keep blocks the world's own record lists.
- Deep caves: all eight new cave kinds at once cost ~4.4 ms per deep chunk (budget 1.5) - use a few per world.
- Observers: textures don't rotate when facing up/down; observers above y 255 are not re-found after a reload.
- Modern-reference numbers for leads came from memory (no decompiled 1.21 reference yet) - tell me if they feel off.

## Please test
Boats (feel + seat), leads on boats, fishing (trail, catches, books), sponge, the five new blocks, the stonecutter
screen, the Studio cave recipe editor and entity turntable, a server update from v0.6.23 to this build.
