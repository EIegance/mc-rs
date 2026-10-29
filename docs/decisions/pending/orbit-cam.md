# ORBIT-CAM decisions (builder, 2026-10-28; spec: the user's orbit camera brief)

Setting rows (registry, page Quality of Life > Camera): `orbit_cam` on, `orbit_min_distance` 4 (2..8), `orbit_max_distance` 24 (8..32),
`orbit_fov` 100 % (50..100). All Live, read from the settings store each frame (no typed view, like `inv_sort`). Key `key.orbitcam`, V.

Decided here (change any of it with one line):
- **The Zoom page is now "Camera"** (same PageId `Zoom`): Quality of Life held its 12 controls already, so a new nav had no room. The
  zoom rows are unchanged; the orbit rows join them. Alternative: a new hub category.
- **V is also the Deposit key's default** (Inventory Sorting). They never act together (V in the world with no screen open; Deposit with a
  container open), and the Controls screen does not mark that pair red. Rebinding either is free.
- **Player stands still**: movement, jump, sneak, sprint, attack, mine, use, drop and pick-block input are ignored while on (a held use is
  released). Hotbar number keys, chat, inventory and Esc still work. The player stays in the world and can be hurt. Not a setting.
- Crosshair, block outline and hand hidden; the body is drawn as in F5 (the view sets `perspective` 1 and gives F5's back on exit; F5 is
  ignored meanwhile). FOV unchanged by default (`orbit_fov` narrows it, eased in).
- **Screens do not end it**: Esc menu, inventory, chat keep the orbit view behind them (V and the mouse do nothing while a screen is open);
  closing the screen returns to it because it never left. It ends on V, the setting off, death, a dimension change, sleeping, leaving the world.
- Start (changed 2026-10-28, user): straight back along the player's own look, the same yaw and pitch as the F5 back view, no side
  offset, no tilt; only the distance glides out (from a short distance) to 8 blocks (limited to the min/max). The pitch is limited to the
  orbit's -10..85, so a look more than 10 degrees up starts at -10 (widening the limit would change the orbit; say if you want it).
  Pivot is the eye (not the body's middle), so the head is the screen centre.
- Max distance default 24 (was 16), range 8..32 (was 8..24), so the wheel reaches further out.
- Pan (mouse, no button): +-12 deg sideways, 12 up, 8 down, about the camera, `tanh` soft limits + critically damped spring, stays where left.
  Orbit (middle button held): free yaw, pitch -10..85 with the same easing. Wheel: 12 % per notch. Middle click does not pick blocks meanwhile.
- Collision: the F5 camera's eight rays (`clip_distance`, shared with F5), cut at once, eases back out (about 0.1 s). Same information as F5.
- Ends at once on exit (no glide out). Multiplayer: client only, nothing is sent.
