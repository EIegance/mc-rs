## D-pending: worldboatride golden differed between the Oracle and Azure VMs (File IO gate left open)

**What.** The suite `worldboatride` (1100 ticks) captured different goldens on the two VMs from the same original 1.6.4 jar:
Oracle 1dcee2ae.. (86814370 bytes) vs Azure 000181b2.. (86837424 bytes). Both JVMs are Zulu 1.8.0_504 (`tools/jdk/zulu8`).
The first difference is the `tickorder` line of tick 900 (the 900-tick autosave): the same identity-hash values appear in both
runs, but Oracle's stream is offset by 4 draws, so the server thread drew 4 identity hashes more (or fewer) before that tick.

**Cause (not the CPU, not Math.sin/atan2, not the JVM).** `ScenarioBoatride.before` calls `ChunkIo.INSTANCE.waitUntilFinished()`
every tick. That call opens the probe's File IO gate when it is closed (`oracle.iogate` `closed:0` -> `open:w0`) and nothing
closed it again: the boatride scenario did not do the restore that `ScenarioDims.before`, `ScenarioMpsoak` and `ScenarioMpsoak2`
do. So at the tick-900 autosave the File IO Thread removed the saved ChunkPos entries from `queuedChunks` concurrently with the
server thread's inserts. Whether a HashSet bin was already treeified at each insert (HashMap.tieBreakOrder draws an identity hash)
then depended on how fast the IO thread ran: Oracle (idle, 20 vCPU) and Azure (load average ~60 from other agents) interleaved
differently. Each VM was internally consistent, which is why each capture looked deterministic.

**Fix.** `oracle/java/server-src/oracle/ScenarioBoatride.java`: `before` now reads the gate, runs the old body as `beforeInner`,
and closes the gate again (waits for `parked:<n>`), exactly like `ScenarioDims.before`. No Rust game code changed.

**Evidence.** After the fix (commit b958fe52), both VMs capture the same golden, `worldboatride.golden` 86837424 bytes,
sha256 000181b2c76d1f76497ba3afa7dd8b93efbad6dc0d528dd5807aeabbe93c73cf, each reported `deterministic` by oracle.py (overlays
checked by sha256sum on both VMs). Oracle's old capture 1dcee2ae.. (86814370 bytes) is replaced. This hash equals the Azure golden
(the gunzipped `worldboatride.golden.gz`) that Rust matched before, so the Rust side needed no change.

**Alternatives considered.** (a) Pin JVM flags (`-XX:ParallelGCThreads`, `-XX:CICompilerCount`, `-XX:+UseSerialGC`): ruled out, the
seed of the server thread's identity-hash stream is equal on both VMs (the values coincide, only the offset differs); thread
creation order is not the cause. (b) Mark the suite Azure-only: rejected, the original is deterministic with the gate closed, so
no machine-dependent reference is needed. (c) Keep the racy gate open: that is the `-Doracle.nogate` investigation mode, not a
reference.

**Other suites.** Every other scenario that calls `waitUntilFinished` without the restore (`ScenarioBoats`, `ScenarioCarts*`,
`ScenarioPortal`, `ScenarioHorse*`, `ScenarioPigride`, `ScenarioEnd`, `ScenarioNether`, `ScenarioNpmob*`, `ScenarioSpwn2`,
`ScenarioCreativeuse`, `ScenarioCov3d`, `ScenarioPortalsoak`) has the same pattern. They pass only because their runs have no
autosave with chunks in the save queue while the gate is open, or no VM split was seen. Not changed here (out of scope of this
slice); worth a sweep: compare the same suite on both VMs after a 900-tick run.

## Sweep (commit 1f184f0f0): every scenario that left the IO gate open

Fixed (`before` runs as `beforeInner`, then the gate is closed again): ScenarioBoats, Carts, Carts2, Carts3, Cov3d,
Creativeuse, End, Horseglide, Horseride, Nether, Npmob, Npmob2, Pigride, Portal, Spwn2. Subclasses that reach these bodies
through inheritance or super.before get the restore too: 69 suites in all, listed in the commit's scratchpad list; every
one was re-captured on Azure and Oracle. ScenarioPortalsoak, Mpsoak and Mpsoak2 needed no edit of their own (Mpsoak's
restore now happens inside ScenarioPortal.before). Dims and Boatride were already restored.

Both VMs: all 69 captures `deterministic`; sizes and sha256 (first 16 hex) identical on Azure and Oracle for every suite.
Examples: worldboatride 86837424 bytes 000181b2c76d1f76 (the Azure golden, unchanged); worldportalsoak 555617016 bytes
28d0c6f5b9d6e96b; worldmpsoak 85443522 bytes 1e093708fa0fe550.

Rust: 53 oracle test names cover the 69 goldens (oracle_portal covers the Portal, Creativenether and Np7 suites).
`remote.py test --vm azure -k ...`: 76 passed, 0 failed. No Rust code changed, so no parity difference was revealed.

Note for later: the golden overlays of the 69 suites are replaced on both VMs (not promoted to the shared dir); land.py
promotes them after the merge.
