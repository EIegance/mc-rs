## D-pending: Render distance up to 32, server view-distance extension, LOD groundwork (VK-RD, SRV-RD)

**What.** (1) Client: graphics-file key `render_distance` (2..32 chunks; own block at the end of `gfx_options.rs`), used only with `renderer=vulkan`.
GL keeps Far / Normal / Short / Tiny (= 16 / 8 / 4 / 2 chunks). Launcher: slider "Render distance (Vulkan)", default 12, written always (GL ignores it).
In game (Vulkan only) the Video Settings entry is a slider (`Opt::RenderDistance` is a float option then); it changes the session's value, the launcher's
value is back at the next start. Window = `2N+1` columns (no 400-block cap), selected through a window key (`render_world::WINDOW_CUSTOM + N`; 0..3 = presets,
GL unchanged). Code keyed on the preset (sunrise tint, sky pass, fog colour / brightness) follows the preset nearest below N (`view_preset`).
Projection far plane / fog use `N * 16` blocks. A slider move rebuilds window + mesh queue after 10 stable ticks.
(2) Remote servers: the client sends the vanilla preset in ClientSettings and never assumes more than it receives. The fog's far distance is
`min(N*16, R*16)`, R = smallest run of loaded chunks from the player's chunk along the 4 axes (`update_served_radius`; raised at once, lowered after 3 samples).
`MC_RD_LOG=1` logs R. Single player: the integrated server's view distance = N (3..32) when the key / slider has a value, else vanilla (10 / `MC_INTEGRATED_VIEW`, 3..15).
(3) Server: `view-distance` is limited to vanilla's 15 (vanilla 1.6.4's `ChunkMap` throws "Too big view radius!" above 15; the server clamps and says so
instead of crashing, a notice) unless `extended-view-distance=true`, then up to 32. `--view` obeys the same limit. Below 3 is vanilla's error (unchanged).
`ChunkMap::new` accepts 3..=32 (callers gate). Keys are read only when present and never written to a vanilla file.
(4) `max-lod-render-distance` (0..80, default 0 = off): parsed, clamped, stored in `DedicatedSettings`, a notice says it has no effect yet.

**Why.** User request 2026-10-19. Vanilla clients keep working at view > 15 (they hold whatever chunks are sent; the 400-block window cap is theirs).
**Alternatives.** Window/fog from the server's view distance via a custom packet (rejected: vanilla servers do not send it; observed radius works with any server).
Persisting the in-game slider into rust-graphics.txt (rejected: the launcher rewrites that file each start; D6 says launcher-only for now).
Clamping view-distance < 3 (rejected: vanilla error stays).

**Evidence.** GCP release: `settings` unit tests (clamp 24 -> 15 / honoured with the extension, LOD key 0..80), `tests/view_distance.rs` (Host at 24 in all 3
dimensions; a client at view 20 gets exactly the 41x41 columns and no chunk beyond), `rd_state` / `gfx_options` / launcher unit tests; mc-server + mc-core + client +
launcher: 1653 passed, 0 failed. GLTRACE OK 40/40 (PC, gl-trace builds of HEAD vs this). Clippy OK (GCP) and the vulkan-feature pass has only main's `screen.rs` warning.
PC RTX 4060 Ti, validation 1.4.357 (`VK_LAYER_PATH`), bench world 4242, integrated server, warm 2400 / spin 200 / fly 400 ticks, validation 0 errors / 0 warnings in all:

| render_distance | spin fps (p50 ms) | fly fps (p99 ms) | cpu ms spin / fly | peak RAM | peak VRAM |
|---|---|---|---|---|---|
| 16 (warm 1800) | 322 (2.95) | 264 (12.5) | 3.07 / 3.65 | 638 MB | 877 MB |
| 24 | 251 (3.76) | 245 (9.7) | 3.94 / 4.02 | 815 MB | 877 MB |
| 32 | 238 (3.79) | 228 (13.7) | 4.17 / 4.34 | 933 MB | 625 MB (3 s samples of the GPU counter: noisy) |

Remote: `mc_serve --view 10` + client at 32: R = 10 (`MC_RD_LOG=1`; fog 160 blocks), validation 0 / 0. Mutants (`tests/mutants/vk-rd.py`, Oracle VM, 33): 30 killed;
survivors: `>= WINDOW_CUSTOM` -> `>` in `chunk_count` (equivalent: key 100 would be 0 chunks, the minimum is 2), the two constants `TICKS_TO_APPLY` / default 12 (tests added, kill by inspection).
Not covered by tests: the `Game` plumbing, the slider's `Opt` methods (process-wide flag), `host_config`, the launcher widget.
