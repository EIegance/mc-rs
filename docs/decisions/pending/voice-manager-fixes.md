# voice-manager-fixes (audit voice-manager-audit-1125, S1-S8)

- S1 group password lock: wrong tries are keyed by (remote IP string, lower-case group name); tries at names no group has are keyed by (IP, "")
  and lock every join of that IP. 5 wrong tries lock 30 s; every further wrong try after the lock doubles it (max 64 min); a streak is forgotten
  10 min after its lock ended; a right password clears the (IP, group) key. The table is capped at 4096 streaks (quietest dropped). Disconnect no
  longer clears it. The integrated server's owner (no address) is the key "local". IPv6 addresses are keyed whole (not by /64): a /64 holder can
  still spread tries over addresses; left as is.
- S2 "Clear old updates": keeps the CURRENT build and the one built before it (the next entry of the list, newest first by build time), never the
  newest number. With no current build among the listed ones it falls back to the old rule (newest number, made current). `StoreClear` got
  `previous`. The client-update bundle clear (`client_update.rs`) still keeps the newest by number (not in the audit).
- S4: folders starting with `.` are not versions (list, set_current).
- S5: `Store` has a shared busy flag; publish, set_current, prune and clear_old claim it and are refused ("A publish or clean-up is running")
  while another holds it; the UI also disables "Make current" and the Clear dialog's "Delete" while a publish task runs.
- S6: `collect_garbage` stops when a version folder's manifest exists but cannot be read or parsed (a folder with no manifest and `.tmp-`/`.old-`
  leftovers are skipped). Side effect: a corrupt version folder blocks blob clean-up until it is removed by hand.
- S3: blobs / `.part` files in `.staging/blobs` that the current plan does not name are deleted before the free-space check.
- S7: the voice thread runs under `supervise` (catch_unwind, state cleared, restarted up to 3 times with 1 s waits, then voice stays off); the
  bridge's TCP frames are taken out before parsing (no parse under the BRIDGE lock); the `expect("a decoder")` is a dropped voice instead.
- S8: an open microphone that delivers no samples for 2 s is treated as dead (reopened with the usual backoff); the 2 s grace starts when the
  open returns.
- No packet or format change, so no `COMPAT` bump.
