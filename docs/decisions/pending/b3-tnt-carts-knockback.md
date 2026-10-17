## D-pending: B3 mass TNT minecart blasts and explosion knockback (a crash, a push that was lost, the vector pool)

**What.** Probes `tntcarts20/50/100/100b/100r` (20 to 100 TNT minecarts packed in a pit, jittered, in two layers or on activator rails, set off by a primed TNT, a fire block or powered
rails, with items, pigs, sheep, zombies, creepers and two players, one in Blast Protection armour), `blastknock` (48 TNT and TNT-minecart blasts at 1 to 9 blocks from two players, a pig, a sheep and
an item, with nothing, a slab, a fence or glass between), `blastzoo` (armoured zombies, minecarts of three kinds, a boat, a golem, a villager, items round four blasts), `poolmobs`, `poolmobs2/3` (what
each mob kind takes from the pool, per tick). Tests `oracle_{tntcarts,blastknock,blastzoo,poolmobs}.rs` (stage driver + `stage/blast.rs`, `common/vpool.rs`), the client replay
`the_blast_packets_of_the_original_move_the_body_as_the_vanilla_client_does` (remote.rs). `blastfly` (a client that moves and flies by the vanilla formulas: no teleports, identical). All identical, 260-950 ticks each (`tntcarts20` 650: the pool is trimmed at 301 and 602), every packet, estate, enbt, pnbt, block delta and pool count.

**Found and fixed (each first seen as an oracle difference or a crash).**
1. 100 TNT minecarts in one pit **overflowed the stack** (a blast sets the next cart off from inside its entity loop: a hundred nested explosions; the frames of the port are big, a test thread has 2 MB,
   a Windows main thread 1 MB; the JVM needs about a kilobyte a level). `explode_full` now continues every 4th nested level (about 21 KB a level in the port) on a fresh 4 MB thread stack (the world handed over by pointer while the caller waits).
2. A cart hit by a blast was **out of `entity_map` while its own damage ran**, so the blasts it set off in turn neither listed it nor pushed it: its velocity missed every nested knockback
   (tick 6 of `tntcarts100`: vx -0.100 against 0.0925; tick 11 of `tntcarts100r`: -0.33 against -12.0). `World::carts_in_flight` keeps its body, lists it in `entities_in_box`, and the pushes are added before the cart goes back.
3. `Vec3d.normalize` takes `MathHelper.sqrt(double)`, a float: the cart push used a double square root.
4. **The `Vec3dPool` (B2's open item) is ported** (`world/vec3_pool.rs`: size, sizeThisTick, activeSize, the trim every 300 ticks of 2000): the explosion packet's player velocity keeps a -0.0 when the pool hands out an old vector
   and loses it when a new one is made. Every `create` is counted where the original makes it: ray traces (`World.rayTrace`: a vector per step, `Block.rayTrace`: 2 + the plane hits + 2 on a hit), block density, `Box.clip`,
   the explosion's own, `applyLiquidDrag` / `getFlow`, carts (`snapPositionToRail`, 4 per push), navigation (`getTempPos`, `getPos` in both loops of `updatePath`, `getCurrentPos`), `TargetFinder`, the goals' start vectors,
   `canSee` (2), the old AI's path following, an enderman's look, arrows, thrown things, fireballs, the bobber, `Item.getUseTarget`. `vec3_pool_warm` and the tests' masks are gone; crowdsoak and firefuzz pass without them.
5. `MobVisibilityCache` is modelled (`World::mob_visibility`, cleared at the start of the mob's `serverTickAi`; the goals ask it, the old AI's `canSee` does not).
6. The vanilla client formulas hold: a blast adds its floats, the own entity velocity (28) replaces the body's, the body flies by the Java's `moveRelative` (50 blasts, 35 velocity packets, 800 ticks, bit by bit).

**Probe notes.** (a) Reading a private field by reflection in the per-tick loop (`Names.field`, `getDeclaredField`) takes one identity hash from the main thread's stream at the first lookup and shifts the hash of every
object made afterwards: the run takes another course (HashSet orders) and the old replay no longer fits; `Scenario.poolStats` therefore records only `Vec3dPool.getSize()` / `getSizeThisTick()`. (b) `sentx` keeps a blast packet
(60) whole whatever its size. (c) Edits at tick 40 are not safe: the stage driver logs the second player in before them, the original after.

**Alternatives.** A mask on the sign bit of packet 60's velocity (what B2 had): hides the same sign everywhere. A pool hint per tick from the golden: needs no counting but proves nothing about the counts.

**Mutants** (`tests/mutants/B3_blasts.py`, oracle VM, 19): 17 killed. Survivors: #4 (the `rposition` of the in-flight pop: carts in flight are a stack, the last is always the one) is equivalent; #14 (`sqrt_d` of the cart push, double vs float) is identical for the distances the scenarios reach. `mutate.py` now counts aborted runs (overflow) as killed.

**Open.** The pool counts of the fishing bobber, ender dragon / ghast looks and fireball deflect, siege and golem spawn vectors and the boat item are read from the Java, not seen in a golden (no scenario draws them); the villager `FleeZombie` / `StayIndoors` ones are (poolmobs2). The original client was not run live against the Rust one (needs a window and input; the packet formulas are compared via the probe's simulated client). Not ported rows: none new.