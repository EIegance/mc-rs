# Backports BP-6 (sponge, fishing): choices made

Spec: `docs/extensions/backports/PLAN.md` items 21-22, user answers 3 and 5, and the v0.6.22 playtest notes. No decompiled 1.21.7 was at hand
(`reference/modern/` does not exist yet): the modern numbers come from the plan and from my reading of `SpongeBlock` / `FishingHook` / the loot
tables, each cited in the module text. Code: `mc-core/src/bp_ext/{sponge,fishing}.rs`, `world/{bp_sponge,fishing_modern}.rs`, hooks in `world/{fishing,liquid,
redstone,drops,mining}.rs`, `loot.rs`, `loot/vanilla.rs`, `enchant.rs`; client `backport.rs`, `particles/`; tests `world/bp6_tests.rs`.

## Sponge (`bp_sponge`)
- **Search**: breadth first through water, depth 6, 65 cells with the sponge counted (so 64 water cells), directions in `Direction.values()` order. The brief
  said "taxicab distance 7"; the plan row (and `SpongeBlock.MAX_DEPTH = 6`) says 6, which I used. One constant (`bp_ext::sponge::MAX_DEPTH`) changes it.
- Triggers: a sponge replacing another block (`old != 19`, also a piston or dispenser placing it) and `neighborChanged` (water flowing up to it). A search that
  needs a chunk that is not loaded does nothing (the 13 x 13 x 13 box must be loaded), so a sponge at the edge of the loaded world never loads chunks.
  Removing the water tells the water around (flags 3), the sponge turns wet with flags 2; the sponge's own neighbour change during that is ignored.
- Wet sponge = 19:1. The item 19 has subtypes only while `sponge::active()` (a process-wide switch like the mushroom one, set from the server's set /
  the client's announcement; a thread-local override for tests). A wet sponge drops itself wet, silk touch keeps the damage, the item places a wet block.
- **Furnace**: wet sponge -> sponge (200 ticks like every recipe, 0.15 xp). An empty bucket in the fuel slot becomes a water bucket when a wet sponge finishes
  (`burn()`); 1.6.4's lava bucket leaves the empty bucket, and a hand-placed one works since the 1.6.4 fuel slot takes anything. Shift-click puts a wet sponge in
  the input slot.
- **Nether**: a wet sponge placed there is a sponge again at once, world event 2009 (new, ours: 8 clouds above the block, client `particles/events.rs`) and a
  `random.fizz` at pitch `(1 + r * 0.2) * 0.7`. The modern `wet_sponge.dries` sound is not in the manifest.
- **Sound**: `bp.sponge.absorb` (the 3 files in the manifest); I gave the manifest rows the fallback `sound:random.drink` (was `none`) so it is not silent
  without the files.
- **Look**: the wet sprite `bp_sponge_wet` (manifest, 1.12.2) is stitched into the block atlas only while `bp_sponge` is on and the file is there
  (`backport::block_sprites`, the root is set at start in `main.rs`); without it the wet sponge draws as the sponge. Creative: the wet sponge follows the
  sponge in Building Blocks and the search. Name "Wet Sponge" through `backport::lang_default` (1.6.4's lang file has no key).

## Fishing (`bp_fishing`, `bp_fishing_enchants`)
- **Hook**: `ModernHook` on the bobber (`None` = 1.6.4's). States flying / bobbing / hooked; buoyancy `d0 * nextFloat * 0.2`, water height 8/9, gravity 0.03 out of
  water, drag 0.92. The cast leaves at modern's speed (`0.6 / len + triangle(0.5, 0.0103365)` per axis) from the eye. Server and client run the same tick and
  seed the bobber's Random from `network id` and the world time (as modern seeds from uuid and game time), so the wobble matches; the server alone runs the wait.
- **Wait / bite**: `timeUntilLured` 100..600 - 100 per Lure level (drawn again each tick while <= 0, as modern), counted down 1 a tick (+1 in rain with a quarter
  of the ticks, -1 under a roof with half), splashes with the chance that grows over the last 60 ticks; then `timeUntilHooked` 20..80 while the fish swims in
  from `fishAngle` leaving **wake particles** (the new client particle `wake`: the splash frames, no gravity, size growing with age) and a few bubbles; the bite is
  a splash + `random.splash` + `nibble` 20..40 with the bobber pulled down (`biting`, told to clients by the new channel `MCRS|Bite`, `mc_net::hook_channel`).
- **Particles**: new `EntityEvent::Particle` -> packet 63 to players within 32 blocks. The client handler now also takes `count == 0` (one particle, velocity =
  offsets * speed, as modern); 1.6.4's server never sends it.
- **Open water**: the 5 x 4 x 5 check of modern (two layers of source water under the hook's cell then air or lily pads), done each tick while a fish is
  coming; treasure needs it at the catch.
- **Loot**: `minecraft:gameplay/fishing_modern` (new vanilla table id) = junk 10 (quality -2) / treasure 5 (+2, `Cond::OpenWater`) / fish 85 (-1), each a table:
  `gameplay/fishing/{fish,junk,treasure}` (new vanilla ids, so the Studio lists and copies them; a pack replaces any). Fish = raw fish only. Junk: lily pad 17, leather
  boots 10 (damaged), leather 10, bone 10, water bottle 10, string 5, fishing rod 2 (damaged), bowl 10, stick 5, ink sac 1 (x10), tripwire hook 10, rotten flesh 10
  (no bamboo). Treasure: name tag, saddle, bow, fishing rod, book, weight 1 each (no nautilus shell); bow and rod worn to at most a quarter of their durability and
  enchanted as at level 30, the book enchanted at level 30. Luck of the Sea level L is `Context.luck`: weight = `max(floor(weight + quality * L), 0)` (now in the
  engine; luck 0 leaves every table untouched). A pack's `gameplay/fishing` (the ST-6 replacement) still wins over all of it, with the switch on or off.
  The Studio's entry editor gained a quality field, the simulator luck / open water, and the new condition.
- **Catch**: as modern, only while `nibble > 0`; 1..6 xp; the fish-caught statistic only for raw fish; wear 1 (fish), 2 (on the ground), 5 (hooked mob) or 3 (hooked item).
  Modern hooks dropped items and primed TNT too, and **does not check pvp**: with `bp_fishing` a player can be hooked whether `pvp` is on or not.
  The pull is modern's `(thrower - hook) * 0.1` whether or not `bp_rod_pull` is on.
- **Sounds**: `bp.bobber.castfast` (0.5) at the cast and `bp.bobber.retrieve` (1.0) at every reel, pitch `0.4 / (r * 0.4 + 0.8)` with the world's Random (1.6.4's
  uses the static `Item.random`, which stays untouched). Missing files fall back to `random.bow` (manifest).
- **Enchantments** 61 Luck of the Sea, 62 Lure: levels 1-3, weight 2, cost `15 + (L-1)*9` .. `+ 50` (as 1.7). `bp_fishing_enchants` got `MCRS|Ext` bit 19 (client
  creative inventory and tooltips). The row list `item::enchantments_all()` has them (after the 22) only while a process-wide switch is on
  (`bp_ext::fishing::set_enchants_active`, same pattern as the sponge), so the 1.6.4 enchanted-book draw (`nextInt(22)`) is untouched. A fishing rod is
  enchantable at a table (enchantability 1) while it is on; nothing else fits a rod (Unbreaking stays a digger enchantment as in 1.6.4). Books and rods that carry
  them keep working with the switch off (rows are found, nothing panics). The enchanting rework (`ench_ext`) ignores them in its quality score.
- Creative inventory: books of level 3 in Tools, every level in the search. Tooltips name them through `backport::lang_default`.
- Luck from the player (modern `owner.getLuck()`) does not exist in 1.6.4; only the rod counts.

## Not done / open
- No screenshot, nothing run in a game window (no local build allowed): the look of the wake trail, the dip and the wet sponge are unseen.
- The `wake` particle uses the rain splash frames (cells 19-22), which is my reading of modern's `fishing` particle; if it looks wrong that is one line in `kinds::wake`.
- Wake trail range: the client culls particles beyond 16 blocks, so a bobber cast far out has no trail for a viewer farther away.
- `fishing.json` beside `server.properties` (the plan's stopgap) was not built: the Studio's Loot page exists, replace the `fishing/*` tables there.
