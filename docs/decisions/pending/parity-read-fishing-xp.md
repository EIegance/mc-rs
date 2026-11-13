# Parity reading audit: fishing, XP orbs, item entities, player XP (2026-11-13, read-only)

Scope: the Rust server (`crates/mc-core/src/world/{fishing,orbs,items,players,drops,hazards,mobs,hoppers}.rs`,
`crates/mc-server/src/{menu_net,tracker,interact,lib}.rs`) against `reference/src/server` (`FishingBobberEntity`,
`FishingRodItem`, `ExperienceOrbEntity`, `ItemEntity`, `PlayerEntity.increaseXp / addXp / getNextLevelExperience /
getXpDrop`, `LivingEntity.tickPostDeath`, `Block.dropXp`, `OreBlock`, `FurnaceResultSlot`, `HopperBlockEntity`,
`EntityMap`), every extension OFF. No cargo, no oracle run: every item needs a probe before any fix (`docs/ref/PARITY.md`).

## Coverage found
- Fishing: `worldfishing` (cast, bite with pinned `nextInt(500)` / rain `nextInt(300)`, reel before a bite, in-ground,
  hooked cow, slot change, 32-block rule, thrower exemption for 5 air ticks, rod break, creative), `worldfishing2` (lava,
  rain fizz, 1200-tick in-ground removal, thrower death). XP: `worldxpbottle`, kill suites (`statkill`, `skeletonkill`,
  `golemkill`, `namedkill`), `statmine`, `enchmine`, `horsebreed`. Items: drops, `creativedrops`, `betweendrop`, hoppers.
- Thin or none: a bobber whose thrower changed dimension; a hooked ender dragon; item merge with NBT stacks; orb pull
  over many ticks with two players.

## Read and found identical (no action)
Cast (position `y + 1.62 - eyeHeight - 0.1F`, speed 0.4, `thrown` gaussians x/y/z, float length, atan2 angles); the
`random.bow` pitch from the static `Item.random`; the tick order (base tick, thrower checks incl. `squaredDistanceTo >
1024`, hooked entity follow at `minY + height * 0.8`, shake, in-ground with the three `nextFloat * 0.2`, ray trace,
entity clip grown 0.3, `takeDamage(thrown, 0)` hook); 5 water slices, `nextInt(500/300)` bite, `nextInt(30) + 10`
timer, `-0.2F` dip, splash sound + particle draws, the triple-`nextFloat` sink, drag `0.92/0.5 * 0.9`, `*0.8`;
`retrieve` (pull `d * 0.1 + sqrt(sqrt d) * 0.08`, raw fish 349 only, stat 2025, orb `nextInt(6) + 1` at `thrower.z +
0.5`, wear 3 / 1 / 2 / 0, `in_ground` overrides). Orbs: size 0.5, `-0.03F` gravity, lava bounce, `pushAwayFrom`, target
refresh `lastTargetUpdateTick < renderTicks - 20 + networkId % 100`, 8-block pull towards `y + 1.62` (server player
`getEyeHeight`), friction, `-0.9F` bounce, age 6000, health 5, pickup (`xpCooldown` 2, `random.orb` pitch draws,
`sendPickup(1)`), `roundSize` table, no merging (1.6.4 has none). `increaseXp` (score before the cap, float progress,
level loop), `addXp` (reset below 0, levelup sound every 5th level, `< ticks - 100.0F`), `getNextLevelExperience`
(17 / 17 + 3(l-15) / 62 + 7(l-30)), player death XP `min(level * 7, 100)` (0 with keepInventory), mob XP (equipment
bonus on the mob's Random, animals `1 + world.random.nextInt(3)`), breeding `nextInt(7) + 1`, ores / spawner / bottle /
furnace (`Math.random` fraction) / dragon. Items: `-0.04F`, `noClip = pushAwayFrom`, `(int)` cell change or `ticks % 25`
for lava + merge, `grown(0.5, 0, 0.5)`, merge rules (alive, id, NBT xor / equals, metadata only for subtypes, smaller
into larger, max size, `max(pickupDelay)`, `min(age)`, `setItem` marks dirty), friction, `-0.5` bounce, despawn 6000,
health 5 (lava 4, fire / cactus 1, nether star vs explosions), pickup delays 10 (block / entity drops, jukebox) / 40
(player drop) / 0 (`/give`), partial pickup (`addItem` true with a remainder: pickup packet with the full count, the
client removes the entity), hopper `getItem` (unit box above, first alive) and hopper-minecart `grown(0.25, 0, 0.25)`.
Tracker ranges (item 64/20, orb 160/20, bobber 64/5) and the "attack an invalid entity" kick. Extensions (`bp_fishing`,
`bp_rod_pull`, loot tables, `bp_more_stats`, hopper bowl, spectator) are all gated and do not leak.

## Suspected mismatches (crashes first)

| # | Rust file:line | Java method | What differs | How a player would notice | Confidence | Suggested oracle probe |
|---|---|---|---|---|---|---|
| 1 | `crates/mc-core/src/world/fishing.rs:569` (`player_use_fishing_rod`) | `FishingRodItem.startUsing` -> `FishingBobberEntity.retrieve` | **Crash.** `p.fish_hook` still names a bobber of the dimension the player left: a nether portal keeps the same player object (Java `transferPlayerToDimension`), and the old-world bobber is only dropped by its own tick (`fishing.rs:166`, the `ForeignThrower` snapshot: alive, holds rod, within 32 blocks of the player's *new-dimension* coordinates) or never, when its chunk unloads (`chunk_cache.rs:113` drops it from `entity_map` without clearing the hook). Using the rod then does `entity_map.remove(&bid)` in the new world and panics ("a fishing bobber that is gone but still held is not ported"). Vanilla calls `retrieve()` on the other world's object: fish item in the bobber's world, orb in the thrower's world, wear 0/1/2/3, hook cleared. | Fishing near a portal close to 0,0 (nether coordinates /8 stay within 32 blocks), stepping through with the rod held, right-clicking in the Nether: single player crashes, a server kicks ("Internal server error"). Same after the bobber's chunk unloads. | medium-high (code path explicit; trigger needs the bobber to survive the transfer) | `fishxdim`: overworld portal at (4, 64, 4), pond beside it; cast, stand in the portal 80 ticks, in the Nether `PlayerUse` with the rod at +5, +40 ticks; record the bobber's removal tick, the reel's wear, the item / orb spawns per dimension. Variant: walk 40 blocks away in the Nether first (bobber removed, next use casts). |
| 2 | `crates/mc-core/src/world/fishing.rs:181` (`bobber_tick`) | `FishingBobberEntity.tick` (hooked entity branch) | **Crash.** A bobber hooked to an ender dragon part panics once the dragon has left `entity_map` (death animation over, unloaded, or changed dimension). Vanilla: `EnderDragonPart.removed` is never set, so the bobber keeps sitting at the part's last box until the thrower check removes it. | Hooking the dragon with a rod and still holding it when the dragon finishes dying (rises ~20 blocks over 200 ticks, often still within 32): the server crashes. | medium | `fishdragon`: End with a pinned dragon, hook its body, `kill` it, keep the rod held; record the bobber position each tick and its removal tick. |
| 3 | `crates/mc-core/src/world/items.rs:49` (`item_tick_rest`) | `ItemEntity.tick` (`(int)lastX != (int)x ...`) | Extension scope only, not a vanilla leak: in a world with `bounds.min_y < 0` (the Deep) the cell test floors **x and z** too, not only y as the comment intends. At negative x / z (e.g. x in (-1, 0)) truncation and floor disagree, so the lava check and merge run on other ticks than in a vanilla-bounds world. | Items on the negative side of 0 in a Deep world merge / bounce out of lava a tick earlier or later; nothing in vanilla-bounds worlds. | high (code) / low impact | none (extension); the Deep owner decides whether x / z should keep `as i32`. |

Fix ideas (parity lane, after a probe): (1) resolve the hook across worlds (the server knows every dimension's map):
run `bobber_retrieve` on the bobber in its own world with the thrower from the current one, the fish there and the orb in
the thrower's world. A bobber dropped by a chunk unload stays reachable in Java (`player.fishingBobber`): keep its last
state for the reel (wear from it; `World.addEntity` refuses the fish in an unloaded chunk) rather than panicking. (2) keep the part's last shape on the bobber (or a ghost of the dragon) instead of panicking.
