## D-pending: server-relight resend bytes cut to near vanilla's (SRL2-4)

**What.** With the option on, the light resend pass (`mc-server/src/chunk_map.rs`) sends only light worth a packet:
1. *Small changes are dropped.* Each mark counts the cells its writes changed (`Marks.cells`: engine write count per section; an
   initial lighting's centre: exact nibble diff against what the chunk held). A section under `LIGHT_MIN_CELLS` = 6 is cleared
   unsent when its chunk settles.
2. *Far light waits.* A section is sent only if a receiver is within `LIGHT_NEAR_BLOCKS` = 64 blocks of its box (3D), else after the
   chunk has been quiet `LIGHT_FAR_QUIET` = 300 ticks. The check runs every 5th tick of a chunk (CPU). Unloaded chunks drop their marks.
3. The out-of-band marks that ride a vanilla 64-change Packet51 pass the same two filters.

**Why.** After SRL2-1/3 the engine cost less than vanilla's; the extra was resends (crowd +18 % bytes, edit +80 %). Measured on
the bench: nearly all resends were the initial lighting of chunks the client got unpopulated (vanilla sends before population), and
57 % of the resent sections were below y=64 (lava and cave light, nobody near); half the ring marks changed under 16 cells.

**Alternatives.** Hold the first chunk send until lit: rejected, vanilla sends chunks of rings 8-10 unpopulated and they are never
lit (their -x/-z neighbours are not loaded). Carry dust across settles (sum small changes): same bytes +0.16 MB for 20 fewer wrong
cells, dropped. A per-player byte budget: not needed after 1+2. SRL2-2 (save the lit state): not done, reload lighting costs
0.069 ms a chunk, not worth the NBT tag.

**Evidence (aws release, srl4_bench, 3 interleaved rounds, off -> on).**

| Scenario | Mean ms | p95 ms | Bytes MB | Resend MB |
|---|---|---|---|---|
| crowd | 37.82 -> 37.26 | 89.01 -> 87.51 | 24.74 -> 25.61 (+3.5 %, was +18 %) | 0.44 |
| edit | 0.96 -> 1.03 | 2.07 -> 2.14 | 0.70 -> 0.83 (+18 %, was +80 %) | 0.13 |

Received wrong cells (`lightorigin_client_light`, vanilla-engine client model, asserts <= 1 % of off's 65839): 207 before,
now below 658 (T=4: 472, T=8: 645). Stored wrong cells 0. New test `far_and_small_light_waits`; `resend_budget_and_timing` marks
near chunks only and allows the 5-tick look. Off = vanilla untouched (full mc-server/mc-core suite: 1001 passed).
Sweep (T, near, far-quiet -> crowd resend MB / wrong cells): 24,48,400 -> 0.07 / 1051 (too stale); 8,64,300 -> 0.36 / 645;
6,64,300 (chosen) -> 0.44 / ~560; 8,96,300 -> 0.78 / 665.
