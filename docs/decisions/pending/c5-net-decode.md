# C5 - client packet decode on a thread (net_decode_thread)

Decisions (builder, 2026-11-06):
- Setting `net_decode_thread` (Performance > Optimisations, default on, NextWorld, env `MC_NET_DECODE_THREAD`). Off = the decoder runs on the
  main thread and packets are kept as bytes and read again where they are applied (the pre-C5 behaviour, no typed hand-off).
- Design: the connection reads the socket/pipe on the main thread (cheap, non-blocking) and gives the bytes to a `net-decode` thread that
  decrypts, frames, parses into typed packets (`Packet: Any + Send`, `Raw::parse` takes the typed value out once) and cuts chunk packets by
  header. `fetch` waits for every batch given so far, so a tick sees exactly the packets that were read before it (same tick as before).
  Chunk packets still go to `ChunkDecoder` from the main thread at fetch time with the world's `Env` (order and env unchanged).
- Keep-alives are answered from the decoder's batches (frame loop: non-blocking, so a reply can come one frame later than before; at the
  tick: waited for) and no longer reach the queue; `packets_in[0]` therefore never counts them.
- Typed packets drop their bytes (saves a copy and a cache-cold hand-off): every `apply` arm parses its packet once (checked); a second
  `parse` of a typed `Raw` panics with a clear message.
- Flight recorder: new columns `net_app` (apply loop time inside `net`) and `net_dec` (decoder thread time of the batches taken in the
  frame, not main-thread time). Packet dumps are made on the decoder thread only when the recorder is on.
- Dense entity table (C5 b) NOT done: `Entities.map` is used by ~96 sites incl. renderers (another agent is editing entity render culling).
  Done: the per-tick `boxes` / `ids` vectors are reused (`Entities.tick_boxes`, `tick_ids`).
- No COMPAT bump (no packet or format change).
