## D-pending: NP2 closed-set arms and small guards

**What.** The 18 NP2 sites of `docs/reports/np-triage.md` (batches B2, B10, B11 and tracker.rs:833) after the reachability
audit (NP plan 3c). Three cleared with vanilla evidence, nine reclassified D (unreachable from any game input, or vanilla
throws too), six left with reasons.

**Cleared (oracle `npsmall`, `oracle_npsmall.rs`, identical on GCP, 30 ticks):**
- `menu.rs:619` `button_click` on a non-enchanting menu: vanilla `Container/InventoryMenu.onButtonClick` is `return false`; the
  server's `handleMenuClickButton` still calls `updateListeners`. Probe cases: click on window 0 (own inventory), on an open
  chest (window 1) at ticks 4 and 8. Now returns false.
- `menu_net.rs:795` `open_cart_menu` for a hopper cart over an open window: `openHopperMinecartMenu` replaces `menu` without
  `closeMenu` (no close packet, no onClose), like `openEnchantingTableMenu`. Probe: right-click on a hopper cart at tick 12
  while the chest is open (window 2). `own_synced` is saved only when no window is open.
- `monsters.rs:758` spider jockey initialized before its spider is added (spawn egg, spawner). Reachable: 1 % of spider
  initializations in those two paths. Vanilla order: spider constructed (network id N, Random seed S), `initialize` makes the
  skeleton (N+1, S+1), the skeleton is added, `startRiding(spider)`, then the spider is added. Fix: `monster_initialize` reserves
  N and S when the spider has no id (`World.jockey_pending`), the skeleton takes the next ones, and `add_entity_id` gives N and
  S back to the spider's add and links `vehicle`. Probe: spider egg at tick 20 with `nextInt(100)` pinned to 0 (jockey), at
  tick 24 pinned to 1 (no jockey).

**Reclassified D (the panic stays, no code):**
- `spawner.rs:293` natural spawn of other names: names come from `monster_entries`, `creature_entries` and the ambient / water
  lists, all in the match.
- `populate.rs:122` `creature_entries` of biome > 22: biomes 0..22 are all in the match; a biome byte above 22 makes vanilla's
  `biomeList[id]` null, so `getSpawnEntries` throws too.
- `mobs.rs:2362` `population_spawn` of other names: the caller draws names only from `creature_entries`.
- `monsters.rs:792` `monster_initialize` of other kinds: game callers pass only the 13 kinds of `initialize_kind` (and the
  zombie / pigman / portal callers); the rest are test-harness calls.
- `monsters.rs:804` `skeleton_set_type(1)` after the first tick: callers are `monster_initialize` and the NBT read, both before
  any tick.
- `integrated.rs:347` a second login on one memory link: a `Link` is made per `IntegratedServer`; the in-process client logs in
  once.
- `text.rs:41`, `text.rs:49` colour / italic on a `Tx::Seq`: the only `Seq` is built in `basic.rs:340` and passed straight to
  `source_message`.
- `commands/basic.rs:228` `/publish` without the integrated server: `publish` is registered only by the singleplayer command
  list (singleplayer.rs test), and every singleplayer server has `lan` set in `from_host`.

**Left (panic kept, precise message):**
- `mobs.rs:2338` `mob_set_equipment` while goals run: callers are pre-tick, BUT the skeleton pickup path
  (`monsters.rs` `mob_loot_pickup`, `l.equipment[slot] = Some(stack)`) bypasses `SkeletonEntity.setEquipment`
  (`updateAttackType`). A skeleton that picks up a sword keeps its bow goal: a silent divergence, to fix in its own slice
  (route the pickup through `mob_set_equipment`; this assert then becomes reachable and must be cleared with it).
- `mob_spawner.rs:83` a spawner of a non-mob-kind name: the bat (spawn egg 65, `Entity::Bat`, not a `MobKind`), plus minecarts
  and other non-mob entities vanilla spawns.
- `mob_spawner.rs:160` a spawner entry with a `Riding` chain: vanilla `MobSpawner.java:135`; reachable only by hand-edited NBT.
- `tracker.rs:833` a pearl landing after its thrower changed dimension: the handler's player lives in another `World`. NP7.
- `lib.rs:1108` a respawn packet from a kicked memory player: needs `recreatePlayerEntity` for a departed player. Race-only.
- `host.rs:311` level types other than default / default_1_1 / largeBiomes (superflat `FLAT`): F1 feature.

**Mutation.** 17 mutants of the fix (`mutgen.py bc6d5c21`) on the Oracle VM, killer `oracle_npsmall` only: 14 killed, 3 survived.
Survivors: (a) `menu.rs` guard inverted (enchanting-table clicks): killed only by `oracle_enchant`, not in this batch;
(b) `return true` in `button_click`: equivalent, the caller discards the bool; (c) the natural-spawn jockey branch
(spider already added) losing its `vehicle` link: no probe case here (needs a natural spider jockey with pinned rolls).

**Evidence.** `npsmall_matches_oracle` identical after the three arms; the capture prints `deterministic` for
`worldnpsmall`. The stage runner gets one new record op, `addmc` (a minecart of a variant added before its tick), next to
`addfar`; no other shared file changes.
