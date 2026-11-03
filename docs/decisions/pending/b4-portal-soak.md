## D-pending: B4 portal / dimension-travel soak (28 scenarios against the original)

**What.** 26 passing differential tests (`oracle_b4*`: every packet, the player's state, entities and Randoms of all three worlds, every tick)
and 2 open (`#[ignore]`: `b4mp2crowd`, `b4endout2`). Probe base `ScenarioDims` (+ `Dimmake`, `DrawTrace`, which can trace `World.random`), player
quirks `ScenarioB4q`, legs `ScenarioB4legs`; harness `tests/common/dims.rs`. 119 blocks outside the overworld are set with the forcing flag.

| suite | scenario |
|---|---|
| b4end90, b4limbo | nether portal block in the End (old dimension 1: the placing is skipped, the player is in limbo) |
| b4n119, b4endout | end portal blocks in the Nether / End: the player; items, orbs, mobs, carts, dying mobs OUT of the End to the overworld spawn |
| b4zoo, zoo2, zoo3, mp2dying | ~25 entity kinds Nether<->OW, old-AI monsters with targets in the other world, dying mobs |
| b4q{menu,eat,water,dead,ride,leash,map,map2,pet,rain} | player quirks at a crossing (chest open, eating, water, death, riding, leash, maps, pets, rain) |
| b4blocks, b4mp, b4mp2, b4ghost | stacked/broken portals; two players crossing opposite ways; nine entities onto the End platform; zombies hunting the player |
| b4high/low/edge/yaw | portals at y 250+, y 1..3, x 29,999,990 (setBlock ignores >= 30M), the player looking at yaw 123.5 |

**Fixed (cause -> fix).** Mobs with a target in the other world drew differently -> ghosts (`World::ghosts`, `foreign_refs_of`,
`adopt_foreign_players`, `entity_or_ghost`). Monsters never crossed an End portal (early returns) -> `animal_tick` wrapper. 119 default
full-cube bounds kept an item in the Nether -> `collision_shape`. Player leaving the End by a nether portal -> limbo
(`add_limbo_player_entity`). Maps shared across worlds (`map_player_moved`, noSky, Nether rotation). `PlayerEntity.remove()` closes menus at a crossing
(`player_removed_menus`, `menu_dim`), respawn copies SelectedItemSlot, absorption version. Items/orbs/carts/boats: the copy `changeDimension(1)` makes
is taken in the middle of `Entity.move`, before the fire step (`fire` -1 vs 0): `World::move_fire_before`. Captures were non-deterministic (identity hash
shift from the IO thread): `ScenarioDims.before` re-closes `oracle.iogate`.

**Original's oddities.** Limbo player (End -> Nether by a nether portal); `EndPortalBlock.onAdded` removes itself outside the overworld unless
forced; the portal cooldown is renewed while touching a portal; the End platform placing adds the y offset twice; after `changeDimension` the old
object's move goes on in the DESTINATION world at the scaled coordinates (End -> overworld at x*8: it reads and so generates chunks there, 4*289 draws of
`World.random` for a spider on the chunk border: `b4endout2`); a made entity burns one Random and 3 `Math.random`.

**Open (B4d, 2026-11-03).** Nothing of the original list is open any more: `b4endout2`, `b4mp2crowd` (B4b: the move tail in the destination), maps of two
dimensions (B4c `b4cmap`), `read_entity` + `Riding` (B4b `b4ride`), the bobber in an end portal (B4b `b4bobber{,2}`), the respawn's `PlayerEntity.remove()` drops
(B4b `b4qdead2`) and `leftdragon` (identical, un-ignored) all pass; all 35 `oracle_b4*` re-run identical. Last piece: the End EXIT (`leave_the_end`) did not call
`PlayerEntity.remove()` (cursor stack + crafting grid drop in the End at once): fixed, oracle `b4qend`.

**Mutants** (`tests/mutants/b4_portal_soak{,2,3}.py`, `remote.py mutate -n 2 --vm oracle`): 32 mutants of the transfer code, 19 killed. 3 equivalent
(yaw of the arrival, `y = 50` before `place_at`, the old object's position before the NBT copy). 10 survive all 25 tests: ghost position of the leaving
player, map holder of a limbo player, portal cooldown copy to the End, `alive` for a dying mob in End -> Nether, the foreign-ref radius / player / kind /
refresh (two redundant routes), leash holder back, the player's own grid in `player_removed_menus` (covered by the open-menu part).
