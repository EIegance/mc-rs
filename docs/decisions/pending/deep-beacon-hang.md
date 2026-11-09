# DEEP-BEACON-HANG (user 2026-11-09, 0.7.5)

A beacon placed at y -2 hung the client's main thread for good ("the main thread has not started a frame for 20 s").

## Cause
`World::get_precipitation_height` (mc-core/src/world.rs, the walk down a column for the highest block that blocks movement or is liquid) started
with `h = -1` ("none") and looped `while y > lo && h == -1`, setting `h = y + 1` when it found a block and moving down otherwise. A block at
y -2 gives `h = -1`: the loop read "found" as "not found yet" and never moved on. Any block that blocks movement at y -2 (a beacon, a stone floor)
as the highest block of a column open to the sky (the user's 3 x 3 ladder shaft through the bedrock layer) hung the caller: the server's tick
(`tick.rs`: every tick a random column of each ticking chunk, 1 in 16, asks for it - no rain needed, so the server stops within seconds) and the
client's rain particles (`particles/rain.rs`, every tick while it rains, columns within 10 of the camera). How the user's client main thread stalled
with the server stuck is not proven here (the dedicated server was not run); the client's own rain walk is the same loop. For y >= 0 nothing changes (`h` is never -1 after a find there); the fix is a `found` flag.

## How it was found
Server-thread-only unit scenes and a client scene in `proto2_tests.rs` (memory pipe, no mesher) did not hang, because they had no open column and no
rain. A cross-built client in a tall world (`--open new:7:cheats:tall`, new) with the user's shaft hung the integrated server; the new all-thread stall
sampler (`stall_stack.rs`) showed `Server thread: World::get_precipitation_height` from `tick_server`.

## Decisions
- The watchdog now writes `crash-reports/stall-DATE-client-stack.txt`: three samples of the main thread and one of every other thread (Windows
  x86-64: SuspendThread, GetThreadContext, the PE unwind tables; names from the exe's COFF symbol table, which the shipped build keeps; module+offset
  always). The integrated server's hang report (`crash-DATE-server-hang.txt`) holds the same text (`crash_watch::set_stacks_hook`).
  `MC_STALL_STACK_TEST=1` writes one report 4 s after the start, to see that it works on a build.
- A dedicated server (`mc_serve`) has no such sampler yet; its watchdog is the older "note + position" one. Worth adding if a server hang shows up there.
- `--open new:SEED[:cheats][:tall]`: `:tall` makes the world deep and tall (the `vanilla` preset), for scripted checks like this one.
- Not changed: the cached value -1 for "block at -2" equals the "none" answer; both mean the rain lands at -1, as before for none.
