## D-pending: S6 command blocks (they run), and the client's command block editor

**What.** (1) A command block now executes. `CommandBlock.neighborChanged` (a rising edge of `hasNeighborSignal` sets metadata bit 0 with flags 4 and
schedules the tick, rate 1; a falling edge clears the bit) is `World::command_block_neighbor_changed`; `CommandBlock.tick` is
`World::command_block_tick`: `CommandBlockBlockEntity.run` (nothing on a client world) goes through the new `ServerHooks::command_block_run`, the count it
returns is stored (`SuccessCount`, the comparator output) and `updateNeighborComparators` follows. Before, any neighbour update of the block hit the
"neighborChanged of block 137 not ported yet" panic in `liquid.rs`. (2) The server side (`Net::command_block_run_impl`, `commands/mod.rs`): with
`enable-command-block` off (`areCommandBlocksEnabled`; the integrated server: always on) the run is 0; else `run_command(world, Source::Block, command)`.
`Source::Block` is the command block as a `CommandSource`: name = its `CustomName` ("@" or the named item's name), `canUseCommand(level, _)` = `level <= 2`,
`getCommandSourceBlockPos` = its own position (selectors `@p`/`@a`/`@r` with `r`, `x y z`, `c`, `m`, `l`, `score_`, `name`, `team` work relative to it), the
dimension of its world, `sendMessage` = nothing, not a player (`asPlayer` fails: `/kill`), and `testfor` (only a command block may test) now parses the player.
`CommandManager.sendSuccess` reads `commandBlockOutput`: it gates only the message to the other operators (the console always logs a command block's
feedback); `/gamerule commandBlockOutput` from the block takes effect for its own `sendSuccess` at once (`BlockSource::output`, kept current by `/gamerule`).
The entity events a command made are drained at the end of the run, so their packets come in vanilla's order. (3) `enable-command-block=true` is no longer
in `DedicatedSettings::unsupported()`. (4) Client: `CommandBlock.use` runs on the client in `ClientPlayerInteractionManager.useBlock`
(the server's `openSignEditor` opens nothing for a command block): `block_has_use` knows the block, a right-click opens `CommandBlockScreen`
(`command_block_screen.rs`, replaces the "not ported" message screen): the text field (32767 chars) with the block entity's command, "Console Command" /
the `@p @r @a` hints, Done (active while the trimmed text is not empty; Enter) sends `MC|AdvCdm` (x, y, z ints + `writeString`), Cancel / Escape close.

**Why.** Audit S6 (COVERAGE_GAPS G10) and QUEUE P20 ("command blocks do not execute"). The server was already half there (`MC|AdvCdm`, the block
entity and its NBT, the comparator reading `SuccessCount`).

**Alternatives.** Running the command after the world tick from a queue (cheaper plumbing, but the command's effects would come after the other scheduled ticks of
the tick and `SuccessCount` / the comparator one tick late): rejected, `ServerHooks` already gives the world a synchronous way into the server's state
(`with_hooks`). A `world` argument for `send_success` (59 call sites) instead of `BlockSource::output`: rejected for the churn.

**Evidence.** `oracle_cmdblock`: `worldcmdblock` (ScenarioCmdblock, 362 ticks, two players: five command blocks powered by a redstone block / lever / button /
a named block / a comparator with a lamp; rising edges only, stone placed and removed beside blocks that are on and off, a piston facing a command block,
pulses shorter than the block's tick, 48 commands: say tp give testfor gamerule commandBlockOutput invalid empty time kill effect gamemode selectors with
arguments scoreboard commands above level 2 (kick deop stop) me help seed ...) and `worldcmdblock2` (`enable-command-block=false`): all packets of both
connections, entity states and the saved chunks' block entities (`Command`, `SuccessCount`, `CustomName`) identical. Scenes `cmd_gui`, `cmd_gui_empty`
(`cmdgui=<ticks>:<mouseX>:<mouseY>:<command>`, SceneShot `PinnedCommand`): 0.000 % pixel mismatch against the original client.

Mutants (`tests/mutants/S6_cmdblock.py`, oracle VM): 17 of 18 killed; the survivor (the final `drain_entity_events` of a run) is equivalent: every command
drains its own entity events. Both goldens captured on GCP and the Oracle VM with the same sha256. Probe pitfalls found: `/weather` without a duration and a
`/tp` far away (chunk population with unseeded entity Randoms) make a capture non-deterministic; `/gamemode 0 @a` takes the operator out of creative mode, after which
`MC|AdvCdm` is refused and the block keeps running its old command.

**Open.** A command that replaces its own command block (none exists in 1.6.4) panics ("not ported"); command blocks in the Nether / End slot and a redstone
clock were not probed (the code path is the same slot-agnostic one).
