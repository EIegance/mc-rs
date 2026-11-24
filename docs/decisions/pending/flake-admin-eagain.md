# FLAKE-ADMIN-EAGAIN

Cause: `AdminClient` (mc-worldgen-config/src/admin.rs) set a 20 s socket read timeout and every read error was an `io` AdminError. On
Linux a read timeout is `WouldBlock` (os error 11), so a server that took > 20 s to answer (`activate` saves every loaded chunk
first, slow on a loaded VM disk) failed the call with "Resource temporarily unavailable". The same client is the World Studio's and
the Server Manager's, so a busy host hit the same thing.

Fix: the socket wakes every 1 s (tick); `read_line_retrying` / `read_exact_retrying` / `write_all_retrying` treat
WouldBlock / TimedOut / Interrupted as "not yet", keep the bytes already read, and give up only after a per-request patience
(`REPLY_PATIENCE` 120 s, `set_reply_patience`), with an `io` error saying the server did not answer. The server's hello read keeps the
plain `read_line_limited` (a silent connection must still be dropped). No protocol change.

Decision: 120 s patience (was 20 s); a timeout still ends the connection (a late answer would be out of step) with code `io`, which
World Studio already shows as "lost the connection".

Not reproduced: 30x of the test under a concurrent build on ovh passed before the fix (the stall needs a slow disk); the unit tests
inject WouldBlock / TimedOut / Interrupted and a server slower than the tick.
