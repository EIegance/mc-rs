# Live-apply fixes (2026-11-11), from `live-apply-audit.md`

Done, each with a test (commit per fix):
1. **Renderer row (Restart):** `refresh` resolves `rod_fix` / `lazy_animation` defaults with the renderer that RUNS
   (`gfx_options::effective_running`, `resolve_for(.., Some(running))`: the start-up renderer, or GL after the fall back);
   `o.renderer` stays the file's word so `restart_keys` still lists the row.
2. **Deep View off:** the sky's `deep_void` (hole view) now needs the live `deep_view` option too (`depth_fog::hole_view`).
   Decision: the Deep fog edge (`game.rs` ~3861) stays on the env hook only: the row's hint speaks of the hole view alone, and the
   user's rule keeps the Deep's dust / fog. NOT checked on screen: both VMs were out of disk for a cross build (oracle 0.4 GB free,
   gcp booked), and the change is one condition; `tools/scripts/deep_view_shots.py` with `MC_GFX_DEEP_VIEW=off` is the check.
3. **Far Chunks:** the join latches `far_registered` on `Remote`; `far_tick` follows the latch. Decision: switching Far Chunks off mid-session
   keeps the distance messages and the pruning going (the server keeps its ring until the rejoin, NextWorld), so far chunks no longer pile
   up; they are not torn down at once. Switching it on mid-session does nothing until the next join (the server never got the REGISTER).
4. **Voice Chat on in-game:** `Remote::voice_late_register` sends one REGISTER listing `MCRS|Voice` from `voice_pump` (each frame) when the
   switch is on, the Play phase runs and the join did not list it. The servers' REGISTER handlers are idempotent per channel.
7. **Save vs launcher edit:** `Store` tracks `unsaved` keys; `save` re-reads a newer file and writes the keys changed here over it; keys
   taken from the disk are reported by the next `reload_if_changed` (`carried`) so the views follow.
9. `ext_options::reapply` fills a removed key with the default of the running renderer.

Not done (label-only or larger; left for a slice of their own):
- 5 (Illumination mirrored from a remote server: needs a server announcement, medium), 6 (single-player render distance larger mid-world).
- 8 relabels: `chunk_prep_thread` / `fill_order` NextWorld -> Live and the `ca-*` dedicated rows Restart -> Live. Pinned by lists in
  `mc-settings/src/tests.rs`, `settings_store_tests.rs` and the launcher store tests; low impact, so skipped. `stats_survival_only` mixes
  client (live) and integrated server (open time): left as NextWorld.
