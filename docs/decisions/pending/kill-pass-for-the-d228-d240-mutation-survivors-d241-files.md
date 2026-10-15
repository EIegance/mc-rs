## D-pending: kill pass for the D228-D240 mutation survivors (D241 files)

**What.** The survivors of `docs/MUTANTS_VM.md` (D227-D240 backlog) that were worrying are killed or explained; details per mutant in that file's last section.
New tests: `world::dimension::tests` (queue_end_portal_change / queue_dimension_change: direction and `dimension` field), `world::storage::chunk_tick_tests`
(`chunk_ticks` from the buckets and from the index against the plain filter), the client test `a_dragons_wings_follow_its_climb_on_the_client`, and the oracle
`cartdet2` (`ScenarioCartdet2`, suite `worldcartdet2`, `oracle_cartdet2`): a detector rail released with `setBlockMetadata` under a chest cart, read by a comparator.
Mutants: `tests/mutants/D241_*.py` (subsets of the D228-D240 files plus hand-written direction swaps).

**Why.** Several survivors were artefacts of the run (the D234 squid, D233 abilities, D239 bucket key, and all 17 D240 mc-core sites were killed by tests the run did not
include); three were real gaps (D228 dimension assignment, D230 detector rail unpressed, D239 `chunk_ticks` buckets, client dragon wings).

**Found on the way.**
- `World.setBlockWithMetadata` with the same id and another metadata still calls `onRemoved` and `onAdded` (WorldChunk.setBlockWithMetadataAt), so a detector rail "released"
  that way presses itself again at once if a cart is on it. Probes that need a silent metadata change use `setBlockMetadata` (new record `cartmeta`).
- The stage driver replays `putlate` records before the minecart records of the tick; a scenario that needs two block edits in a given order uses `cartmeta` / `cartput`
  (replayed in file order by `stage/carts.rs`).
- `mutate.py --testpar` always refused its baseline (the summary line contains `failed; build`): fixed.

**Alternatives.** A pure-Rust model test of the comparator instead of the oracle: rejected (no oracle behind it). Deleting the `dimension` assignment as dead code:
rejected (vanilla sets it; `transfer_from_end` documents that the NBT copy depends on it).

**Evidence.** `D241_dimension` 5/5, `D241_cartdet` 2/2 (+ `28 => 29` by oracle_cartdet), `D241_jvm_core` 4/4, `D241_jvm_server` 12/12, `D241_jvm_client` 1/1,
`D241_squid` 1/1, `D241_abilities` 1/1; `D239_pendingticks` 16 killed incl. the bucket key and `storage.rs:227`. Regression (Oracle VM): mc-server + mc-core 451 passed, 0 failed.

**Open.** The GCP VM disk was full (242 GB, other agents' targets), so everything ran on the Oracle VM; its goldens for `worldcartdet2` and 148 other suites were captured there
(the GCP VM's `worldcartdet2` golden is from an earlier version of the scenario: recapture it before testing there). `worldnight` is non-deterministic on the Oracle VM. The client test
`game::usage::tests::a_sandbox_throw_follows_the_original` fails on the Linux VM (not examined).
