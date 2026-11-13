# Villager alpha 2, E5 hostile villages: decisions (2026-11-13)

- **Which village is hostile:** `hash(seed, start chunk) % hostile.one-in == 0` (SplitMix64, no vanilla Random), decided at the village piece's first post-process
  with `vox_hostile` on; only new chunks. The flag is saved on the piece (`VoxHostile`) only when true, so vanilla village NBT is unchanged. A village whose start
  is saved before any piece was post-processed and reloaded loses the chance (pieces built without `start` are never hostile).
- **Marks:** 4 skulls on the well roof corners (y 16, the roof is y 15) instead of fence tops (the fences end under the roof).
- **Vault is built at runtime**, not at generation: the first time a bandit ticks near its village record (`vox_hostile_mark`), 8-24 blocks from the record's
  centre (not the well) on the first flat (+-1) 5x5 spot of natural ground whose chunks are loaded; retried at each dawn. Stone-brick hut 5x5x4, iron door,
  buttons outside and inside, empty chest at the back. Reason: generation cannot see the terrain beyond the chunk being built.
- **Bandit guard = `Prof::Bandit` + `guard` record** (L3-4, iron armour and sword), not `Prof::Guard`, so ranks, patrols, barracks and the smiths' gear dawn never
  touch it. Bandits are `locked` (the claim pass would turn an unlocked job-less bandit into an unemployed villager).
- **Counts:** per spawn 1 in 3 is a guard (hash of its cell); at the first look the guards are brought to 2..=6 (a bandit is promoted or a guard demoted).
  `bandit_guards` is both the live count and the state: -1 conquered with the vault unfilled, -2 conquered and filled (saved, so a restart never fills twice).
  Loaded guards raise a too-low count at each dawn; unloaded ones count (they stay in the number).
- **Targets:** the bandit's player target goal is the vanilla `ActiveTarget(Player)`; range and bounds are checked in `track_can_target` (8 for a bandit, 16 / 24 at
  night for a guard, inside the village radius, +16 for a guard).
- **Cure:** weakness + golden apple starts a 1200-tick cure on that bandit (flag bit 64, `claim_time` = end); a cured guard counts down like a dead one.
- **Edits outside the file list (one line each):** `world/villagers.rs` (golem gate `!village.vox_hostile`, after the unchanged draw) and
  `world/vox/village_data.rs` (`vox_villager_died`: a bandit is not mourned, its death calls `vox_bandit_died`).
- **Stubbed:** "2 bandit guards stand at the vault" (they keep the idle wander); no title text for the conquest on the client (E6).
