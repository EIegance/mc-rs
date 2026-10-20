## D-pending: the own player burns by the synced flag (P8-7)

**What.** On a client of a server (single player is one too) `Entity.isOnFire()` of the local player is `!immuneToFire && (fire > 0 ||
getFlag(0))`, and `Entity.baseTick` makes the client's `fire` 0 (`if (world.isMultiplayer) fire = 0`) and writes data 0 bit 0 only
`if (!world.isMultiplayer)`. So the own player's burning is the server's flag, which packet 40 carries to the player itself.

**Cause (two parts).**
1. `net_client` read bit 5 (invisible) of the own entity's data 0 but not bit 0: a new `Event::SelfFire(bool)` (set in `game/remote.rs`
   on `body.base.fire_flag`) carries it.
2. `World::player_base_tick` (shared by the server player and the client's walking body) ran the server's fire code on a client too: it
   counted the timer down / dealt `ON_FIRE` damage and wrote `set_fire_flag(timer > 0)` each tick, erasing the synced flag. Now, as
   vanilla: `is_multiplayer` -> timer 0, no flag write; and the lava `takeDamage` (always false on a client) is skipped there (the
   `setOnFireFor(15)` after it stays: the timer is above 0 in the lava tick, as vanilla's).

The overlay (`renderOnFireEffect`) and the flames of the own body in F5 (`post_render` -> `render_on_fire`) already existed and are
pixel-identical in scenes; they only never saw a burning own body in a connected game.

**Evidence.** Scenes `view_back_fire`, `view_front_fire` (new: F5 with `fire=1`, the oracle client's own player burning; `own_player_at`
gets the timer) and `view_fire`: 0.000 % on GL, `view_back_fire` / `view_fire` 0.000 % on Vulkan (`vk_look.py`). Tests:
`net_client::tests::the_own_player_burns_by_the_synced_flag` (integrated server: the flag comes, then goes with the fire),
`mc-core/tests/client_fire.rs`. Live: `tools/scripts/check_p8_7_fire.py` (`--server rust|integrated`, `--view 0|1`): burning in the fire and
after leaving it, not burning once out; the `--do state` line gained `burning`.

**Not done.** `voidTick` damage on a client body (`player_take_damage(OutOfWorld)`) is likewise false in vanilla and still runs
locally: not touched here.
