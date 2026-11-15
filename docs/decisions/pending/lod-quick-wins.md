# LOD quick wins (audit 2026-11-10, read-only, 25 min)

Small independent items in the current LOD code, each about a builder-day. Not repeated here: GPU-LOD-PLAN LG-2 (opaque-clean pipeline without
`discard`, `lod.wgsl` 156-162 mask + 199-202 alpha test, which turn off early-Z for every LOD pixel), LG-3 (quad arenas are `CpuToGpu` host memory,
`render-vk/src/lod/mod.rs` 681), LG-4 (full streaming pace), LG-7 (caps). Items 3-4 are the stopgap before LG-4. Ranked, bugs first.

## Bugs
1. **Neighbour re-meshes are thrown away, so holes stay.** `client/src/lod_render.rs` 382: a result whose own section version equals the resident one is
   skipped. `request_with_neighbors` (410-423) re-meshes the neighbours of a changed section to fix their boundary faces, but their own version has not
   changed, so the new mesh is dropped. A neighbour that turns non-opaque at the shared face then leaves a culled face missing: you see through the
   terrain until the section itself changes. Also, a *new* section never triggers its resident neighbours (335 only handles resident `k`). The
   mesher counts an absent neighbour as open (`mc-lod/src/mesh.rs` 165), so neighbours meshed before it arrived keep hidden boundary walls forever.
   **Change:** `mesh_job` (501-522) returns `version` = a hash of the section's version and its six neighbours' versions (0 when absent), and step 1
   also calls `request_with_neighbors` for non-resident new keys. **Picture:** changes (holes closed, hidden walls gone). **Measure:** unit test
   (neighbour edited to air -> the face appears); `LodStats.quads_all` after an 80-chunk fill, before/after (expect fewer quads).
2. **Dropped uploads still count as resident and ready.** `client/src/lod_draw.rs` 68 ignores `LodRenderer::upload`'s `false`
   (`render-vk/src/lod/mod.rs` 704-727: slots full at `MAX_SECTIONS` = 32768 (`cull.rs` 34), arena budget, or a write error). `LodView` still
   marks the section resident and then the node ready, so the GPU walk draws that node with a section missing (a hole) instead of its coarser parent.
   This can happen at `lod_distance` 256 / Fine (~40k sections). `NodeSet::insert` failing (`cull.rs` 371-378, 16384 nodes) is safe for the GPU,
   but `column_ready` (`lod_render.rs` 252) still tells the ring that the column is covered. **Change:** the renderer keeps a set of nodes with a
   dropped section. It refuses `set_node_ready(true)` for them and removes them from the `NodeSet`, and clears the entry on `remove` / `clear`.
   Log once. **Picture:** holes become coarser terrain. **Measure:** test with a tiny slot cap; `dropped` in `LodStats` / flight recorder.

## CPU / streaming (picture identical unless noted)
3. **The upload cap is spent on non-uploads.** `lod_render.rs` 368-376 counts `taken` before the relevance and same-version checks, so stale and
   duplicate results use up the 6-a-tick budget. Count only real `target.upload` / `remove` calls. Then raise `MAX_UPLOADS` 6 -> 16 and
   `MAX_UPLOAD_BYTES` 1 -> 2 MiB (26-28). The upload-bound cold fill at 80 chunks drops from >= 69 s to about 26 s. Do item 4 first.
   **Measure:** `lod_fill` time (LG-0 scenario, or `ViewStats.uploads` per second with `MC_LOD_LOG`); hitch-bench frame p99 must not change.
4. **Byte-by-byte copy on the render stream.** `render-vk/src/lod/mod.rs` 732 `bytes_of(quads).collect()`: a per-byte iterator and a new `Vec` per
   part, inside the frame. Write the `[[u32; 2]]` slice as bytes directly (`bytemuck::cast_slice` or a word-write on `HostBuffer`; the target is
   little-endian). **Gain:** about 5-10x on the copy (estimate). **Measure:** flight recorder `emu_wait` / `body` during a fill; a microbench in `tests/lod.rs`.
5. **Each mesh job decodes 7 sections under one mutex.** `lod_render.rs` 504-515 reads, inflates and fully decodes the 6 neighbours to use one
   32x32 face slice of each. `LodStore::get` (`mc-lod/src/store.rs` 328-342) reads the file while holding the store lock, so the 2 workers
   serialize on it. **Change:** a small shared cache of neighbour face slices (key + version -> 32x32 voxels, 4 KiB each) or of `Arc<Section>`
   (128 entries); jobs already run in distance order, so siblings hit it. **Gain:** mesh ns per job down an estimated 3-5x. **Measure:**
   `ViewStats.mesh_ns / mesh_jobs` (exists); `lod_fill` time.
6. **`stats()` every tick, only to read `resident`.** `lod_draw.rs` 231 calls `view.stats()`, which walks every wanted node and key
   (`lod_render.rs` 240, two SipHash lookups per key through `Layers::contains`, `mc-lod/src/select.rs` 180). Add `LodView::resident_count()`.
   **Gain:** a likely large share of the 113-209 us frame-thread LOD tick (estimate). **Measure:** flight recorder tick column; instruction counts.
7. **Ring rebuilt on every readiness change.** `lod_draw.rs` 276-297 rebuilds the whole window (up to 65x65 at RD 32), and `column_ready`
   (`lod_render.rs` 252-263) costs up to 10 hash lookups per column. It runs whenever `ready_gen` moves: nearly every tick during a fill, and on every
   plan (462). **Change:** bump a window-local generation only for nodes that intersect the window, or patch the ring only under changed nodes.
   **Measure:** as 6, during a fill at RD 32.
8. **SipHash for Node / SectionKey maps.** `lod_render.rs` 121-153 and `select.rs` 159 (`Layers`: two maps a lookup). Add a 10-line Fx-style
   `BuildHasher` in `mc-lod` (no new dependency). The iteration order changes only the order of removals and ready flags, which you cannot see.
   **Gain:** about 2-4x on every lookup in items 6-7 and in `apply_plan`.
9. **The plan job takes the store lock twice per candidate.** `lod_render.rs` 492-493 does `contains` and then `meta` for 20 y values per
   level-0 column, once a second while data lands, contending with the mesh workers. Use one `meta` per key.
10. **Plan churn duplicates jobs.** `apply_plan` (426-427) cancels the queue and clears `queued`, which also forgets jobs that are running.
    The re-request (453-455) then meshes them a second time. Keep the running keys in `queued`: `cancel_queued` (`pool.rs` 80) only returns a count, so it would need to return the dropped keys.

## Check intent (picture changes)
11. `select.rs` 79: `focal_px` is fixed to 1080 px at 70 deg FOV. "Quality px" therefore ignores the real window height and FOV: at 4K a voxel spans
    twice the set pixels, and FOV changes are ignored. Pass the real focal length if the setting is meant in screen pixels. User decision.

## Status (2026-11-10, branch worktree-agent-ad8f5901978b739e5)
Done: 1 (mesh version = hash of own + 6 neighbour versions; a new section also re-requests its resident neighbours), 2 (renderer records dropped
uploads; `LodTarget::take_failed` lets the view forget them as resident, node goes not-ready, next plan retries; no retry cap, replans at most once a
second), 3 partly (budget counts only real uploads/removes; MAX_UPLOADS / MAX_UPLOAD_BYTES NOT raised: no hitch bench run), 4 (Vec with capacity,
no bytemuck dependency). Left: 5 onward; `NodeSet::insert` failure (16384 nodes) still lets `column_ready` report covered.

## Status (2026-11-15, branch worktree-agent-a9029824bcadcc439; bench `lod_view_bench`, `MC_LOD_BENCH=1 ... -p client --features vulkan -k lod_view_bench`, gcp at load 50+, so numbers are noisy)
Kept: 6 (`LodView::resident_count()`; the per-tick `stats().resident` cost 59-235 us on a 5000-node plan, now 80 ns), 8 (`mc_lod::hash` Fx hasher for the Node / SectionKey
maps; frame thread per plan during a flight 4.5 -> 1.5 ms, `plan_job` -3.6 %), 9 (one `meta` per candidate: `plan_job` 15.2 -> 14.65 ms), 5 (`SectionCache`: 96 decoded
sections shared by the mesh jobs, validated by the store's version; `mesh_job` 2.09 -> 1.78 ms, -15 %).
Skipped: 3 (raising `MAX_UPLOADS` / `MAX_UPLOAD_BYTES` needs the hitch bench on a GPU: no unit measure), 7 (the ring is off by default, `lod_ring`), 10 (at most the 2 running
jobs per plan are meshed twice, about 26 jobs of 3000 in the flying-fill bench; the carried-keys logic measured nothing: reverted), 11 (user decision: pixel scale). 4 was done
in 8b3086a07 (quad copy), 1-2 in 9e71e050f.
