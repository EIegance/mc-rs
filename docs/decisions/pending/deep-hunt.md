# DEEP-HUNT and DEEP-NO-PORTALS (server rows `deep-hunt`, `deep-no-portals`, default ON, Restart, server page "Mobs")

Code: `mc-core/src/world/deep_hunt.rs` (module doc = the spec), `World::deep_rules` (`DeepRules`), `ai/path_memo.rs`, `portal.rs`.
Plumbing like `dormant-mobs`: `DedicatedSettings.deep_rules` -> `HostConfig.deep_rules` -> `Server::set_deep_rules` (three dimensions). The
single-player server stays OFF (no row there; the brief said "server side"; `HostConfig` literal `DeepRules::OFF`).

## Hunt - my choices (the spec left them open)
- Hunters: zombie, skeleton, creeper, spider, cave spider (feet below y 0, world with `bounds.min_y < 0`, content variant not passive/neutral).
  Not: witches, pigmen, endermen, slimes, silverfish (neutral or no path AI).
- Acquire: nearest player in the Deep within 32 blocks (3-D), no line of sight, one scan per 18 ticks per mob; creative / spectator players excluded
  (as vanilla). Sneaking does not shorten it. Keep: while the player stays in the Deep within 40 blocks (hysteresis), seen or not.
  A spider also needs no darkness and does not give up in the light. A player above y 0 is never hunted.
- Path: range 40 (vanilla 16 for most kinds), node budget 400 expansions per search (the closest node so far is the answer, as a failed search
  gives), `MemoKey.budget` keeps budgeted and free searches apart. A search for a far (> 16) or unseen target runs at most every 20 ticks
  (+ id & 7) per mob (melee `canStart` and tick, skeleton ranged goal, spider old AI); a near target in view keeps vanilla's cadence.
  The chunk window of a search is `range + 16` = 56 blocks around the mob (vanilla zombies already do this with follow range 40).
- Dormant mobs: `ax.hunter` never sleeps and wakes at once (same exemption as a mob with a DMD state).
- Spawning: unchanged (DEEP-CAP already spawns in the Deep only near a Deep player).

## Measured (GCP VM, load high, thread CPU ns from /proc/thread-self/schedstat, `tick_entities` only, interleaved A/B/C x 4 rounds, 100 hunters)
Test `deep_hunt_bench` (mc-core, runs only with `--env DEEP_BENCH=1` through `remote.py test`; room with a wall, the player 28 blocks away):

| scene | vanilla (row off) | hunt on, memo on | hunt on, memo off |
|---|---|---|---|
| way round (gap in the wall) | 975 us/tick | 1117 (+14 %) | 1448 (+49 %) |
| sealed (no way: searches repeat) | 945 us/tick | 1061 (+12 %) | 1787 (+89 %) |

Memo hits 55 % / 88 % of 2564 / 4293 searches per 400 ticks. A 60 mob run gave the same shape (281 / 274 / 282 and 271 / 310 / 665).
So 100 hunters cost about 0.12 ms per tick over vanilla (a 50 ms tick); the memo over the Deep rows is what keeps the sealed case cheap.

## Known limits
- A spider stuck behind a wall may climb it instead of using the gap (old AI + wall climbing; the test for spiders uses an open lit room).
- Hunters walk to the nearest reachable point when the player is sealed off (vanilla's "closest node" answer) and re-plan every 20 ticks.

## Path memo over the Deep rows
`note_reads` checks the world's rows (`memo.min_y..max_y`) instead of 0..256; dependency sections are signed (`y >> 4`, read through
`Chunk::section_at`: -8..-1 Deep, 16.. high band); a read outside the rows is still `impure` (never stored). A section that does not exist
stamps (0, 0), so creating it later invalidates. Reading a pending band parses it before the stamp is taken at store time.

## No portals - rules chosen
- No portal lit below y 0: `portal_create` refuses when the opening's bottom row `y < 0` (flint and steel and fire both end there). An opening
  at y 0 with its frame at y -1 is allowed (the portal blocks are all at y >= 0).
- Forcer (the destination world): `portal_find` and `portal_generate` end their columns at y 0 (`portal_floor`: `max(min_y, 0)`), so a Deep portal is
  never found or picked, and no spot below 0 is built in; with no spot, the vanilla fallback platform at y 70..height-10 is used. A cached Deep
  portal is dropped from the forcer cache. Vanilla bounds / Nether / End: floor is 0 = unchanged (test compares on vs off).
- Existing Deep portals stay lit and keep working as a way UP (into the Nether). The way back from the Nether never ends at them: it finds or
  builds a portal at y >= 0 (a new one near the old coordinates). Documented, not hidden: a player who used an old Deep portal returns at the surface.
- The 128 block search radius, the chunk loads, items / mobs (same forcer code) are unchanged.
