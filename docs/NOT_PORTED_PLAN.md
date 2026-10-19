# NP0: clearing the not-ported list fast (2026-10-19)

Goal (user): stop spending 20 minutes of probe + test per tiny arm ("a golem damaging a mob"). Keep rule 1 (bug-for-bug) and
rule 2 (a passing differential test), but let one test cover MANY items.

## 1. What the machine triage found

`python -I tools/scripts/np_triage.py -o docs/reports/np-triage.md` scans `crates/` (comments excluded) for every panic /
assert / expect / diagnostic that says "not ported" (and `todo!` / `unimplemented!`: there are none). Output, committed:
`docs/reports/np-triage.md` (all sites grouped by batch with file:line, kind, effort guess, doc tag, message, vanilla names).

| | sites |
|---|---|
| scanned (code lines, no comments) | 213 |
| client UI / render / diagnostics text (not game behaviour) | 22 |
| test harness (`crates/*/tests`, unit tests) | 13 |
| defensive game paths: vanilla itself throws, a malformed tag, an entity that "left the world" (D1 27, D2 24) | 51 |
| **live game paths worth clearing** | **127** (S0 18, S1 72, M 37 by the script's guess) |

Key facts:
- `docs/NOT_PORTED.md` lists 252 rows; only 178 game sites still exist in the code. About 75 rows are stale (closed by D196-D230).
  After this plan the hand-kept list is retired in favour of the generated report (step NP-end).
- By area (live): mobs 24, combat 16, blocks 15, items 10, vehicles 9, redstone 8, server/dimension 8 (+3 dimension), the rest 1-6 each.
- **The estimate of 127 is an upper bound.** Many arms are closed sets in vanilla (natural spawn lists, population lists, target
  selectors, damage sources). `spawner.rs:293` names a kind outside the biome lists, which no vanilla list contains; a monster
  `tryDamage` only ever meets the targets its selectors allow. Those panics are unreachable and need no code. The first job
  of every batch is the reachability audit (3c), which will move an expected 30-50 % of the sites to D.
- The script's effort is a guess from the message shape: S0 = one arm where vanilla runs the base behaviour or a table row,
  S1 = one vanilla method per arm, M = state across ticks / ordering / identity-hash order. `kind=arm` (a `_ =>` / `other =>`)
  is cheaper than `kind=guard` (an assert on a state).

## 2. Batches (one agent, one branch, one probe, one test each)

Grouped by the area of the code AND by the vanilla class that decides the behaviour, so one probe exercises a whole group.
"Files" are disjoint between batches, so three can run in parallel and land together.

| batch | triage ids | live sites | effort / model | what it clears | agent-h |
|---|---|---|---|---|---|
| NP1 block arms | B3 | 20 (S0 13) | Haiku, Sonnet for the 7 S1 | `canSurvive` / `canBePlaced` / `neighborChanged` / `tick` / `doEvent` / `use` / collision box / ray trace / drops of the block ids with no arm; step sounds; falling-block landings; block-entity chunk read | 2 |
| NP2 closed sets and small guards | B2 B10 B11 + tracker.rs:833 | 18 (S0 5) | Haiku | spawn / population / init kind tables, spawner entries, menu guards, command text siblings, tracker pearl, `/publish`, world type | 2 |
| NP3 damage matrix | B1 + B9's two arrow sites | 23 (S1) | Sonnet | who hurts what: monsters, golems, ocelot, witch, wither skull, fireball, lightning, arrows (thorns, block hits), death-message keys, `findTarget` per kind | 3.5 |
| NP4 item / vehicle / rider arms | B4 | 18 (S1) | Sonnet | `using item`, placing an item with no arm, minecart / boat meeting X, riding any entity, mob riders on horses and pigs, minecart variants | 3 |
| NP5 enchant / potion / map data | B7 | 11 (S1) | Sonnet | enchantment tables for every id (category, min/max xp), custom potion effects (name, splash, dispense), non-128 maps, attack-modifier operations | 3 |
| NP6 mob AI states | B8 | 9 (M) | Sonnet + architect review | movement / look control, jump boost on a ridden horse, bred foal, leashed horse eating hay, fleeing speed bonus, horse menu chest | 4 |
| NP7 dimension and portals | B5 | 15 (M) | Sonnet | dead / sleeping player in a portal, end-portal tails, spreadplayers across dimensions, entities changing dimension | 5 |
| NP8 tick-order edge cases | B6 | 8 (M) | architect | dragon part in lava / void, saddle on the dragon, tree-bins explosions, global entity added during its tick, piston hurting an entity, block entity set while they tick | 5 |
| NP-end | docs | - | Haiku | replace the hand-kept `NOT_PORTED.md` by the generated report + the list of kept D sites; `check` script that fails when a new "not ported" site is not in the report | 0.5 |
| (not here) F1 whole features | F1 | 5 | own slices | superflat (`level-type=FLAT`), Anvil conversion of old worlds, unhandled packets, missing `/commands`: these are features, tracked in `docs/QUEUE.md` | - |

Total: 8 batches, about 28 agent-hours, against roughly 190 hours at one slice per site. The batch table orders them
(section 4). The D sites (51) get no batch: `NP-end` documents each with its reason (vanilla throws too, or unreachable).

## 3. The fast method (applies to every batch)

a. **One shared multi-case probe per batch.** `oracle/java/server-src/oracle/Scenario<Batch>.java` builds a "zoo": every case of
   the batch in its own cell (a walled pen or a 16-block-spaced slot on one floor), started on a stagger (every 20-40 ticks), one
   golden for all. Precedents: `ScenarioPlaceall` (a table of `{tick, id, ...}` entries, 163 block items in one run),
   `ScenarioB4zoo` (a script of kinds), `ScenarioB4q*`. The case table lives in the probe AND is mirrored by the Rust test.
   Rules: pin the Randoms that matter (`PinRandom`), peaceful off only when the case needs it, walls so cases cannot reach each
   other, `deterministic` must print for the suite before anything else is done.
b. **One test, `compare_estates` every tick**, copied from `oracle_placeall.rs` / `oracle_breed.rs`. No per-item test files.
c. **Order inside the batch**:
   0. *Reachability audit* (about 20 minutes): per site, from the vanilla source, list the inputs that can reach it (spawn lists,
      target selectors, damage sources, item ids). Sites no vanilla input reaches are reclassified D: the panic stays, one line in
      the batch note, no probe case. Unreachable by the port but reachable in vanilla = a probe case.
   1. Write the probe + test with ALL reachable cases, capture once (`remote.py capture <suite> --vm gcp -j 8`).
   2. Run the test; fix the first panic or first difference; rerun. Loop (about 2 minutes per run on GCP). One agent clears the
      whole table; no re-briefing between items.
   3. Time box: a site still different after 2 fix attempts is cut back to a precise panic message and listed in the report
      (do not sink an hour in one arm; it becomes its own slice).
   4. Regression (`testpar -p mc-server -p mc-core`), clippy on GCP, one conventional commit.
d. **Model by effort**: S0 = Haiku (`Agent` with `model: haiku`, subagent `porter`); S1 / M = Sonnet; architect only for NP6 / NP8
   review. Escape hatch: if Haiku's test is not identical after 3 loops, or two sites turn out S1, the coordinator continues the
   SAME branch with Sonnet (SendMessage), not a new brief.
e. **Mutation testing once per batch**, on the Oracle VM: `remote.py mutate ... --vm oracle -n 1` over the batch's diff,
   killers = the batch test only. Survivors are listed in bulk in the batch note (equivalent / dead arms noted as such). No
   per-site mutation runs.
f. **One decision note per batch**: `docs/decisions/pending/np<N>-<slug>.md` (<= 40 lines): sites cleared (file:line list), sites
   reclassified D with reasons, cases in the probe, mutation result. No per-item notes.
g. **Land three batches at a time**: batches with disjoint files (see the table: NP1 blocks, NP2 tables/menus, NP3 combat) are
   briefed together, merged one after another with `land.py`, and ONE full verify (checked + release + both clippy passes) runs on
   the trio, not three. A trio is two agent-hours of coordinator time instead of six.
h. **Scope**: nothing but the listed sites and arms that block them. A neighbouring gap found on the way goes into the report.

## 4. Order (frequency in play x cheapness)

1. **NP1 block arms**: highest frequency (every block placed / powered / broken / exploded), S0, doc rows tagged REACHABLE /
   FALLBACK (`drops.rs`, `liquid.rs:176`, `mining.rs` use arms).
2. **NP2 closed sets**: cheapest (S0, mostly unreachable), clears 18 sites in two hours and shrinks the list visibly.
3. **NP3 damage matrix**: the "golem damages a mob" class; three FALLBACK rows; one arena covers 23 sites.
4. NP4 item / vehicle / rider arms (frequent in play, S1).
5. NP5 enchant / potion / map data (reachable from the enchanting table and anvils).
6. NP6 mob AI states (horses and leashes are common in survival, but each guard is M).
7. NP7 dimension and portals (rare combinations: a dead or sleeping player in a portal).
8. NP8 tick-order edge cases (rarest, most expensive).
Waves: wave 1 = NP1 + NP2 + NP3 (parallel, ~4 h wall clock), wave 2 = NP4 + NP5 + NP6 (~4 h), wave 3 = NP7 + NP8 + NP-end (~5 h).
Expected after wave 3: live sites 127 -> about 0 (cleared or reclassified D), plus F1 features in the queue.

## 5. First three briefs (porter template; fill nothing else)

All three start with: "First read `.claude/agents/porter.md` and follow it. You work in a fresh git worktree: first
`python -I tools/scripts/worktree.py link`, then `git merge --ff-only main`; commit in your worktree."

### NP1: block arms (model: haiku; Sonnet for the 7 S1 sites)
```
# Slice NP1: block arms with no vanilla-matching arm
Sites (docs/reports/np-triage.md, batch B3): block_logic.rs:93,144; drops.rs:187; entities.rs:890,962,1441; explosion.rs:941;
liquid.rs:176,327; mining.rs:305,634,685,693,708,1336; pistons.rs:142,571; redstone.rs:232; redstone_io.rs:29; world.rs:1865.
Step 0 (audit, 20 min): for each site name the vanilla method (Block.canSurvive / canBePlaced / neighborChanged / tick / doEvent /
use / getCollisionBoxes / beforeMinedByPlayer, reference/src/client/net/minecraft/block/*.java) and list the block ids whose class
overrides it and is not yet an arm. A site no placeable id reaches is reclassified D (keep the panic, note it).
Probe: Scenario/ScenarioNpblocks.java + oracle/suites/worldnpblocks.json, modelled on ScenarioPlaceall: a stone floor, one cell per
block id from your audit, staggered every 30 ticks: place it, change a neighbour, let a scheduled tick run, right-click it empty
handed, mine it, put a TNT 3 blocks away. ~250 ticks per 8 cells; split into 2 suites if longer than 1500 ticks.
Test: crates/mc-server/tests/oracle_npblocks.rs from oracle_placeall.rs, compare_estates every tick.
May panic as not ported: the sites you cut by the 2-attempt time box (listed in the report).
Files you own: world/{liquid,drops,mining,pistons,redstone,redstone_io,explosion,entities}.rs, block_logic.rs, world.rs.
Done: test identical on GCP; clippy OK; one commit; docs/decisions/pending/np1-block-arms.md; mutation once on the Oracle VM.
```

### NP2: closed-set arms and small guards (model: haiku)
```
# Slice NP2: spawn / population / init tables, menu guards, command text, tracker pearl
Sites (batch B2 B10 B11 + one B9): spawner.rs:293; mobs.rs:2338,2362; monsters.rs:758,792,804; populate.rs:122; mob_spawner.rs:83,160;
tracker.rs:833; menu.rs:619; menu_net.rs:795; commands/basic.rs:228; commands/text.rs:41,49;
host.rs:311; integrated.rs:347; lib.rs:1108.
Step 0 (audit, the main work): from the vanilla source decide per site whether ANY input reaches it: Biome spawn lists
(creature / monster / water / ambient), the villager and zombie population, spawner NBT (EntityId any registered name, spawn eggs),
a text component with siblings (/tellraw is not in 1.6.4), a menu click packet from a hacked client. Unreachable -> reclassify D,
one line each, no code. Reachable -> a probe case.
Probe: Scenario/ScenarioNpsmall.java + oracle/suites/worldnpsmall.json: a spawner block per reachable entity name (staggered),
a skeleton given a bow then a sword while its goals run, a spider jockey from a spawner, the menu packets as the
second client sends them (Scenario.interact). Pin the Randoms.
Test: crates/mc-server/tests/oracle_npsmall.rs from oracle_breed.rs.
Files you own: world/{spawner,mobs,monsters,mob_spawner}.rs, populate.rs, menu.rs, mc-server/src/{menu_net,tracker,host,integrated,lib}.rs, commands/{basic,text}.rs
(mobs.rs / monsters.rs: only the listed arms).
Done: as NP1 (identical test on GCP, clippy, one commit, one pending note listing cleared / reclassified sites).
```

### NP3: damage matrix (model: sonnet)
```
# Slice NP3: who hurts what
Sites (batch B1 + two B9 arrow sites): combat.rs:524,647; golems.rs:269,310; hazards.rs:70,93,160; lightning.rs:303; nether_mobs.rs:297,727,760;
ocelot.rs:137,147; old_ai.rs:130; projectiles.rs:714,959,989,1012; witch.rs:122; wither.rs:438,449,531,582.
Step 0 (audit): per site build the attacker x target table from vanilla: the target selectors of every mob (TargetGoal /
ActiveTargetGoal / RevengeGoal in reference/.../entity/ai), the damage sources (DamageSource.mob / fireball / magic / lightning /
thrown / arrow), and the entity classes each can meet (players, every MobKind, items, boats, minecarts, hanging, xp orbs,
fireballs, end-crystals, dragon parts). Cells no vanilla path reaches -> D.
Port per cell the takeDamage chain of the target class (Entity.takeDamage / LivingEntity.takeDamage / MonsterEntity /
AnimalEntity overrides; death-message key per DamageSource) in vanilla call order.
Probe: Scenario/ScenarioNpdmg.java + oracle/suites/worldnpdmg.json: an arena of walled pens in a row; each pen holds one attacker
and one target, started every 40 ticks, with the attacker forced onto the target (setTarget, as the older probes do) and
the Randoms pinned; players watch via a second player that gets hurt by the same sources (death messages).
Test: crates/mc-server/tests/oracle_npdmg.rs from oracle_attack.rs.
Files you own: world/{combat,golems,hazards,lightning,nether_mobs,ocelot,old_ai,witch,wither,projectiles}.rs.
Done: test identical on GCP, regression, clippy, one commit, one pending note, mutation once on the Oracle VM.
```

## 6. Risks and how the plan handles them
- A too-big probe hides which case differs: the first differing tick maps to a case by the stagger table; print the case name in
  the test's failure message (done once, in each batch's test).
- Cases interfering (pathing, cramming): pens, staggers, pinned Randoms; if a case is noisy, run it in its own suite
  (`worldnp<batch>b`), not its own agent.
- Haiku fidelity: it only gets arms whose vanilla behaviour is "the base method" or a table row; the oracle test is the judge.
- Reclassifying to D without proof: every D needs one line naming the vanilla list or selector that makes it unreachable; the
  coordinator spot-checks 3 per batch.
- Docs: the hand-kept `NOT_PORTED.md` goes stale quickly (75 stale rows today); NP-end replaces it with the generated report and a
  check, so the next "ton of stuff" is visible by running the script.
