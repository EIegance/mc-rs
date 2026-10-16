## D-pending: P23 missing and mis-pitched sounds (user playtest)

**What.** Five user reports, checked against the reference and the goldens:
- Fixed, item in lava: `ItemEntity.tick` (`random.fizz`, 0.4, 2.0 + r * 0.4, at `y - yOffset`) drew its random and emitted
  nothing (`crates/mc-core/src/world/items.rs`). Oracle: `oracle_sounds` (worldsounds golden, ScenarioSounds).
- Fixed, fire put out in the sandbox: `extinguishFire` emits world event 1004 (`random.fizz`, 0.5, 2.6 + (r - r) * 0.8)
  for the server's broadcast; the sandbox had none (`crates/client/src/mining.rs`). Creative also makes the event on the
  client first (`ClientPlayerInteractionManager.instaMineBlock`), so creative hears two fizzes, as the original's single player.
  Unit tests: `a_fire_put_out_makes_the_fizz_event`, `a_fire_put_out_is_the_fizz_of_world_event_1004`.
- Vanilla, pitch up on XP pickup: `ClientNetworkHandler.handleEntityPickup` plays `random.orb` at 0.2 and
  `((r - r) * 0.7 + 1) * 2` (about 2.0) on top of the server's `random.orb` 0.1 at about 0.9. The Rust client does the same.
- Vanilla, pitch up on buttons: none found. The press is 0.6 and the release 0.5 in ButtonBlock, as in the port.
- Not reproduced by reading, open: lever and button presses silent in the sandbox. The server packets match vanilla (goldens
  worldblocks2, worlddoors, worldcontraption: 26 / 16 `random.click`; worldarmed, worldbow: `random.orb`). The client chain
  (`Event::Sound`, `client_play`, paulscode-style clamp, mixer step) is faithful. Check with `MC_SOUND_LOG=1` in the sandbox.
- Not changed, vanilla: fire ambient (`fire.fire`) is ported (`particles/display.rs`, sound_tests).

**Pitch chain, verified.** `SoundEventPacket` writes `(int)(pitch * 63.0F)`, clamped 0..255 (tracker `play_sound`, same
as vanilla), and the client reads `byte / 63.0F` (`named_sound_pitch`, unit test). `SoundEngine.play` hands the pitch to
paulscode, whose `Source.setPitch` clamps it to [0.5, 2.0] (checked in the bytecode of
`vendor-private/.../soundsystem-20120107.jar`); the mixer's step is `pitch * rate / device`. So every fizz (2.6 +- 0.8) plays at
2.0, as the original does.

**Alternatives.** Changing the pitch conversion to fit the ear: rejected, the chain matches the original. Emitting the sandbox
events through `hear` directly: rejected, the world's `entity_notify` is the one path both the server and the sandbox use.

**Evidence.** `oracle_sounds`: the sounds scenario (lever x2, stone and wooden button, lava item, orb, fire punched out,
second player at 40) identical; `-p mc-server -p mc-core` 511 passed 0 failed on GCP; client unit tests pass; clippy
`-D warnings` clean (mc-core, client, mc-server, all targets).

**Not done.** Multiplayer client creative: vanilla plays the local fizz too (`instaMineBlock`); `net_client/interaction.rs`
does not (the server's broadcast still plays one). Left: outside the sandbox report.
