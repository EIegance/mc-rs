# VOX A4-2 "Moments" (level shows, weddings, birth visit, chronicle), builder decisions 2026-11-15

Spec: `U:/mcwt/reports/vox-alpha4-proposal.md` A4-2 (Q3 a, Q6 a: recommended options; no visitors). COMPAT 35 -> 36 (History is sent now, villages file V3).
The village heart (code name bell, gold stand-in) has no settled look or name: no text, row or sound here calls it a bell. The wedding's rings use
`WEDDING_RING` (one const in `world/vox/events.rs`, today the same sound as the other gatherings); the chronicle text says "a wedding", never where.

Keys (default on, "Village life"): `events.moments` (level shows, wedding, birth visit), `events.chronicle` (rows + History tab). Off = alpha 3 behaviour.

Decisions the spec left open:
- **Level shows** are a flag on the villager (`LEVEL_UP_SHOW` / `LEVEL_DOWN_SHOW`, saved, cleared at the next dawn evaluation = "that day"); the first tick (every
  20th) with a player within 24 plays 3 x entity status 14 / 13 (the vanilla happy / angry puff) and `random.orb` 0.5 / `mob.villager.no`. No new packet.
- **Wedding** = a new director show (kind 7) between promotion and feast. Breeding sets `VoxVillage.wedding_due` (saved) and remembers the pair (runtime). At the
  next dawn the show runs in the gather window: the pair gets hearts (status 12), a cleric or Consul does the gather pose, the rest celebrate, 2 rings. "In front of
  the pair" is only the pose, not a position (everyone stands within 5 blocks of the heart like at the other shows). A wedding whose pair is gone is dropped;
  a reload forgets only who the pair was.
- **Birth visit**: not a director show. At a birth the next gather window (today's if it has not ended) is recorded; adult non-guard villagers whose bed is within
  16 blocks of the parents' bed (else where they stood) walk there (`PHASE_EVENT`) when a player is within `events.show-range`, with a happy puff every 40 ticks.
  Runtime only (lost on reload). Up to 4 pending visits per village.
- **Chronicle rows**: deaths (profession, level, cause: zombie / player / fall / fire / drowning / other; bandits excluded), tier changes (up and down), births,
  weddings, feasts, festivals, level changes from Journeyman up (`LEVEL_ROW_MIN` 3, else every villager's first steps would fill the 64 rows). No funeral
  row (the death says it), no promotion row, no conquest row (not produced here; the wire kind stays). Death level is packed in the high 4 bits of `arg2`.
- **Save**: `mcrs_villages.dat` V3 (`VILLAGES_VERSION`; the villagers' `Vox` stays V2) adds `Chron` (int array, 2 ints per row) and `WeddingDue`; a V2 file loads empty.
- **Client**: the History tab (5th tab, shown only when the server sent a History message for the village, newest first) is added here because A4-1 left it out;
  text in `vox_ui::history_text`.
- Tests were not run on the PC GPU: no screenshot (UI described above).
