## D-pending: weighted pressure plates already match 1.6.4 (playtest v0.6.25 report is vanilla behaviour)

**What.** The user reported that light (gold, 147) and heavy (iron, 148) weighted pressure plates "neither activate when a
player walks on them, nor need different amounts of items". New oracle variant `wplates` (`ScenarioWplates.java`, suite
`worldwplates`, test `oracle_wplates.rs`): seven light plates (stacks of 1, 2, 10, 32, 63, 64, 2x64), seven heavy plates
(1, 64, 5/9/10/11 stacks of 64, 64+63 etc.), a redstone lamp under every plate, a client walking onto and off a light and a
heavy plate, a second drop at tick 150 on already pressed plates. Blocks (`cdelta`: plate metadata, lamp 123/124), the
player, the packets and every entity state are identical to the original: `wplates_match_oracle` passes unchanged, no
Rust fix was needed.

**Why it is vanilla.** `WeightedPressurePlateBlock.calculateOutputSignal` counts ONLY `ItemEntity` in the plate's box and
sums `getItem().size` (the stack size, not 1 per entity), up to `weight`: gold 64, iron 640 (not 150; 150 is a later
version). Output = `ceil(min(weight, sum) / weight * 15)`. A player, a mob or an arrow counts for nothing, so walking on a
weighted plate never powers it; the heavy plate needs 10 stacks of 64 for full power (one stack gives 2).

**Alternatives.** A "player/mob presses weighted plates" or modern weights (150 / 15, entity count) would be an extension
behind a setting (rule 3), not a parity fix; not done.

**Evidence.** Golden `worldwplates` (deterministic, 260 ticks), `oracle_wplates` identical on the Oracle VM.
