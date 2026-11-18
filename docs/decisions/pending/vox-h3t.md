# vox-h3t: situational bows (H3), guard aggressor list, tactics finish (2026-11-17)

Base integ-b15c; cherry-picks of Fable's 5f1f6e85f (vox-hard H3) and 2a24fad50 (vox-tactics). No new settings or config keys: the `archer.*` keys were removed;
every number is a `const` in `world/vox/archers.rs` (MELEE_RANGE 3.5, RANGE 8..20, HEIGHT 3, STALL_TICKS 60, DAMAGE 3 + 0.5 per level, SPREAD 4).

1. Existing key `fletcher.arrows` default 16 -> 32 (registry + config; STOCK 128, CARRY 32 constants): arrows were the limit once guards hit for 3.
2. Arrow `damage` = hit / `ARROW_SPEED_CAP` 1.7 (Fable used 1.6): the hit is ceil(speed * damage), 1.6 * 1.875 rounds up to 4; 1.7 keeps a level-1 hit at 3 from 5 to 20 blocks.
3. Tactics' bow rule = `archers::can_shoot_now` (kit + enemy 3.5-20 blocks), not the weapon in hand: a stance can start before the bow is out.
4. Line of fire now includes iron golems (one box query along the line, villagers + golems).
5. Village aggressor list: `VoxRuntime.aggressors` (player id, village centre), noted in `villager_set_attacker` for non-Ledger players, runtime only. A guard
   reads it through a `TrackIronGolem` goal (priority 2) whose can-start is the nearest listed aggressor when the mob is a villager. Forgiveness: the dead target
   fails `entity_alive`, a respawn is a new entity id (the stale entry is pruned at 32 entries); a rejoin is a new id too.
6. A post's height is read from loaded chunks only (`&self`); an unloaded side counts as ground (no bow-first for the post).
7. `vox_ally_in_line` also blocks the shot for a bandit in the line (the guard waits a moment).
