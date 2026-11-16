# Playtest 0.7.15

What's new since 0.7.14. Nothing below has been played yet. `PLAYTEST-0.7.14.md` still counts for everything older.

## Fixed: the lead crash
- [ ] Hold a mob on a lead, then Save and Quit, and rejoin: no crash, and the mob is still leashed.
- [ ] Spawn two of the same mob: they don't behave as twins. Before this fix, every entity had the same all-zero ID.

## Villagers
- [ ] **Big towns:** no hitch when a big village gathers or goes to bed. Peak tick work went from 211-289 to about 18 million instructions.
- [ ] **New UI:** the Ledger and setup screens are one grey 1.14-style panel with icon tabs (Overview, Happiness, Villagers, Economy, Guards, People, History). Some labels may still overlap here; a polish fix is in the next build.
- [ ] **Trade screen:** the level bar shows real progress.
- [ ] **Guards:**
  - A zombie next to a guard by day: the guard fights back and kills it. Off-duty guards fight with their fists.
  - At dusk, guards walk to their post and gear up, then patrol. At dawn they take their armour off at the post.
  - Ring an alarm by day: off-duty guards within 24 blocks of their post gear up and fight; the rest fight unarmed.
- [ ] **New switch:** "Village Work" exists in the villager settings and is on.

## Coming next (not in this build)
- Workstation stores and porter deliveries, the meeting area with food hand-outs, 1.14 farming and butchers.
- The guard look (armour, one-arm weapon pose, folded arms off duty).
- Trade XP gated by buildings, the moon week, elders.
- LOD seam fix (water line, outlines, slivers) and faster distant-terrain loading.
