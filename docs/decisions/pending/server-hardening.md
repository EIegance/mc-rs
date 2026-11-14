# Server hardening (ROBUST-NET core + `server-hardening`), 2026-11-13

From `server-abuse-audit.md`. Core = transport, no gameplay change, no setting. Extension = one switch.

## In core (always on)
- Closing connections (`close_after_flush`) discard what they receive (no `rbuf` growth); a closing connection with bytes left to write is
  dropped 5 s after the close (`CLOSE_DEADLINE`); a client that reads nothing of a non-empty send queue for 30 s is dropped (`WRITE_STALL`).
- Read cap 64 KB per connection per poll; `rbuf` over 256 KB fails the connection (client packets are at most ~33 KB).
- A second `252` (key reply) is "Protocol error" (RSA decrypts once per connection).
- `max-connections-per-ip` (default 32, 0 = off; loopback exempt, because tunnels forward everyone from it) and `login-timeout` (default
  60 s wall clock, 0 = off), both `server.properties` rows on the Server page. Not given an SP switch: the integrated server has no sockets.
- Outbox of a socket player capped at 64 MB inside one tick (`MAX_TICK_OUTBOX`): past it the packets are dropped and the connection closes
  with disconnect.overflow. 64 MB, not 2 MB: a login chunk burst is legitimately several MB in one tick.
- Voice TCP frames (248): 200 per connection per second, the rest dropped unparsed (the relay's own ceiling is 150).
- Update download: at most 16 request threads (`MAX_THREADS`); the rest are answered `Busy` on the spot.

## Behind `server-hardening` (key `server_hardening` / `server-hardening`, World Rules, default ON, NextWorld, SP switch)
- Move packet: `dx2+dy2+dz2 - v2 > 100` is "moved too quickly" (set back; the 1.7 rule, beside vanilla's per-axis min check); `y` outside
  -256..1024 or a non-finite x/z is "Illegal position". The owner of a single-player world stays exempt as in vanilla.
- Block use (packet 15, not face 255): ignored (no answer) when the block is more than 16 blocks from the player or its chunk is not
  loaded; the neighbour's update is skipped when that chunk is not loaded.
- Books (`MC|BEdit`/`MC|BSign`): more than 50 pages refused. Titles (16) and pages (256) were already checked.

## Decisions I made
- Default ON as briefed (the coordinator asks the user).
- "No recompress on every send": not built as a cache. With 50 pages x 256 chars the tag is at most ~13 KB raw, so the gzip in
  `Out::compound` is a few microseconds; the unbounded 1.7 MB books were the cost. A per-stack cache would touch every item packet.
- Rows 11 (move flood = one player tick per packet), 12 (creative spam), 16 (tab completion rate) of the audit are not done: they change
  gameplay timing and were not in this slice. Rows 8, 10, 14, 15, 19 are the P3/P4 packages, untouched.
- Follow-up architecture item: socket I/O still runs on the tick thread (`Listener::poll_until`); moving it to its own thread is the real fix
  for the CPU an unauthenticated socket can still cost per poll.
