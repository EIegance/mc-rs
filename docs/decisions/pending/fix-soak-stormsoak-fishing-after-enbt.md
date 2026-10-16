## D-pending: oracle_soak / oracle_stormsoak / oracle_fishing after the enbt recapture: test setup, not the port

**What.** All three failures were test-side; the port and the goldens are fine (no capture was repeated).
- `oracle_soak`, `oracle_stormsoak` (the lazy `TickStream` tests): their `TICK_OPS` lacked `"enbt"`, so the per-tick bucket
  held no `enbt` records and `compare_enbt` returned at its first line - which also skipped `world.touch_listed_tags()`
  (the probe's `writeNbt` renames the live stacks' tags to "tag"; the next equipment sync resends them). A skeleton with
  enchanted leggings (nid 3362, in the world since tick 3) was first tracked at tick 7: the golden sent the stack tag as
  "tag" (gzip NBT `\n\0\3tag...`), the port as "" (51 vs 48 bytes) - the "packets differ from #16". Stormsoak tick 24 is the
  same effect (an equipment packet, 47 vs 46 packets). Fix: `"enbt"` added to both `TICK_OPS`; the tests now also compare
  every entity's saved-NBT hash each tick (both pass with the hashes identical: the port's NBT was already right).
- `oracle_fishing`: the packets, estate and enbt compare identical to the end; only the scenario-coverage guard
  `(fish, orbs) == (2, 2)` was a course-dependent number the enbt probe re-rolled (D253: the probe shifts the identity-hash
  sequence). Now `(1, 1)`; the other guards (13 bobbers, 10 reeled in, 3 removed, hooked, in-ground, wear, broke) hold.

**Why not non-determinism.** The first difference is a deterministic function of the missing rename; fixing the test setup
makes both soaks pass over their whole compared range (soak: the suite's test-ticks; stormsoak: its ticks).

**Alternatives.** Re-capturing (not needed); special-casing tick 7 (no).

**Evidence (GCP, release).** `oracle_fishing`, `oracle_stormsoak`, `oracle_soak` (296.6 s) ok; `oracle_fishing2` ok.
Rule for the future: a test that reads its golden through `TickStream` / its own record filter must list `enbt`
(`nenbt`, `xenbt`) in its tick ops, or `compare_enbt` silently does nothing (and skips the tag-rename replay).
