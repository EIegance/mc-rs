# STATS-SURVIVAL: statistics pause outside survival (`stats-survival-only`)

Spec (user 2026-10-29): with the setting on, no statistic (vanilla and the BP-4 ones) increments for a player who is not in survival.
Creative and adventure pause; hardcore is survival and counts.

Switch: `stats_survival_only` (Gameplay page, `NextWorld`, default **on** for the user through `LAUNCHER_DIFFERENCES`; the game's own and
the core default are **off**, so the oracle and parity tests stay vanilla). Server key `stats-survival-only` in server.properties
(read when present, else **on**: the dedicated default is `mc_settings::SERVER_DIFFERENCES`, like `enderman-griefing` and
`snow-golem-damage`; the key is never written to a file that lacks it; the Server Manager's new profile shows `true`. The registry row,
the client and the core `Server`/`HostConfig` defaults stay off). No startup notice line for it: on by default, it would print at every start. Integrated: the client's value is passed to the integrated server (`integrated_start.rs`).

Choices made:
- **Server chokepoint**: `EntityEvent::Stat` in `mc-server/src/tracker.rs`, the one place a count leaves the server (packet 200). Every vanilla
  and BP-4 count goes through it, so one check covers them. The check is `mc-server/src/stats_survival.rs::paused`.
- **Achievements are not paused** (the user's decision was to leave them as they are): a count whose id is an achievement
  (`stats::is_achievement`) still goes through, in creative too, and the announce-achievements line still fires.
- **Timer restarts are not counts**: the `RESET` amount (time since death / rest set back to 0) still goes through; it counts nothing.
- **Client-local counts** (distances, jumps, minutes played, sneak and time-since-death timers, drops, the game's own `GAMES_LEFT`) pause
  in `client_stats.rs` (`ClientStats::is_paused`) with the same rule. The mode is the body's `game_mode`, so adventure is told apart.
  The client reads its own setting; a dedicated server with a different value leaves the two sides different for local counts only
  (open: an announcement bit in `MCRS|Ext` would fix it; not done, it needs a new flag).
- **No server-side count of its own** is kept: nothing is recorded for a paused count (the stats file of the client is the record).

Open:
- A new dedicated server.properties gets the registry default (off). The user's "on by default" applies to the launcher / integrated
  setting; if the server manager should write `true`, change the server default in `server-manager` (not done).
- Tests: `mc-server/tests/stats_survival.rs` (creative / adventure break nothing, survival counts, the pause rule), `client_stats.rs`
  test `the_local_counts_pause_outside_survival_when_the_setting_is_on`.

# Default on (2026-10-31)

- The user's decision (playtest 2026-10-31): on by default. The registry row, the launcher and the dedicated server now all default to on
  (the two `*_DIFFERENCES` rows for it are gone: they are the game's default now). `ExtOptions::default()` is on.
- Not changed: the core's `Net` default (`stats_survival_only: false` in mc-server) and the oracle / parity tests, which build the server
  without the setting.
- The launcher sample keeps `stats_survival_only=off` (the samples spell non-defaults on purpose).
