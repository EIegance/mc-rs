# VOX WP-B (workstation blocks, village kit) - decisions

- **Switch:** one new backport row `bp_vox_blocks` ("Villager Workstations", `Feature::VoxBlocks`, flag bit 23, default on, Backports page "New Blocks", server key
  `bp-vox-blocks`). It gates the recipes, the creative entries and the user's textures (also the Easel's and Disc Lathe's); a placed block keeps working with it off
  (look = the manifest's vanilla fallback). Not tied to `villager_overhaul`: the blocks are usable without villagers.
- **Blocks (11):** 206 composter, 207 barrel, 208 kiln, 209 butcher block, 210 cartography table, 211 fletching table, 212 loom, 214 grindstone, 215 smithing table,
  217 guard post, 218 ledger. **Not built:** the lectern (213, dropped by plan 7) and the **bell (216)**: no user texture, no function in this brief, so no block and
  no bell on the well yet (plan 1.13 listed it).
- **Textures:** manifest rows source `user`, 34 faces; a 32x32 face map is cut by `backport_assets.py` (`x.tl.png` = the top-left face of `x.png`; tl/tr/bl/br).
  The composter file is 32x16 (sides, top): its bottom is the sides. No user textures for the ledger (crafting-table top, bookshelf front, spruce planks) or the
  guard post (spruce log): vanilla sprites.
- **Fronts:** butcher block, grindstone, smithing table, fletching table, loom, cartography table and ledger face the player (metadata 0..3 like the stonecutter).
  Fletching table: its front texture on the front and the back; cartography table: north texture on the front, south texture behind. Grindstone is a plain cube
  (the user's 4-face map), harvested with a pickaxe (stone rules), the kiln with a pickaxe (cauldron rules); every wooden block follows planks (axe speeds).
- **Kiln:** the cauldron model (render type 24, full-cube collision, so nobody falls into the lava) with the user's flat top, a lava surface 1/16 under the rim
  (animated `lava_still`), light 13, hardness 2 / 10. Its item shows lava on top.
- **Barrel:** a chest's block entity under id 207 (saves as `Chest`), one block of 27 slots, opens under any block, no double barrel; metadata = facing 0..5 (the
  opening faces the player, like a dispenser) + bit 8 while a menu is open; the staves' grain follows the axis. Sounds `bp.barrel.open/close` = the user's
  chest_open / chest_close (fallback: the chest's). Hopper / comparator support: not done (the barrel is not a hopper source or target yet).
- **Recipes (ours, not asked):** composter (7 wooden slabs), barrel (6 planks + 2 slabs), grindstone, smithing table, fletching table, loom, cartography table (modern
  shapes); kiln (7 brick blocks round a cauldron and a furnace), butcher block (3 logs, 5 planks, iron ingot), ledger (3 planks, 2 books, emerald), guard post
  (iron sword between 2 logs). Creative: Decorations and search, after the stonecutter.
- **Easel / lathe:** user textures (easel sides / top / bottom; lathe top over the jukebox sides), and both follow planks' tool rules (an axe at its tier speed).
- **Village kit:** only while the overhaul is on (`World.vox`), after the vanilla drawing, no vanilla Random draw (the smithy's pick has its own Random by position).
  Fixed cells per piece read from the layouts: beds (one per villager the piece spawns), enchanting table (library), brewing stand (church), butcher block, kiln /
  grindstone / smithing table (smithy), composter (field corner). No oracle village is affected (`vox` is `None` in every test config).
- **COMPAT not bumped:** the plan has WP-D bump it once (27 -> 28) at alpha 1 for the channel and these blocks; two bumps would only make clients re-download twice.
- **Composter / other workstations have no player function** (butcher block: none by decision; composter, grindstone, loom, cartography, smithing: alpha 2).
