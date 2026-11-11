# STAGE-DIRECT - mesh workers stage their own vertex bytes (design, 2026-11-10)

CLIENT-PLAN-3 item 5 (M; step 1 S), designed together with the terrain part of GPU-PLAN GP-6 (UMA). Written from code reading at `baef1907d`
(no runs). Tier **T0**: byte-identical picture, same frame for every section. Vulkan only; GL untouched. No setting (plan rule: same picture ->
default on); an env switch `MC_STAGE_DIRECT=0` for A/B runs and as a kill switch.

## 1. What happens today (the code)
1. **Mesh worker** (client `mesh_ahead.rs:362-373`, pool `mesh-ahead`, below-normal priority): `compile_chunk_window` -> `preparer.prepare(..)`
   (`vk_terrain.rs` `Preparer` -> `compact_batch` -> `terrain::compact_layer`, vertex.rs:406) makes an `Arc<CompactLayer>`: `bytes` (28 B
   vertices) and, with `palette_encoding()`, `palette: Some(PaletteForm { vertices (16 B), values: Vec<u32> })`. The translucent sort worker
   (`translucent_sort.rs:231`) runs the same `Preparer` for resorted layers. Inline meshes are converted on the main thread
   (`VkTerrainSink::upload_section`, `compact_batch` when `prepared` is None).
2. **Hand-off**: the result waits in the pool until `MeshAhead::take` / `mesh_defer` integrate it on the main thread (or is evicted, `evict_to`,
   mesh_ahead.rs:498-501: guesses can sit there for many frames). `VkTerrainSink::upload_section` (vk_terrain.rs:83-102) queues
   `Terrain::upload_section_id` into the emulator's command stream (`in_stream`, EMU-RT2): it runs on the **render thread (rt)** in stream order.
3. **rt, upload** (`Inner::upload_section`, renderer.rs:1406-1459): drops the earlier pending of the key, `book.insert` picks the table slot and the
   arena range, `book.set_palette` the palette range, and pushes a `Pending { slot, layer, first, data, form, resort }`. `resort_layer`
   (1462-1488) and `remove_section` (1513-1522) edit `pending`; `set_vertex_palette` (1492-1511) clears it.
4. **rt, transfers** (`record_transfers_inner`, 1934-1967, once per frame from `record_pass_in_frame` 1795 or the WorldPass flow 1925): drops dead
   pendings, keeps a prefix within `UPLOAD_BUDGET` = 64 MB (`audit::within_budget`), the rest waits. `record_transfers_of` (2115-2284) sizes the
   frame slot's staging (`ensure_slot_staging`, `CpuToGpu`, grows x2, per slot), records one barrier, grows arenas / the palette buffer
   (`ensure_phys` 1842, `ensure_palette` 1883, GPU copies of the old contents), then **copies every pending's vertex bytes into the mapped staging
   on the rt** (2177-2188) and the palette words **one `u32` at a time** (2189-2196), then atlas / lightmap / index bytes, then records
   `vkCmdCopyBuffer` staging -> arenas / palette and the barrier to vertex input.
5. **Lifetime**: frees carry a tag (`retire_tag` 525: `submitted + in_frame`); `begin_frame` (1739) releases everything with tag <=
   `release_threshold(submitted, F)` (517) after the frame slot's fence wait. F = `present::frames_in_flight` = 2 windowed, 1 otherwise.

So every uploaded byte is written twice by the CPU: once into the layer's `Vec` on a worker, once into write-combined staging on the rt - the
thread the frame thread waits for at the swap (`emu_wait`, `swap`). On a fill frame of 20-80 sections that is 3-30 MB on the rt (est. 0.5-5 ms).

## 2. The change in one paragraph
A **stage ring**: one persistently mapped, host-coherent buffer per `Terrain`, cut into 16 KiB pages. The worker that made a layer reserves
pages, copies the exact bytes the rt would stage (palette form or 28 B form, plus palette words) into them, and stores the **lease** in the
`CompactLayer`. The rt takes the lease when it makes the `Pending`, and at transfer time records `vkCmdCopyBuffer` ring -> arena regions
instead of copying bytes; the lease is retired with the frame's tag and its pages return after the fence, like arena ranges. Anything that
does not fit, does not match or comes from the main thread takes today's path. Which sections upload in which frame, to which ranges, does not
depend on the ring at all.

## 3. Ring layout and sizing
- **Pages**, not a FIFO ring. Leases are released out of order (a guess evicted from the pool, a pending deferred by the budget, a section
  replaced before its copy), and a FIFO would be blocked by its oldest hole. A lease owns a list of pages; they need not be contiguous: the
  copy into the arena becomes one `VkBufferCopy` region per run of consecutive pages (dst is contiguous, so a run is one region). No
  fragmentation, no compaction. Page = 16 KiB: a surface layer of 130-450 KB is 9-28 pages, waste is half a page per layer on average
  (~8 KB, < 5 % of a surface section; small translucent layers waste more but are few bytes).
- **Lease byte layout** (logical, mapped onto its pages in order): vertex bytes `[0, v)`, then at `align16(v)` the palette words `[.., +p)`
  as little-endian `u32` (the bytes `to_le_bytes` makes today). `v`, `p` and the **form** (`Form::Compact28` / `Form::Palette16 { raw }`) are
  stored in the lease.
- **Memory**: `MemoryLocation::CpuToGpu` (gpu-allocator 0.28: required `HOST_VISIBLE | HOST_COHERENT`, preferred `+ DEVICE_LOCAL`) - the same
  location as today's slot staging, so the GPU side of the copy (source memory, bandwidth) is what it is now. Usage `TRANSFER_SRC`. The ring
  checks `HOST_COHERENT` on its memory type at creation; without it the ring is off (no flushes from workers).

| device (caps) | where `CpuToGpu` lands | ring size | note |
|---|---|---|---|
| integrated (`device_type` INTEGRATED_GPU; UMA) | DEVICE_LOCAL+HOST_VISIBLE system RAM (often HOST_CACHED on Intel) | 64 MiB, at most `device_local_host_visible_bytes / 64`, at least 32 MiB | this **is** GP-6's terrain path, see section 9 |
| discrete with ReBAR (`memory.rebar`) | VRAM through the BAR (write-combined) | 96 MiB | worker writes go over PCIe once; the GPU copy is VRAM -> VRAM |
| discrete, 256 MiB BAR | the 256 MiB BAR heap (shared with uniforms, the emulator's rings, slot staging) | 32 MiB; on allocation failure retry `GpuToCpu` (host RAM), then off | the slot staging shrinks in exchange (section 7) |
| `MC_STAGE_RING_MB=N` | - | N (0 = off) | for the measurement runs |

  Sizing reason: held pages = copies in flight (F <= 2 frames x the frame's uploads: 3-30 MB typical on fill frames, the 64 MB budget is a
  burst cap) + pendings + results waiting in the mesh-ahead pool (up to `2 * workers + 32 + extra` sections, mesh_ahead.rs:499: tens of MB at
  RD 32). A full ring is never an error (section 5), so the size only trades memory for the share of bytes staged on workers; slice 3 tunes it
  from `#ring_unstaged_kb`.
- **Admission headroom**: a worker reserves only while `free_pages - k >= pages / 8` (k = the lease's pages), and a lease larger than
  `pages / 8` is never staged. The last eighth stays for whoever comes next (the pool's guesses cannot starve the copies of the next frame).

## 4. Reservation protocol (workers <-> rt)
Not lock-free; **the rt never takes a lock of the ring**:
- `StageRing` (shared, `Arc`): the buffer + allocation (owned here, see lifetime), `base: NonNull<u8>` (mapped), `pages: u32`,
  `free: Mutex<FreeList>` (`Vec<u32>` stack + the `Receiver<PageRun>` below), `returns: Sender<PageRun>` (std mpsc: `send` never blocks),
  `free_count: AtomicU32`, `id: u64` (process-unique), counters (`AtomicU64`: staged bytes, refused for room, refused oversize).
- **Reserve** (worker / sort worker, `StageRing::stage(&self, layer: &CompactLayer) -> Option<Lease>`): compute bytes and k pages; fast
  refusal by `free_count` without locking; lock `free`; move everything in the receiver into the stack (`try_iter`); check the headroom
  again; pop k pages; unlock; `free_count -= k`. Then, **outside the lock**, copy the bytes page by page (`ptr::copy_nonoverlapping` into
  `base + page * PAGE`; palette words as one byte slice, little-endian host asserted at compile time). The lock is held for a pop of <= 64
  indices (< 1 us); workers are below-normal priority, so a preempted holder delays only other workers, never the rt.
- **Return** (`Drop for Lease`, any thread): `returns.send(pages)` and `free_count += k`. Non-blocking, so the rt can drop leases freely
  (retain / clear / release at `begin_frame`).
- **Ownership = exclusivity**: a page belongs to exactly one lease from pop to send; workers write only their own pages, the GPU reads only
  pages of leases recorded and not yet released. No two writers, no write under a GPU read.
- **Happens-before** (host side): worker writes -> lease stored in the `CompactLayer` -> `Arc` handed through the pool's done channel (mutex)
  -> main thread -> `in_stream` command queue -> rt records the copy -> `vkQueueSubmit` (host writes to coherent memory before the submit are
  visible to the commands of that submit). Every hop is a release/acquire pair already.
- **Lease in the layer**: `CompactLayer.staged: StageSlot`, a `Mutex<Option<Lease>>` wrapper whose `Clone` gives an empty slot, whose
  `PartialEq` is always true and whose `Debug` prints the size (the existing `derive`s and `assert_eq!` tests keep working). The rt takes it
  once (`take()`); a second upload of the same `Arc` (a re-upload, check mode's clones) finds it empty and takes today's path.
- **Who stages**: only `Preparer` instances given a ring (`VkTerrainSink::preparer` -> `Preparer { ring: terrain.stage_ring() }`): the mesh-ahead
  workers and the translucent sort worker. The main thread's inline `compact_batch` never stages (that would move the copy from the rt to the
  frame thread, no gain).

## 5. Lifetime, fencing, full ring, section release
Lease states and who ends them:

| state | held by | ends when | pages go back |
|---|---|---|---|
| reserved, being written | worker | `stage` returns | - |
| in a layer, waiting | `CompactLayer` in the pool / main / command stream | the layer is dropped (evicted guess, refused job, late, forgotten) | at once (never read by the GPU) |
| pending | `Pending.lease` on the rt | `pending.retain` drops it (replaced key 1411, removed section 1520, resort replaced 1485, dead place 1946), `set_vertex_palette` clear 1504 | at once (no copy recorded) |
| deferred by budget | `Pending.lease` | recorded in a later frame | as below |
| recorded | `Inner.ring_retired: VecDeque<(tag, Lease)>`, tag = `self.tag()` while `recording` (= `submitted + 1`, like `retire`) | `begin_frame` with `release_threshold >= tag` (after the slot's fence) | then |
| Terrain dropped | `Inner::drop` after `device_wait_idle` drops `ring_retired` and pendings | - | the `StageRing` itself goes with its last `Arc` |

- **Invariant to keep** (the only new rule for `record_transfers_of`): every fallible step (`ensure_slot_staging`, `ensure_phys`, `ensure_palette`,
  the index `Buf::new`) stays **before** the first ring copy is recorded, and leases move to `ring_retired` only after all copies are recorded.
  A failed frame (`note_transfer_failure`) therefore recorded no ring copy, keeps its pendings with their leases (P8-4 retry), and nothing is
  freed under a GPU read. Today's order already satisfies it (copies are recorded at 2244, after the last `?`); the slice moves the index
  buffer creation above the staging fill to make it explicit and adds a debug assertion.
- **Fence**: the lease's pages are read only by the copy in the frame it was recorded in; `release_threshold` already proves that frame done
  (the same proof the arena ranges and retired buffers use, tests at renderer.rs:3409-3430). A frame that began and was never submitted
  (minimised window) recorded nothing that runs; its leases are freed later, still safe.
- **Full ring**: `stage` returns None, the layer carries no lease, the rt stages its bytes as today. Never a wait, never a different frame.
  Counted (`#ring_unstaged_kb`).
- **Ordering with section release**: unchanged by construction. The book's ranges and slots are freed with their own tags exactly as now;
  the lease is a property of the *bytes*, not of the place. A copy recorded into a range whose section is removed later in the same frame
  writes a range nobody draws (as today). A removal before the record drops the pending, and with it the lease.
- **Another `Terrain`** (renderer restart, device change): `lease.ring_id != self.ring.id` -> the lease is dropped (its own ring takes the
  pages back, kept alive by the lease's `Arc`), today's path.

## 6. What stays identical in the picture (T0 argument)
- The set and order of pendings, the budget prefix (`within_budget` sums the same `align16(v) + align16(p)` for staged and unstaged pendings:
  the budget is a per-frame upload volume cap, not a staging-size cap), the arena / palette destinations, the growth copies and all barriers
  are unchanged. Only the **source** of a copy changes (ring pages instead of the slot's staging), and the bytes in it are the bytes
  `vertex_bytes()` / the palette words would have been: same producer function, copied, not re-encoded.
- What the ring state can change: nothing visible. Full ring, refused lease, mismatch -> the same bytes by the old route in the same frame.
- **Check mode** (`set_self_check`, `CheckState`): for a staged pending, read the lease's pages back and compare with `vertex_bytes()` and the
  palette words before recording; a difference is a check violation (and a panic in tests). The existing arena readback
  (`check_snapshot` / `check_verify`) then proves the arenas hold the mesh, ring or not.
- `stats.uploaded_bytes` keeps counting every uploaded byte (F3 and the frame log keep their meaning); new `ring_bytes` counts the staged share.

## 7. Files and functions
render-vk
- **new `src/terrain/stage_ring.rs`**: `PagePool` (pure bookkeeping: free stack, receiver, counts, headroom; unit-testable without Vulkan),
  `StageRing { pool, mem: RingMem, buf, alloc, id, page }` with `StageRing::new(dev, bytes) -> Result<Option<Arc<StageRing>>>` (location
  per section 3, coherence check), `stage(&self, &CompactLayer) -> Option<Lease>`, `regions(&self, &Lease, part, dst_offset) -> impl
  Iterator<Item = vk::BufferCopy>` (splits at page boundaries, merges runs), `read_back(&Lease) -> Vec<u8>` (check mode); `Lease { ring:
  Arc<..>, pages: Vec<u32>, v, p, form }` + `Drop`; `StageSlot`. `RingMem` is a `NonNull<u8>` + length with `unsafe impl Send + Sync`
  (exclusive pages make it sound; documented on the type).
- `src/terrain/mod.rs`: `pub mod stage_ring`.
- `src/terrain/vertex.rs`: `CompactLayer.staged: StageSlot` (Default empty), derive-compatible as section 4.
- `src/terrain/renderer.rs`:
  - `Inner`: `ring: Option<Arc<StageRing>>` (made in `Inner::new` from caps unless `MC_STAGE_DIRECT=0`), `ring_retired: VecDeque<(u64,
    Lease)>`; `Terrain::stage_ring() -> Option<Arc<StageRing>>`.
  - `Pending.lease: Option<Lease>`; `Pending::staged(&self) -> bool`.
  - `upload_section` (1406) / `resort_layer` (1462): take `data.staged`, keep it if `lease.matches(form, v, p, ring id)` where form is the
    one this function chose (`forms[l]`, or the 28 B bytes when `!self.palette`), else drop it.
  - `record_transfers_inner` (1934): unchanged budget; passes `&mut pending`.
  - `record_transfers_of` (2115): `need` sums only unstaged pendings; in the fill loop a staged pending pushes `ring.regions(..)` into a
    `ring_copies: HashMap<vk::Buffer, Vec<BufferCopy>>` (vertex part to the arena, palette part to `pal`) and an unstaged one does today's
    copy; after the staging loop, `cmd_copy_buffer(ring.buffer, dst, regions)` per destination next to the staging copies (2244); then the
    leases move to `ring_retired` with `self.tag()`. Step 1 (palette words as one slice copy) lands first in the unstaged path.
  - `begin_frame` (1739): pop `ring_retired` up to the threshold (beside `retired`). `Drop for Inner` (3248): clear `ring_retired` after the idle wait.
  - `TerrainStats`: `ring_bytes`, `ring_unstaged_bytes`, `ring_free_pages`, `ring_pages`.
  - Check mode: the compare of section 6 in `record_transfers_of`.
client
- `src/vk_terrain.rs`: `Preparer { ring: Option<Arc<StageRing>> }`; `prepare` stages each converted layer; `preparer()` (242) passes
  `self.terrain.stage_ring()`; the test at 313-319 builds `Preparer { ring: None }`.
- `src/flight.rs` / `src/frame_log.rs`: `rt_stage` (if P-0/P-1 have not added it: the staging loop's microseconds) and counts `#rt_stage_kb`,
  `#ring_kb`, `#ring_unstaged_kb`, `#ring_free_pct` from `ended_frame_stats`.
- Not touched: `mesh_ahead.rs`, `mesh_defer.rs`, `translucent_sort.rs` (they call the `Preparer`), the GL sink, the LOD renderer (its uploads can
  take the same ring later: `lod/mod.rs` keeps its own staging).

## 8. Slices and tests
**S0 (S, builder) - step 1 + the column.** Palette words as one slice copy in `record_transfers_of` (bytemuck `cast_slice` as a direct dep of
render-vk, or `from_raw_parts` behind a `cfg(target_endian = "little")` compile assert). `rt_stage` span + `#rt_stage_kb` if missing.
Tests: the slice copy equals the `to_le_bytes` loop on random words (incl. empty and odd counts); existing check-mode tests pass.

**S1 (S-M, builder) - the ring, no wiring.** `stage_ring.rs` with `PagePool` and the `Lease` mechanics over a `RingMem` that tests back with a
`Vec<u8>`. Unit tests: region splitting at page boundaries and merging of consecutive pages; palette part at `align16(v)`; headroom and oversize
refusals; `Drop` returns pages; `free_count` equals the stack + receiver after any sequence; `StageSlot` clone is empty and compares equal.
**Stress test** (`concurrent_reservations_never_share_a_page`, `--release`, ~2 s): 8 reserver threads + 1 sort-like reserver stage random sizes
(1 B .. 600 KB, a few over the cap) for 200 k leases total, each writing a pattern derived from (thread, seq) into its pages; a "render thread"
receives leases over a channel, verifies the pattern (catches any overlap), keeps them as "in flight" for F = 2 simulated frames with tags, then
drops them; a random 20 % are dropped by the reservers without hand-off (evicted guesses) and 5 % held 50 frames (budget deferral). An owner
table of `AtomicU32` per page asserts single ownership on every pop and push. The rt thread only sends and drops (asserts it never touches
the mutex: `PagePool` counts lock acquisitions by thread id in test builds). End: all pages free, no thread blocked longer than 1 s (timeout =
failure). A second variant runs with a tiny ring (64 pages) so refusals and the headroom path are hit constantly.

**S2 (M, builder) - wiring.** Sections 4-7 in renderer.rs, vertex.rs, vk_terrain.rs; `MC_STAGE_DIRECT=0`. Tests (pure, in renderer.rs with a
fake ring where a device is not needed, else the headless device tests the terrain already has):
- lifecycle: upload then remove before the record -> pages back at once; a replaced upload's lease freed; a budget-deferred pending keeps its
  lease and is copied in a later frame; `set_vertex_palette` frees all pending leases; a recorded lease comes back exactly at
  `release_threshold >= tag` (F = 1 and 2), not a frame earlier;
- mismatch: a lease of the 28 B form while `palette` is on, a lease of another ring, a second upload of the same `Arc` -> today's path, same bytes;
- failure: a forced `ensure_phys` error leaves pendings and leases in place and records no ring copy;
- check mode on (`set_self_check(1)`) over a scripted fill of 200 sections ring on / off / tiny ring: 0 violations, arenas equal;
- `MC_GFX_DIFF=<key>` random cameras on the SOD-18 scene list + the fresh-terrain fly scene (CLIENT-PLAN-3 section 5), ring on vs off: 0
  differing frames; the screens gate at the next `land.py --full`.
- one P-1 fly run with the Khronos validation layer and synchronization validation: no new reports.

**S3 (S, measurement + tune, PC GPU runs one at a time).** Section 10; sets the ring sizes from `#ring_unstaged_kb`; lands S2 only on a
measured rt win (`dont-land-what-isnt-good`).

**S4 (later, optional).** GP-6b for terrain on UMA (section 9) only if S3's `#gp_xfer` on the iGPU says so; the LOD uploads through the ring.

## 9. GP-6 on UMA: one design, and why the GPU copy stays
On an integrated GPU `CpuToGpu` already is device-local host-visible memory, so the ring **is** "written in place" for the staging side: the
worker's copy lands in memory the GPU reads directly, the rt does no byte work, and the per-slot staging buffers shrink to atlas / lightmap /
index / unstaged bytes (less shared memory held, D3's concern). The remaining GPU copy ring -> arena is kept, because skipping it needs the
worker to write the **arena** range, and that range does not exist when the worker runs: `book.insert` picks it on the rt in stream order
(after the removals and replacements queued before it), and an arena can be reallocated by growth (`ensure_phys`: new buffer + GPU copy of
the old) between a worker's reservation and its write. Moving placement to the workers changes which offsets sections get (the T0 "same
ranges" proof is lost), puts the book under a lock the rt and 8 workers share, and races growth; writing in place from the rt brings the CPU
copy back to the rt. Cost of keeping the copy on UMA: the GPU reads and writes each byte once (3-30 MB per fill frame -> est. 0.1-0.5 ms of
shared bandwidth, on the GPU timeline, overlapping). S3 measures it as `#gp_xfer` on the iGPU (or the 4k proxy); GP-6b is designed only if it
is above 0.3 ms on fill frames. GP-6's other parts (LOD and entity arenas, sprite strips) stay GP-6 items.

## 10. Measurement (S3)
- **Render thread, the target**: the P-1 fresh-terrain flight, `load_hitch_bench.py run --fresh SEED --off 400 --speed 1.5` (and 2.5) in SP,
  `--views 16,32`, 4 interleaved rounds, sides `--env MC_STAGE_DIRECT=0` / `=1`, flight recorder on. Columns on frames with
  `#rt_stage_kb > 1024`: `rt_stage` (expected: the staging loop's ms gone except unstaged bytes; est. 0.5-5 ms -> < 0.2 ms), `rt_busy` p50 /
  p99, main's `emu_wait` and `swap`, frames > 16.7 / 25 ms and p99 of the whole run. Plus the `--cpus 4` run (weak-laptop stand-in): the
  workers now do the copy, so check that mesh-ahead `late` and the fill time (sections/s) do not get worse.
- **Ring health**: `#ring_unstaged_kb` share of bytes (< 10 % at RD 32, else raise the size), `#ring_free_pct` minimum, `MC_MEMSTAT` resident
  host-visible memory vs the off side (ring + slot staging; no more than +64 MiB on the dGPU, no growth on UMA).
- **GPU**: `gpu_gate.py run --run off@EXE@... --run on@EXE@... --env MC_STAGE_DIRECT=..` with the `--fly` window (added by UPLOAD-BARRIER;
  until then a P-1 run with `MC_GPU_TIMER=1`): `#gp_xfer`, `#gpu_us`, `g_terrain` equal within noise on the RTX; on the iGPU machine (D1) or
  `--proxy 4k` the same, and the GP-6 number of section 9.
- **Land rule**: `rt_stage` on fill frames down >= 70 % and `rt_busy` p99 down on RD 32, no GPU column worse beyond noise, no fill-time loss
  in the 4-CPU run, 0 differing frames. Otherwise S2 stays on its branch.

## 11. Risks
- Worker writes into BAR (write-combined over PCIe on discrete GPUs) are slower per byte than into RAM; they run on 8 below-normal threads that
  are idle at the end of a job, and the fill rate is checked in the 4-CPU run.
- More host-visible memory on non-ReBAR cards (256 MiB BAR): 32 MiB ring with the `GpuToCpu` fallback; the slot staging stops growing to the
  64 MB budget because most bytes no longer pass through it.
- `unsafe` mapped writes: confined to `RingMem` with the single-ownership rule, covered by the stress test (and Miri on the `Vec`-backed
  `PagePool` tests where it runs).
