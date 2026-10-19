## D-pending: the server perf probe runs on Linux (SPB); the A/B bench is `remote.py perf`

**What.** `perf_probe` builds and runs on Linux. Thread CPU time comes from `clock_gettime(CLOCK_THREAD_CPUTIME_ID)`
(the Windows code keeps `QueryThreadCycleTime`). The probe prints a `window NAME START END` line per phase
(CLOCK_MONOTONIC ns) and the tick thread's id (`/proc/thread-self`); `--profile` stays Windows-only. Shares on Linux
come from `perf record -e cpu-clock -F 999 -k CLOCK_MONOTONIC`, cut to the windows by `perfbench.py` and summed as self
shares of the tick thread. The table reports mean, median and p95 tick ms (mean and p95 are new in the probe's line).
`remote.py perf --rev A --rev B --rounds N` runs the two sides interleaved (A B A B ...) and one perf record per side.
The probe's `Cfb8` is `mc_net::cfb8::Cfb8` (the server's cipher), not a copy.

**Why.** Every SP slice must report before/after numbers, and the heavy work moved to the GCP VM (CLAUDE.md). The
Windows-only probe could not run there. Interleaved rounds with medians are the only way to see a few-percent change
through the VM's load (the busy mean of one side moved 15.2 to 18.3 ms between rounds in the SP1 run).

**Alternatives.** (a) An in-process Linux sampler (signals and frame-pointer walks): needs frame pointers and an
addr2line step; perf already does both. (b) One probe run per phase: the world generation would sit in every profile.
The phase windows cut it out instead. (c) Keeping
`--profile` for Linux too: the sampler is Windows x64 (RtlVirtualUnwind, dbghelp).

**Overlay.** Each side's checkout takes the probe's source (`crates/mc-server/examples/perf_probe`) from the tooling
commit, so an old revision is measured with the same probe as the new one. Only the server code differs.

**Evidence.** SP1 (`31f2aac5` against its first parent `97e2a581`, GCP, 5 interleaved rounds, crowd + busy): see
docs/SERVER_PERF.md section 4. `perfbench.py` unit tests: 12 pass (`python -I tools/scripts/test_perfbench.py`).

**Caveats.** The VM is shared: the load is in the JSON (`loads`). `perf` needs sudo here (perf_event_paranoid 4).
The unresolved samples are shown as `[libc.so.6]` / `[kernel.kallsyms]` instead of `[unknown]`. The probe's encryption
share moves (the faster cipher), so older Windows numbers are not comparable for `enc`.
