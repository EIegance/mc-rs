## D-pending: The fishing rod (346) and its bobber, server side (a Sonnet; verified on the oracle)
**What.** `FishingRodItem.startUsing` (`World::player_use_fishing_rod`) and `FishingBobberEntity` (`Entity::Bobber(BobberEntity)`,
`world/fishing.rs`): the cast (`random.bow` from the static Item.random, the thrower's constructor at `y + 1.62 - eyeHeight`, 0.16 back and
0.1 down, `thrown(.., 1.5F, 1.0F)` with the bobber's own Random), the tick (thrower gone / dead / not holding a rod / more than 32 blocks
away: removed; hooked entity: copies its place and returns; in-ground; ray trace and the nearest entity box grown by 0.3 - the thrower is
passed by for 5 ticks -, `takeDamage(thrown, 0)` hooks what takes the hit; `Entity.move` with its step distance, the swim sound and the
block's step sound (`makesSteps()` is true for a bobber); the five water slices, the bite roll `nextInt(500)` / `300` in rain, the splash
sound and the particles' draws, the drag), `retrieve()` (wear 3 for a hooked entity, which gets `0.1 * d + sqrt(d) * 0.08` as velocity; wear 1
and a raw fish flying to the thrower, the fish-caught statistic 2025 and an orb `nextInt(6) + 1` at the thrower when `fishTravelTimer > 0`;
wear 2 when in the ground), `swingArm` (new `EntityEvent::Swing`: the trackers only, not the player), the AddEntity packet (type 90, data
the thrower's network id, so the velocity goes along) and the tracker entry (64, 5, velocity). `thrown_damage_entity` now returns
`takeDamage`'s result. `Entity::Bobber` is not saved (not in `Entities`), has no collision, and is listed with the lightning's `markDamaged` kinds.
**Vanilla quirks kept (all seen on the oracle).** A bobber that hits a block sets `inGround` but never `blockX / Y / Z` / `block` (-1 / -1 / -1 / 0):
the next ticks read the block at (-1, -1, -1) (air, equal to `block` 0), so it hangs in the air where it was for exactly 1200 ticks and removes
itself (`remove()` clears the thrower's field). A bite needs the fish timer: the line reeled in the tick after a dip gives a fish, `fishTravelTimer`
counts down only in water. An entity hit replaces a block hit (`HitResult(entity)`), and a player can never be hooked (`takeDamage(.., 0)` is false): a bobber cast
straight up falls back through its thrower's box (grown by 0.3, after 5 air ticks) without hooking or stopping, and lands in the ground below.
`liquid.splash` of the bobber entering water is sent (the throwables' port draws the same floats but sends no sound: see open).
**Oracle.** `ScenarioFishing` / `worldfishing` (320 ticks, a stage with a pond; Item.random and the bobbers' `nextInt(500)` / `(300)` pinned with
`PinRandom`): cast + bite + reel (fish, orb, stat, wear 1), reel without a bite, onto the stone (wear 2), a cow hooked and pulled (wear 3), slot
change and 40 blocks of walking (bobber removed by its own tick), rain (bound 300), straight up through the thrower, a rod that breaks, creative.
`ScenarioFishing2` / `worldfishing2` (1300 ticks, rain, lava): a bobber burning in lava, 1200 ticks in the ground, a new cast after that, the
player's death. `oracle_fishing`: 10211 packets in 320 ticks identical; `oracle_fishing2`: 1300 ticks identical (both connections, every entity).
**Alternatives rejected.** Setting `blockX / Y / Z` on the hit (a "fix"); folding the bobber into `ThrownEntity` (different tick, base tick and
retrieval; a separate kind keeps the throwables' tests untouched).
**Open.** The client draws neither the bobber nor its line (the client port ignores spawn type 90); the `random.fizz` path of a burning bobber put
out by rain/water is ported but not reached (a bobber in lava is under the rain's precipitation height); a bobber in a nether portal or changing
dimension panics; `ThrownEntity` still sends no `liquid.splash` when entering water (vanilla does: `Entity.checkWaterCollisions`), found while porting.
