# VOX alpha 5, A5-0 contract: decisions (2026-11-16)

Slice A5-0 (data + plumbing + tests; no behaviour). What the later slices build on, and what I chose where ALPHA5.md did not settle it.

- **Switch**: `vox_village_work` / `vox-village-work`, Villagers page, default on, NextWorld, needs `villager_overhaul`; the same key is the single-player switch.
  `VoxParts.work`. The Hello byte is full (8 parts), so `work` is not a Hello bit: it rides on the `Ui` flags (`ui::VILLAGE_WORK = 8`), which older clients ignore.
  `VoxParts::from_bits` always returns `work: true`. `vox_looks` (client look switch) is A5-8's, not added here.
- **Saves**: `Vox` VERSION 3 -> 4 (`Xp`, `Duty`, `Carry`, `To`); V1-V3 load (Xp from Prog with the DEFAULT thresholds/days: the record has no config). `mcrs_villages.dat`
  VILLAGES_VERSION 3 -> 4 (`Stores`, sorted by position). Prog stays saved and used until A5-6 moves levels to XP.
- **Net**: `MCRS|Vox` kinds 16 Progress, 17 Stores, 18 Ask (next free after the setup kinds 14/15). Server ignores Ask until A5-7. COMPAT 37 -> 38.
- **Metadata 19**: `view::META_LOOK`, a byte of the uuid hash, sent for every VOX villager (the tracker's 17/18 are taken; 19 is free for villagers).
- **Keys** (58 new in `villagers.properties`, sections "Village work", "Guard duty", "Levels from trading", "Moon week", "Essential roles"). My numbers where the plan gave none:
  night watch 67 % (day 33, full moon 100; cross-checked day <= night <= full moon), no rota under 3 guards, gear durability 100 points / 6 per night / repair below 30 % /
  40 per day, essentials loss food 40 / guards 20 / mason 3 / other 8 percent (cap 70), baby growth 48000 ticks (2 days; most mobs 24000), porters max 4 per village.
- **Stores**: `VoxWorld.stores: HashMap<[i32;3], Store>`; API in `world/vox/stores.rs`. A broken workstation loses the items (the POI hook drops the record when the block
  there is no longer its profession's workstation). Players get only `store_view` (read-only).
- **Phases**: PHASE_DELIVER 14, PHASE_PLAZA 15, PHASE_FARM 16 with empty goal ticks; dawn hooks `vox_plaza_dawn` / `vox_fields_dawn` run under `parts.work`.
  Flags `FED` (bit 29) and `DELIVERED` (bit 30) are cleared at the dawn evaluation. Today's farmer code stays in `schedule.rs` until A5-5.
- **Left to later slices**: all behaviour (growth age is only `work::baby_growth_age`, nothing applies it yet; nobody should assume babies grow slower until a slice does it).
