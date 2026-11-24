# Playtest 0.7.20

New since 0.7.19. Everything older is still covered by `PLAYTEST-0.7.19.md` (its villager items were never played; they are folded in below).

## Guards (your 0.7.19 notes + the combat rebuild)
- [ ] **Crowds:** guards fight what is on them first and spread along a zombie line (one group each), no circling, no piling onto one zombie.
- [ ] **Creepers:**
  - guards with a fletcher bow shoot them;
  - sword guards never strike a creeper;
  - on a lit fuse every guard steps out of the blast and comes back;
  - an unlit creeper nearby no longer stops guards fighting other mobs.
- [ ] **Up high:** a bow guard shoots a skeleton on a pillar or ledge. Sword guards pick another target.
- [ ] **Sieges:** skeletons, witches and spiders attack villagers without being hit first.
- [ ] **Zombie among villagers:** a guard arrives much sooner (bench: 437 -> 139 ticks uncovered).
- [ ] **Lone guard vs a crowd:** lasts longer (a known weak spot, still possible to lose).
- [ ] **Armour legs:** an armoured guard's leggings and boots follow its legs when running.
- [ ] **Door warden:** during an alarm a guard holds the door of a house with children; guards rally, then a victory pose.

## Village life
- [ ] **Bell gathering:** villagers stand around a hanging bell, about 2 blocks apart, nobody under the bell, none inside houses.
- [ ] **Meal at the chest:** 2 at the chest, up to 3 waiting nearby; the rest eat elsewhere.
- [ ] **Master Clerics (alpha):**
  - during a village fight they cast (arm up) and summon 2-3 translucent blue-tinted minions (zombie brutes, skeleton archers, a spider) for 30 s;
  - minions attack only mobs and players who hurt villagers or guards;
  - no drops, no XP;
  - switch: Customize Villagers.
- [ ] **Villager Looks** is now inside Customize Villagers.
- [ ] **Trading near a creeper:** a villager you trade with still runs from a hissing creeper.

## Physics ragdoll (bind the key in Controls; unbound by default)
- [ ] **Collapse:**
  - you tumble with real physics (Rapier) down stairs and hills;
  - you float in water and sink slowly in lava;
  - mobs and players can push you;
  - impact and fall damage apply.
- [ ] **Getting up:** you can stay limp as long as you like. A key or move key gets you up when you're resting or barely moving, not while falling or tumbling.
- [ ] **Other players** see your body. If you die limp, your body stays until you respawn.
- [ ] **Mob ragdolls:** 1 in 10000 killed mobs collapses as a ragdoll. The odds are a server setting (Mobs > Ragdolls page; 0 = off).

## Distant terrain (LOD)
- [ ] **Shadow lines** across flat desert from high up: gone.
- [ ] **Lowering render distance:** no sky holes (24 -> 8 tested).
- [ ] **Handover to real chunks** while flying fast: no flicker.
- [ ] **Multiplayer:** after a fast flight and stop, the view ahead fills in about 15 s (was more than 17.5 s).
- [ ] **Please check in your own world (couldn't be shown in our test scene):**
  - zoom / low FOV keeps far LODs;
  - far tall grass doesn't look like cards;
  - no flip-flopping at a LOD level boundary.
- [ ] **Water draw calls:** far water at RD 80 is ~0.4 ms cheaper per frame (picture identical).

## World generation
- [ ] **Biome Size 4:** biomes are ~13-15x the area of Size 1.
  - Worlds made in 0.7.19 keep the old rule unless you re-set Size in the Studio.
- [ ] **Cave rim (dry cave sides)** is on.
- [ ] **Faster generation:**
  - distant LOD terrain from the seed is up to 10-20x faster;
  - going below y 32 no longer spikes ~40 ms.

## Fixes
- [ ] **Dimension travel:** boats don't rubber-band; arrival waits for the ground under you; open screens stay open; the mouse is grabbed only when the window is active.
- [ ] **Older clients:** a 0.7.19 player's boat works on a 0.7.20 server.
- [ ] **Sound:** audit fixes S2-S9.
- [ ] **Enchanting:** audit fixes E1-E7, plus above-max books.

## World Studio
- [ ] **Live atmosphere:** changing atmosphere in the Studio updates a running world without a rejoin (ATM-6).
- [ ] **ATM-4** is in too.

## Performance
- [ ] Server ticks are cheaper:
  - distant-terrain ring rebuild, light resends, saved-spawn scan and more;
  - autosave writes on a separate thread.
- [ ] Client:
  - the sound mixer never blocks a frame;
  - cheaper LOD settings, glyph and entity paths.

## Known, not in this build
- Village spot booking steps 3-4 (events on seats, attendance by need) are ready for 0.7.21.
- LOD birth fade (pop-in blending) is being built.
- Guard bench leftovers: a bit more damage per kill in two scenes, idle time in three.
