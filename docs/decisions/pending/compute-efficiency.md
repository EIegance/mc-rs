## D-pending: compute efficiency 2026-11-11 - use both VMs, shorter slot queue

Read-only review: no cargo, no VM job. Sources: `ssh` status reads of both VMs at 19:25-19:31 UTC, the scripts at
f8556f718, the preland logs of the last 25 h in `U:/mcwt/reports`. "est." = my estimate. Not repeated: workflow-review
1 / 2 and throughput-plan (merged test binaries, debug 0, one-pass clippy, fail-fast preland, slot pools, land train).

### 1. What the machines showed
| | gcp (16 vCPU, 47 GB) | oracle (20 vCPU, 47 GB) |
|---|---|---|
| load 1 / 15 min | 66-72 / 35-44 | 0.06-1.2 / 8-11 |
| RAM used / available | 5 / 41 GB | 1 / 45 GB |
| disk free | 369 of 755 GB | 105 of 193 GB (goldens 49 GB) |
| testpar processes (2 run, the rest wait) | 21-26; oldest waiter 3774 s | 2 |
| `/proc/pressure` some avg60 | cpu 76 %, io 1.4 %, memory 0.02 % | not read |

- **F1 Oracle idles because nothing sends work there.** Preland logs, 25 h: 101 gcp jobs, 41 Oracle jobs; only 29 of the
  142 went through `auto` (22 gcp, 7 Oracle), the others named a VM (land.py:16 default `--vm gcp`; CLAUDE.md "agents use
  `--vm gcp`"; builder.md:41). Under `auto`, `choose_vm` (remote.py:907-914) takes the VM holding the checkout's target
  dir, else "most free space": since the gcp disk grew, gcp (369 GB) wins every time. `NEW_TARGET_GB` test = 70 (+5), so
  Oracle (105 GB free) accepts exactly one test agent. No load figure is read anywhere.
- **F2 RAM is not the limit.** 5 GB used with two builds and one clippy running; all rustc together 6.7 GB; the biggest
  rustc 2.8 GB (mc_client tests). Est. peak per heavy job: 6-10 GB build + up to 6 GB tests (14 workers x <= 400 MB, behind
  testpar's `RESERVE_MB` guard). 47 GB carries 4 slots on either VM. On gcp the CPU is the limit.
- **F3 Why load 66-72 with 2 slots x 8 jobs.** Runnable threads by name: 58 `lto`, 11 `opt`, 7 `rustc` (rustc codegen
  workers). One test-binary rustc (oracle_creeperwall) had 21 threads, 16 runnable; its parent is the sccache server and
  its environ has no `CARGO_MAKEFLAGS` (a cacheable crate, mc_net, has it). So the test-binary compiles (sccache
  "non-cacheable: crate-type", 20257 of 58086 requests) run outside cargo's jobserver, up to 16 threads each:
  `CARGO_BUILD_JOBS=8` bounds processes, not threads. The merged test binaries (~600 -> 16 such compiles) remove most of
  it; no separate fix. Consequence: the slot count must be measured again after that lands (item 5).
- **F4 One preland passes the slot queue 3-4 times.** preland.py:682-692 starts tests, tests-plain and the flake gate as
  separate `remote.py test` jobs; each takes its own heavy slot (5 agents showed 3 waiting testpar each, 8 s apart). The
  gold / plain split (`test_jobs`, preland.py:283) existed to send plain crates to a VM without goldens: there is none
  since 11-06 (`GOLDENS_VMS` = both). 10 of the last 25 testpar runs did under 60 s of work (build 0-28 s, tests 0-25 s).
- **F5 The slot is a lottery.** `heavy_slot` (testpar.py:149-169) polls every 5 s with no order: a 3774 s waiter stood
  beside a 134 s one. A 30 s job waits like a workspace run (build 830-1725 s + tests 851-1153 s).
- **F6** clippy runs outside the slots (own flock, 8 jobs): 24 cargo jobs on 16 vCPU when both slots build.

### 2. Ranked changes
| # | Change | Gain (est.) | Effort | Risk |
|---|---|---|---|---|
| 1 | **Load-aware `--vm auto`, and nobody names a VM.** `PROBE_SH` adds `LOAD $(cut -d' ' -f1 /proc/loadavg) $(nproc) $(pgrep -fc 'testpar.py --root')`; `choose_vm` ranks by (waiting jobs + bookings newer than the probe) / slots, not by free disk; the held target dir wins only while its VM's queue is at most 2 jobs per slot longer (moving costs one cold build, 8-18 min; the queue costs 60). land.py default `--vm auto`; builder.md:41 and the CLAUDE.md Working line say "`--vm auto`, never name a VM" | 16 -> 36 vCPU in use (+125 %); slot wait 60 -> 15-25 min at 15 builders | S: ~40 lines + doctests | Oracle disk until item 2; perf benches share Oracle (instruction counts hold under load; a wall-time bench should take both Oracle slots first) |
| 2 | **Booking per VM, from measurement.** `NEW_TARGET_GB["test"]` = max(15, 1.3 x the biggest live `target-s-agent-*` on that VM): the probe already has the sizes. It falls by itself when debug 0 (9.8 GB) and the merged binaries (0.78 GB + client) land | Oracle carries 6+ test agents, not 1 | S | under-booking: the GC and the disk guard stay |
| 3 | **One slot pass per preland.** a) `test_jobs` returns one job when every `AUTO_VMS` entry is in `GOLDENS_VMS` (5 lines). b) the flake gate runs as a second testpar inside the same remote job, under the same slot (`MCR_NO_HEAVY_LOCK=1`, as mutate.py does) | queue passes 3-4 -> 1 per preland: wait per preland about -50 to -65 %; one cargo graph, not 2-3 `-p` sets | a) S, b) S-M | low: preland's log parsing (keep one log per part) |
| 4 | **Ordered slot queue with classes.** A ticket file `/tmp/mcwt-locks/q/<class>-<time>-<pid>`; a free slot goes to the lowest live ticket. Class 0 land check, 1 `-k` jobs (flake gate, iteration, reruns), 2 `-p` subsets, 3 workspace; one class up per 20 min waited | short jobs wait < 5 min, not up to 60; a land no longer queues behind agents | S-M: ~50 lines in `heavy_slot` + python tests | dead tickets (test the pid); long jobs wait a little longer |
| 5 | **Slots and jobs per VM** (`VMS` rows: `slots`, `jobs`; exported as `MCR_HEAVY_SLOTS` / `CARGO_BUILD_JOBS`). Tonight: Oracle 2 x 10, gcp stays 2 x 8 (cpu pressure 76 %: a third slot adds no throughput today). After the merged binaries: read `cpu some avg60` under a full queue, aim at 40-70 %; expected gcp 3-4 x 6, Oracle 4 x 6. Later, adaptive: `heavy_slot` admits job N+1 (min 2, max 5) when cpu some avg10 < 60 and MemAvailable > 12 GB, one admission per 60 s | Oracle +25 % now; +30-50 % per VM once builds stop oversubscribing | S (constants), M (adaptive) | rustc RAM peaks are not behind testpar's guard: watch `free -g` at 4 slots |
| 6 | **nice by class, not for clippy.** Workspace-size test jobs run `nice -n 5`; clippy and `-k` jobs stay at 0 (clippy is the short, fail-fast job). A second clippy lock at 4 jobs (rest of throughput item 4) | short jobs near their solo time at load 60 (CFS weight about 3:1) | S | none |
| 7 | **Keep agent targets after a preland** (`--keep` the default) once targets are under 15 GB; the GC (free < 150 GB, idle 30 min) cleans. Warm builds in the logs: 0-68 s; cold: 830-1725 s; 5 of the last 25 runs had failures, and each rerun and the land are cold today | 14-28 min of a slot per rerun | S | disk: only after debug 0 lands |
| 8 | **Cancel superseded and orphan jobs.** `start_job` kills older waiting jobs of the same snapshot with the same arguments; a stopped agent runs `remote.py cancel` | one orphan = up to 30 min of a slot | S | not seen tonight (each triple was one preland): low priority |

Checked and not recommended: more gcp slots today (CPU-bound, F3); test sharding across VMs for agent runs (a second build
costs more than the 0-19 min of tests); a content-hash skip of unchanged crates (every extension touches mc-settings, so
client, mc-server, launcher and server-manager change hash; `reverse_closure` already skips mc-core) - log closure hashes
for a day before paying for it; sccache across snapshot paths and seeding targets by copy (throughput-plan measurement 2).

### 3. Tonight, without the user
One tooling branch, python tests only (light: the PC), one normal preland as canary after each land:
1. Items 1 + 2 + 5 (constants) + 3a: all in remote.py / preland.py, doctests exist for `choose_vm`.
2. Until that lands, by hand: new builders get `--vm oracle` for clippy (7 GB booking) and one builder at a time for tests.
3. Item 6, then item 4 and 3b (each with its own python tests).
4. After the throughput branch (debug 0, merged binaries) lands: item 7, and the slot measurement of item 5.

### 4. For the user (morning)
1. Oracle is also the perf-bench VM: may builds share it? (recommended: yes; benches judge by instruction counts)
2. The CLAUDE.md line "agents use `--vm gcp` (or `auto`)" becomes "`--vm auto`, never name a VM". (recommended: yes)
3. Growing Oracle's disk (throughput-plan option b) matters less once item 2 and the merged binaries are in: skip it?
