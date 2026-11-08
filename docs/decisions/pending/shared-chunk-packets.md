# SHARED-CHUNK-PACKETS: one compression for the players that are sent the same chunk bytes

Server performance, core (no setting, no format change, no `mc_update::COMPAT` bump: the bytes on the wire are today's).

**Where the work was.** Chunk data is encoded per player in two places and zlib-compressed in both: the bulk chunk packet 56 (`ServerPlayerEntity.tick`,
up to 5 pending chunks of that player; `data::chunks_packet_parts` + `deflate_into_input_sized`, on the compression workers with the perf layer, inline
without it) and the protocol v2 band sections 240 (`send_band_sections`, `zlib_compress` inline on the tick thread, per player). The packet 51 of a
changed holder (block changes, SRL-3 light resend) was already ONE job for all receivers of the holder (`holder_send_chunk_deferred`); the far ring
(`far_ring.rs`) compresses on its own workers per viewer from the save (left alone, see Open).

**Design.** `shared_chunks.rs`: `Shared`, a memo of `compress(raw bytes) -> compressed`, asked where the compression runs (a worker for 56, the tick thread for
240). Key = the exact input: nothing to invalidate (a block, light, biome or block-entity change is different bytes, so another entry; the Deep / band
sections are just another input). No stamp is used because light and biomes have none; hashing the bytes is cheaper than the deflate it saves.
An entry keeps the compressed bytes and two 64-bit hashes (seeded at start-up, so contents cannot be crafted to collide); a slot whose check differs is a
plain compression. An identical input being compressed by another worker is waited for (one deflate, whoever asks first; a compressor that panics frees
the slot). Bounded: an entry leaves 200 ticks after its last use, the memo never holds more than 48 MB (oldest first), and with fewer than two players it
is not asked at all (no hashing). Hash + compare are off the tick thread (workers); the first version also kept a copy of every input for an exact compare:
it made the tick thread slower (allocator churn, kernel time up from 3.7 % to 5.5 % of its samples) and was dropped for the keyed double hash.

**Decided: not the per-chunk compressed bulk variant.** Players that load the same area do not always get the same 5-chunk groups (a chunk generated
between two players' ticks, different pace), so only part of the bulk packets are byte-identical: 36 % of the compressions were reused with 4 players on
one line (437 of 1203). A per-chunk compressed piece (sync-flush deflate blocks concatenated into one valid zlib stream, adler32 combined) would share
every chunk, up to (N-1)/N, but changes the bytes (the shared dictionary across chunks goes, +5 bytes a chunk) and needs a setting + SP switch. The extra
saving is about 2-3 ms of worker CPU per tick at 4 players, none on the tick thread: not worth a format switch now. Left as an option.

**Bench** (GCP VM, load 75-95 from other jobs: CPU seconds of the threads, not wall; `perf_probe convoy`, N creative players log in at the spawn and fly the
same line at 3 blocks a tick for 300 ticks over new terrain; same binary, `--no-shared-chunks` = A, shared = B, 4 rounds interleaved A B, medians; tick
thread, encryption = the network thread's work, other = compression + terrain workers):

| players | arm | process cpu s | tick thread s | encrypt s | other threads s | compressions reused | memo peak |
|---|---|---|---|---|---|---|---|
| 4 | A off | 14.86 | 5.34 | 0.41 | 9.53 | - | - |
| 4 | B on | 13.15 (-11.5 %) | 5.30 (-0.8 %) | 0.41 | 7.88 (-17 %) | 437 of 1203 (36 %) | 7.1 MB |
| 8 | A off | 21.04 | 6.44 | 0.79 | 14.61 | - | - |
| 8 | B on | 16.64 (-20.9 %) | 6.37 (-1.1 %) | 0.79 | 10.25 (-30 %) | 1135 of 2312 (49 %) | 11.7 MB |

A/A noise (both arms off) is about 2 % on the tick thread. The tick thread is unchanged on purpose (compression was already on the workers); the gain is
the CPU of the worker threads, which is what a weak dedicated host runs out of with several players exploring. Instruction counters are not available on
the VM (no `insn` lines), so the figures are CPU time.

**Open.** The far ring's per-viewer compression could share by (dir, cx, cz, saved time) the same way (worker threads, not tick thread).
