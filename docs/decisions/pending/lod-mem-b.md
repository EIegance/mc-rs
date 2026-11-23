# lod-mem-b (VIEW-STREAM): decisions (code-only, not compiled)

Branch `lod-mem-b` from `lod-mem-a`. Files: `client/src/lod_render.rs`, `mc-lod/src/pool.rs`. No glue elsewhere: the view drains
`LodStore::take_evicted_view()` itself at the top of `LodView::update`.

- M2: `LodView::note_evicted` forgets answered / landed / stale / held version of the plan nodes (and answered nodes) whose
  region file was deleted, so a gated source asks again. A node left with zero keys is also "evicted": not ready (not "ready and
  empty") until a plan lists sections for it or it leaves the plan. Resident sections stay drawn (sticky rule). In a non-gated
  view (SP) there is no ask; the node falls back to its ancestor until the import (package A) re-plans. A node that is genuinely
  empty after the re-import stays not ready (the coarser ancestor draws) until it leaves the plan: accepted, no hole.
- M7: bytes are counted after the same-version check.
- M9: "versions" are content hashes (no order), so "newest version wins" is "the latest result of a section wins" (arrival order).
  All finished results are drained into `pending_meshes` every tick and handed over by `prio_of` within the same budget. Bound:
  not a sync channel (the drain empties it every tick) but back-pressure: `JobPool::set_paused` while more than 2 x MAX_UPLOADS
  results or 2 x MAX_UPLOAD_BYTES wait; a running job still delivers. A section stays in `queued` until its result is handed over.
- M10: `JobPool::queued_tags` + `apply_priorities`: priorities are computed on the frame thread outside the pool lock, only map
  lookups run under it. `apply_plan` compares the plan with the applied one: same node list = no set / index rebuild, only nodes
  whose key list is new or changed (plus landed and removed-key nodes) are re-checked for readiness (was: every node, every plan),
  `ready_gen` only moves when nodes or leaves changed. Not measured (no run): add spans `apply_plan` / reprio in the bench pass.
- `have` map is dropped for evicted nodes; a plan already in flight at eviction may carry the old `have` once (asks then say Same
  for a moment; the next plan corrects it). Left for the next pass.
