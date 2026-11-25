# settings-audit-fixes (branch settings-audit-fixes; findings: U:/mcwt/reports/fable-settings-1125.md)

## Decisions made (no default value changed)
- shine_tint / shine_bloom: already `Shown::FileOnly` (no screen, launcher or search lists them); keys still parse. A registry test now pins both facts until the SHINE tint / bloom slices land.
- `craft-shift-into-grid`: the client row `craft_shift_into_grid` is now `Side::Integrated` (same key, default on, Live) so the Server Manager shows the server key. Single player keeps serving the button always (the row is the switch: the client asks only while on); making the server follow it would break the live toggle.
- Voice: `voice_range`, `voice_shout_range`, `voice_max_bitrate`, `voice_groups`, `voice_group_cross_dimension` (new page "Voice on LAN", NextWorld, Gameplay > Voice Chat) feed the LAN relay through the server's own reader (`settings::voice_config`). Defaults equal the dedicated ones (a test).
- Custom Art: the 14 `ca-*` rows are single-player rows too (`ca_*`, World > Custom Art, NextWorld; pages "Custom Art" / "Art Fallbacks" are no longer dedicated-only). Read through `settings::art_config` into `art_net::set_config`. Supersedes "no single-player switch" of art-manage-m1 / m2.
- `share-skins` and `lod-share-worldgen` got SP rows (`share_skins`, `lod_share_worldgen`, Gameplay > Multiplayer). NOT given one (LAN has no use): `lod-server-cache`, `max-lod-render-distance` (Far Chunks covers it), `far-upload-limit` (LAN link), `refuse-newer-world` (the host is asked before opening a newer world).
- Now in game: `update_auto`, `client_relight`, `dry_nether_end` (not a backport). Backports stay launcher-only (PLAN.md:63).
- Live: `chunk_send_rate`, `local_chunks_raw` (new `MemoryPipe::set_tuning`). Cannot be live, now said in the hint: `renderer`, `gl_no_error_context`, `vk_tier`, `perf_layer` (needs a restart); `far_chunks` (channel listed at login), `fill_order`, `net_decode_thread` ("applies when a world opens").
- New launcher pages so a row is filed like the game's header: Multiplayer, Simulation, Controls (the two craft-shift rows left Sorting; `sort_assist` is on Sorting now), Voice on LAN. `entity_net_smooth` hint fixed (servers too); the ten particle sliders have their own hints (finding 19 said none: they had one shared text).
- vox_looks (finding 21) was already on the Villagers page.

## Questions for the user (nothing changed; recommendation first)
1. Duplicate pair `potion_particles` / `particle_amount_potion` (and `far_block_particles` / `particle_amount_block_break`): drop the toggles and keep the sliders (0% = off)? Recommend yes, mapping an old `off` to 0%.
2. `uncapped_fps` vs Max FPS "Unlimited": keep only Max FPS plus a vsync switch? Recommend yes.
3. `clouds` vs Video Settings clouds: remove our row (vanilla's Clouds option already does it)? Recommend yes.
4. `chunk_fade_in` (off) vs `lod_fade` (on): one "Fade In" switch for both? Recommend one switch, default on for both.
5. `sonar_block`: the block does nothing until SN-3; hide the row until then? Recommend hide (FileOnly).
6. Stale design docs: `vk_gpu_pose` (registry on, E2 plan says off), `entity_parallel` (registry off, ROADMAP says on after EMU-WET + ENT-BAKE), `lod_plants` and `modern_stats_screen` (docs say off, registry on). Recommend: record the vk_gpu_pose flip as your decision, keep entity_parallel off until both slices are confirmed landed, fix the two docs to "on".
