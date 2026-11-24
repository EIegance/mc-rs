# Playtest 0.7.21

New since 0.7.20. Everything older is still covered by `PLAYTEST-0.7.20.md` (its guard, cleric and ragdoll items are still worth a pass if you haven't played them).

## LOD (distant terrain)
- [ ] **Level Blend slider** (LOD settings, default 10 %): where two LOD detail levels meet, they blend over this share of the distance. 0 % gives a hard step; higher is softer. It applies live.
- [ ] **Distance Haze** (LOD settings, off by default): turn it on and far LOD fades softly into the sky colour. With it off, the picture is the same as 0.7.20.
- [ ] **Tall peaks:** fly over mountains that go above y 256. There should be no sky-coloured holes in the LOD over the peaks while the high band loads.
- [ ] **Villages and structures near the edge:** the closest LOD ring now shows the structures that really stand there (villages, temples), with no missing or doubled houses where the LOD meets real chunks.
- [ ] **Low render distance:** at render distance below 16 with the LOD on, the sky, sun and fog use the far colours, so the LOD doesn't look like it is sitting in fog.
- [ ] **Terrain Fade-In:** this is now the only fade switch. New LOD pieces fade in instead of popping.
- [ ] **Very long distances:** fewer missing LOD pieces when you look out very far. The table of ready pieces is bigger (32768).

## Villagers
- [ ] **Bell gathering:** the bell hangs above ground. Villagers gather around it at the meeting spots, not under it and not crowding into nearby buildings.
- [ ] **Festival:** villagers sit on the seats around the village heart. How many come depends on how much they need it.
- [ ] **Guards vs skeletons:** sword guards stay out of a skeleton's range instead of standing in its fire, and bow guards trade shots.
- [ ] **Cleric minions:**
  - a summoned spider only bites the mob or player that hurt the village, never villagers or guards;
  - the guard holding the door no longer gets stuck in the doorway.

## World Studio atmosphere (servers)
- [ ] **Publishing while a player downloads:** publish a new atmosphere pack while a client is still downloading the old one. The client should end up with the new one, with no mixed or broken pack.
- [ ] **Oversized pack:** publishing a pack that is too big keeps the previous one live and says why in the reply.
- [ ] **Light shafts** (atmosphere options, off by default): turn them on and look toward the sun through trees. Rays should be soft and not blow out the image.

## Not in this build (next one)
- Lower-priority cleric/warden/atmosphere review fixes (items 5-10).
- Distant Fog setting: it currently does nothing; being fixed.
