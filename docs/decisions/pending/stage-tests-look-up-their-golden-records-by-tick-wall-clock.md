## D-pending: stage tests look up their golden records by tick; wall-clock asserts only in release (T9)

**What.** `tests/common/mod.rs` gets `Records` (the golden's records, `Run.records`) and the `Ticks` trait: `at_tick(t)` is
`iter().filter(|r| r.v(0).i() == t)` answered from a per-tick index, `has_op(op)` is `iter().any(|r| r.op == op)` from an op set.
A slice or Vec keeps the scanning implementation, so the helpers that take `&(impl Ticks + ?Sized)` behave the same for
every caller. The stage harness (`stage/*.rs`, `common/*.rs`, `oracle_spawnprot.rs`) asks per tick for some dozens of ops;
each ask was a scan of the whole golden. The particle and ping tests keep their functional asserts in every profile; the
wall-clock bounds run only with `#[cfg(not(debug_assertions))]` (release), and the measured time is printed in all profiles.

**Why.** `worldspawnprot.golden` has 324k records (110 MB text). Per tick the stage loop, the nine `apply` modules and the
compare helpers scanned all of them about 30 times: 1900 ticks x 30 scans x ~2.5 ms = the whole 168 s run (measured on an
idle GCP VM, before the change). After the change: 8 s release, 10 s checked (`remote.py test --vm gcp -k spawnprot`).
The 600 s failures of 2026-10-19 were the same scans under VM load.

**Equivalence.** `at_tick(t)` yields exactly the records with a first token `Value::I(t)`, in file order, which is the
predicate every rewritten call site already tested (`r.v(0).i() == t`). `tickorder` / `tickstate` are one per tick at
tick k+1 in every golden (checked with awk on the VM), so `set_identities` / `check_world` index by tick instead of by
ordinal, with `expect` on the lookup. The same checks run on the same golden; no record is skipped.

**Alternatives.** (a) Keep the scans and raise the timeout again: rejected, it hides a 20x cost. (b) Split the golden per
op at load time: changes the order of `find`-style lookups across ops. (c) Gate the spawnprot test itself to release: weakens
it. (d) A relative timing bound for the particle tests: needs a baseline that is itself a wall-clock measurement; the
cfg gate is simpler and the release run keeps the 600 ms / 15 ms bounds.

**Not changed.** The liveness deadlines (`Instant::now() < give_up`, `elapsed() < 60 s` in crash_safety, skin_live,
net_client, server_ping:630/682, launcher) are waits for an external process, not performance thresholds; they stay in
every profile. The 1800 s spawnprot entry in `LONG_TEST_TIMEOUT_S` is removed; soak keeps its own.

**Evidence.** Full `remote.py test --vm gcp -- -p mc-server -p client --no-doc`: 2944 passed, 0 failed (job
test-1019-194012). `remote.py clippy --vm gcp`: CLIPPY OK 7d28924f.
