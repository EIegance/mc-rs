# Smooth Skies: always on, no setting (2026-11-19)

User 2026-11-19: "Smooth Skies should be on by default, btw. If it's even a setting, it shouldn't be."

## Decision
- Smooth Skies (`client/src/smooth_sky.rs`, Vulkan renderer) is always on. The user's answer makes it a fixed part of the
  Vulkan path, not an option.
- Removed: the registry row `smooth_skies` (Graphics > Fog in game, Distant Terrain on the launcher page), its key in
  `lod_cfg::KEYS`, and `lod_cfg::Params::smooth_skies`. Generated docs (`docs/ref/SETTINGS.md`) and the player guide row are
  removed too.
- Old saved `smooth_skies=...` lines in options files are ignored (no registry row, no error).
- Debug switch: `MC_SMOOTH_SKIES=0` turns the path off for A/B pictures. Read once; undocumented to players; not a setting.
- The code path is unconditional: `smooth_sky::enabled()` returns true unless the debug switch is set. Vanilla fog and sky
  are the GL renderer's (unchanged) and the Vulkan path with the debug switch.

## Notes
- `tools/scripts/smooth_skies_shots.py` still writes the removed key for its bench pictures; it is harmless (ignored) and
  `MC_OPT_SMOOTH_SKIES` no longer does anything. Left as is (bench helper, not game code).
- Historical notes (`docs/decisions/pending/smooth-skies.md`, the archive, PLAYTEST-0.7.17) keep their old wording.
