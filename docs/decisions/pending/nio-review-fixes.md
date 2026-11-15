# NIO review fixes (builder notes, 2026-11-14)

Source: `U:/mcwt/reports/nio-review.md` (NIO-1/2/3/5). Code: `crates/mc-server/src/netio/{threaded,mod}.rs`.

- **HIGH (Windows stream corruption)**: no socket write timeout any more, on any platform. The writer sends pieces of at most 16 KB with a blocking `write`;
  every error, including `TimedOut` / `WouldBlock`, ends the connection (a timed-out send may have sent part of the buffer: Windows documents the state as
  indeterminate), only `Interrupted` is retried. Stall / overflow / close deadline are judged by the **tick** from `Shared::writing_for()` (time inside the
  current send call): >= `write-stall` (30 s) = "the client stopped reading", >= 20 ms with more than 2 MB queued = "disconnect.overflow" (the writer checks the
  same after each piece). The tick kicks by `abort` -> `shutdown(Both)` + `CancelIoEx` (Windows). Test: `a_send_that_timed_out_after_a_partial_send_is_never_repeated`. The reader's wake-up (`CancelIoEx`) fails with WSAEINTR 10004 (std: `Uncategorized`, not `Interrupted`) or 995; on Windows both count as a timeout (`is_timeout_code`, test `a_cancelled_read_is_a_timeout_on_windows_only`). The sweeper ends only when the listener is stopped, nothing is dying and no connection thread is left (a connection dropped at the crash path is still woken at its `kill_at`).
- **Windows reader**: `SO_RCVTIMEO` only off Windows. On Windows the reader blocks without a timeout, publishes a deadline (30 s idle / 1.5 s partial ping) and the
  tick wakes it with `CancelIoEx` (extern "system" kernel32, no new dependency). Checked with Python/ctypes on the user's PC: `shutdown(RD/RDWR)` does NOT wake a
  blocked `recv` on Windows, `CancelIoEx` on a duplicated handle does (recv returns WSAEINTR, socket stays usable). The Windows-only code is untested at runtime in the
  VM tests (cross-compile checked only).
- **Dying connections**: a connection the tick lets go of goes to a sweeper thread (`net sweep`) that shuts its socket down when the flush time is up (or at once
  when only the reader is left): a writer blocked on a non-reading peer or a Windows reader cannot outlive the connection.
- **MED**: rows `max-pending-logins` (default 256) and `max-pending-per-ip` (default 16), Server page, dedicated only (like the sibling `max-connections-per-ip`;
  the LAN host uses the defaults: the World pages have no room for two more SP rows, and a LAN host is not a public server). 0 = no cap, loopback exempt. Both
  transports apply them (inline counts connections in the login state). IPv6 counts by its /64 (one host or subscriber owns a /64), IPv4-mapped as IPv4. The
  per-address default (16) is above the old hard-coded 4 so a NAT / classroom logging in together is not refused; slots are freed by login or `login-timeout`.
- LOW 3: the tick reads the writer's verdict before draining the reader's EOF (log says overflow / stopped reading). LOW 4: EOF / IO error no longer `abort`s, the
  writer's DROP_FLUSH writes what it holds. LOW 5: accept loop under `catch_unwind`, logged and restarted. LOW 6: the stop self-connect tries the bound family
  first (`::1` for `::`), then the other. LOW 7: I/O stacks 512 KB (was 128 KB; only touched pages are committed); no deep-NBT test added. LOW 8: covered by
  CancelIoEx / the sweeper. LOW 9: the gain is the worst tick (-48 % at 100 bots), not instructions; the setting hint says so.
- COMPAT: not bumped (no packet or format change).

- **INTEG note (2026-11-14), no SP rows for `max-pending-logins` / `max-pending-per-ip`**: kept dedicated-only, like the siblings `max-connections-per-ip` and
  `login-timeout` (server-hardening.md). They are transport flood caps for a public listener; the LAN host's `Listener` already starts with the same defaults
  (256 / 16, loopback exempt) as the registry rows, so a single-player switch would change nothing but add two rows to full pages. Add SP rows for all four together if wanted.
