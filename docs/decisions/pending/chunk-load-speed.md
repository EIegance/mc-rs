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
