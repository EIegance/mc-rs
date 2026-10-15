## D-pending: the fishing bobber and its line on the client; throwables splash when they enter water (a Sonnet; verified on the oracle)
**What (client).** `handleAddEntity` type 90 (`Entities::add_object`): a bobber of a player the client knows (the local player, or a table player;
a stranger's makes no entity) becomes that player's `fishingBobber` (`Entities::own_hook` for the local player, copied to `body.fish_hook` after
the net tick; `PlayerEntity.fish_hook` of a table player); `remove()` clears the field unconditionally, as vanilla's does. The velocity packet is
`lerpVelocity` (kept apart: `BobberEntity.lerp_velocity`), a position packet `lerpPositionAndAngles` (3 steps). `World::bobber_client_tick`
(`fishing.rs`, dispatched from `client_tick_projectile`): `Entity.tick`'s water, the lerp branch, then the server's flight without the server-only
parts (no thrower / hooked-entity checks, entities from the client's table, `takeDamage` hooks nothing); the bite's bubbles / splash are returned
as particles (the server's `bobber_after_move` is the same code with the draws only). A bobber that removed itself (1200 ticks in the "ground",
the void) leaves the table. `FishingBobberRenderer` (`entity_render::render_bobber`): the particle sheet's cell (1, 2) billboarded, then the
line as a 16-segment `GL_LINE_STRIP` (colour 0, lighting and texture off) from the rod's tip (first person: `Vec3d(-0.5, 0.03, 0.8)` turned by the
thrower's pitch, yaw and swing) or the model's hand (`bodyYaw`, `eyeHeight` 1.82 of a remote player; any third person view). `View` got
`perspective` and `thrower` (a `BobberThrower`: last / current place, angles, body yaw, attack progress, eye height). A player with a bobber out
holds a stick in the model (`player_equip`, `PlayerRenderer.renderSpecials`); the first person hand shows `fishing_rod_cast`
(`PlayerEntity.getItemSprite`). Client use (`FishingRodItem.startUsing` with `isMultiplayer`): the cast plays `random.bow` and swings the arm,
a retrieve (`retrieve()` returns 0 at once) only swings; the server's packets make and remove the bobber. The sandbox casts through
`World::player_use_fishing_rod` (the stale `the_fishing_rod_is_not_ported` test is replaced).
**Oracle.** Six screenshot scenes against the original client (`SceneShot` builds `FishingBobberEntity(world, x, y, z, thrower)`, `thrower=me` the
camera's player or `thrower=<N>` another scene player; the new `pond` world): `fish_cast_fp`, `fish_cast_fp_swing` (yaw 345, swing, partial 0.6:
found the `lastYaw` pin), `fish_cast_tp` / `fish_cast_tp_front` (views 1 and 2: the stick, the arm's swing, the body yaw), `fish_other` (two
other players, attack progress wrapping 0.9 -> 0.1, body yaw between ticks), `fish_bobber_close` (the sprite): all 0.000 %, `max 0`.
The client's tick and spawn handling are not an oracle matter (no packets): unit tests `a_bobber_is_the_fishing_bobber_of_its_player`,
`a_bobber_floats_in_a_pond_and_eases_towards_the_packets`, `a_bobber_in_the_ground_removes_itself_after_1200_ticks`, `the_fishing_rod_casts_and_reels_in`.
**Server (Part B).** `Entity.checkWaterCollisions` of a throwable (and, through `arrow_base_tick`, of an arrow; and of a firework rocket) sends
`liquid.splash` (volume `sqrt(vx^2 * 0.2 + vy^2 + vz^2 * 0.2) * 0.2` capped at 1, pitch `1 + (nextFloat - nextFloat) * 0.4` from the entity's Random)
to every listener; the port drew the two floats and sent nothing. The bubbles / splash particles are no-ops on a server (draws only, already there).
New scenario `ScenarioThrowwater` / `worldthrowwater` (a pond corridor; snowballs at pitch -20 / 60 / -5, an egg, an xp bottle, a splash potion,
an ender pearl) and `oracle_throwwater`. A client-ticked projectile (`remote_mob_move` on for the tick) collects its sounds instead of sending them.
**Alternatives rejected.** Drawing the line with immediate-mode GL (the original goes through the Tesselator's vertex arrays: same bytes);
a bobber of the table with the thrower as a pointer (an id lookup in `View.thrower` keeps the renderer free of the tables).
**Open.** The client plays none of its own sounds for ticked projectiles / bobbers (the splash of entering water, `random.splash` of a bite,
the step sounds: collected and dropped, as for the arrows); a bobber hooking a client boat is not modelled (`hookedEntity` is read only on a server);
`FishingBobberEntity` in a nether portal on the client only flags.
