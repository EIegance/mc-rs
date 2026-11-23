# lod-mem-e: server LOD asks follow the player (M4, M5, M11)

Code-only slice, not compiled or run (build VM saturated); a later batch compiles.

- **Protocol: no version bump.** `Unwant` is a new client-to-server message kind (8) inside VERSION 7. An older server ignores it (decode -> None) and
  answers the asks as before; an older client never sends it. Nobody is cut off. `mc_update::COMPAT` NOT bumped (the brief limits the files; an older
  client keeps working, it only lacks the cancel): the coordinator may bump it if it wants old clients prompted.
- **Client (`lod_remote.rs`, plus ~10 lines in `lod_client.rs::remote_tick`, outside the brief's file list but the only place that knows the plan):**
  every 4 ticks the whole unanswered plan is ordered by the view's own `order_seed_asks` (class, cone, coarse first, behind, distance) and given to
  `Session::round`: asks outside the first `KEEP` (192) of that order are dropped and sent as `Unwant`, the free room (IN_FLIGHT 96) goes to the first
  nodes not asked. Nodes answered in the last 3 s are not asked again (the view lists them until the cache took the answer in).
- **Server priority:** reads start coarse level first, then the nearest to the player's chunk now (not FIFO). The view's visibility class is not
  known to the server; with the client's cancel the difference is small. A not-ready node (import busy) is retried 10 ticks later and does not block
  the others; at most 64 readiness checks a tick.
- **Unwant on the server:** drops the node from queue, queued set and the unsent outbox; a read already under way is dropped when it finishes.
- **M5:** `node_ready` uses a `(rx, rz)` HashSet rebuilt with the file list (identical result to the scan; test compares).
- **M11:** `held` (and `dirty`) pruned every 200 ticks to nodes whose nearest edge is within the player's LOD distance + 16 chunks. Safe because the
  client drops its answer for a node that leaves its plan and asks again (with its version) when it returns.
