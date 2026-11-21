# ATM-3 - Fog Simple (decisions, 2026-11-20)

Spec: `docs/extensions/studio/BIOME-ATMOSPHERE-PLAN.md` ATM-3 + `ATM-IMPL.md` section 5. Code: `mc_content::atmos::fog` (`simple_tier`, `lerp_params`),
`client/src/atmos_client.rs` (`FogSetting`, `simple_fog`), `sky.rs` (`AtmosSky`), `game.rs` (`setup_fog`, `sky_env`).

1. **Setting key `atmos_fog`** (the brief), not ATM-IMPL's `atmos_fog_quality`: `auto` (default) / `off` / `simple`, Live, its own hub page Atmosphere (`PageId::Atmosphere`; Particles holds twelve controls already), category
   Atmosphere, `needs biome_atmosphere` (still default off, so a world looks vanilla until the player turns the master on). `auto` = `simple` until
   ATM-4 adds a fuller tier (it then adds `analytic`). The master `biome_atmosphere` lost its `.vk()` tag (the haze also runs on OpenGL); its hint now
   says particles are Vulkan only.
2. **No new draw code**: the haze changes the colour the game's own fog gets (via `SkyEnv.atmos`, mixed in before the time of day / weather / depth
   darkening, so night stays dark and the Deep still darkens it) and the fog end (`var10 = min(var10, profile far)`, right after `fog_scale`, so the
   Deep's eased void clamp stays the upper limit by construction). The sky dome takes `sky_tint` of the haze colour. No profile at the camera, master
   or `atmos_fog` off: `simple_fog()` is `None` and every hook leaves its input alone (bit-identical).
3. **Formula differs slightly from ATM-IMPL 3.1**: haze share at the fog's end is `1 - exp(-rho * (end - start))` (capped by `max_opacity`), not times
   `max_opacity` again, so the fog is exactly `max_opacity` hazy where the haze ends. The fog end never goes below 4 blocks (`MIN_FAR`).
4. Simple uses the density at the eye only (a fog layer below the camera does not show from above; Full will). The colour share is measured against the
   previous frame's fog end before the shortening (`atmos_base_far`; `sky_env` runs before `setup_fog`), so it cannot feed back into itself.
5. **Ease**: the 2-profile blend and its 1 s ease are ATM-1's `BlendState`; the per-tick fog values are interpolated by the frame's partial tick
   (`lerp_params`), so a border crossing has no 20 Hz steps. Fog runs without particles (particle quality off or the GL renderer): the tick keeps the
   blend and the fog blender going but no simulation and no Deep-dust replacement.
6. Nether / End: the dimension's fixed fog colour takes the tint too (the author chose the haze colour); only the overworld sky dome is tinted.
7. No `COMPAT` bump (no packet, block or format change).

8. Shots (`U:/mcwt/reports/atm3-shots/`, `tools/scripts/atm3_scene.py` + `atm3_shots.py`): a / border / b = full haze, half, none across a Desert | Forest
   border; deep-plain / deep-pack = the Deep tunnel; ident-branch == ident-main (no pack, master on) byte for byte. In the Deep the haze is nearly
   invisible by design: the depth darkening and the void clamp are applied on top of it, and the dust is untouched.

Open for the user: whether Auto should show as "Auto (Simple)"; a density cap above which Simple looks flat (a dense haze with `max_opacity` 0.9 ends the
view at `start + 2.3 / density` blocks).
