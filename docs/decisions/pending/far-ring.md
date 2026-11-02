# far-ring (SRV-RD: saved chunks past the view distance, never ticked)

Idea from the Horizon research (row 7); no code taken. Our client + server only. `mc_update::COMPAT` 5 -> 6.

## What it is
- Server: `max-lod-render-distance` (server.properties, 0..80, default 0 = off = vanilla; Server Manager row existed). Past `view-distance`, up to
  min(that, the client's render distance), a Rust client is sent the chunks the save holds. `crates/mc-server/src/far_ring.rs`.
- Channel `MCRS|Far` v1 (`mc_net::far_ring`): client -> server its render distance (after login, when it changes); server -> client "the chunks of the
  bulk packets that follow are far" and "these loaded chunks left the real view and stay as far". The chunk data is the ordinary bulk chunk packet (one chunk
  per packet, compressed on the reader thread); unload is the vanilla unload packet.
- Reads on 2 threads (1 in single player) through `mc_core::far_read::FarReader` (region files on disk, read-only, header cached 3 s). Never a `World`
  chunk, never ticked, never generated: a chunk the save lacks is skipped and looked for again after 30 s.
- Lowest priority: only on ticks when the player has no real chunk waiting or sent; same budget as real chunks (fixed `chunk-send-rate` or the HZ-2
  pacer, which counts far chunks in its batches). Nearest first (circle, not square).
- Brake (`mc_net::far_ring::Brake`): tick mean (about 20 ticks) over 38 ms pulls the allowed radius in one eighth per 10 ticks, down to nothing past the
  view; under 28 ms it lets out one eighth per 60 ticks. Chunks already sent stay; only new reads stop.
- Client (`net_client/far.rs`): far chunks are ordinary loaded chunks (meshed, culled, drawn); a set remembers which are far. A real chunk packet for the same
  position replaces the far one. The client drops far chunks beyond render distance + 1 (every 20 ticks) as well as obeying the server's unloads.
- Single player: the integrated server runs the ring with max 32 whenever the client setting is on; with the Vulkan slider the integrated view distance
  already equals the render distance (the ring is empty), so it matters for GL (render distance 16 > view 10) and for `MC_INTEGRATED_VIEW`.
- Client setting `far_chunks` (Performance > Chunk Loading, default on, NextWorld, env `MC_FAR_CHUNKS`): off = the channel is not listed (no far chunks on any
  server) and the integrated server runs no ring.

## Decisions I made (change freely)
- Client switch exists ("Far Chunks", default on), because the integrated server needs a user-visible switch (rule 3) and it also lets a user opt out on a
  metered link. `max-lod-render-distance` alone gates a dedicated server.
- Block updates in the ring are NOT sent. Refresh: every 100 ticks the server looks at the region-header save time of 32 sent chunks (round robin) and sends a
  chunk again when its save time changed (so a changed far chunk shows within a few minutes of the world saving it; the world saves every 45 s). A chunk that
  left the real view ("demoted") keeps what the client had (the freshest copy) and is not refreshed until it re-enters the view.
- Tile entities (signs, chests), entities and band sections (WG-D5 512-high worlds, `Chunk::ext`) are not sent for far chunks: far terrain is the vanilla
  0..256 blocks, no signs/chests/banners. Sending tile entities from the NBT is possible later (the reader drops them now: `load_nbt_view_only`).
- The ring reads the files on disk, which lag the running server (written at saves). A chunk loaded in memory but not yet saved is read as the older disk copy
  or skipped (absent); a chunk leaving the view is demoted precisely so the client's newer copy is not replaced by an older disk read.
- Fog/draw distance: no change; `fog_far` already uses the client's render distance (P8-5) and the window is the render distance.
- Brake thresholds 38 / 28 ms and the step sizes are guesses; the dedicated server feeds them with the work time of `Server::tick` only.
- `tickstat` now prints p99 too (the probe needs it).

## Evidence
Tests (Azure, release): `mc_server::far_ring_tests` (ring = the shell past the view up to min(max, render distance), data == the save's bytes, never in the
`World` / nothing written to the save / absent chunks skipped, off = no marker + no read + no thread, brake, demote vs unload when walking 6 chunks, real chunk
replaces a far one, shrinking render distance unloads, dimension reset drops late reads, no storage = no ring, changed save time = resend), `mc_net::far_ring`
(codec, ring geometry, brake), `client net_client::far` (far set, demote, trim beyond render distance + 1).
PC probe `tools/scripts/far_ring_probe.py` (RTX 4060 Ti, Vulkan, `mc_serve` on 127.0.0.1 with view-distance 10, an explored 81 x 81 chunk world, the player
standing at the origin, `max-lod-render-distance=40`; 2 runs each, the numbers are the mean of the two; "first 20 s" = the 10 tickstat windows after the join,
which hold the fill):

| client render distance | ring | columns | all columns in after | server tick mean, first 20 s (idle run mean) | server tick p99 | client after the fill |
|---|---|---|---|---|---|---|
| 16 | off | 529 | 1.6 s | 1.20 ms (0.80) | 15 ms | 1460 fps, p99 1.6 ms |
| 16 | on | 1089 | 3.8 s | 1.23 ms (0.78) | 11-15 ms | 1210 fps, p99 2.0 ms |
| 24 | off | 529 | 1.6 s | 1.14 ms (0.73) | 13-14 ms | 1460 fps, p99 1.6 ms |
| 24 | on | 2401 | 6.4 s | 1.43 ms (0.87) | 14 ms | 590 fps, p99 2.8 ms |
| 32 | off | 529 | 1.6 s | 1.16 ms (0.74) | 14 ms | 1440 fps, p99 1.7 ms |
| 32 | on | 4225 | 10.6 s | 1.69 ms (0.95) | 15-25 ms | 342 fps, p99 4.0 ms |

The ring costs the tick thread about 0.1-0.5 ms a tick while it fills and nothing after (the p99 is the join itself, the same with the ring off). The client cost
is the extra terrain it draws (the same as a render distance of 32 on an integrated server: 228 fps in `vk-rd-render-distance.md`). The ring fills at about 240
chunks a second (12 a tick: `chunk-send-rate` 12, the pacer is idle). Screenshots (render distance 24, view 10, looking east from y 125):
`U:/mcwt/reports/far-ring-a6a16241-rd24-on.png` (terrain, forest and sea out to 24 chunks) and `far-ring-a6a16241-rd24-off.png` (the terrain ends at about 10 chunks).
The metric counts only columns inside the render-distance window (a dirty mark on a column beyond it is not an arrival).
