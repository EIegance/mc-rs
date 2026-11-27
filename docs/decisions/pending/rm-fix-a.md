# RM-FIX-A (mc-remote transport: audit rm-audit-1127 H1, H3, M3)

- H1: `Core::recheck` (authorizer, once per `recheck_interval`, clock shared by both threads) now runs in the reader too: on every
  decrypted frame and on every idle read tick. The writer uses one deadline per frame (`write_all_deadline`, `dead_after`
  total), so a trickle reader no longer keeps it alive. Revocation therefore takes at most `recheck_interval` + one 500 ms read
  tick even with a stuck writer.
- H3: `accept_retry(&io::Error) -> Option<Duration>`; `serve` never returns on a per-connection error (log at most once a
  minute via eprintln, wait 20 ms / 100 ms / 1 s on ENFILE-EMFILE-ENOBUFS-ENOMEM). DECISION: on Linux EBADF / EINVAL / ENOTSOCK
  (the listener itself is dead) `serve` still returns `Err`: retrying forever would hide a dead daemon. The audit's second half
  (daemon.rs sets `ctx.restart` when the accept thread ends) is package D, not done here.
- M3, DEVIATION from the audit: no persisted `known.json`. Instead (needs no state dir, so no daemon change): (1) prelude
  deadline 2 s (`Options::prelude_timeout`); (2) handshake permits made by `Acceptor::handle` are evictable: when the pool is
  full, a newcomer from an address holding fewer slots evicts the oldest handshake of an address holding 2+ more (socket shut
  down); a lone address never evicts itself, per-address limits unchanged; (3) when IK message 1 names a paired key, the
  handshake moves to a "claimed" pool of its own (same size and per-address limits, same fair eviction), so strangers cannot
  starve it and a replayed message 1 from 2 addresses cannot hold it either. The old 2-slot known-address reserve is kept.
- Residual: an attacker with 3+ addresses can still evict a legit handshake in the few ms between prelude and message 1.
