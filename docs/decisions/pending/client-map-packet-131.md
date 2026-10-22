## D-pending: the client takes maps from packet 131 and no longer paints them itself

**What.** `NetClientHandler.handleMapData` is ported: packet 131 with item id 358 (`FilledMapItem.getMapData(id, world)`, a new empty
`SavedMapData` when the client has none, kept in `world.maps`) runs `SavedMapData.update(byte[])` (`MapData::update` in
`crates/mc-core/src/world/maps.rs`): kind 0 = a colour run down column `d[1]` from row `d[2]`, kind 1 = the decorations replaced (`icon-<i>`,
type = `d >> 4`, rotation = `d & 15`), kind 2 = the scale. Any other item id is only logged ("Unknown itemid"). The client side of
`FilledMapItem.tick` is `if (!world.isMultiplayer)`: `map_item_tick` returns at once on a multiplayer world, so the client no longer makes
`map_N`, rewrites the stack's damage or paints (the guard-audit item "listed, not fixed (maps)"). The held map (`ItemInHandRenderer`) and the
map in an item frame (`ItemFrameRenderer`) draw `world.maps.get(id)` only, which is vanilla's null check on `getSavedMapData`.

**Also on a multiplayer world (vanilla `getSavedMapData` makes no data when `world.isMultiplayer`):** `UpscaleMapRecipe.matches` (client crafting
grid) reads the existing data's scale and says "no" for a map the client has none of; `FilledMapItem.onResult` of such a map is a vanilla
`NullPointerException` and panics here as "not ported" (unreachable with the vanilla server: the server sends the scale packet to every map in
the main inventory on its first tick).

**Why.** Packet coverage audit and guard audit both listed it: a server game's picture depended on the client's local computation, which
disagrees with the server (the client's terrain, its own spawn point, a respawned world). Single player is the same path (integrated server).

**Evidence.** Server side was already compared with the original (packets 131 of a held map, of item frames; `oracle_maps`,
`oracle_mapframe`, `oracle_b4cmap`, `oracle_b4qmap`, `oracle_b4qmap2` identical, re-run after this change). Client:
`packet_131_fills_the_clients_map_with_colours_icons_and_scale` (wire decode of all three kinds, the negative bytes, the unknown id, a map made by
its first packet), `a_clients_filled_map_is_not_computed_locally`, `a_held_map_reaches_the_client_through_the_server_packets` (integrated server,
held map: after the player puts it away the client's colours, decorations and scale equal the server's).

**Alternatives.** Keep the local computation as a fallback (rejected: bug-for-bug is the packet's data, and the fallback made the maps depend
on the client's loaded chunks). A client scene against the original client's held map: not done (the renderer was compared earlier from the
same data; only the data source changed).

**Left.** Out-of-range runs / empty arrays panic with the Java exception named (a vanilla server never sends them). A dimension change makes a
new client world, so the maps are lost there as in vanilla (the server's holder is not reset, so the packets that follow are only the changes).
