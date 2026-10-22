## D-pending: P7-9 sleeping name tag under the ground is vanilla (scenes + live run), scene players cull as RemoteClientPlayerEntity

**What.** Playtest 7 P7-9: the name tag of a sleeping player hangs under the ground. Checked against the original client instead of by
code reading:
- New scene kind: `player ... sleep=<x>:<y>:<z>` (SceneKinds.java: `trySleep` on the `RemoteClientPlayerEntity`, size 0.2, eyeHeight 0.2,
  camera offset; scene_entities.rs: the same state) and world `bed4` (four beds, one per facing, build_world.py). Scenes
  `nametag_sleep_{far,high,low,back,close}` (all four facings, five camera angles, tags on): 0.000 % against the original.
  In the original's own frames the sleeper's tag is drawn under the ground too (the tag anchor is y_entity - 1.0 = 0.0625 under the
  floor of the bed block: `dy - eyeHeight(0.2) - 1.5 + height(0.2) + 0.5` with y_entity = bed + 0.9375), seen through the grass by the
  depth-less dim pass; so the report is vanilla, not a Rust bug. The previous agent's code reading was right.
- Live (check_p7_9_sleep_tag.py, two Rust clients on mc_serve): the watcher's table holds the sleeper at y 4.9375 (bed 4 + 0.9375, the
  server's 1/32 grid), height 0.2, eye 0.2, sleeping, bed (252,4,253) - exactly the scene state that matches the original. After waking:
  eye 0, height 1.8, y 4.1. The own player in F5 never draws its own tag (`entity == camera`).
- Found while doing it (harness, not game): `game.rs` culled a scene's players with `remote = false` (viewDistanceScaling 1), so players
  with a 0.2 box 13+ blocks away vanished in scenes while the original (RemoteClientPlayerEntity, scaling 10) drew them. Scene lists now
  cull with `remote = true`. (In a real game the lists were already right.)
- New client script step `peers` (every other player: place, size, eye height, sleeping, bed).

**Alternatives.** Moving the tag up for sleepers: would be a deviation from the original; refused (hard rule 1). A mod could do it.

**Evidence.** screens.py oracle + all for the five scenes: 0.000 %. Live run printed the table above. Not run on the PC after the
coordinator's no-PC order: unit tests / clippy on aws (see report).
