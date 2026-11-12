# SPAWN-SONAR SN-1 / SN-2: decisions made while building (2026-11-11)

Built on the user's decisions of 2026-11-11 (docs/extensions/spawn-sonar/PLAN.md section 10). Choices the spec did not settle:

1. **Fuel model.** 1 redstone dust = 600 ticks (30 s) of projection; while it burns the sonar re-pings every 160 ticks (8 s, the show time) so the picture stays; a
   right-click / redstone edge inside the burn pings at once for free. A powered sonar relights from its fuel slot. Constants in `mc_core::sonar` (`BURN_TICKS`, `REPING_TICKS`).
2. **Loading the fuel**: right-click with dust in hand (whole stack up to 64; creative keeps its dust) or a hopper from any side; no GUI. A hopper under the sonar cannot pull it out.
3. **Same position, running job**: a request for a sonar whose scan still runs is dropped (a held right-click must not pile up scans); at most 8 jobs run (oldest goes).
4. **Budget** 8 chunk columns per tick (`CHUNKS_PER_TICK`; the plan said 16): the scan visits every cell of a column through the world's own reads (bands included, the Deep
   too) with a sliding window, about 1 block read per solid cell. A column is scanned only when it and its 4 neighbours are loaded; the others count as `skipped`. Nothing is loaded.
5. **Wire**: a blob is 12 bytes (centroid per axis as a byte, fill 0..255 instead of the plan's x4 weight, 2 reserved bytes); 2000 blobs per message; the weights `(8 - L)/8`
   are summed per bin and sent as the bin's fill of a full light-0 bin. Ring 2000 ms, show 8000 ms in `Begin`.
6. **Block id and item id 240**, class `SonarBlock`, iron cube, hardness 3.0, resistance 10, placeholder look: note-block sides with an iron-block top. Row key `ca.sonar`.
   `custom_art::is_reserved` also answers for 240 (the stats tables skip it like Custom Art's ids). COMPAT 28 -> 29 (the integration took 28).
7. **Power** is remembered in metadata bit 0 (no extra state); the edge pings once per rising edge.
8. **Multiplayer clients** do not know the server's `sonar` switch: no creative entry there. Left for SN-3 (a flag on the channel).
9. `sonar_radius` / `sonar_show` / `sonar_cooldown` settings are not added (radius is a constant; `sonar_show` is the client slice's).
