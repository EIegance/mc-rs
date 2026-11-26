# PT22-BUGS: chickens flapping (B1), glass under water (B2)

Status: NOT root-caused. No code change to the game; tests and a shot rig only.

## B1 chickens flap all the time
- Render and tick match 1.6.4 (`RenderChicken` bob = (sin(oFlap..wingRotation) + 1) * (oFlapSpeed..destPos); `chicken_client_tick` = `onLivingUpdate`).
- Server: a chicken walking on a floor has EXACTLY the floor's y on every ground tick (`mc-core/src/world/chicken_ground_tests.rs`, 6 chickens x 1200 ticks).
- Client: a chicken fed relative moves on a floor (entity_net_smooth on and off, y exact or one step above) is on the ground on every tick but the spawn tick
  (`a_chicken_walking_on_a_floor_stays_on_the_ground_...` in `net_client/entities.rs`).
- Found failure mode (vanilla physics, kept out of the test): a server y that rounds to one 1/32 step BELOW the floor (`floor(y*32)`) puts the client box
  inside the floor; `Entity.move` does not clamp it, the chicken sinks, `onGround` stays false and the wings flap until the next packet. The server does
  not produce such a y on full blocks (probe above), so the user's case needs another source (a floor top that is not a multiple of 1/32, e.g. a lily pad;
  terrain steps with the 4-unit send threshold; or something only the real server + client pair shows). Needs a playtest log (`g=` / `fs=` of the
  remote anim dump, game/remote.rs) from a flapping chicken.
- Not done: a client-side snap of a box that is <= 1/32 inside a floor (it would differ from vanilla physics; decide after the real case is known).

## B2 glass under water
- Rig: world `ptwg` (tools/screens/build_world.py), scenes `pt22_gw_*`, `tools/scripts/pt22_glass_water_shots.py`; shots in `U:/mcwt/reports/pt22-bugs/before/`
  (`<scene>_default` = options at defaults, `_vanilla` = clear_glass_water and translucent_sort off).
- From above (scenes a-e) default and vanilla differ in at most 60 pixels: no missing water overlay found with plain glass and stone bricks under 4 blocks
  of water. Underwater scenes (f-j) are dark (light under 4 water blocks) and differ only by the translucent sort / water side faces.
- Not reproduced; candidates left: stained glass / panes (translucent layer, sorted by quad centre), glass at the water surface level, LOD / fade.
  No fix, no "after" shots.
