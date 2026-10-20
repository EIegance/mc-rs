## D-pending: NP6 mob AI states (batch B8, 10 sites)

**What.** Probe `npmob` (`ScenarioNpmob`, suite `worldnpmob`, 230 ticks) + test `oracle_npmob`: horses made as a chunk makes them (a temporary
horse's NBT, edited, `Entities.create(nbt)`, recorded as `npmnbt`; the Rust stage makes a throw-away horse first for the temporary one's network
id, Random seed and `Math.random()` draws). Cases: (1) a player rides a tame saddled horse with Jump Boost II and jumps it twice; (2) a tame
chested donkey is killed with a sword and clicked by the sneaking player in the next tick (`die` -> `dropChest` clears the chest flag, the 17 slots
stay); (3) three pens with a `Bred` foal (`Age` -24000) and a bred / unbred / near bred adult; (4) two pens with a horse eating hay leashed to a
fence knot 8 / 5 blocks away. `4148 packets in 230 ticks identical`.

**Cleared (ported).**
- `horse_ride.rs` jump boost: `velocityY += (amplifier + 1) * 0.1F` (float product widened).
- `leash.rs` `updateForLeashLength`: a leashed horse beyond 6 blocks stops eating (flag 32).
- `horses.rs` bred foal: `findNearestEntity(16)` + `findPath` (loads the chunks around it) + `setPath` (the old AI's field, never read by a horse).
  The `Bred` flag is set only by NBT (`readCustomNbt`), so only crafted NBT / a spawner reaches it.
- `menu_net.rs` horse menu over a chest flag that does not fit the inventory: a donkey killed with a chest has flag 8 cleared and 17 slots kept ->
  `HorseCtx.chest` / `slots()` (2 menu slots, `size` 17); a quick move in such a menu and `chest` over a 2-slot inventory (`getItem(2)` throws in
  vanilla) stay panics.
- Found on the way: `Entity.readNbt` calls `setPosition` again after `readCustomNbt` (`shouldSetPositionOnLoad`); the loader did not, so a baby
  loaded from NBT kept a box off its x/z by half its width change (`entity_nbt.rs`, mobs).

**Class D (unreachable, panic kept).**
- `mobs.rs:1587/1590` movement / look control `moving` / `looking`: `mob_server_tick_ai` runs only for bats, which have no goals, no navigation, no
  leash (`canBeLeashed` false) and never call `getMovementControl().update` / `getLookControl().lookAt`.
- `mobs.rs:1492` bodyMovement without a mob: the only caller with `None` is a player, and players have `ai_enabled` false.
- `old_ai.rs:227` fleeing bonus ending: `fastMovementCooldown` is set only by `AnimalEntity.takeDamage` (all animals use the new AI, and
  `aiTick` runs only for old-AI mobs: slime, ghast, enderman, pigman, blaze, spider, silverfish, squid), so it is 0 in `old_ai_tick`.
- `client_mobs.rs:221` jump of a ridden horse on a client: `jumpStrength` is set only by the server's packet handler (grep: `handler.rs`).
- `horse_ride.rs:62` a bat on a horse: only a crafted `Riding` tag; `rider_controls` panics for it as well.

**Alternatives.** Reading the donkey case with a 2-slot inventory and chest flag: vanilla throws AIOOBE when the menu reads slot 2, kept as a panic.
**Evidence.** `oracle_npmob`; no mutation run (one campaign at the end).
