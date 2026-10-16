## D-pending: playtest-2 items P19-P21 re-checked on the integrated server

What: each item of the user's playtest 2 (`.gib/Playtest 2 notes/8-15-26.md`) reproduced live on the integrated path (`python -I tools/scripts/check_playtest2.py
--server integrated --only lead,ender,silver,plate,piston,dig,cart,beacon,table,web,noweb`; worlds `tools/screens/build_world_p2.py`), the client-side ones also
against Mojang's ORIGINAL server (`--server original`, same Rust client, 127.0.0.1) as the reference. `P2_SHOW=<regex>` prints matching client log lines.

| item | class | evidence |
|---|---|---|
| P19 leads | gone | lead used up, cow `leash=<player>`, no item entity (lead) |
| P19 enderman stare | gone | not angry looking away; angry=1 within 24 ticks of the stare (ender) |
| P19 creeper + skeleton = no disc | **real, fixed** | `CreeperEntity.die` was missing; `oracle_creeperdisc`: 4 discs, packets / estate / enbt identical |
| P19 monster egg in creative | gone | silverfish 0 -> 1 after one creative break (silver); `oracle_silverfish`, `oracle_creativemine` |
| P20 beacon | **real (client), follow-up** | server gives the effect (`oracle_beacon`; packet 41 arrives), the client drops packets 41 / 42 / 44 |
| P20 enchanting | **real (client), fixed** | `Event::Xp` never set the shared player's level (`sync_levels` is off in a server game): every survival table click was refused at level 0; live 30 -> 23 levels (table) |
| P20 stone pressure plate | **real (server), fixed** | the move handler holds the player outside the entity map (plates look entities up there) and the stone plate ignored players; wooden plate and string too; `oracle_plateplayer`, live (plate) |
| P20 piston delay | gone | block-by-block ticks identical to the original server (piston) |
| P20 block-break delay | gone | creative row of 4: 6-tick gaps (5 + 1) on both servers (dig); unit tests |
| P20 creative flight in cobweb | vanilla | `Entity.move` isInWeb (x0.25, y0.05, velocity zeroed): 80 ticks of flight: z 252.49 -> 246.32 (original) vs 252.50 -> 246.34 (integrated); without web 252.5 -> 211.8 (web / noweb) |
| P21 horse inventory while riding | gone | `check_multiplayer_net --server integrated --only horseride`: the inventory key opens the horse window |
| P21 minecart chest / hopper | gone | live: Chest / Hopper windows open; `oracle_cartmenu` |
| P21 minecart furnace | vanilla | no window in 1.6.4; coal in hand is taken (4 -> 3) (cart) |

Fixes: `mobs.rs` (`living_die`: creeper + skeleton attacker, `RECORD_13 + nextInt(12)`, after the other drops; ghosts count: `instanceof`), `redstone_io.rs`
(`calculateOutputSignal`: stone = living incl. players, wooden / string = any entity that cannot avoid traps - bats do), `players.rs` (`player_move` keeps a stand-in
copy of the player in the map for the move), client `apply_xp` (+ test), scripted steps `lookatent`, `screen:enchant:N`, `screen:beacon:P,S`, `fx=` / `ench=` in `dump`.
Tests: `oracle_creeperdisc`, `oracle_plateplayer` (golden: ScenarioCreeperdisc / ScenarioPlateplayer), `plates_bat` (a roosting bat presses neither a wooden plate nor a string; vanilla
source only), client `the_servers_experience_packet_sets_the_shared_players_level`. Mutants `tests/mutants/playtest2_recheck.py`: 12 of 12 killed (`remote.py mutate -n 2 --vm gcp`).
Alternatives: change `with_player` to leave the player in the map (every handler borrows it: too wide); make the plate look at the move's body (the string and buttons need the map too).

Follow-up (client, P20 beacon / every potion): `ClientNetworkHandler.handleEntityStatusEffect` (41: `new StatusEffectInstance(effect, duration, amplifier)`, `addStatusEffect`),
`handleEntityRemoveStatusEffect` (42: `removeEffect`, no modifier removal), `handleEntityAttributes` (44, `EntityAttributesPacket`: the attribute modifiers; on a multiplayer client
`onStatusEffectApplied` adds none itself), `tickStatusEffects` (client: durations count, nothing is removed, `%600` upgrade) for the body in `game/remote.rs`;
files `net_client/mod.rs` (packets 41 / 42 / 44 are "not handled yet"), `game/remote.rs`, `mc-core/src/world/effects.rs` (`add_effect` is private). No oracle: the
check is `check_playtest2.py beacon` (fx= must show `1:0:..` after the payment).
