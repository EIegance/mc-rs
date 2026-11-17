# rd80-mem-1 (memory slice M0 + M1, 2026-11-17)
- Kept: M0 (MC_MEMSTAT bytes per structure, far vs real, ws / private / live heap, far vs near re-sort job counts) and M1 Win B
  (a far column's sections keep no `FaceMasks` in `occ` and a `SectionVis` without `comps`). Measured -0.57 GB live heap, -0.6 to -0.7 GB working set at RD 80 (far80d).
- Shelved: Win C (no CPU sort source for far sections). A flight (farfast80d) sends ~125,000 re-sort jobs for far sections in 3000 ticks (30,000 near):
  re-meshing instead would be far costlier. Far sort sources are ~190 MB; only a smaller source format would save it (not done).
- Decision: "far" = the client's `FarSet::is_far` at the time the mesh is integrated, no distance margin. Reason: far chunks hold no entities or block entities,
  and every proof ray runs between the camera and an entity inside the real square (convex), so it never crosses a far section. A box that straddles a far
  section gets a conservative answer (no faces: drawn; stripped comps: every cell of a reached component counts as reached).
- Demoted columns (real -> far) keep their old masks until the next remesh (measured: 3k sections, 7 MB after a flight): not swept.
- The vk graph audit skips stripped sections and counts them as blocking, so it cannot blame the graph for the missing faces.
- `MC_FAR_KEEP_CULL=1` restores the old behaviour (the A side of the A/B). No registry setting: nothing vanilla or visible changes (picture identical, memory only).
- Tools: `MC_CROSS_EXTRA_FEATURES` in cross_build.py (client/memstat build), `rd80_mem_ab.py` (A/B driver, same exe, env switch).
