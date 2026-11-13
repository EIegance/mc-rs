# VOX master OFF: vanilla-parity read (2026-11-12, read-only, main 976710c30)

Question: with `villager-overhaul` off (`World.vox == None` on every dimension), is every villager/village path the 1.6.4 one?
Method: every `vox` call site outside `world/vox/` and `vox_ext/` (mc-core, mc-server, mc-net, client) read at file:line; the diff of
every VOX commit since `210be30ac^` checked for removed or rewritten vanilla lines; spot checks against `EntityVillager.useRecipe`,
`addDefaultEquipmentAndRecipies`, `onDeath`, `EntityZombie.onKillEntity` / `convertToVillager`. No cargo, no VM run.

## Verdict

No crash and no vanilla-visible leak found with the master off. No Random draw, goal, path, NBT tag, packet or file is added off:

- Gates: `tick.rs:251` (vox_tick), `villagers.rs:46` (nitwit draw on the villager's own Random, only on), `:110` / `:286` (guard flee,
  mating), `:617` (vox_villager_tick), `mobs.rs:759` / `:3440` (goal + guard target insertion), `golems.rs:111`, `zombies.rs:106` /
  `:145`, `mining.rs:741` (Ledger use), `structure/village.rs:853` -> `kit.rs:70` (kit returns before any draw or block),
  `poi.rs:17` / `:43`, `trade.rs:168` / `:329` / `:367` (`vox_economy_on` is false when `vox` is None).
- Trading off: `villager_add_trade_offers` / `villager_get_offers` / `villager_trade` are the pre-VOX code line for line (the only other
  change, `take_villager` via ghosts, is the parity fix 9cfadece7); `MC|TrList` bytes unchanged; `vox_trader_opened` /
  `vox_consul_opens` need `vox_registered`, which `vox_register` (`vox_net.rs:186`) never sets when off.
- Metadata: index 17 is registered/sent only for `vil.vox.is_some()` (`tracker.rs:225`, `:366`); `vil.vox` is only set by gated VOX
  code or by the NBT load, which ignores `Vox` when off (`entity_nbt.rs:1239`, `:1345`).
- Files: `villagers.properties` is created only when on (`mc_serve.rs:192`, `integrated_start.rs:262`); `mcrs_villages.dat` is neither
  loaded nor written off (`host.rs:972`, `:998`). The `Vox` tag is written only when the entity has a record (`entity_nbt.rs:570`, `:636`).
- Client: the 1.14 trade screen needs the server Hello (`vox_ui::active`), reset on each connection (`net_client/mod.rs:545`).
- Oracle coverage: differential tests build worlds with the core default `vox: None` (`world.rs:1281`, `host.rs:1255`,
  `chaos_play.rs:143`), so the existing goldens already exercise the off path.

## Suspected leaks / mismatches (crashes first: none found)

| # | file:line | what differs with the master off | how a player notices | confidence | probe / check |
|---|---|---|---|---|---|
| 1 | `entity_nbt.rs:1239`, `:1345` (vs the comment at `:569`) | Loading with the master off drops the `Vox` compound and the next save writes none, so every villager's (and kept zombie villager's) record is erased for good. The comment says the tag "stays in the file ... dormant when off". The behaviour off is vanilla; the loss shows once the overhaul is back on. `mcrs_villages.dat` keeps member lists that point at villagers with no record. | Turn the overhaul off for one session, then on: every villager is back to level 1, jobless or rerolled, and nitwits are gone. | high | Not an oracle case (not vanilla). Unit test: load a chunk with `Vox` on an off world, save it, reload it on an on world, and assert the record is kept. Fix: keep the raw compound (an opaque `Option<NbtCompound>`) when off. |
| 2 | `chests.rs:159` (`chest_tick`) | Every chest block entity tick does an extra `get_block` for the barrel test. That gate is neither the villager master nor `bp_vox_blocks`. | Not visible; a small cost for each loaded chest on each tick. | high (that the cost exists) | Bench instruction counts on a chest-heavy world. Fix: have `barrel_tick` look at the block-entity kind, or reuse the block id read by `chest_update_shape`. |
| 3 | `bp_ext/vox_blocks.rs:3`, `chests.rs:21` / `:266`, `block_entity.rs:382`, `block_entities.rs:228`, `menu_net.rs:1367` | The workstation blocks (206-218), the barrel's chest block entity and the kiln are behind `bp_vox_blocks`, not the villager master. With the master off and that switch on, the blocks still craft and appear in creative. The Ledger (`mining.rs:741`) then does nothing. | New blocks in a game whose villagers are vanilla. This is by design, but the user may expect the master to hide them. | high (it is the design) | Ask the user whether `bp_vox_blocks` should `.needs("villager_overhaul")`. |
| 4 | `settings.rs:418`, `mc_serve.rs:192` | A dedicated `server.properties` that lacks `villager-overhaul` runs the overhaul and creates `villagers.properties` (default on is the user's decision). An existing vanilla world moved onto this build gets VOX records on first contact and its offers rolled by VOX. | The owner must add `villager-overhaul=false` to keep a world vanilla. | high (it is the design) | None. Consider a note in the Server Manager. |
| 5 | `targets.rs:320` | The `ActiveMonster` filter skips creepers and endermen for villager owners, and this is not gated. Vanilla villagers have no target goals: only `vox_ensure_guard` (gated, `mobs.rs:3443`) gives them one. | No one can notice while it stays unreachable. | low (unreachable off) | `worldgolemfight` / `worldsiege` stay identical. Fix (hygiene): add `self.vox.is_some() &&`. |
| 6 | `tracker.rs:1840` | For every synced value of every tracked entity on each tick: a compare with 17, then `synced.has(17)` for kinds that use index 17 (players, carts, boats, wolves, ocelots, creepers, endermen, wither). It adds a key only when one is missing, and off none is (every kind registers its 17). | Not visible. | medium (this is perf only) | Move it into the `K::Villager` branch, or run it only when `world.vox` is set. |

## Per-tick hooks that run with the master off (performance)

| where | how often | cost |
|---|---|---|
| `tick.rs:251` | each world tick | one branch |
| `mobs.rs:3440` | each mob AI tick | a kind compare and a branch |
| `villagers.rs:617` | each villager mobAiTick | one branch |
| `villagers.rs:110`, `:286` | each FleeZombie / VillagerMating `can_start` (all mobs with the avoid goal) | one branch |
| `bp_observer.rs:48` -> `poi.rs:16` | every block or metadata change (worldgen, pistons, redstone) | a load and a branch, before the observer early-out |
| `chunk_cache.rs:157` | each chunk unload | one branch |
| `chests.rs:159` | each chest block-entity tick | one extra `get_block` (row 2) |
| `tracker.rs:1840` | each synced value of each tracked entity, each tick | a compare plus a set lookup (row 6) |
| `village.rs:552` via the AnimalCtx copy | each villager tick | 8 more bytes copied (`Option<Arc>`) |
| client `net_client/entities.rs:1693` | each client mob, each tick | a kind compare (the `ticks % 20` test comes after) |
| client `main.rs:2316`, `net_client/mod.rs:707` | each frame / each client tick | one uncontended mutex lock each (`vox_ui`) |

None of these is measurable alone. Rows 2 and 6 are the only ones worth folding into a gate.

## Suggested oracle re-checks (no new probe needed)

The off path is what these existing suites run. Keep them in the `land.py --full` gate for any VOX change:
`worldtrade`, `worldtrade2`, `worldtradegone` (MerchantRecipe generation, uses, refresh, `MC|TrList`), `worldvillage`, `worldvillagepop`,
`worldvillagemate`, `worldvillageflee`, `worlddoors` (VillageCollection, breeding, AI and Random draws), `worldgolemspawn`,
`worldsiege` (golems, siege), `worldzombiecure`, `worldleftvillager` (conversion, curing, NBT).
