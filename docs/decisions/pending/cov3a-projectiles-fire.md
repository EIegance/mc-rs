## D-pending: COV3a - projectiles, eye of ender, fireworks and falling anvils (2 probes, 1 fix)

**What.** Two multi-case probes for the "B. Projectiles, fire and falling blocks" lines of `docs/COVERAGE_MEASURED.md` (139 lines):
- `cov3a` (`ScenarioCov3a`, suite `worldcov3a`, 330 ticks): 8 fireballs the player punched (survival + creative) into a boat, minecarts, a
  chest minecart, two paintings and a falling sand block; arrows stuck in a cactus and in soul sand; the player's arrows into two bats;
  17 falling anvils (damage bits 0/4/8, 12 heights, on minecarts, an item, an orb, a painting, an ender crystal).
- `cov3b` (`ScenarioCov3b`, suite `worldcov3b`, 220 ticks): an eye of ender through a sheet of water and a sheet of lava; four firework
  rockets launched into water, lava, fire and lava under water, one through a chimney in the rain (the fizz).
Rust: `tests/stage/cov3.rs` replays `oent` (= `add_probe_entity`) in the stage driver; tests `oracle_cov3a.rs`, `oracle_cov3b.rs`.

**Divergence found, fixed.** An arrow stuck in a block calls `Block.onEntityCollision` of it (`ArrowEntity.tick`); the port had arms for
plates, tripwire, buttons, rails and cobweb only. `SoulSandBlock.onEntityCollision` (`velocityX/Z *= 0.4`) was missing: the stuck arrow's
step at the end of that tick used the full velocity (x off by 0.01 at the first tick, `projectiles.rs`). Added; also the cactus arm
(`Entity.takeDamage` marks the arrow damaged; not visible in the packets: an arrow's tracker sends no velocity updates).

**Evidence.** `cov3a: 6099 packets in 330 ticks identical`, `cov3b` identical (every tick's packets and estates, world Random included).
Coverage of the two tests alone (`coverage.py run -k oracle_cov3`): anvil damage bits (46-53), anvil on cart / item / orb / painting /
crystal, eye `baseTick` water / fire / lava, firework `baseTick` water / fire / lava / fizz, fireball vs minecart / boat / painting /
falling block with a player shooter, arrow vs bat: all reached.

**Left, with the reason (no game input reaches it).**
- `projectiles.rs` thrown `in_ground` branch and `nether_mobs.rs` fireball `in_block_ticks`: `inGround` is only ever set by reading NBT.
- `projectiles.rs` stuck-arrow arms for plates 70/72/147/148, tripwire 132, button 143, detector rail 28, cobweb 30: `World.rayTrace(..,
  ignoreBlocksWithoutCollision = true)` skips every block whose `getCollisionShape` is null, and these are exactly those blocks.
- `projectiles.rs` water-bubble / crit particle lines (client sandbox only), `the_end.rs` / `nether_mobs.rs` `immune_to_fire` branches
  (no projectile is fire-immune), eye `y < -64` (the eye starts at the player's height).
- `anvil.rs` boat arm: a falling block collides with a boat's box (`getCollisionBox`), so it lands on top and never overlaps it.
- `nether_mobs.rs` bat as the shooter of a fireball: a bat never attacks.

**Oracle limit (kept).** `Explosion`'s own `new Random()` (the flames of a fireball) is clock-seeded in the original, so a blast that finds
an air cell over an opaque block is not reproducible: `cov3a` uses a glass floor (not opaque) and mobGriefing off; flames over a stone
floor stay uncovered by differential tests. Alternatives: pinning that Random in the oracle jar (a bytecode change; not done).
