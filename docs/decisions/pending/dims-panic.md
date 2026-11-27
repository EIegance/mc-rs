# DIMS-PANIC (mesh-ahead panics after a death in the Nether)

Cause: `MeshAhead` (perf layer) keeps a `ColumnCache` of column copies keyed by chunk position only, and queued/finished jobs. A dimension change
(`Event::Respawn` with another dimension) replaced the world, the mesh queue and the renderer, but not the mesh-ahead state. The overworld's first
guesses reused the Nether's column copies (same positions, sections without sky light arrays) while the job's env said `has_sky = true`:
`Section::get_sky_light` -> "NullPointerException" on every mesh-ahead worker. (The env itself was already captured at submit time with the job;
`take` also refuses a result whose copy does not match the live world, so no bad mesh was ever used, only the panics.)

Fix:
1. `Game::drop_mesh_jobs()` at the dimension change: `MeshAhead::clear()` (jobs + column cache) and the deferred picks.
2. `ColumnCache::column` reuses a copy only when its revision equals the live column's (the chunk map gives every inserted chunk its own epoch).
3. Backstop `block_renderer::sky_of`: a section without sky array in a world with sky reads dark and logs once (a valid 1.6.4 world never has it, so
   output for valid data is unchanged).

Paths: every dimension change (portal, death respawn, /tp across dimensions, End exit, the Deep) reaches the client as `Event::Respawn`, so the one
hook covers them; `instant dimension travel` only decides the loading screen (`r.travelling`), not the world swap. A login builds a new `Game`.

Decision: the backstop reads 0 (dark) instead of panicking; kept because a mesh worker panic floods the log and loses the section's mesh.
