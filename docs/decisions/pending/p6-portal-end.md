## D-pending: P6-portal - creative nether portal (P6-9) and the End not drawn after entering (P6-10): both vanilla / not reproduced

**P6-9, a creative player does not go through a nether portal at once.** Not reproduced; the port already does what the original does.
`PlayerEntity.getMaxNetherPortalTime()` is `abilities.invulnerable ? 0 : 80` and `Entity.baseTick`'s `portalTime++ >= max` makes the first
tick in the portal block change the dimension. New oracle `worldcreativenether` (`ScenarioCreativenether` extends `ScenarioPortal`: creative
from tick 3, no pigman; `ScenarioPortal` gained `dumpNetherAt98`, default true, so its goldens are unchanged): the player is in the Nether at
tick 17 (walk-in at 8, a survivor's 100) and walks out; `oracle_portal::creative_nether_portal_matches_oracle`: 70 ticks, every packet and both
worlds identical, with no port change. Live: `tools/scripts/check_p6_portal.py` (the Rust client on its integrated server and on
`mc_serve`, creative by `gamemode 1`): the client's world is the Nether's 4-5 state lines after the walk, a survivor's after 31 lines (80 ticks).
Client test `a_creative_player_goes_through_a_nether_portal_at_once` (world made creative, `/gamemode 1`, survivor 80). The client only
shows the overlay / nausea (`portal_tick`, Q8); nothing on it delays a change. Open: what the player saw; a cooldown (10 ticks, renewed while
touching a portal) or a flying player that passes a 0.25-thick portal between two packets would feel like a delay and is vanilla too.

**P6-10, the End island and platform not drawn until a rejoin.** Not reproduced for a player who walks into the portal: the client's End world
holds the platform chunk and the obsidian (`the_end_after_the_switch_has_the_platform_in_the_world_and_marked_for_meshing`: block column
identical to the server's, the platform column dirty in the new mesh queue, none of the overworld's), and the GPU picture of the live run
(`check_multiplayer_net.py --only remote_end --server integrated`: platform, end stone, dark sky). A CREATIVE walker is D238's original bug:
`handlePlayerMove` goes on with the overworld after the portal, puts the player at the packet's overworld coordinates inside the End, the End's
chunk map follows, the platform chunks lose their watchers and **`World.tickEntities` drops the player's entity, which is what sends the
pending chunks (`ServerPlayerEntity.tick`)**: no chunk of the platform is ever sent again. New oracle `worldendcreative2` (`ScenarioEndcreative2`:
as `endcreative`, but the probe client ANSWERS every teleport the way the vanilla client does): `oracle_endcreative2`, 200 ticks identical - the
echo does not bring the chunks back (the dedicated server sends the player back as "moved too quickly"). The live client shows exactly that
(`check_p6_end.py --mode 1`: it stands at (100, 49, 0), 0 chunks, the body does not tick). Unverified against the original: the integrated
server's OWNER (exempt from "moved too quickly": `player.move` over the whole distance, then `PlayerManager.move`); the port follows the
Java, and the live integrated run still sends no platform chunk, (by D238's mechanism: the player's entity leaves the End's tick list, and that tick sends the pending chunks; not traced further here). An oracle with a
singleplayer owner (client jar's IntegratedServer) would settle it. Not changed.

Side find: the earlier Q2 / B4 client test teleports the player into the End portal with `teleport_player_at`; the client then stays at the
overworld coordinates in the End (a stale teleport target), and `chunk_under_the_body` passes on the chunk around THOSE coordinates. The new
walking test is the one that pins the platform.

**Captures.** The return home (tick 71, the walk back into the portal) makes `worldcreativenether` non-deterministic at the tick after it, on both
VMs and at any `-j` (two outcomes: other identity hashes of the ticking chunks, one chunk packet 1 byte longer), also when the return is delayed
by 60 ticks; the run therefore stops at tick 70. With 70 ticks it is deterministic on GCP and Oracle (same sha). Goldens (`worldcreativenether`,
`worldendcreative2`) on GCP, `worldcreativenether` also on Oracle. Not investigated: why a creative player's return differs from the survivor's.
**Mutants** `tests/mutants/p6_creative_portal.py` (11 of the portal timer / creative abilities).
