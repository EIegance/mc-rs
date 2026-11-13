# Settings defaults slice (user 2026-11-12)

1. `stats_per_world`: default ON in the game too (registry, `ExtOptions::default`). The launcher override is gone from
   `LAUNCHER_DIFFERENCES` (two left: `occlusion_culling`, `render_distance`), so a launcher.json that never named it migrates to the
   default. A launcher.json / file that says off (the samples do) keeps its off.
2. `crowd_push_cap`: stays default ON (user 2026-11-12). Recorded in `farm-drops-scatter.md`. It is the exception to "server-perf extensions
   default off" (the dedicated server and single-player both run it on; the SP switch stays).
3. Single-player Server View slider: range 3..32 (was 3..15). New single-player row `extended_view_distance` (server key
   `extended-view-distance`, default off, Next world, World Rules page, World > Simulation category): the dedicated-only row became an
   `Integrated` row (the server reads the same key; the Server Manager keeps it in its Server category). Without the switch the integrated
   server clamps Server View to 15 (`integrated_start::sp_view_distance`); with it, up to 32. The Vulkan Render Distance path (VK-RD, up to 32)
   is unchanged. Decision: the user said "behind the existing extended view distance setting", which existed only for the dedicated server, so
   the switch got a single-player row (rule: every server-side extension has one). No packet / format change, so no COMPAT bump.
4. `mouse_tweaks`: already default ON in the registry; nothing changed.
