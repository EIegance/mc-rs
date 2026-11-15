# Client session audit 1115 (fixes)

- #1: the client-built cache (server without LOD service) is wiped once per connection (Game flag `lod_wiped`; a Game is made per connection),
  not on every LOD client start. The wipe runs on the open thread after the old close ended. Kept: another world on the same address
  must not inherit an earlier connection's chunks (the old rule), so "never deleted" means across restarts within a connection.
- #2: `LodIngest::open_in_background` (claims the root, waits the close, wipes, opens); the game polls a `LodOpening` each tick; the sync
  `start`/`start_remote` are test-only now. A dimension change drops a pending opening (the thread ends that ingest itself).
- #3: `answered` is pruned to the plan's nodes (plus nodes landed after the plan started) in `apply_plan`; a node coming back is asked again
  (server answers Same). Chosen over eviction notes from the store (no plumbing); costs one ask per node re-entering the plan.
- #4: only the quad arenas are released (trailing idle ones, when no section is left, retired via `Device::retire`). The side buffer, tile
  array and staging stay (not done).
- #5: LodView and TintWorker drop on a `lod-view-close` thread (`OffThread`).
- #6: TAAU history freed after 120 frames without a TAAU frame (`TAAU_IDLE_FRAMES`).
- #7 skipped (resident_count on worktree-agent-a9029824bcadcc439).
- #8: beacon / beam maps pruned lazily (identical behaviour), horse tracks dropped after 60 s unseen, `loop_started` removed in `stop_entity`.
  Not cleared on world switch (no hook); no tests for the sound / render thread-locals.
- Tests of lod_render (OffThread, answered pruning) only build with `--features client/vulkan`.
