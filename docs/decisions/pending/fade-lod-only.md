# fade-lod-only (branch fade-lod-only; supersedes the "One Fade In" part of settings-audit-fixes.md)

## User decision 2026-11-25 (verbatim)
"the dithering should be exclusively for LOD terrian not native terrain, cause it seems like random chunk updates make the game redeitehr and load in random chuncks that typically would just insta refresh with no visisasble change"

## Built
- `chunk_fade_in` ("Fade In", Video > Details, default ON, Vulkan) drives only the LOD birth fade (`lod_cfg` `fade_in` -> `lod_draw` -> `set_birth_fade`). Real chunks never dither or fade, on a remesh or on first load: `vk_backend::apply_fade` always gives the native terrain 0 s (`FadeOptions::native_seconds`), so the terrain pass is the one it always was.
- Hint (vanilla-sounding): "Distant terrain fades in instead of popping in. Nearby chunks always appear at once."
- Old config keys: `chunk_fade_in` still parses (now meaning the LOD fade only; the level-2 migration of `lod_fade` is unchanged); `chunk_fade_time` is still parsed and written but unused, so it is `Shown::FileOnly` (no screen, launcher or search row).
- The renderer's `Terrain::set_fade` stays (a renderer capability, test `terrain_lean`); nothing in the client turns it on. The `MC_GFX_CHUNK_FADE_HOLD` screenshot hook no longer reaches the native terrain.
- No default changed (Fade In stays on; for real chunks that is now a no-op).
