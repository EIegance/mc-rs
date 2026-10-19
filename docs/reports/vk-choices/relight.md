# CROSSROADS vk-relight: caves lighter than the server's light?

**Question.** With `client_relight=on` the client draws light recomputed from the blocks (vanilla's own `findLight` rule), so the lava lakes and
caves that the server leaves unlit are lit and shown as vanilla shows them after a block update nearby. Is that what you want as the
Vulkan-track default, or keep the stale look (`off`)? Default now: `off` (vanilla look), as the doc says.

**Options.** `off` (the world's light as sent) or `on`. Same scene, same camera, same frame (GL renderer, seed 3 saved world of `overhang_b`):

| scene | off | on |
|---|---|---|
| `relight_cave_a`: a cave 47 blocks under the spawn, a lava pool beside the camera | `relight/relight_cave_a_vanilla.png` (lava and cave black) | `relight/relight_cave_a_relight.png` |
| `relight_cave_b`: a cave 13 blocks under the spawn, lava 2 blocks away | `relight/relight_cave_b_vanilla.png` | `relight/relight_cave_b_relight.png` |

(PNGs are git-ignored; they are in this folder in the worktree of the slice.)

**Numbers.** Over the 441 loaded chunks of that world the overlay lights 67052 block-light cells and 10163 sky-light cells that the world holds
darker, and darkens 221 / 2165 that it holds brighter (stale-bright cells). Cost: about 3.6 ms a chunk arrival including the packet decode
(release, GCP VM). Frame time is unchanged (the light is a read).

**Recommendation.** `on`: it is what vanilla itself shows after any block update near the lava, and the image is what the level of light says
it should be. Keep `off` as the default for the GL parity gate.

Reproduce: `MC_GFX_CLIENT_RELIGHT=0|1 python -I tools/scripts/screens.py rust relight_cave_a`; `MC_RELIGHT_REPORT=1` prints the counts and spots.
