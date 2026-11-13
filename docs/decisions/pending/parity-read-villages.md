# Parity read: vanilla villages (every extension off)

Read-only parity read, 2026-11-13 (Opus, job 5 style). Java: `world/village/{SavedVillageData,Village,VillageDoor,VillageSiege}`,
`trade/{TradeOffer,TradeOffers}`, `VillagerEntity`, `IronGolemEntity`, `ZombieEntity` (onKill, interactMob, conversion),
`VillagerMatingGoal`, `WanderThroughVillageAtNightGoal`, `StopFollowingCustomerGoal`, `TrackIronGolemTargetGoal`,
`ProjectileAttackGoal`, `ServerWorld.tick`, `World` constructors, `ReadOnlyServerWorld`. Rust: `village.rs`,
`world/{villagers,golems,siege,trade,zombies,witch,targets,lightning,village_blocks}.rs`, `mc-server/src/host.rs`.
Prior reads skipped (trade menu / `tradegone` = containers C2; village layout = structures; Monster list = combat/player).

## Verified identical (do not re-read)

- `SavedVillageData.tick` order (village ticks, removeEmptyVillages, one pending update, addPendingDoors with the
  `32 + radius` join and int cast of the float distance, dirty every 400), `markForUpdate` cap (`<= 64`), the 32x8x32
  door scan order, `getDoor` (pending first, `|dy| <= 1`, radius gate), `addDoor` sky-access sides and indoor offsets.
- `Village.tick`: `removeInvalidDoors` (one `nextInt(50)` per village per tick, `isOutsideVillage`), attackers cleanup
  (`|ticks - last| > 300`), population every 20 / golems every 30 (box +-radius, +-4), reputations cleared at pop 0,
  golem spawn (`golems < pop/10 && doors > 20 && nextInt(7000)`, 10 tries `16/6/16`, `hasSolidTop`, 2x4x2 solid scan,
  `golems++` even when `addEntity` fails), `updateCenterAndRadius` (int division, `max(32, (int)sqrt + 1)`),
  `getNearestVillage` float compare, reputations clamp -30..10, bad <= -15, `canMate` 3600, NBT keys both ways.
- Siege: daylight reset, the 0.5..0.501 window, `nextInt(10)`, `initSiege` (two `nextFloat` per try, `(int)` of
  `float * 0.9` double, other-village check), `findSpawnPos` always null (vanilla bug kept; `unreachable!` is sound).
- Trading: all five profession tables (items, chances, `BUY_OFFERS` / `SELL_OFFERS` ranges, draw order incl. the
  gravel/flint, enchanted book `ALL` (extension-gated), priest `2 + nextInt(3)` before `5 + nextInt(15)`), `getChance`
  fold above 0.9, the gold-ingot fallback, `Collections.shuffle` algorithm, `improve` / `isCheaperThan`, `get(index)`,
  level-up (40 ticks, only without customer, `increaseMaxUses(nextInt(6)+nextInt(6)+2)` on disabled offers when > 1,
  event 14 + rep +1, Regeneration 200), `trade()` (last-offer match, riches), `updateOffer` sound gate, `maxUses` 7,
  StopFollowingCustomer (`stop` clears the customer, menu validity). No XP from trades in 1.6.4 (correct).
- Breeding: `nextInt(500)`, village range 0, `pop < (int)(doors * 0.35)`, nearest villager +-8/3/8 (last of equals),
  300-tick timer, 2.25 distance, mate `getMating`, `nextInt(35)` hearts, child `initialize` (gaussian then
  `World.random.nextInt(5)` profession), ages 6000/6000/-24000, event 12 on the child.
- Iron golem: village lookup `70 + nextInt(50)`, home radius `(int)(r * 0.6F)`, `die` rep -5 (not player-made),
  drops (`nextInt(3)` poppies, `3 + nextInt(3)` iron), `TrackIronGolemTargetGoal` (attacker, else 1/20 bad-rep player).
- Zombie villagers: `onKill` (difficulty >= 2, normal `nextBoolean` from the killer's Random, initialize, baby kept,
  1016 at the killer), golden apple cure (`nextInt(2401) + 3600`, Weakness removed, Strength `min(diff-1, 0)`,
  event 16, synced 14), decrement (1/100 roll, +-4 scan of bars/beds, cap 14, 0.3 each), `convertToVillager`
  (initialize, converted flag -> +5 all reps at next lookup, -24000 for a baby, Nausea after `addEntity`, 1017),
  `ConversionTime` NBT, `canDespawn`.
- Witches from lightning: not in 1.6.4 (only pig -> pigman, creeper charged); Rust adds none. Correct.
- VOX hooks: every one is behind `World.vox` (`None` with the master switch off, `mc-server/src/lib.rs:1747`); `Vox`
  NBT is not read when off. No leak found.

## Findings (ranked)

| # | Where | Vanilla | Port | Impact | Size |
|---|-------|---------|------|--------|------|
| V1 | `world/witch.rs:119-124` (`witch_ranged_attack`) | `ProjectileAttackGoal` keeps its own `target` while the navigation runs (`shouldContinue = canStart() \|\| !nav.isDone()`), so `doRangedAttack` can hit a target that left the world (dead 20 ticks, despawned, unloaded); the witch reads its velocity / health / effects from the object | `target_body` finds the ghost (and `mob_can_see` sees it), then `entity_map.get(&target)` is `None` -> `panic!("a witch attacking None is not ported")` | **Crash** (server). Repro: a witch provoked by a snow golem (snowball = revenge target) or a tamed wolf; the target dies or melts out of the witch's range; >= 20 ticks later the walking witch gets within 10 blocks, sees the spot, cooldown hits 0. Swamp edges near villages with snow-golem defences. | S |
| V2 | `world/golems.rs:61`, `:123`, `:416`; `world/villagers.rs:99`, `:541`, `:588` | Village attackers, a mate, a followed golem, a fled zombie are Java objects that outlive the world | Ghost (2048) / removed-position (16384) eviction turns these into panics ("an attacker of a village that was never in the world", "a villager killed by an attacker that left the world is not ported", mate/golem "never in the world", "position ... not known") | Crash only after > 1536 burials during the hold (busy mob farms + a village fight). Very rare. | S |
| V3 | `mc-server/src/host.rs:489` (overworld only) | Nether and End `World` constructors load their own copy of `data/villages.dat` (`ReadOnlyServerWorld` swaps `savedDataStorage` only after); on tick 1 each copied village draws `random.nextInt(50)` in that dimension and `getBlock` force-loads/generates that dimension's chunks at every door (x, z); the doors fail, the villages go. Never saved. | Dimension worlds start with no villages | No visible gameplay change; the Nether/End `World.random` stream starts N draws later and some far Nether chunks are generated at start-up instead of on visit (population order). | M (probe needs a restart of a saved world) |

## Deferred (deep edge, not regular play)

- `ZombiePigmanEntity` inherits `ZombieEntity.onKill`: a pigman killing a villager on normal/hard converts it; Rust
  `zombie_on_kill` requires `MobKind::Zombie` (and lends only a zombie's Random). Pigmen practically never target villagers.
- Reputation `TreeMap<String>` order is UTF-16 code-unit order; `BTreeMap<String>` is code-point order. Differs only for
  names mixing U+E000..U+FFFF with supplementary characters (`getNearestPlayer` tie order, NBT list order).
- Villager `trade()` names the customer from `entity_map` only; Java uses the customer object even if it left.
- Not parity: `VillageSet.doors` / `arena` never shrink at runtime (a door re-found after 1200 unseen ticks is a new
  entry); compacted only by save/load. Memory grows slowly on long-running servers. Queue as perf, not parity.

## Fix packages (disjoint files)

**P1 - witch ghost target (V1).** Files: `crates/mc-core/src/world/witch.rs` only (+ a test in `world/parity_gone_tests.rs`).
Brief: in `witch_ranged_attack` read the target with `self.entity_or_ghost(target)` instead of `self.entity_map.get`
(Player / PathMob arms unchanged; a ghost `Bat` cannot occur - keep the panic for other kinds). Vanilla reads the
removed object's last velocity, health and effects - the ghost holds exactly those. Unit test: witch with an active
`ProjectileAttack` whose target cow is buried (removed, ghost kept), countdown 1, in range: one potion spawned, aimed at
the ghost position, no panic. Probe idea (optional, `ScenarioWitchgone.java` + `oracle/suites/worldwitchgone.json`):
witch at (0,64,0), cow at (14,64,0) in a glass corridor, probe sets the witch's attack target to the cow, at tick 40
`cow.setDead()`; record the thrown potion's spawn and velocity for 120 ticks. Pitfall: the potion kind reads the
removed target's state (>= 8 blocks and not slowed -> slowness; else health >= 8 without poison -> poison), so the
ghost must be the object as it was removed (health <= 0 for a dead one: the poison branch is skipped).

**P2 - evicted-object fallbacks (V2).** Files: `crates/mc-core/src/world/golems.rs`, `world/villagers.rs`,
`world/entities.rs` (record), test in `world/parity_gone_tests.rs` (has `bury_many`). Brief: keep a
`removed_monster: HashSet<u64>` filled in `note_removed` (is_monster_kind of a PathMob) and trimmed with
`removed_order`; `villager_die_hook` uses it instead of panicking (not known -> treat as not a monster, no effect).
`village_nearest_attacker`: fall back to `removed_positions`, skip the attacker if unknown. Mate / followed golem /
flee target: fall back to `removed_positions` + `removed_eyes`, else stop the goal (no panic). Tests: `bury_many`
after each reference is taken, then tick the goal / die hook; assert no panic and the documented fallback.

**P3 - Nether/End village copy (V3), queue low.** Files: `crates/mc-server/src/host.rs` (dimension world setup),
`crates/mc-core/src/village.rs` (a `never_save` flag). Load `villages.dat` into every dimension world, mark the
copy unsaved. Probe: reopen a saved overworld that has a village (`worldvillagepop` world), record Nether chunk loads
and the Nether `World.random` state at tick 2.
