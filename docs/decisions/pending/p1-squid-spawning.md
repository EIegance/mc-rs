## D-pending: P1 - squid (and every mob) piling up in the sandbox: nothing despawned

**What.** User playtest: a brand-new world's ocean full of squid (F3 `E: 18/295` against vanilla's `10/133`). Cause: the
single-player sandbox (`crates/client/src/game.rs`, overworld, body not mirrored) ran `World::tick_server` with the player in
`world.players`, then CLEARED `players` before `tick_entities`. `MobEntity.checkDespawn` (`mobs.rs::check_despawn`) looks for the
nearest player in that list, so with it empty no mob ever despawned (128 blocks at once, 32 blocks after 600 ticks with 1 in
800); the spawner kept adding groups up to its caps (the hostile cap alone is 70 * chunks / 256) and everything stayed.
New `World::tick_sandbox(players)` (tick.rs) holds the list for both halves; the sandbox calls it.

**Checked and vanilla (the port was right).** `NaturalSpawner.tick` caps (water 5, `count <= cap * chunks / 256`, the count taken
ONCE per tick, so whole groups of 4 overshoot), the eligible chunks (17 x 17 with the outer ring, 289), `isValidSpawnPos` for water,
`SquidEntity.canSpawn` (45 < y < 63), no world-gen spawning of squid (`populateChunk` is creatures only), `getEntityCount`
(persistent ones excluded), the squid's `aiTick` ending with `checkDespawn`. Oracle `worldsquidocean` (seed 3, whose spawn borders
the sea, 890 ticks, animals on, one player standing): the ORIGINAL itself reaches 20 squid at once (+26 / -6 over the run): a
fresh single-player world does fill with squid for the first minutes; the user's vanilla screenshot just caught fewer.

**Evidence.** `oracle_squidocean`: every tick's packets, every entity's state and NBT hash identical (spawner chunk order from the
golden's identity hashes), and the census `(peak, added, removed, last) = (20, 26, 6, 20)` asserted. Unit test
`mc-core/tests/sandbox_tick.rs` (a squid 140 blocks away: stays with no player, gone with
one; a squid at 10 blocks stays).

**Why not the other way.** Making `check_despawn` fall back to something without players would change the server path, which is
verified; the fix belongs to the sandbox's tick order. The worlds are saved at tick 900 (identity hashes stop being
reproducible), so the golden is 890 ticks: the 600-tick far-away rule runs at most 290 ticks of it.

**Left.** The sandbox still keeps its own tick order (no `ServerPlayerEntity`); the integrated-server switch (QUEUE 1.6) removes the
class of bug. A longer probe (a player who walks along the coast) would exercise 1 in 800 despawns more; not done.
