## D-pending: edge-case oracle probes and mutation runs for pistons, rails and boats (P14-P16)

**What.** About 35 new probe variants (`oracle/java/server-src/oracle/EdgeBase.java` + `Scenario{Pistrail,Pistfuzz*,Railfuzz*,Boatfuzz*,Hazfuzz*,
Pistplace*,Pistpush,Pistplayer,Railpower,Railwalk*,Boatsurf*,Boatride,Boatlava,Boatplace*,Boatdeep,Edgesoak*}.java`, suites `oracle/suites/world<name>.json`,
tests `oracle_{pistrail,pistfuzz,pistplace,pistpush,pistplayer,railwalk,boatsurf,boatride,boatlava,boatplace,edgesoak}.rs`). Each compares, every tick,
the blocks of a 19 x 10 x 16 box (`cdelta` records: only the cells that changed, `tests/common/cells.rs`), every entity (`estate`, `enbt`), the
packets of both players and the player state. Seeded random contraptions (pistons both kinds / every facing, the four rail kinds, minecarts,
boats, mobs, items, water / lava / cactus / fire, redstone blocks toggled on 1-6 tick pulses, player clicks beside fast piston clocks) make the
bulk; designed lanes cover rails beside pistons, push limits, carried entities, power reach of rails, boats on ~45 surfaces, ridden and left.
`tools/scripts/mutgen.py --files --path <file>` (new) mutates whole files, not only a commit's diff. `tools/scripts/oracle.py`: `as_completed(futs)`
iterated the dict's tuple keys (every capture crashed after the work; now `by_future`).

**Accepted glitches (accepted-glitch-deviations.md): masked divergences = none.** All three are client-prediction glitches (ghost blocks from the
client's own piston / placement prediction, the sinking boat of the client's `boat_client_tick`); the server-side runs (blocks, entities, packets) are
identical to the original, so no mask was needed anywhere. Rail duplication (1): not seen server-side either (every rail drop matched).

**Real bugs found and fixed (each first seen as an oracle difference):**
1. Sticky piston pulling a block plays `tile.piston.in` at the pulled block's cell (vanilla advances x/y/z before the sound).
2. `RailBlock.onAdded` -> `neighborChanged` on `this` after a shape update broke the rail: drops `this` block, not the (now air) cell (a panic).
3. Boat / minecart synced entries 17-19 dirty when set and set back within a tick (damage every tick: cactus, fire): `synced_touched` masks.
4. `ServerPlayerEntity.getEyeHeight()` is 1.62 (the port used height * 0.85 = 1.53 in the in-wall / submerged checks): a rider's head under a ceiling.
5. Items in lava: the `random.fizz` 0.4 sound was never sent (only its pitch draw); burning items put out by rain: fizz 0.7 sound missing.
6. A boat in lava (was a panic): lava damage 4, on fire 15 s; a boat breaking a lily pad (was a panic).
7. `Entity.move`'s wet check used `inWater = false` for boats and rockets: burning boats in water did not fizz.
8. Fizz and fire / cactus damage order in `Entity.move` (damage first, then the burning check) for boats, minecarts (fizz also missing there).
9. Mobs: the fire timer was updated before the fire damage, so a cow killed by the first fire contact dropped cooked instead of raw meat.
10. Pistons moving entities: mobs now use the living move (step / swim sounds and draws), items / orbs / boats / minecarts get their hazards; a falling
    block landing in a moving piston block (was a panic) neither lands nor drops.

**Survivors (mutation runs: pistons 30 killed / 23 survived / 2 compile errors of 55; rails 38 / 17 of 55; boats 22 / 23 of 45; round 2 was
stopped after 34 of the 63 survivors, new probes killed 5 rail ones).** Reason per survivor:
- client-only code (`client_block_event`, `client_tick_block_entities`, `boat_client_tick` / lerp, particles, client friction): not observable on the server (pistons #2,#3; boats #16-25).
- note block / chest block events in `do_block_event` (pistons #3,#5,#6): not piston code, not probed here.
- equivalent: `[0i32; 13]`, `while n < 13` (the `n == 12` return comes first), `progress >= 1.0`, `id <= 0` (air has no block entry), `& 15` bounds of dust strength, `sin/cos(x +- pi)`, `pitch %= 360` (always 0), `var23 <= 0.2`, `invulnerable` return, `boat_interact` result (ignored), `entity_map.insert` before a panic.
- unreachable in the scenarios: `last_progress <= 1.0` (the block entity removes itself in that tick), the `removed` flags / `moving_pending` / `forget_kept_block_entity` / `x >> 5` chunk lookups (only a block-entity tick that sets or removes another block entity: not ported, asserts), boat portal step (`portal_resume`), void removal flag `removed = false` (boatdeep drops boats into the void: the mutant is killed only by the later run), `y <= -64`.
- real gaps left: `n.connections[i] = ..` (rail soft connections), `shape = 6` (one curve), detector rail `update_neighbors(x, y - 1, z)` (needs a pressed detector with a reactive neighbour of its support block: railpower has a lamp and a piston there, still survives: check the chunk-update flag), head collision box edge 0.75 -> 0.76 and `block_bounds` of the head (no entity rests against it), piston-moved item / minecart hazards (`item_move_after`, `minecart_move_after` deleted: the pistpush lanes do not make them take damage), hanging entities moved by a piston (`!removed &&` mutant), `k = 1` of the vacated-cell update loop (needs a signal-source block moved next to a 3-way rail).

**Not done / open.** Round 2 of the mutation run (29 of 63 survivors untested against the new probes: boat placement, void, deep water, rail walks);
mutation runs of `edgesoak*` (each takes 2-5 min a run); a piston pushing the player is only probed (pistplayer: the player is pinned after one push);
player fire-timer order (only mobs fixed); minecart / TNT `inWater` (vanilla never sets it for them: matches). Entities pushed by a piston that are
arrows, thrown things, fireworks, falling blocks, TNT still assert "not ported" if they meet a hazard. Rows for NOT_PORTED.md: none new (two panics removed).
Soak lengths: edgesoak 1800 ticks (300 s on the loaded VM), edgesoak2 1200 (107 s); the first versions of 3000 / 2000 ticks took 880 s.
