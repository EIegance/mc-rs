# Playtest 0.7.18

New since 0.7.17. None of it has been played yet. Everything older is still covered by `PLAYTEST-0.7.17.md`.

## Villagers: your 0.7.17 notes (17-25)
- [ ] **Guard combat:**
  - No armour on/off loop.
  - Guards keep facing the mob they fight.
  - They spread over several mobs: about 2 melee and 1 archer each, mobs near villagers and children first.
  - Patrols at the edge of the village answer alarms.
  - A few zombies no longer take a village: in test sieges, 0 villagers died.
- [ ] **Detection range:** 24 blocks at Novice, rising to 64 at Master.
- [ ] **Doors:** patrols pass doors one at a time.
- [ ] **Guard shifts:**
  - The night watch patrols at night and sleeps in its beds from dawn to about noon.
  - The day watch holds the day and sleeps at night.
  - A guard without a bed naps seated at its post.
  - An attack wakes the resting watch.
- [ ] **Bell gathering:** in big villages the gathering area grows with the crowd, so nobody crowds the bell.
- [ ] **Farmers:** they plant empty farmland.
- [ ] **Balconies:** villagers on a fenced balcony with no way down go back inside and out by the real door.
- [ ] **Held items:** they sit a little lower, in the folded hands.
- [ ] **Villager Sounds** (Options > Music & Sounds):
  - Sliders for voices, doors (25 %), the bell, work, guards and children.
  - Your own doors keep their normal volume.
  - A 0.7.17 player on this server still hears villager sounds.
- [ ] **`/village` commands** (op): `info`, `siege start/stop`, `threat`, `alarm`, `time <days>`, `rebuild`, `reset-threats`, with tab completion.
- [ ] **Tooltips:** Ledger and workstation tooltips draw on top of the icons.
- [ ] **Masons:** an abandoned dirt pillar is cleared by another mason; without a mason it crumbles after 3 minutes.

## Distant terrain (LOD)
- [ ] **Joining with a warm cache:** no giant blocks and no black gaps. Near areas stay hidden until detailed (sky and fog show briefly), and the field is detailed in about 9 s (was 34 s).
- [ ] **Far snowy forests:** leaf-coloured sides with white-flecked tops, like the real trees, with no grey streaks.
- [ ] **Water edge:** no black dashes on water at the LOD edge.

## Performance
- [ ] **Render distance 80:**
  - Walking main-thread time 2.72 -> 1.30 ms.
  - Flying 2.89 -> 1.56 ms.
  - Still 1.53 -> 0.75 ms.
- [ ] **Big towns:** about 6-10 % less server work per tick.
- [ ] **GPU:**
  - Water is no longer drawn twice when nothing needs it: -10 to -25 % GPU at RD 32.
  - The vignette is skipped in daylight.
- [ ] **Smooth Skies** is always on (the setting is gone).

## Known, not in this build
- LOD forest trunks and gaps at mid distance (needs a generator bump).
- HDR highlights: parked.
