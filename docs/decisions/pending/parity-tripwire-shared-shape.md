## D-pending: tripwire output state tests the block's shared bounds (parity read redstone F1)

**What.** `World::tripwire_update_output_state` (`crates/mc-core/src/world/redstone_io.rs`) built the entity box from the
string's own metadata shape (ground 0..0.09375, suspended 0..0.5, attached 0.0625..0.15625). Vanilla
`TripwireBlock.updateOutputState` reads the block's shared fields `minX..maxZ` (`TripwireBlock.java:150`): the
constructor's 0..0.15625 until a ray trace's `updateShape` stores another string's shape (block 132 is in `RAY_STORED`,
`block_bounds`). The port now reads `block_bounds.get(&132)` or the table shape, and does not write it (vanilla's
`updateOutputState` does not call `updateShape`).

**Why it matters.** An entity standing on a 2-layer snow beside a ground string (box from y+0.125) presses the string in
vanilla, not in the old port; an item on a 4-layer snow beside a suspended string (box from y+0.375) does not press it in
vanilla, the old port did (its 0.5 box caught it).

**Evidence.** New probe `ScenarioTripwireshape.java` + `oracle/suites/worldtripwireshape.json` (golden captured on gcp,
deterministic). Three rows of hooks with a string between (stone behind each hook): ground string + item on snow meta 1,
suspended string + item on snow meta 3, control (item in the string's cell). Vanilla result at tick 60: hooks powered in
rows 1 and 3 (meta 15 / 13), row 2 not (7 / 5). `oracle_tripwireshape`: 708 packets in 60 ticks identical, plus the hook
states asserted. Not probed: a low jump crossing (a player's box through a string; the same code path), and a string whose
shared bounds were stored by a ray trace of another metadata (shape state is global in vanilla; `oracle_tripwire` covers the rays).

**Alternatives.** Keep the per-metadata box (wrong for every entity whose box lies in 0.094..0.156 or above 0.156 on a
suspended string); reproduce the shared-state quirk (chosen: the rays already store it).
