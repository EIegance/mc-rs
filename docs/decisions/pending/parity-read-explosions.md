# Parity reading audit: the explosion engine (2026-11-12, read-only)

Scope: `Explosion.damageEntities` / `damageBlocks`, `ServerWorld.explode`, `World.getBlockDensity`, the entity overrides of
`getBlastResistance` / `canExplodeBlock`, TNT (block, primed, minecart), creepers, ghast fireballs, the wither (spawn blast,
skulls), end crystals, beds in the Nether / End, `ExplosionPacket` and the client's `handleExplosion`, all extensions off.
Rust: `crates/mc-core/src/world/explosion.rs` and its callers; Java: `reference/src/server` (client handler from
`reference/src/client`). No cargo, no oracle run: every row needs a probe before a fix (parity lane, `docs/ref/PARITY.md`).

## Coverage found
Well covered (suites `oracle/suites/world*.json`): craters and chains of unlit TNT (`tntcrater`, "the primed TNTs have no
igniter"), knockback (`blastknock`, `blastfly`), a zoo of entity kinds (`blastzoo`), TNT carts (`carttnt*`, `tntcarts*`,
`cartwither`), creepers (`creeper*`, `leftcreeper`), ghasts (`netherghast`, `leftghast`), the wither (`wither*`, `npwither`,
`netherwither`), crystals (`endcrystal`, `crystalhits`), beds (`hellbed`, `netherbed`, `endbed`).
Thin or none: TNT primed by a player or a mob and the chains it sets off; blasts nested inside a TNT-cart or charged-skull
blast; a fireball inside a blast with a living source; the dragon hit by a sourced blast.

## Suspected mismatches (crashes first)

| # | Rust file:line | Java method | What differs | How a player would notice | Confidence | Suggested oracle probe |
|---|---|---|---|---|---|---|
| 1 | `explosion.rs:409-412` (igniter lookup), fed by `projectiles.rs:729-731` | `TntBlock.onEntityCollision` -> `ignite(.., arrow.shooter)`; `Explosion.getSource()` -> `PrimedTntEntity.getIgniter()` | A burning arrow shot by a mob (a skeleton with a Flame bow, or any skeleton arrow that flew through fire / lava) primes TNT with the skeleton as igniter (`a.shooter` filter accepts `PathMob`). When that TNT goes off with any entity in range, `igniter_pos` panics: "an explosion credited to an igniter that was never a player". Java: the blast's attacker is the skeleton. | **Server crash** when a skeleton's burning arrow hits TNT. | high (code) | `skeltnt`: a skeleton holding a Flame bow (or arrows through a lava curtain) shooting at a TNT block with a zombie and a pig beside it; record the blast, damage, velocities, the zombie's revenge target (it should turn on the skeleton). |
| 2 | `explosion.rs:477-480` | `MinecartEntity.takeDamage` / `BoatEntity.takeDamage` with `source.getAttacker()` = the igniter object | The TNT's igniter is a player who left the world's map (died and respawned, went through a portal, logged out: only a ghost is left). If the blast reaches a minecart or boat, Rust panics "a vehicle blown up by an igniter that left the world is not ported"; Java hurts the vehicle with the old player object as attacker (creative check on that object). | **Server crash**: light TNT next to a minecart or boat, then respawn / take a portal / disconnect before the 4 s fuse ends. | medium (depends on the ghost lifetime) | `tntghost`: player lights TNT beside a rideable cart and a boat, is `/kill`ed and respawns at once (variant: steps into a nether portal); record the vehicle breaking and drops. |
| 3 | `explosion.rs:119-127` (`tnt_on_exploded`), `explosion.rs:532-552` (no source passed) | `TntBlock.onExploded`: `new PrimedTntEntity(world, .., explosion.getSource())` | TNT blown up by a blast inherits the blast's `getSource()` as igniter (the player who lit the first TNT, a creeper, the wither, a skeleton). Rust's chained TNT has no igniter, so every second-generation blast is sourceless. (A ported fix must also accept a non-player igniter, see #1.) | Chained TNT lit by a player: mobs killed by later TNTs give no XP and no player-kill drops; no "was blown up by <player>" death message; mobs get no knockback from the player's direction and no revenge target; a creative player's chain still drops paintings / item frames. Creeper-set-off TNT: mobs do not retaliate against the creeper. | high | `tntchain`: a player lights one TNT (flint and steel) that sets off a second TNT 4 blocks away; zombies, pigs and a painting sit only in the second blast's radius; record XP orb spawns, damage, velocities, chat death messages; variant: a creeper as the first blast; variant: a creative player. |
| 4 | `explosion.rs:288` and `:293` reading world flags; set in `vehicles.rs:985/1012` and `explosion.rs:175-177` | `Explosion.damageEntities`: `this.source.getBlastResistance / canExplodeBlock` of the blast's own source | `cart_blast` and `explosion_charged_skull` stay set for every blast nested inside a primed TNT cart's or a charged skull's entity loop. A crystal (`world.explode(null, ..)`) set off by a primed TNT cart sees rails and the blocks under rails as resistance 0 and unbreakable; a crystal or TNT cart set off by a charged (blue) skull caps every block (but bedrock / end portal / frame) at 0.8 (obsidian breaks). Java: each nested blast uses its own source (none for a crystal). | Wrong crater around a crystal chain-detonated by a TNT cart or by a blue wither skull (rails survive or obsidian breaks). Rare. | high (code), impact low | `nestflags`: (a) a primed TNT cart on rails next to an end crystal standing near more rails on obsidian; (b) a charged `WitherSkullEntity` (set charged) hitting beside a crystal and a TNT cart on obsidian; record both craters (`crater` lines). Fix idea: pass both flags into `explode_full_body` per blast. |
| 5 | `explosion.rs:505-507` (large `Fireball` falls to the default `markDamaged` arm) | `ProjectileEntity.takeDamage`: with `source.getAttacker() != null` the fireball's velocity becomes the attacker's look vector, acceleration 0.1 of it, `shooter` = the attacker | A ghast fireball inside a blast with a living source (creeper, player-lit TNT, wither spawn blast, mob-lit TNT) is deflected along the attacker's look and becomes the attacker's in Java; Rust only marks it damaged and adds the blast push. | A ghast fireball passing a creeper as it blows keeps its course in Rust; in vanilla it turns and flies the creeper's way. Rare. | high (code), impact low | `fireballblast`: a slow ghast fireball spawned beside a creeper that explodes (and beside player-lit TNT); record the fireball's velocity packets and where it hits. |
| 6 | `explosion.rs:336-352` -> `dragon.rs:522-525` (`DragonDamage::Explosion` carries no attacker) | `EnderDragonEntity.takeDamage(part, source, ..)` -> `damageDragon(source)` -> `LivingEntity.takeDamage` with `source.getAttacker()` | A dragon part hit by a player-lit TNT or a creeper blast passes the attacker on in Java (knockback from the attacker, `attackingPlayer`, hurt direction); Rust always damages without one (the comment assumes crystals and unlit TNT only). | The dragon does not recoil from a player's TNT the way vanilla does (flight path differs after a TNT hit). | medium | `dragontnt`: player-lit TNT under the dragon's path in the End; record dragon velocity / position after the hit. |
| 7 | client `particles/events.rs:134-137` | `Explosion.damageBlocks(true)` on the client: `world.random.nextFloat()` twice for the (silent: `WorldRenderer.playSound` is empty) explosion sound pitch before the particle draws | Rust's particle pass starts drawing at once, so the explode / smoke particles use a shifted random sequence. | Nothing visible (particle jitter only). | low | none needed; note for a client-random pin if one is ever added. |

## Read and found matching
- Ray grid: 1352 face rays, x outer / y / z inner, direction in float then double, `world.random.nextFloat` per ray, strength
  and costs in f32 (`(resistance / 5 + 0.3) * 0.3`, `-0.225` per step), positions in double; the same-cell cache
  (PERF 10.3) changes nothing (no world change during the rays; the TNT-cart override reads only blocks).
- Resistance: `blastResistance / 5` (stairs carry their own row; `x / 3 * 3` is exact for every base block), wither-skull
  cap `min(0.8)` except bedrock / end portal / frame, TNT-cart rail cover for both resistance and `canExplodeBlock`.
- Affected-block order: `JavaHashMap` with `ChunkPosition.hashCode` (`x * 8976890 + y * 981131 + z`), then `addAll`.
- Entities: the box `floor(x -/+ 2P - 1)`, source excluded, `distanceTo` as float sqrt / 2P, eye heights (server player
  1.62, living 0.85 * height, wolf 0.8), damage `(int)((i*i + i) / 2 * 8 * 2P + 1)`, density grid with float counters,
  Blast Protection `floor(i * lvl * 0.15F)` on armour (players) / all five slots (mobs), `damagedPlayers` without it,
  nether stars, small fireballs and skulls refuse, crystals nest, paintings / frames drop unless the igniter is creative.
- `damageBlocks(false)`: the sound's two draws, drop chance `1 / power`, TNT never drops, `setBlock(0, flags 3)` then only
  TNT's `onExploded` (`nextInt(20) + 10` fuse, float centre); fire after all blocks with the blast's own Random, not gated
  by `destructive`; the list cleared after the fire for non-destructive blasts.
- Sources: creeper `radius * 2` charged, wither spawn power 7 at eye height (destructive = mobGriefing), skull power 1,
  crystal power 6 source null, bed power 5 with fire at the foot's float centre (Nether, End, Hell biome), ghast fireball
  source null with fire and mobGriefing, TNT cart `4 + nextDouble * 1.5 * min(sqrt(v2), 5)` and fall detonation.
- `ExplosionPacket`: `(int)` truncation of the centre for the byte offsets both ways, velocity as float, 4096 range; the
  client removes the cells, `hugeexplosion` for power >= 2 (client blasts are always destructive), adds the velocity.

## Probe notes
- The fire of a fireball / bed blast comes from `Explosion.random = new Random()` (unseeded): a probe must pin it (or compare
  only the count distribution) before fire cells can be compared.
- Rows 1 and 3 share one fix (an igniter that may be any living entity, passed through `explosion_damage_blocks` to
  `tnt_on_exploded`); probe them together.
