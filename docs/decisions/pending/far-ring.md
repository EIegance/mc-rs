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
See the report of the builder run (tests on Azure, PC probe `tools/scripts/far_ring_probe.py`).
