## D-pending: MC|AdvCdm (command block editor payload) and the menu of zombie / skeleton horses

**What.** The last two reachable server panics of REVIEW_2026-10-15 3.1 (items 5-6).
1. `MC|AdvCdm` (`ServerPlayNetworkHandler.handleCustomPayload`) is ported: `Net::command_block_payload` (interact.rs).
   Order as vanilla: `areCommandBlocksEnabled()` false -> chat `advMode.notEnabled`; else `canUseCommand(2, "") && creative`
   false -> `advMode.notAllowed`; else read x, y, z (ints) and `Packet.readString(256)` (short length 0..=256, then chars);
   a short or missing payload, a length over 256 or negative does nothing (vanilla prints the exception); a position without a
   `CommandBlockBlockEntity` does nothing; else `World::command_block_set_command` (`setCommand` + `markDirty` + `notifyBlockChanged`,
   which sends the block change and the block entity packet 132 type 2 to the watchers) and the chat
   `advMode.setCommand.success` with the command as its only argument. All messages: no colour, `system` flag true, through
   `send_chat` (the chat-visibility filter of `sendPacket`).
2. `Net.command_blocks` (`enable-command-block`) is new; `mc_serve` sets it from the settings. `Settings::unsupported`
   still refuses `enable-command-block=true` (command blocks do not run: `CommandBlock.neighborChanged` / `run` are not
   ported), so a live `mc_serve` only answers `advMode.notEnabled`; the enabled path is exercised by the oracle test.
3. Zombie (3) and skeleton (4) horse menus: only the name table was missing (`HorseBaseEntity.getName`: "Zombie Horse",
   "Skeleton Horse"; an unknown type is "Horse"). The port's `horse_interact` already covered them (angry horse, no armour,
   no chest). The chest-size assert next to it stays: a horse with the chest flag but an inventory of 2 (NBT `ChestedHorse` on a
   horse / undead horse) makes vanilla's `HorseMenu` read slots past the inventory; not reached by any scenario.

**Why.** Panics reachable by any creative op (command block editor) or by `/summon EntityHorse {Type:3,Tame:1b}`.

**Alternatives.** Keep `enable-command-block=true` refused (done: execution is a separate feature). A command with an unpaired
surrogate panics ("not ported": the chat JSON goes through Rust strings) - only reachable with command blocks enabled.

**Evidence.** Probes `advcdm` (op-permission-level 2, enable-command-block true), `advcdm2` (disabled), `horseundead`
(captured on GCP, deterministic); tests `oracle_advcdm` (2 tests) and `oracle_horseundead`: packets, entity states and the
saved chunk identical. Mutants (18): survivors: `block_entity_mark_dirty` deleted (`updateNeighborComparators` of the
command block: a comparator beside it reads the success count, which `setCommand` does not change, so nothing observable
happens; equivalent for the oracle), the donkey name (covered by `oracle_horseinv`, run with the mutants).
