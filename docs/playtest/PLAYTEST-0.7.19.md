# Playtest 0.7.19

New since 0.7.18. None of it has been played yet. Everything older is still covered by `PLAYTEST-0.7.18.md`.

## Villagers: your 0.7.18 notes
- [ ] **Guards defend the whole village:**
  - They reach mobs out to the village's radius + 16 blocks (before: about 19 blocks from the centre).
  - They hit back when attacked anywhere in that range.
  - Edge sieges in the tests: 0 villager deaths.
- [ ] **Retarget on hit:** a guard hit by a mob turns on it (short commitment, no flipping). A villager hit nearby pulls the closest free guard. Guards on watch answer alarms.
- [ ] **Creepers** (your answer):
  - Archer guards shoot them at range.
  - Melee guards stay out of blast range and pull villagers back.
- [ ] **Masons rebuild** village blocks destroyed by a creeper during a guard fight, over about 3 work days. Player builds outside village structures are left alone.
- [ ] **A mob inside a house:** villagers don't walk in; guards clear it first.
- [ ] **Smaller fixes:**
  - A guard can't reach a mob: no more constant path retries.
  - Guards no longer swap targets back and forth.
  - A mason left on a pillar after a reload comes down.

## Distant terrain (LOD): your 0.7.18 notes
- [ ] **Holes near the real-chunk edge** (river banks, shores): fixed from the code. The holes never showed up in our test world, so please look for them.
- [ ] **Content-pack colours:**
  - Grass and water colours of content-pack biomes match the real chunks.
  - The water seam line is gone (please check on a custom water colour).
- [ ] **Near snowy trees:** a thin snow layer, leaf-coloured sides.
- [ ] **Village well:** fence posts and walls look like the real ones (no dark corner blocks).
- [ ] **Near shading and lighting:** smooth lighting on the nearest LOD levels.
- [ ] **LOD tall grass** on the nearest levels.
- [ ] **Leaf depth** (your idea): leaves 4 blocks deep on the nearest LOD trees, then 3, 2, 1 farther out.
- [ ] **Smoother far slopes** (V2-4): coarse terrain sits at the real ground height, so slopes read as slopes, not terraces.
- [ ] **Zoom / low FOV** no longer blanks the far terrain.
- [ ] **Server Manager** Duplicate / Backup / Restore give the world a fresh LOD cache.
- [ ] **Two game copies on one folder** can't write the same LOD cache (please check on Windows).

## World Studio
- [ ] **Per-biome fog** (`biome_atmosphere` on, Options > Atmosphere > Fog): a biome's atmosphere profile tints the fog and sky and eases across biome borders. Biomes without a profile look unchanged.
- [ ] **Atmosphere page** (Content > Atmosphere): profile and emitter editors, sprite import, presets, biome picker, export into the pack. The test bed has time / weather / wind sliders, its light follows the time, and particles use the game's own pass.

## Performance
- [ ] **Lean terrain shader:** GPU time at 4K is -14 to -22 % in villages, smaller elsewhere. The picture is identical.
- [ ] **Big towns:** about 6-9 % less server work per tick (two passes).
- [ ] **LOD cost:** about +0.1 ms per frame at RD 32 for the new near detail (grass, leaves).

## Older clients
- [ ] A 0.7.18 player on a 0.7.19 server: block-break particles in the high and deep bands and the workstation screen show stand-ins instead of missing textures.

## Known, not in this build (next build)
- Studio atmosphere fixes: Publish after "Load from this world's packs" fails; "Most opaque" becomes the maximum fog thickness (your choice).
- LOD: no hole in the first frame after a teleport; LOD GPU pass -3 %.
- Client: a content pack with a huge PNG can't crash the client; a failed swapchain rebuild retries.
- Villagers: house refuge / door-break alerts / cornered villagers fight back; archers reposition for creepers, melee guards take cover from unreachable skeletons (in progress).
