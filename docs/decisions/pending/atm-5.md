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
4. **Particles are drawn by the game's `ParticlePass`** (user 2026-11-21; first version painted them with egui): the pass has a forward-depth mode (`ParticlePass::new_forward`:
   `LESS_OR_EQUAL`, the vertex shader writes `(z + w) / 2` when `misc.z` is set) and draws over the Studio's scene inside its rendering scope, so terrain hides them by depth, with the Studio's
   haze (linear, radial) and a lightmap of the time of day. The Studio hands it `StudioParticles` (batch, GL view / projection, billboard vectors, textures: `particles.png` or a soft-disc
   stand-in, and the pack strips stacked into one `Content` picture). Off = the game's pass is bit-identical (the flag is 0).
5. **Fog**: the Simple tier (`simple_tier`) through `SceneParams.atmos_fog`, replacing the Studio's smoothstep haze and tinting the horizon; `FogTier` is the hook for ATM-4's
   `atmos.wgsl`. Distances run from the eye's distance to the point looked at. The isometric camera has no haze (as before). The picture follows the Time slider (user 2026-11-21): `darkness(time)` from the game's
   celestial angle multiplies terrain, far field, sky and haze with the night blue (0.2, 0.22, 0.34); 0 is exactly the old picture. Particles get sky light x daylight, block light as it is. A thin haze (density 0.01) is faint in a 176-block bed, as the Simple tier is in the game.
6. **Test bed** = the Builder's forced-biome disc in its own `View3d`: pick a biome of the selected profile (or emitter's profiles), reach, "Stand in the biome", "Cross the border"
   (fly camera 20 blocks before the first non-forced column east, walks 9 s at 6 blocks a second), time / weather / wind / quality / particles / fog, readout "particles alive / cap,
   blend weights". Light is approximate (sky 15 above the column height, block light 14 only in emitting blocks); tints use typical colours.
7. **Editors**: sprites = own strip (PNG import, frames follow the width, 8-32 px, 64 KB, 16 frames, 1 MiB per pack) or a frame of `particles.png` from a clickable grid (needs the
   user's `client.jar`; else a number and soft discs). Colour / size over life are small own widgets (4 keys max): `gradient.rs` / `curve_ui.rs` are bound to the document. Every
   field has units, a tooltip and Reset. Biomes: an open "Add biomes" panel (filter, a button per vanilla / custom biome and per region; a region adds its interior and edge biomes
   once, shown as "from region X"). The Deep void-dust checkbox shows when the profile lists a custom (band) biome (no cheap "lives below y 0" test).
8. Not done: `.mcpart` export / import of the atmosphere; live apply (ATM-6); the Studio bench (< 0.5 ms per frame at Medium) was not measured. Shots: `tools/scripts/atm5_shots.py`
   (`MC_STUDIO_PAGE=atmosphere`, `MC_STUDIO_ATMOS="preset=..;biome=..;time=..;weather=..;select=..;border=N[,walk];bed=<3d spec>"`).

User answers 2026-11-21 (also in the plan, section 7 item 12): the lighting follows the Time slider; particles on a GPU pass; "Add from preset" stays empty.
