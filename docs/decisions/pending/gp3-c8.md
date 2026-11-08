# D-pending: GP-3 C8 - parallel entity prepare (`entity_parallel`)

Spec: `docs/extensions/perf/ROADMAP.md` C8, `GPU-PLAN.md` GP-3. Code: `crates/client/src/entity_par.rs` + `entity_par/pool.rs`, `render-vk/src/emu/thread.rs` (`SideRec`),
`entity_render::render_entity_ec` (the one renderer over a game context or a worker's recording).

**What it does.** Worker threads run the unchanged renderer of a plain mob (`render_entity_ec`) while the emulator records the commands the thread makes into a
`SideRec` (the queue's own entry bytes) instead of queueing them; the frame's thread queues the recordings in the order the entities are drawn, doing at the
recorded marks what only it can (texture binds, which may load the texture; the flight recorder's entity record). The emulator's worker sees the same commands
in the same order, so the frame is the same bytes. Setting `entity_parallel` (Performance > Optimisations, default **on**, Live; `MC_ENTITY_PAR=0|1`); needs
the Vulkan renderer with `emu_thread` + the native entity path, else every entity is drawn as before. Pool: cores/2 threads (1..4, none under 4 cores;
`MC_ENTITY_PAR_THREADS`), used from a frame that follows one with 6+ eligible mobs (`MC_ENTITY_PAR_MIN`).

**What stays on the frame's thread, and why.**
- The culling verdicts (`Query::verdict`): the proof budget (`exact_left`), the group proofs and the memo make an answer depend on the order of the questions.
- Light at the entity (`dyn_lights` frame state is thread-local), the flight recorder, texture binds, the replay, `taau::note_entity`.
- Every entity the workers may not draw (`entity_par::eligible`): kinds with a shared `Random` (enderman), `GL_NORMALIZE` left on (slimes), animation tracks (horse),
  boss bars, players, items, vehicles, anything riding / leashed / named / on fire / with stuck arrows (`skip_safe` says which renderers leave nothing a later draw
  reads: a draw that is not made on the frame's thread changes nothing the next draw sees), and mobs that hold something or wear a helmet block (drawn as items with
  the game's context: **a skeleton with its bow is drawn by the frame's thread**; a later slice can mark the item draw like a bind).
- Anything a worker's renderer needs the game for (a mesh to compile at its first use, a read of GL state, the game context) stops its recording by an unwind
  (`SideAbort`); the entity is then drawn by the frame's thread in its place, and a job no worker has started by the time it is its turn is taken back.

**Decisions.** (1) Default on: the picture gate `MC_GFX_DIFF=entity_parallel` (tools/scripts/entity_par_diff.py) is byte-identical over every scene tried
(`docs/extensions/perf/ROADMAP.md` C8 result). (2) The shared mesh table (`SHARED_LISTS`) is one table for all threads; a part's mesh is still made by the frame's thread only.
(3) Workers have their own models (thread-local `Renderers`): sound because a skip-safe renderer sets every pose from the entity.
(4) `emu_tag` has a per-thread tag for workers so the profile's global tag is not moved.
Open: held items / helmet blocks on a worker (skeletons with bows) via a mark; the cull verdicts are the biggest serial part left (~40 % of a mob's main cost).
