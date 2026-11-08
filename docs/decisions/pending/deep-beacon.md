# deep-beacon: beacons below y 0, old-world beams, the crash-report gap (DEEP-BEACON-2 / DEEP-TNT-FREEZE, 2026-11-08)

## Decisions
1. **A beacon at y < 0 in a world with a Deep sees the sky when its column is clear up to the Deep's bedrock ceiling** (`mc_core::deep_beacon`):
   walking up from y + 1 to y 4, the first bedrock block is the ceiling (active; the beam ends there); any other block with an opacity puts it
   out; a column that is open past the bedrock layer (a hole through y 0..4) asks vanilla's `hasSkyAccess` (the real sky). y >= 0 and worlds with
   vanilla bounds are vanilla's (the code path is not entered). Server (`update_levels`, effects) and client (the client world measures its own pyramid
   too, and the beam's length) call the same function. **No registry row**: the rule only exists in tall worlds below 0, where a beacon could
   never work before; say if you want a switch.
2. The Deep's beam is drawn from the beacon up to the bedrock ceiling (not 256 blocks through the rock).
3. **Beam V scroll in old worlds**: vanilla's `-t * 0.2 - floor(-t * 0.1)` is no fraction (it falls 0.1 a tick: -5e7 at 5e8 ticks) and an `f32` texture
   coordinate there steps by 4 repeats - the beam turned into a few lines on a server with an old world. Above 2^14 ticks the phase is now wrapped to
   [-1, 0) in `f64` (the texture repeats, the same picture), the angle to one turn. Below 2^14 ticks: vanilla's arithmetic, unchanged.
4. **Crash reports that were never written** (`mc_server::crash_watch`): the breadcrumb `crash-reports/last-panic-client.txt` (every panic, rate
   limited), a session marker that the next start of a run for a human turns into `crash-DATE-client-aborted.txt` if the run did not end cleanly,
   a Windows fatal-exception filter (`crash-DATE-client-fatal.txt`: stack overflow, access violation), and the integrated server's watchdog
   (`crash-DATE-server-hang.txt` after 90 s without a finished tick, `MC_WATCHDOG_SECONDS`, 0 = off; the client then crashes with its own
   report instead of hanging). The "Server thread" now has a 256 MiB stack (it had Rust's 2 MiB; the main thread has 256, the world loader 64).

5. **Chest lids under the bedrock** (coordinator, same area): a client world put no block entity of a row outside 0..255 on its ticking list
   (`be_list_add` asked whether the band is "awake", which only the server's sweep sets), so chests, ender chests, spawners and beacons in the Deep
   never ticked on a client. Client worlds (`is_multiplayer`) now list them. A client beacon in the Deep whose pyramid rows are in sections the
   server did not send (its Deep window is 64 blocks) keeps the server's levels instead of measuring air.

## Not reproduced
The y -2 client crash (dedicated server) and the SP TNT freeze did not reproduce: beacons at y -2 / -73 / -125 with and without pyramids and blasts
at y -128..6, a chain of 50 TNT, TNT falling down a shaft into the Deep, with and without `breakable-bedrock`, all end in time without a panic on
the integrated server tick in a real Deep world; the client's beacon packet / missing rows / 5e9 world time test passes. Suspects left: a
stack overflow on the 2 MiB "Server thread" (now 256 MiB) and the beam's V coordinate in an old world (fixed). Whatever it was, the next one leaves
`crash-reports/*-aborted.txt` / `-fatal.txt` / `-server-hang.txt` and the flight record.
