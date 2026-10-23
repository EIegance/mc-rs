## D-pending: lazy_animation is an in-game row (Rust Graphics, Performance page, and the launcher)

What: the SOD-8 switch (`anim_lazy`, animated sprites written only when a draw samples them) gets the same wiring as the other
graphics options: key `lazy_animation=on|off` in `rust-graphics.txt`, an in-game row "Lazy Animated Textures" on the Performance
page (applies at once), a checkbox on the launcher's Extensions page, the sample file and the key-list tests.

Why: user rule of 2026-10-21: every client option is an in-game setting, not only an env var.

Design (mirrors `rod_fix`, the other renderer-dependent boolean):
- The default follows the renderer: on with `vulkan` (`anim_lazy::DEFAULT_ON_VULKAN`), off with `gl`
  (`gfx_options::default_lazy_animation`). A file without the key takes that default.
- `MC_LAZY_ANIMATION` (SOD-8's variable, the bench tools' `anim_check.py`) still wins over the file, with the same
  on/1/true/yes and off/0/false/no spelling. `MC_GFX_LAZY_ANIMATION` works like every other `MC_GFX_` key.
- The switch is set by `gfx_options::apply_live`, which runs at start-up, on every in-game edit (`edit_many`) and on the
  fall-back to GL (`fall_back_to_gl`, which re-resolves with `renderer=gl`). The game follows `anim_lazy::enabled()` every
  frame (`Game::sync_lazy_animation`), so no restart is needed.
- The launcher writes the key in its file order (after `rod_fix`) and moves it with the renderer like `rod_fix`, unless
  the user set it on purpose.

Alternatives: a tri-state `auto|on|off` (as `vk_tier`) would show "Auto" in the row; rejected because `rod_fix` already
gives the same behaviour with a boolean, and an explicit on/off in the file is what the launcher writes anyway.
Putting the row on the Details page was rejected: the switch does not change anything the player sees.

Evidence: `remote.py test --vm aws -k lazy_animation` (1 passed), `-k gfx` (80 passed), `-k graphics` (15 passed).
The picture is unchanged by design: `tools/scripts/anim_check.py` compares the hashes of both settings (SOD-8).

Options that are env-only or flag-only and have no row (left, not added): `MC_VK_FOG_RADIAL` (fog comparison on the
Vulkan emulation), `MC_SOUND=off|null` (audio device override), `MC_VK_WINDOW` (tests), `--width` / `--height` (launch
window size; a candidate for a Video page row, decide first), `--resourcepack` (the vanilla Resource Packs screen covers it).
`client_relight` is file-only on purpose since SRL-4 (the server extension `server-relight` replaced its checkbox).
