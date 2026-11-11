# Robustness audit fixes (C1, H1-H4) - decisions and what is left

Fixed on branch worktree-agent-a8e631f41cd7eae3b (no setting: safety limits; valid clients unchanged; no COMPAT bump, no wire change).

## Decisions
- **C1.** `nbt::read_compressed_net` (used by `In::compound`, so every client item / book) sets a thread-local budget: 2 MB decoded
  (each element 96 bytes, strings 2 bytes per unit, arrays by payload, charged before the read) and depth 64 (files keep 512 and no
  budget). A list of END tags is charged per element, so the 16M claim stops after about 22k. The login state no longer parses ids it does
  not handle (`LOGIN_IDS`): any other id is "Protocol error" at once (vanilla sends the same text after parsing).
- **H1.** `MAX_PENDING_SEND` = 2 MiB, measured on the bytes still unwritten after the socket write (not at enqueue like vanilla), so a
  burst a reading client takes at once never counts; over it the connection is closed ("disconnect.overflow", logged). The write loop now
  drains the buffer once per poll instead of per partial write. If Auto chunk pace / LOD / far ring ever need more on slow links,
  raise the constant.
- **H2.** Per-player queue limit 4096 packets or 1 MiB -> kick "disconnect.overflow" (socket connections only; the integrated server's
  memory pipe is not limited). `handler_tick` moves packets instead of cloning them.
- **H3.** `MCRS|Lod`: at most 16 Want messages per player per tick (counted before decoding, the rest dropped), at most 64 re-asks (a node
  already queued) per tick (the older entry then stays and answers); a `HashSet` index makes new nodes O(1). Range check uses
  `unsigned_abs` (L1 fixed).
- **H4.** The oracle (`oracle_loginnet`) shows the original accepts any name that has no colour code (`a<section>z`, a NUL ...), so the
  handshake refuses only names a file name cannot hold: `/ \ : * ? " < > |` ("Invalid username!", `path_safe`). The `[A-Za-z0-9_]{1,16}` rule
  of the audit was tried first and broke that oracle test. Save / load of `players/<name>.dat` skip such names too, and the
  achievements file replaces those characters with `_` (a memory connection's name is not checked at login).

## Left for later (medium / low, not a few lines)
M1 pending-login cap and RSA off the tick thread; M2 contain panics of the per-player extension ticks; M3 stack test for depth (the
depth cap 64 on the net removes most of it; the files still allow 512); M4 art partial-upload byte budget; M5 per-kind rate limits on
voice / proto2 / content / ext announcements; L2 update download thread before its limits; L3 offline impersonation (trust on first use).
