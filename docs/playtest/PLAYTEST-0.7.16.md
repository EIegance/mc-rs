# Playtest 0.7.16

New since 0.7.15. None of it has been played yet. Everything older is still covered by `PLAYTEST-0.7.15.md`.
Tip: start a fresh world for the villager and worldgen items. Old worlds still load.

## Villages: the overhaul, batch 2
- [ ] **Generation:** villages generate as in vanilla again, without the extra blocks. Hostile villages still exist.
- [ ] **Farming and deliveries:** farmers keep seeds from the harvest instead of filling their inventory. Porters carry goods between workstations.
- [ ] **Fisherman:** he walks to water, casts and reels in. Push him: the bobber follows him.
- [ ] **Guards:**
  - Bow or sword depends on the situation (a target out of reach gets the bow), and the weapon doesn't flicker back and forth. The bow uses the skeleton's aiming pose.
  - A patrol retreats at about 25 % health, or 15 % with the Centurion close by, and the group falls back at 30 %.
  - Hit a villager: the guards hunt you, then forgive you about 15 s after your last hit or after you die.
  - Their arrows can hit you.
- [ ] **Children:** no growth stages. A child grows up after 45-90 minutes of play, slower in a village short of food. Children sleep in their parents' bed and play in the snow. They take any free workstation when they grow up and join in during village events.
- [ ] **Threats and sieges.** Only the Consul (or you) rings the bell; the other villagers run to safety.
  - **Monsters:** zombies, skeletons, witches in raids, daytime wolves, and in events creepers and sappers.
  - **Siege:** before a siege the village is sized up. Dirt ramps scale with the village size and drop normally when broken. Siege zombies break doors on every difficulty.
  - **Rebuilding:** masons rebuild the damage over time, without materials. Blocks you place or break win over their plan. Chests drop their contents and are rebuilt empty.
  - **To test:** new villages have a grace period. The first siege can't come before day 3 and is certain by day 8. `/time add` moves the days on, and `/time set` also works now.
- [ ] **Afterwards:** villagers you defended give a small discount that fades after a day or two. There are no gifts or celebrations.
- [ ] **An unloaded village is frozen:** nothing happens to it while nobody is near.

## World Studio
- [ ] **LOD terrain:** off by default in every tab, including the biome builder, which also shows a bigger view area.
- [ ] **Scrolling in the 3D view:** it only zooms and no longer scrolls the page.
- [ ] **Biomes:**
  - A new surface biome opens straight on its editing page.
  - Use "New from preset" or "Import" on a biome you're editing, including your own biomes.
  - Import and export biomes and features to put them in a pack.
  - Change the number of water pools, or turn them off.
- [ ] **Surface blocks:** mossy cobble patches, and 1.8 packed ice and coarse dirt, can be used in your own biomes.
- [ ] **Formations:** the rock-formation options now change the biome (before: "no such value").
- [ ] **Trees:** the leaf radius works. Test the shape builder, the extra options and decorations with the live preview.
- [ ] **Surface feature builder:** build features from basic shapes, with rotate/mirror, mixes, variants, erosion and scale, underground and in water, and as clusters. The feature library has 28 presets.
- [ ] **New biome presets:** 14 of them, including the new Alpine Tarns with one or two large lakes formed by the terrain.

## Distant terrain (LOD) and far view
- [ ] **Far view:** at render distance 80 it feels lighter. Main thread time went from 10.4 to 7.4 ms in the bench, and memory use is about 0.6 GB lower.
- [ ] **Single player:** the server view is capped (default 20) and the far ring shows stored chunks. A render distance change applies live.
- [ ] **Seams:** no water-line seams, gaps or hairlines where the LOD meets real chunks.
- [ ] **Level morph:** distant terrain blends from one LOD level to the next instead of popping.
- [ ] **Zoom:** zooming in keeps the far detail.
- [ ] **Forests:** LOD forests are as dense as the real ones (jungle, big oaks).
- [ ] **Snow on trees:** near snowy LOD trees have a thin frosted top, and far ones should be white.
  - KNOWN, from a code review not yet checked in the game: far snowy forests may turn green from the second LOD level out, and far hills may still pop past about 1500 blocks. A fix is next.

## Other
- [ ] **High-resolution screenshot:** Shift+F2 takes one at 1x-4x the window size, set with a slider in the options. It follows F1 (no HUD when hidden).
- [ ] **F3 day counter:** it only counts while a player is online, and a night skipped by sleeping counts as a day.
- [ ] **Joining a newer server:** you can join, and a chat line tells you the server is newer. The update downloads in the background and installs at the next start.
- [ ] **Settings:**
  - Dry Nether applies without a restart.
  - Backport options mention the next world where that matters.
  - Shift-Click to Grid is a client setting.
  - Illumination and Smooth Mob follow the server.

## Coming next (not in this build)
- Village fixes from review: the mason's spot at a breach, the sapper's hole shape, door hinges on rebuilt doors, the bobber during the cast, the discount tooltip.
- The LOD snow and morph fixes above; ground snow on far plains.
- Smoother LOD loading after a chunk changes (59 % fewer mesh jobs).
