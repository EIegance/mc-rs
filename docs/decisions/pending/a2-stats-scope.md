## D-pending: where the client keeps statistics and achievements (A2, user extension 2026-10-18)

**Vanilla 1.6.4.** The server sends every increment (packet 200); the CLIENT stores them per user name in
`stats/stats_<user>_unsent.dat` / `stats_<user>.dat` (StatFileWriter), one global record across every world and server.
Achievements unlock in that same record (parent check on the client).

**User request (not vanilla, extensions).**
1. A launcher option "Stats and achievements per world / server" (default ON at the user's wish; OFF = vanilla: one
   global record per user). ON: each single-player world (by its folder / level seed+name) and each server (host:port)
   has its own record, its own achievements map and statistics screen.
2. Keep the design open for a PER LAUNCHER PROFILE overview: each profile logs its stats across all worlds and
   servers and shows a combined view (launcher page and / or in-game), INCLUDING play time, and EXCLUDING everything
   that happens in creative mode (increments received while the player's game mode is creative are kept out of the
   profile aggregate; the per-world record follows vanilla, which counts them).

**Storage plan (for A2).** One store per launcher profile: `profiles/<profile>/stats/<scope>.dat` where scope is
`global` (vanilla mode) or `world-<id>` / `server-<host_port>`; each record holds the vanilla StatFileWriter content
plus, for the aggregate, per-scope counters split by game mode (survival / adventure vs creative) and play time
(client ticks while in the world, split the same way). The aggregate view sums the non-creative parts over scopes.
Vanilla mode writes the vanilla file names so an original client sees the same data.

**Not decided yet.** Whether the aggregate appears in the launcher, in-game, or both (A2 builds the data first;
the view is a follow-up). Single-player LAN guests on a world: their scope is the host's world id.
