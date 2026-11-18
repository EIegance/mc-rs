# vox-moments: decisions made without the user (2026-11-17)

Design: `docs/extensions/villagers/MOMENTS.md`. Code is NOT compiled.

1. SUPERSEDED (user 2026-11-17: no gifts; the feast is the pose, the food and one rocket). ~~**Thanks gifts are real items from nothing**: up to 3 per feast, one per adult, small (3 bread, 8 arrows, 1 book, the Consul 1 emerald).
   A defended threat comes about every 6 days. Alternative: no gifts, or take them out of the bell chests.~~
2. SUPERSEDED (no gifts; the helpers get a scaled 1-2 day price discount instead). ~~**The gifts go to the nearest player**, whether or not they fought (the threat state has no per-player record).~~
3. **Mood thresholds**: any death = vigil; 3+ animals or 12+ unrepaired blocks = no feast; else the feast. The block count is the whole
   ledger (older damage counts too).
4. **The vigil is extra to the funeral**, the same evening, with torches in the hands (item 50 in the hand; not a light source).
5. **"After the rain" uses any rain, not only thunder**, and world-wide rain (a desert village's children come out too).
6. **No full-moon moment**: the full moon is the user's watch night (early home, doubled guard), so the moon week's moment is the harvest
   dance on the rest day.
7. SUPERSEDED (user 2026-11-17): waiting moments are saved with the village (`Life`), the master as a UUID.
8. No new setting (brief): all under `events.moments`.
