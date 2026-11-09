# D-pending: GP-3 C8 - parallel entity prepare (`entity_parallel`)

Spec: `docs/extensions/perf/ROADMAP.md` C8, `GPU-PLAN.md` GP-3. Code: `crates/client/src/entity_par.rs` + `entity_par/pool.rs`, `render-vk/src/emu/thread.rs` (`SideRec`),
`entity_render::render_entity_ec` (the one renderer, over the game's context or a worker's recording).

**What it does.** 2 worker threads run the unchanged renderer of a plain mob while the emulator records the commands the thread makes into a `SideRec` (the
queue's own entry bytes) instead of queueing them; the frame's thread queues the recordings in the drawing order as they finish, doing at the recorded marks what only
it can (texture binds, which may load the texture; the flight record; the item a mob holds). The emulator's worker sees the same commands in the same order: same bytes.
Setting `entity_parallel` (Performance > Optimisations, default **off** (coordinator 2026-11-08: default off until the emulator-thread bottleneck is gone; revisit after CULL-ASYNC / GP-3 E-2), Live; `MC_ENTITY_PAR=0|1`). Needs the Vulkan renderer with `emu_thread` and the native entity path,
else every entity is drawn as before. No pool under 8 logical cores (`MC_ENTITY_PAR_THREADS`); used from a frame after one with 6+ eligible mobs (`MC_ENTITY_PAR_MIN`).

**Stays on the frame's thread, and why.**
- The culling verdicts (`Query::verdict`): the proof budget, the group proofs and the memo make an answer depend on the order of the questions (~40 % of a mob's main cost).
- The light at the entity (`dyn_lights` frame state is thread-local), the flight recorder, texture binds, the replay, `taau::note_entity`.
- Every entity `entity_par::eligible` refuses: enderman (shared `Random`), slimes (`GL_NORMALIZE`), horse (animation tracks), bosses, players, items, vehicles, anything
  riding / leashed / named / burning / with stuck arrows (`skip_safe`: a draw that is not made on the frame's thread changes nothing the next draw sees), a skull helmet,
  mooshroom / witch / snow golem (items drawn with the game's context inside the renderer).
- Whatever a worker's renderer needs the game for (a mesh to compile at its first use, a GL read, the game context) stops its recording by an unwind (`SideAbort`):
  the entity is drawn by the frame's thread in its place; so is a job no worker has started when its turn comes.

**Decisions.** (1) Was planned default on (now off, see above): the picture is byte-identical (gate `entity_par_diff.py`: 5 scenes x 60 cameras, 3 445 recordings) and the frame thread's CPU drops
(user's identical-perf rule). But on this PC the frame time is the emulator thread's and rose ~0-8 % (workers on hyper-threading siblings): your call whether it stays on.
(1b) On the GCP VM (16 vCPU at load 70, lavapipe: no spare cores) the farm's `entities` span got WORSE (1.7 -> 2.3-2.4 ms, `farm_repro.py vm2*`): workers that do not
get a core stall the frame's thread. A guard now switches the workers off for 240 frames after 3 frames in a row that waited > 150 us for them (`STRIKES` / `COOLDOWN`);
the VM number above is with it. A machine whose cores are busy is the case to watch; turn `entity_parallel` off there.
(2) 2 workers, 8+ logical cores: 4 workers were slower than 2 on the frame's thread (-36 % vs -39 % entities ms) and on the emulator's. (3) One mesh table
(`SHARED_LISTS`) for all threads; meshes are still made by the frame's thread only. (4) Workers pose their own models (thread-local `Renderers`): sound because a skip-safe
renderer sets every pose from the entity. (5) `emu_tag` has a per-thread tag so workers do not move the profile's global one. (6) `Game::raw_brightness` is now
`entity_par::raw_brightness_in` (one function for both threads).
Open: the verdicts; first-use mesh compiles make the first frame of each kind serial; a GPU-side pose (GP-3 E-2) is a separate, not byte-equal slice.
