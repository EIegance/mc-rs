# vox-siege: siege logistics and targeting (2026-11-17, on top of vox-threats; not compiled)

Design: `docs/extensions/villagers/THREATS.md` sections 12-17. Code: `vox_ext/threat/siege.rs`, `world/vox/threat/siege.rs`.

- **The plan is pure and never saved** (`siege::plan`, a hash of seed, village, day): shape, groups, waves, rout share, moment. Live, a
  reload and the off-screen fight read the same one. Off-screen it acts through one number (pressure 90-110 % of the points).
- **A walled village is never surrounded on the ground.** One entry stays the rule; the only second front is a feint (a quarter of the
  plain zombies shown at another side for 30-60 s) and the spiders. Open villages get a column, a pincer or a loose ring.
- **Fair spawns:** block light 7 or less (else the darkest: light moves a muster, never cancels), never within 24 blocks of a player, never
  in a view cone of 140 degrees / 80 blocks (no line-of-sight trace). Watched musters are fed from further out; a strike cannot be stared away.
- **Waves** by time of day and points spent (reload-proof); the dusk muster shows the first wave only.
- **Rout** at 60-80 % dead (seeded), at the loss caps, or at 22 500. Left-overs are ordinary monsters, except a sapper: removed when no
  player is within 32 blocks, else harmless and walking off (an ordinary creeper inside the walls would be a blast nobody rebuilds).
- **Ramp dirt left the repair ledger.** It is `ThreatState::works` (a tail after the ledger in the `Threat` array, version still 2: an absent
  tail is empty). It crumbles by itself after the siege (5 s per block when watched, at once when not; unloaded cells wait, never forgotten).
  Masons never touch it. `damage::Entry::ramp` / `added` stay only for older saves.
- **A player digging the ramp:** the block is placed again while the rampers' supply lasts (ramp blocks x 1.5), then the horde holds.
  A player's block in a ramp cell is the player's. Grass grown on the dirt is still the horde's.
- **Targeting:** raiders (75 %) take no player target but hit back; hunters (25 %, +10 per extra player, +15 in a flank group) are vanilla.
  No siege mob's revenge calls the others. Outside: a hit mob always turns, a near player peels at most a quarter of the horde; a 20-block
  leash brings them back. Nobody is sent at the Consul.
- **`siege` is a child module of `world/vox/threat.rs`** (`world/vox/threat/siege.rs`) so it can use that file's private helpers.

Known gaps (for the builder who compiles it):
- The rout's death count is this session's (`Live::spawned`): after a reload mid-night it counts from the reload on.
- `vox_threat_wind_down` still sends walk orders to the rearguard (their attack goals win while they have a target).
- A seen left-over sapper gets one walk order only (the runtime ends with the threat); it then stands until it despawns.
- A ramp finished and crossed is not rebuilt when a player digs it afterwards.
- The awareness anchor is the main muster; a guard does not spot the feint group by itself before the strike.

Questions for the user: see the report (hunter share; what the ramp is made of; ramp dirt drops).
