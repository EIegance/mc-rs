# chunk-load-speed (user playtest 2026-10-31: "rendering chunks is very slow, even in single player")

## What was measured (PC, integrated server, view 12, 625 columns, default options, `tools/scripts/chunk_load_probe.py`)
- The client keeps up: a chunk's visible sections are meshed within a few frames of its arrival; the frustum / graph / region culling is
  not in the way (the queue is not filtered by it; `cullChunks` only sets the sort flag).
- The columns arrive at exactly **100 a second** (5 a tick, `ServerPlayerEntity.onUpdate`): 625 columns = 6.25 s, whatever the client does.
  The picture is complete 0.5-1.5 s after the last arrival (the fill gate holds the sections outside the view until the arrivals stop).
- With the gate each section is compiled 2.6 times in a fill (a neighbour's arrival marks its border): the mesher ran at 3000-4800
  sections a second, i.e. saturated, at only 100 columns a second. A faster server would just have moved the bottleneck to the client.

## Changes
1. `chunk_send_rate` / `chunk-send-rate` (Gameplay page, server.properties, default 12, 5-40, NextWorld, needs the performance layer; with it
   off the server sends vanilla's 5). The chunks are the same, more of them go in a tick. `Net.chunk_send_rate` is 5 for a bare `Net`
   (all tests); the integrated host (`IntegratedConfig.setup`) and `mc_serve` set it from the setting.
2. Ring rule in the fill gate (`MeshQueue::release_held`): while chunks arrive, a held section also waits for the 8 columns round its own (or
   for the columns beyond the radius the server was seen to send); once the arrivals stop / after 3 s / within 16 blocks it goes at once.
   Only the first compile of a section moves; the picture once loaded is the same.

## Decisions I made (change freely)
- Default 12 per tick (240 columns/s: view 12 in 2.6 s; about what the client's mesher sustains once the ring rule removes the re-compiles;
  bandwidth about 3x vanilla's: 16 -> 48 Mbit/s peak during a fill). A server on a thin uplink should set `chunk-send-rate=5`.
- Not touched: the gate's "visible before invisible" rule (`fill_order=vanilla` stays the default). With a fill of 2-3 s it costs ~0.3 s;
  `Chunk Fill: Fastest` turns the gate (and the ring rule) off.
- No `COMPAT` bump: no packet or format changed (a bulk packet holds more chunks; the client reads any count).
- No client build was possible on the PC (no cargo there), so the "after" client timings are a model (`mesh_queue` sim test) plus the
  server-side packet counts, not a measured join.

## Measured (PC, v0.6.25, Vulkan, view 12, median of 3; `chunk_load_probe.py`, logs U:/mcwt/chunkload-a74bebaa4573660ce)
- Send rate works: last column in after 6.5 / 2.9 / 1.6 s at 5 / 12 / 24 (view complete 6.8 / 3.2 / 1.9 s). Dedicated on 127.0.0.1 = integrated (+-0.1 s); GL within 0.5 s of Vulkan.
- **Bottleneck now: the mesh budget, not the mesher.** Max FPS absent = Unlimited = `chunk_mode` 0: one `compileChunks` call (one far section) per frame (picks == frames, 1.2-1.8k/s here).
  Everything behind the camera is meshed 6.2 s after the join at rate 12 (far east 9.8 s), 3 s after the last arrival. MC_PERF_WORKERS 4/8/16, 480p/1080p, `fpsLimit`: no change. Speed = fps (300 fps = 10k sections in 30 s).
- Capped, the budget is vanilla's `previous frame end + 8.3 ms`: Max FPS 144 meshes ~10k sections/s (all done 3.0-3.4 s = last arrival + 0.5 s, 1.0-1.1 compiles/section);
  Max FPS 60 has spent it already: 1 call a frame, ~90 sections/s, fill not done after 20 s, a turn at 3 s shows 95 % holes.
- Ring rule: at rate 5 the 3 s hold binds (75 % of held wait exactly 3.0 s); at 12 it never does. Compiles/section 1.00 spawn, 1.14 far east (~900 re-dirty arrivals).
- Frame spikes: none over 33 ms (first frames 25-28 ms; fill p99 2-10 ms). Turn 3 s after arrival: 35 % meshed at +0.1 s, complete after 0.77 s (3.6 s at rate 5, 0.4 s at 24).
- **Proposed fix (not done):** while `dirty + held` > 64 (a fill) `update_chunks` uses deadline `frame start + 6 ms` whatever Max FPS says (Unlimited and caps under 120 too), at least one call.
  Mesh-ahead makes a call ~0.1 ms, so ~50 sections a frame: all done ~ last arrival + 0.5 s at any frame rate; frames cost ~8 ms only while filling. Rate 24 then buys ~1 s more; 12 stays right.

## Fill budget (this slice; the proposed fix above, done)
- `fill_budget` in `crates/client/src/game.rs`: while a fill runs (dirty + held > 64, latched until the queue is empty, so the tail does not
  fall back to 1 call a frame) `update_chunks`' deadline is `max(vanilla deadline, now + 6 ms)`, Unlimited and capped alike (Vulkan and GL: the same
  `Game` loop). `compile_dirty` keeps taking `take_next` calls (visible-first order, ring rule unchanged) until it, so ~50-60 sections a frame with
  meshes made ahead (~0.1 ms a call); `MeshAhead::depth` grows with the picks, so the workers stay fed. With <= 64 waiting and no latch: the vanilla
  deadline, zero cost. No setting (loading speed only; the order of picks is the same).
- Not fps-independent in absolute terms: the budget is a constant 6 ms a frame, so sections/s = ~60 x fps (30 fps: ~1.8k/s, 200 fps: ~12k/s), up from
  1 x fps. A 30 fps iGPU fills 10k sections in ~5 s instead of minutes. A larger budget at low fps would break the 33 ms frame; change `BUDGET_MS`.
- Unit tests (`fill_budget::tests`, virtual-time frame loop). Real PC timing: run `chunk_load_probe.py` after a build.
