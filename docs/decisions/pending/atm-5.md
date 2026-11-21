# ATM-5 - Studio Atmosphere page (decisions, 2026-11-21)

Spec: `BIOME-ATMOSPHERE-PLAN.md` ATM-5 + `ATM-IMPL.md` section 8. Code: `world-studio/src/atmos_ui.rs` (page, editors, pack side), `atmos_preview.rs` (sim driver,
test-bed world adapter, overlay, the tab), `view3d.rs` hooks, `render-vk` studio `AtmosFog`, `mc-core/src/atmos_world.rs`. Shots: `U:/mcwt/reports/atm5-shots/`.

1. **Entry "Atmosphere"** under Content (`shell::ATMOSPHERE_ENTRY = 7`) + a viewport tab "Atmosphere" (tools strip "Atmos"); opening the page switches the tab (Follow the page).
   Studio only: no registry row, no `COMPAT` bump (the pack sections exist since ATM-1).
2. **The page keeps what the files hold**; export = a plain write (`pack_entries`). A profile with no biome is a draft: not written (the page says so), its emitters are
   written as loose emitters. A bad part stops the export with its name (as Loot) but only drops that part from the preview.
3. **Shared adapter**: the client's `ClientAtmosWorld` moved to `mc_core::atmos_world::WorldAtmos` (client re-exports it) and the wind to `sim::shared_wind`. The test compares
   the Studio's world answers (`StudioAtmosWorld` over the bed's chunks) and the whole sim (200 ticks across a biome border, same seed) with the game's adapter, bit for bit.
   The Studio's tick loop mirrors `AtmosClient::tick_with` (no CPU guard: the preview stays deterministic). One known difference: the game's height map reads one low where a
   column's top block is the top row of the chunk's highest section; the preview's does not.
4. **Particles are painted over the 3D view by egui** (textured quads, additive = alpha 0), not by `render-vk`'s `ParticlePass` with a forward-depth mode as ATM-IMPL 8
   suggested: no new GPU pipeline. Each particle is tested against solid blocks on the way to the eye (voxel walk); water / leaves / glass do not hide. No soft depth fade, no
   fog on particles. A GPU pass can replace the painter without touching the page.
5. **Fog**: the Simple tier (`simple_tier`) through `SceneParams.atmos_fog`, replacing the Studio's smoothstep haze and tinting the horizon; `FogTier` is the hook for ATM-4's
   `atmos.wgsl`. Distances run from the eye's distance to the point looked at. The isometric camera has no haze (as before). The Studio's lighting stays at day whatever the time
   says: time changes which emitters / fogs run, not the sky. A thin haze (density 0.01) is faint in a 176-block bed, as the Simple tier is in the game.
6. **Test bed** = the Builder's forced-biome disc in its own `View3d`: pick a biome of the selected profile (or emitter's profiles), reach, "Stand in the biome", "Cross the border"
   (fly camera 20 blocks before the first non-forced column east, walks 9 s at 6 blocks a second), time / weather / wind / quality / particles / fog, readout "particles alive / cap,
   blend weights". Light is approximate (sky 15 above the column height, block light 14 only in emitting blocks); tints use typical colours.
7. **Editors**: sprites = own strip (PNG import, frames follow the width, 8-32 px, 64 KB, 16 frames, 1 MiB per pack) or a frame of `particles.png` from a clickable grid (needs the
   user's `client.jar`; else a number and soft discs). Colour / size over life are small own widgets (4 keys max): `gradient.rs` / `curve_ui.rs` are bound to the document. Every
   field has units, a tooltip and Reset. Biomes: an open "Add biomes" panel (filter, a button per vanilla / custom biome and per region; a region adds its interior and edge biomes
   once, shown as "from region X"). The Deep void-dust checkbox shows when the profile lists a custom (band) biome (no cheap "lives below y 0" test).
8. Not done: `.mcpart` export / import of the atmosphere; live apply (ATM-6); the Studio bench (< 0.5 ms per frame at Medium) was not measured. Shots: `tools/scripts/atm5_shots.py`
   (`MC_STUDIO_PAGE=atmosphere`, `MC_STUDIO_ATMOS="preset=..;biome=..;time=..;weather=..;select=..;border=N[,walk];bed=<3d spec>"`).

For the user: should the Studio's lighting follow the time slider; should the particle painter become a GPU pass (soft edges, fog on particles) before ATM-4; should "Add from
preset" attach to biomes at once (now: add, then pick biomes).
