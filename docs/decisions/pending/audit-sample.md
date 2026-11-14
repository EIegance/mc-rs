# CLIENT-PERF-4: AUDIT-SAMPLE + translucent-sort keys (CLIENT-PLAN-3 item 6, user decision D1 2026-11-10: "yes, rotating sample"; agent a7c59eee8e695f7e7, 2026-11-12)

What changed (no new setting: the existing `chunk_audit` row, Performance > Renderer, keeps its three values and its default `light`):
- **Light** judges one listed id in 16 per terrain pass: the ids whose number plus the frame's is a multiple of 16
  (`render_vk::terrain::audit::sampled`), so every id is judged once in 16 frames; a lost section is found within 16 frames
  instead of in the frame it is first listed. The graph audit (`RenderWorld::audit_graph`) runs every 16th frame in Light (was every 3rd).
- **Full** judges every id every pass and the graph every frame as before; **Off** does no audit work as before.
- Diagnostic switch (no setting): `MC_AUDIT_SAMPLE=off` puts Light back on every id / every 3rd frame, for A/B runs.

Why: with `chunk_audit=off` the render thread's CPU per frame fell by 0.2-0.28 ms at RD 32 / 1080p (emu worker 0.81-0.91 -> 0.61-0.63 ms;
`rt_terrain` 377-474 -> 266-289 us): the judge reads the section table for every listed id, about 3300 ids in each of two passes, and 94 %
of them are graph ghosts that draw nothing. The picture does not depend on the audit (it only reads; a fault only asks for a remesh).

Decisions taken (spec silent):
1. The sample is by id number + frame (not by list position): the list's order changes every frame, an id's number does not.
2. Ghost ids are sampled like the others (a ghost that becomes visible is already in rotation).
3. `Summary::listed` (the audit's counter) now counts the judged ids, so `lost_listed / listed` stays a rate; nothing reads it for logic.
4. The terrain pass has more frame-log spans (`t_vis`, `t_render`, `t_sink`, `t_handles`, `t_wsort`): diagnostics only, no cost with the log off.

5. **Translucent sort** (no setting, same picture, always on; `t_wsort` 0.133 -> 0.039 ms a frame at RD 32): the colour pass sorts its sections on
   squared distances made once per section (same comparator, same stable sort: `the_keyed_far_to_near_sort_is_the_comparator_sort` compares it
   with `sort_by` on ties), and the depth-only twin of the pass reuses the colour pass' order when its list and camera are the same
   (`WSortCache`) instead of sorting again.

Measured (RTX 4060 Ti, 1080p, bench world, 3 interleaved rounds, other agents on the GPU): fps 850 -> 929 at RD 32 (wall 1.176 -> 1.077 ms),
1155 -> 1193 at RD 24, RD 12 / 16 unchanged. The audit sample alone gave +2 % at RD 32; the sort most of the rest.

Not done (listed in the report): ghost compaction in the handle stream (94 % of a frame's listed sections are graph ghosts), a rest of the
audit's cost that `chunk_audit=off` still saves (about 0.1 ms of render-thread CPU at RD 32; not found in the id judge).
