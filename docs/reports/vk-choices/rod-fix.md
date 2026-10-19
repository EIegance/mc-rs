# CROSSROADS rod-fix: where does the fishing line start?

**Question.** 1.6.4 draws the line from an approximate place. With `rod_fix` on it leaves the tip of the rod as drawn. Keep it `off` for
the GL renderer (exactly vanilla, the provisional default) and `on` for Vulkan (the track's assumption, Q2)? Or on for both?

**Options** (same scene and camera; `vanilla.png` is the original client's frame where an oracle capture exists):

- `off`: vanilla. The first person line starts at a fixed view offset `(-0.5, 0.03, 0.8)` turned by yaw / pitch and the swing, so it
  ignores the FOV, the aspect ratio, the view bobbing and the hand's real place; the third person / other players' line starts at fixed
  body offsets, so it ignores sneaking, riding and the arm's swing.
- `on`: first person, the sprite's tip carried through the hand pass's matrices (hurt tilt, bobbing, lag, equip, swing) and from the hand's
  projection (70 degrees) into the world's (any FOV and speed): the same place on the screen and the same depth. Third person and other
  players: the tip of what the arm holds (the rod, or the stick that stands for it while a bobber is out), read from the model-view matrix.

**Pictures** (`docs/reports/vk-choices/rod-fix/<scene>/{off,on}.png`; the images are not tracked by git, regenerate with
`MC_GFX_ROD_FIX=1 python -I tools/scripts/screens.py rust <scene>`; the first nine are the original's `fish_*` scenes, with `vanilla.png`):

| scene | what it shows |
|---|---|
| `rodfix_fp_fov70`, `rodfix_fp_fov110` | first person at FOV 70 and 110: off starts the line in the air to the left of the rod's tip, on at the tip |
| `rodfix_fp_swing` | mid swing, FOV 90 |
| `rodfix_fp_move` | player and bobber moving between two ticks, FOV 110 |
| `rodfix_tp_back` | third person from behind: the standing player's vanilla origin is within a pixel of the stick's tip (no visible change) |
| `rodfix_tp_front` | third person from the front, the arm swinging: on starts the line at the stick's tip, off at the hand |
| `rodfix_other_stand`, `rodfix_other_sneak` | another player's rod |
| `fish_cast_fp`, `fish_cast_fp_swing`, `fish_move_fp`, `fish_cast_tp`, `fish_cast_tp_front`, `fish_move_tp`, `fish_move_tp_front`, `fish_other`, `fish_bobber_close` | the vanilla-pinned scenes; off is 0.000 % against the original |

**Numbers.** No frame time to speak of: the line is 17 vertices; the fix adds one 4x4 inverse per frame in the first person and one matrix
read-back per rod holder in view in the third person. Off runs none of it.

**Recommendation.** Off for GL (vanilla look, as the track's rule 2 demands), on for Vulkan. The fix is a visible improvement wherever
the line's start is off by more than a pixel (every FOV other than 70 x speed 1.0, swinging, sneaking, riding); standing still in
third person it changes nothing visible. Provisional until the user decides (the launcher checkbox and `MC_GFX_ROD_FIX` switch it).
