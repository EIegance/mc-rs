# ATM-5 - Studio Atmosphere page (decisions, 2026-11-21)

Spec: `BIOME-ATMOSPHERE-PLAN.md` ATM-5 + `ATM-IMPL.md` section 8. Code: `world-studio/src/atmos_ui.rs` (page, editors, pack side), `atmos_preview.rs`
(preview sim driver, test-bed world adapter, overlay, the Atmosphere tab), `view3d.rs` hooks, `render-vk` studio `AtmosFog`, `mc-core/src/atmos_world.rs`.

1. **Sidebar entry "Atmosphere"** under Content (`shell::ATMOSPHERE_ENTRY = 7`) + a viewport tab "Atmosphere" (tools strip "Atmos"). The page edits, the tab previews;
   opening the page switches the tab (Follow the page). No registry row (Studio only, nothing changes in the game); no `COMPAT` bump (the sections exist since ATM-1).
2. **The page keeps what the files hold** (emitters, profiles, strips); export = a plain write (`pack_entries`), so what the game reads is what the page shows.
   A profile with no biome is a draft: not written (the page says so), its emitters are still written as loose emitters. A bad part stops the export with its name
   (as Loot) but only drops that part from the preview.
3. **Shared adapter**: the client's `ClientAtmosWorld` moved to `mc_core::atmos_world::WorldAtmos` (the client re-exports it under the old name) and the shared wind to
   `mc_content::atmos::sim::shared_wind`, so the preview test compares the Studio's world answers (`StudioAtmosWorld` over the test bed's chunks) and the whole sim
   (200 ticks, a walk over a biome border, same seed) with the game's adapter bit for bit. The Studio's tick loop mirrors `AtmosClient::tick_with` (blend, sim, fog
   blender); it does not use the CPU guard (the preview stays deterministic).
4. **Particles are painted over the 3D view** by egui (textured quads, premultiplied alpha; additive = alpha 0), not by `render-vk`'s `ParticlePass` with a forward
   depth mode as ATM-IMPL 8 suggested: no new GPU pipeline, and the preview works on the Studio's existing host. Each particle is tested against the test bed's solid
   blocks on the way to the eye (a voxel walk), so terrain hides them; transparent blocks (water, leaves, glass) do not. Costs: no soft depth fade, no fog on a
   particle. A GPU pass can replace the painter later without touching the page.
5. **Fog**: the Simple tier only (`simple_tier`), through a new `SceneParams.atmos_fog` that replaces the Studio's smoothstep haze and tints the horizon; `FogTier`
   in `atmos_preview` is the hook for ATM-4's `atmos.wgsl`. Distances run from the eye's distance to the point looked at (the orbit camera stands far away), so the
   haze reads as it does from the middle of the bed. The isometric camera has no haze (as before). The Studio's own lighting stays at day whatever the time slider
   says: time changes which emitters / fogs run, not the sky.
6. **Test bed**: its own `View3d` with the forced-biome disc (the Builder's mechanism): pick one of the selected profile's biomes, "reaches N chunks", "Stand in the
   biome", "Cross the border" (fly camera 20 blocks before the first non-forced column east of the middle, then it walks 9 s at 6 blocks a second), time /
   weather / wind / quality / particles / fog controls, readout "particles alive / cap, refused, blend weights". Light is approximate (sky 15 above the column height,
   block light 14 in emitting blocks only); tints use typical colours (no colour maps in the preview).
7. **Sprites**: own strips (PNG import, frames follow the width, 8-32 px, 64 KB, 16 frames max, 1 MiB per pack) or a frame of `particles.png` from a clickable grid
   (needs the user's `client.jar`; without it a number box and soft discs in the preview).
8. **Editors**: colour-over-life and size-over-life are small own widgets (a bar / plot and one row per key, 4 keys max), not `gradient.rs` / `curve_ui.rs`: those are
   bound to the document's altitude bands and height curves. Every field has units, a tooltip and a Reset to the default.
9. **Biomes / regions**: the picker lists the vanilla names and the config's custom biomes by title; a region (`layers.regions`) adds its interior and edge biomes once,
   shown as "from region X". The Deep void-dust checkbox appears when the profile lists a custom (band) biome: the config has no cheap "this biome lives below y 0"
   test, so any band biome counts.
10. Not done: Parts (`.mcpart`) export / import of the atmosphere; live apply to a running world (ATM-6); the studio bench A/B (< 0.5 ms per frame at Medium) was not
    measured (no PC GPU run).

For the user to decide: whether the Studio's lighting should follow the time slider (dark sky and terrain at night); whether the particle painter should become a GPU
pass (soft edges, fog on particles) before ATM-4; whether presets should be attachable to biomes right at "Add from preset" (now: add, then pick biomes).
