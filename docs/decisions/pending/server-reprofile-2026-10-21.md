## D-pending: Server re-profile 2026-10-21 - call-graph profile on aws, new ranking, SP11-SP19

**What.** After SP1, SP2, SP4, SP5, SP10 landed and SP3, SP6, SP8 measured as noise, the original ranking in
docs/SERVER_PERF.md was out of date. A fresh call-graph profile (aws, release + perf-layer, frame pointers, `perf record -g`) of
the probe phases fly / crowd / busy / tnt / edit and of the real `mc_serve` under the PT1 bot soak (12 and 32 bots, all threads)
is written up as section 0 of docs/SERVER_PERF.md: status of every SP row, a top 10 per scenario, proposals SP11-SP19 with
expected gain and risk, briefs for the next five (SP11 SyncedData slots, SP12 path search memo, SP13 cheaper entity copy,
SP14 chunk lookup window and area memo hash, SP15 box reads + liquid count).

**Why.** The probe's `busy` phase had hidden the biggest real cost: path finding is 28 % of the tick thread of a 12-bot night soak
(14 % at 32 bots) but 7 % in the probe, which is why SP3 (a ChunkCache window) looked like noise. The tracker's
`SyncedData::update` (`JavaHashMap<SyncedEntry,i32>::get_mut`, 7 % self in busy / tnt) was left over by SP1, and the working copy of a
mob (`PathMob::clone_from`, 12-14 %) is mostly `ModList` string clones and goal state.

**Tools changed (no game code).** `perfbench.py --callgraph` (inclusive + self shares, `stacks-*.txt`) and the fix for untimed phases
(`gen`, `save`); `remote.py perf --callgraph`; new `perf_serve.py` (profile of `mc_serve` under bots) and `perf_stacks.py`
(callers / callees queries on the stacks files); the probe's `edit` phase, taken from the unmerged SP6 branch (0247bc58).

**Findings that change earlier claims.**
- Compression "off-thread with identical bytes" already exists (deferred.rs, 8 `chunk-zlib` workers, `File IO Thread`); the tick thread
  never waits for it (`resolve_deferred` 0.6 %). Chunk batching is Packet56's vanilla batching.
- SP7 (writer thread) was never started; the socket layer is 3.8 % (12 bots) / 6.0 % (32 bots) of the tick thread, ~0.19 % per player.
- Frame-pointer stacks attribute a leaf function's callers one frame too high; read callers of non-leaf functions only.

**Alternatives.** Keep the old ranking (rejected: it ranks path finding below the tracker and gives SP3 / SP6 / SP8 3-7 % each, all
three measured at about zero). Profile only the probe (rejected: it misses the night-soak path finding). A 100-player soak would show
the network share better; not run (aws cost, the bots' own CPU on the same VM).

**Evidence.** Reports in U:/mcwt/reports: `perf-s-agent-afb521733ac5e34cb-aws-stacks/`, `perfserve-s-agent-afb521733ac5e34cb-aws-12|32/`,
`coord-spre-*.txt`. Doctests of perfbench.py / perf_serve.py and test_perfbench.py pass; clippy on aws (default + perf layer): see the
commit message.

**Rows for docs/NOT_PORTED.md.** None.
