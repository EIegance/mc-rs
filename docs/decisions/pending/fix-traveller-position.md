## D-pending: fix-traveller-position (extension, default on)

**Decision (user 2026-11-02):** fix the vanilla misplaced-traveller bug (`dimwatch-misplaced-traveller.md`) behind a setting, ON by default.

**Setting.** `fix_traveller_position`, registry row on Gameplay > World Rules (after Breakable Bedrock), `NextWorld`, integrated and
dedicated (`server.properties`: `fix-traveller-position`, default true, never written to a file that lacks it). Core `Net` default
off, so the parity and oracle tests see vanilla.

**What it does.** `Net::change_dimension` calls `tracker_sync_placed_player` after the portal forcer has placed the player (not for a
limbo player that a nether portal sends out of the End). Every watcher the spawn packet reached gets an absolute EntityTeleport (packet
34) at the placed position, and the tracker's last position becomes that, so the relative moves start from the right place. Same tick as
the arrival, so the watcher is right within 1 tick.

**Choices I made (not in the brief):**
- Players only. Mobs and items that a portal moves keep the vanilla quirk; the same fix would apply to `process_transfers` later.
- The tracker's `initialized`/`x` reference is left alone, so the first tick's `updatePlayers` runs as in vanilla.
- No packet change, so no COMPAT bump (packet 34 already exists).

**Tests.** `crates/mc-server/src/fix_traveller_tests.rs` (in-crate, through `change_dimension`): on, a watcher in the Nether, in the
overworld (way back) and in the End gets one correct teleport in the arrival's tick and no second one; off, no teleport (vanilla).
`oracle_dimwatch` sets the core flag off explicitly and still matches the golden.
