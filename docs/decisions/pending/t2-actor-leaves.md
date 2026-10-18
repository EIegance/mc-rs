## D-pending: T2 the actor leaves (ghost lookups for pearl, igniter, killer, shooter, trader)

**What.** Things made by a player (or a villager's customer menu) keep working when the player object or the trader has left the world, as in
vanilla where the Java object lives on: (1) an ender pearl whose thrower quit or died and respawned; (2) a primed TNT whose igniter left
(damage attacker, creative check, position); (3) the kill credit (`takeKillScore`: statistic, `totalKillCount` / `playerKillCount`) and the
scoreboard names of a killer that left; (4) an arrow's hit-a-player packet (`GameEvent 6`) to a shooter that left; (5) a trade menu whose villager
was removed (the `IMerchant` object lives on: customer, offers, trades, sounds).

**How.**
- `World::entity_or_ghost` (D225) is used for those lookups (`explosion.rs`, `sb.rs`, `mobs.rs` `living_die`, `hazards.rs`, `projectiles.rs`,
  `trade.rs`: `take_villager` / `put_villager` write the ghost back, `villager_customer` / `set_customer` read and write it).
  `remove_entity_now` now calls `note_removed` (name, eye height) like the sweep, so a respawned player's old object is a full ghost.
- `Net::former_eids` (old entity id -> connection): a respawned player's old object is served by the same handler. `Net::conn_for_eid`
  finds the connection of a player object (connected, departed, or replaced by a respawn); `GameEventTo` and `Stat` events go to the
  connection (`send_conn`; a departed connection logs them, as the original's closed handler does - the probe's `sent2` shows them).
- Ender pearl (`EnderPearlEntity.onCollision`): a thrower that is removed (a quit player's body stays in the map flagged `removed`, a
  respawned one is a ghost) emits the new `EntityEvent::GhostTeleport`. The server: connection departed -> nothing
  (`networkHandler.disconnected`); connected -> `ServerPlayNetworkHandler.teleport` moves the player the handler serves NOW (the
  new player object after a respawn, with the OLD object's yaw / pitch), the old object's fall damage is a no-op (dead). A pearl landing
  in a world the handler's player is not in panics ("not ported").
- A respawn teleports the old object too (`updatePositionAndAngles` through the handler that still holds it): `set_ghost_pose` keeps the angles.
- The vehicle branch of an explosion with an igniter that left panics ("not ported"; before, the igniter was silently ignored).

**Why.** The original never checks that the actor is still there; the port panicked (`entity_or_ghost` unported branches) or silently
differed (kill credit and `sent2` packets missing).

**Alternatives.** Resolving the pearl in core with a `disconnected` flag on ghosts (rejected: the connection is a server fact; the event
keeps core free of it). Keeping a villager's offers in a side table (rejected: the ghost already holds the whole `PathMob`).

**Evidence.** Goldens `worldleftthrown`, `worldleftthrownb` (ScenarioLeftthrown / Leftthrownb: ender pearl over a pit, TNT with flint and steel
next to pigs / items / the first player, a lobbed bow shot, splash potions of harming and poison, snowball, egg, fishing rod; the second player
quits or is killed and respawns while all of it is under way), `worldleftscore` (ScenarioLeftscore: teams, `totalKillCount` /
`playerKillCount` / `deathCount`, two lobbed arrows and a full draw after the shooter quit; the first player dies), `worldtradegone`
(librarian and farmer removed with the trade menu open, every slot clicked and shift-clicked), `worldhorsegone` (horse removed with its menu
open), `worldcartgone` (chest cart broken by the second player with the first player's menu open). Tests `oracle_leftthrown`,
`oracle_leftscore`, `oracle_tradegone`, `oracle_horsegone`, `oracle_cartgone`: every packet of both connections and every entity state
identical each tick. `open_trader` / `open_horse_menu` / `open_cart_menu` "left the world" panics stay: they are reached only with the
entity present (the open event comes in the same call as the interaction).

**Not ported / left.** `docs/NOT_PORTED.md` rows: a vehicle blown up by a TNT whose igniter left; a pearl landing in another world than its
thrower's handler player; the creative-mode check of a ghost igniter on item frames is ported, on vehicles not.

**Mutants** (`tests/mutants/t2-actor-leaves.py`, 20 mutants of the commit, tests leftthrown / leftscore / tradegone): 16 killed, 4 survived.
- `living_die`: `a.id == k` -> `!=` killed by the attack / bow / pvp / sboard suites (`-b` file); `a.player && a.id == k` -> `||` survives: the
  operand is the old "acting attacker is out of the map" path and is only different when the killer is a mob and the attacker a player, which
  has no observable effect (the stat event goes to a mob's id). Not part of this change (only the first operand moved to `entity_or_ghost`).
- `s != hid && ...` -> `||` (arrow hit packet to the shooter): differs only for an arrow that hits its own shooter (a bounce); no suite does that.
  Unchanged logic, only the lookup moved to `entity_or_ghost`.
- `put_villager` writing a trader that left back to its ghost: the golden has no villager sound after the removal (the villager's `yes` sounds
  stop at the tick it left, 5 and 7 sounds before), so the ghost's later state (its Random, uses, delay) shows in no packet; the write stays
  so the object lives on as in vanilla.
