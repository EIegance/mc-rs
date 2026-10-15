## D-pending: a scene pins the render ticks from the start (the `nv_day` flake was the torch flicker, not the layer)

**What.** `main.rs` calls `Game::pin_render_ticks(s.anim)` right after `Game::new` for a `--scene` run (before the first
tick), not only in each rendered frame. `pin_render_ticks` sets `anim_pinned`, which `tick_light_map` (torch flicker),
the atlas animation tick and the table-book tick respect.

**Why.** PERF.md 13.4 saw `nv_day` with the performance layer at 0.061 % / 1.240 % (blue channel off by one) in 2-3 of 8
renders. The cause is not a worker thread and not the layer: the scene's meshes are bit-identical in every run (hash of
every section's vertex data over 16 runs, bad runs included). What differs is the lightmap. A scene pinned its render
ticks (`anim_pinned`) only inside the first rendered frame, but the timer can run ticks before that frame (after a slow
load it catches up, up to 10 per frame). `Game::tick_light_map` steps the torch flicker with `Math.random()` while
`anim_pinned` is false (`DBG` trace: 2-9 flicker steps before the first frame, flicker up to +-0.4), and the pinned frame
then uses that flicker (`flicker * 0.1 + 1.5` in `light_map`): a one-level change in a few pixels (blue first, near a
rounding boundary). The layer only changes the odds (threads competing for the CPU during load make a long first frame
more likely): the layer build with `MC_PERF_LAYER=0` also failed (4 of 16) under CPU load. The default build was 10/10
clean only because an idle machine runs no tick before the first frame.

**Alternatives.** Resetting the flicker to 0 when pinning (hides the ticks that already ran: the atlas animation and
table books would still have ticked); removing the pre-frame ticks (a timer change for every run).

**Evidence.** With 12 busy-loop processes on 32 threads: before, 12-20 of 30 layer renders bad (flicker steps in every
bad run, none in the clean ones except tiny flickers); after, layer 30/30, `MC_PERF_LAYER=0` 20/20, layer without load
12/12 at 0.000 %. Mesh digests identical in all runs before the fix.
