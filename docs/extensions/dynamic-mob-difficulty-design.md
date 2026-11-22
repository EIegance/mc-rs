# Dynamic mob difficulty: design and slices (DMD)

The user's spec: [dynamic-mob-difficulty-spec.md](dynamic-mob-difficulty-spec.md) (a verbatim copy of `.gib/Dynamic Mob
Difficulty Rework ...md`, 2026-10-24). The prerequisite named at the top of the spec (the spawn-light extension ignoring
the sky at night, configurable mob caps, split caps for sky-exposed and covered spawns) is a separate slice,
**SPAWN-FIX** in `docs/QUEUE.md`, and is not designed here. DMD does not depend on it in code, but the DMD playtest
(DMD-8) runs after SPAWN-FIX lands, because mob density changes how strong the scaling feels.

A server extension, **off by default**. Off is byte-identical to vanilla: no field is read, no Random is drawn, no
packet changes. On, a mob whose current target is a level-0 player (or an exempt player) also behaves exactly like
vanilla (section 9 makes that a test). Pattern: the enchanting rework (`enchanting-rework-design.md` 1.2,
`crates/mc-server/src/ench_config_file.rs`).

---

## 0. Vanilla 1.6.4 facts the design builds on

| Fact | Where (reference / port) |
|---|---|
| Two AI systems. **New AI** (goal selector + target selector, `aiEnabled()` true): zombie (and zombie villager), skeleton, wither skeleton, creeper, witch. **Old AI** (`PathFinderMobEntity.aiTick`): spider, cave spider, enderman, silverfish, zombie pigman, blaze. Slime, magma cube and ghast have their own AI and are out of scope. | `ZombieEntity` / `SkeletonEntity` / `CreeperEntity` / `WitchEntity` constructors; port `mobs.rs` `animal_server_tick_ai` (new) and `old_ai.rs` `old_ai_tick` (old); dispatch in `mobs.rs` around line 2615 |
| New-AI target = `MobEntity.attackTarget` (`m.attack_target`), set by the target selector (`targets.rs target_selector_tick` -> `target_goal_start` -> `pets.rs wolf_set_attack_target`) and from outside (`reinforce.rs` zombie reinforcements, `mobs.rs` iron golem push). Players are found by `ActiveTargetGoal<PlayerEntity>(chance 0, checkVisibility true)`: entities in the mob's box grown by (followRange, 4, followRange), sorted by distance. | `targets.rs` 326-370 |
| A new-AI target is kept while it is within followRange (a sphere) and, for goals that check visibility, until it has been out of sight for more than 60 ticks (`TrackTargetGoal.shouldContinue`). | `targets.rs track_should_continue` 169-191 |
| Old-AI target = `PathFinderMobEntity.walkTarget` (`m.walk_target`), from `findTarget()`: the nearest attackable player within a hard-coded 16 (silverfish 8, enderman 64 + stare); also set by `takeDamage` (revenge, `combat.rs` 118) and pigman anger. Its path: `World.findPath(entity, target, 16.0F, ...)`. The followRange attribute is not used by the old AI. | `old_ai.rs` 20-135, 65-71 |
| Attributes (`EntityAttributes`): `generic.movementSpeed` (zombie 0.23, skeleton / creeper / witch 0.25, spider 0.8, ...), `generic.attackDamage` (monsters: zombie 3, spider 2, enderman 7, ...), `generic.followRange` (16 by default, zombie 40). `computeValue`: base + op-0 sum, then + base x op-1 amounts, then x (1 + op-2) each. Modifiers are keyed by UUID (`removeModifier` / `addModifier`). Movement speed and maximum health are the only **tracked** attributes: a change goes to every watcher in Packet 44 (`speed_dirty` -> `tracker.rs` 1809). | port `entity.rs` `ModList`, `compute_value`, `follow_range()` 3611, `attack_damage_value()` 3686, `speed_attribute()` 3692; `item_attrs.rs put()` (the remove-by-UUID-then-add of `apply_entries`) |
| A modifier with `setSerialized(false)` is not written to the entity NBT (sprint boost, pigman / enderman anger boosts, witch drinking). | `entity.rs AttrMod::serialized` 2817 (a fixed `NOT_SAVED` UUID list) |
| Movement: the new AI's speed is `moveControl.speed x movementSpeed` (`ai.rs move_control_tick` 1089); the old AI's forward speed is `speed_attribute()` (`old_ai.rs` 284). Melee damage = the attackDamage attribute (`combat.rs monster_try_damage` 529). Skeleton arrows do NOT use attackDamage: `doRangedAttack` sets `range * 2 + gaussian * 0.25 + difficulty * 0.11` (`projectiles.rs skeleton_ranged_attack` 1168). Creeper explosions and witch potions use no damage attribute. | |
| Navigation: `PathNavigation.findPath` searches within followRange (`ai.rs nav_find_path_entity` 814, `nav_move_to` 764). The A* (`ai.rs find_path` / `build_path` / `neighbors` / `valid_node`) only steps to the 4 horizontal neighbours, up by at most 1 (when the cell above is open), down by at most the safe fall distance: it never crosses a gap. `find_path` loads / generates every chunk within `range + 16` blocks (vanilla's `WorldRegion`). | `ai.rs` 455-740 |
| Melee goal (`MeleeAttackGoal`): re-paths to the target every 4-10 ticks only while it sees the target (or `pauseWhenMobIdle`); `canStart` paths to the target's exact position whether or not it is visible. Ranged goal (`ProjectileAttackGoal(1.0, 20, 60, 15)` for skeletons): `moveTo(target)` every tick unless in range and seen for 20 ticks; shoots when the countdown reaches 0, in range and visible. Creeper: `CreeperIgniteGoal` starts within 3 blocks (squared 9), the fuse burns up while the target is within 7 and visible; it explodes at `fuseTime` (30). | `mobs.rs` goal ticks 3229-3324, `creeper_ignite_can_start` 3374, the fuse in the mob tick 2498-2520 |
| The spider's leap (old AI `attack`): `vx = dx / d * 0.5 * 0.8F + vx * 0.2F` (same for z), `vy = 0.4F`, when 2 < d < 6, on the ground, 1 in 10. The model for the creeper lunge. | `SpiderEntity.java` 84-86 |
| Airborne motion of a living entity (`LivingEntity.travel`, not in water / lava): `updateVelocity(sideways, forward, speedInAir = 0.02)` adds `forward * 0.02 / max(1, |input|)` along the yaw (a new-AI zombie's forward input is `speed x movementSpeed` = 0.23: only 0.0046 per tick; an input >= 1 gives the full 0.02), `move(velocity)`, horizontal velocity x 0.91, `vy = (vy - 0.08) x 0.98`. On the ground the acceleration is `getSpeed() x 0.16277136 / slipperiness^3` where `getSpeed()` is the move control's speed (new AI) but a fixed **0.1F for the old AI** (its forward input `speed_attribute()` only scales up to 1 after the normalisation: a spider's 0.8 gains at most +25 %). A jump sets `vy = 0.42`. | port `mobs.rs living_travel_inner` 1194, `update_velocity` 1135 |

---

## 1. Architecture

### 1.1 One pure module plus thin hooks

`crates/mc-core/src/dmd_ext/` (new; no world access in `config` / `curve`):

| File | Contents |
|---|---|
| `config.rs` | `DmdConfig` (every key of section 7), `Default`, `KEYS: &[KeyDoc { key, default, comment: &[&str], tooltip }]` (one row per key, in file order: the single source of the file's comments, the tooltips of the Server Manager (SET-6b) and the docs), `parse_report(text) -> Result<Parsed, Vec<ConfigError>>` (same contract as `EnchConfig::parse_report`: unknown keys, missing keys, line numbers), `to_text()` (every key preceded by its comment lines, grouped by section headers, canonical float printing as in `EnchConfig`), validation (section 7.9) |
| `curve.rs` | `bonus(curve: &Curve, level: i32) -> f64` (section 3), `Unlocks::for_level(cfg, level) -> Unlocks { detection, tracking, parkour, lunge, burst }` (each a `bool`, plus the computed numbers), all `+ - * /` only (bit-identical everywhere, like `ench_ext`) |
| `state.rs` | `DmdMobState` (per mob, `Copy`, about 64 bytes: the applied key, cooldowns, burst / leap / tracking state; section 2.3) and `DmdWorld` (the world-side runtime: `Arc<DmdConfig>`, `epoch: u32`, `exempt: HashSet<String>` lower-cased, `random: JavaRandom`, `max_detect_bonus: f64` of this tick) |
| `mod.rs` | the UUIDs (2.2), `eligible(kind) -> MobSet` (which abilities a kind can have, section 4) |

The behaviour hooks live where the vanilla code they extend lives, each a few lines behind `if let Some(d) = &self.dmd`:
`world/dmd.rs` (new: `dmd_reconcile`, `dmd_detect_range`, tracking pings, the lunge, the burst, the parkour leap),
called from `mobs.rs` (`animal_server_tick_ai`, the goal ticks), `old_ai.rs`, `targets.rs` and `projectiles.rs`.

`World` gets `pub dmd: Option<Box<DmdWorld>>` (None = off, the default; `World::new` leaves it None). `PathMob` gets
`pub dmd: Option<DmdMobState>` (None unless the extension is on AND the kind is eligible; set when the mob is first
ticked with the extension on, never written to NBT, never compared by estate dumps: add it to the `entity_clone_from`
exhaustive-field lists like any field). No other struct changes.

### 1.2 Configuration (same pattern as ENCH 1.2)

- Master switch: `server.properties` key **`mob-difficulty=false`** (written with its default; `properties.rs`,
  `HostConfig.mob_difficulty: Option<Arc<DmdConfig>>`, `mc_serve.rs`, `integrated.rs`, applied to the three worlds
  like `set_monster_spawn_max_light`).
- Parameters: **`mob-difficulty.properties`** next to `server.properties` (single player: `<game dir>/mob-difficulty.properties`).
  Read only when the switch is on (an off server never creates it). Missing file: written with every key, each preceded
  by its comment. Missing keys: appended at the end WITH their comment lines. Unknown key: console note, ignored.
  Invalid value: refuses to start with the line number. Loader: `crates/mc-server/src/dmd_config_file.rs`, a copy of
  `ench_config_file.rs` plus `set_key_line(path, key, value)` (rewrites the one `key=` line in place, keeps every other
  byte, writes `<file>.tmp` then renames; used by the exemption commands).
- `/mobdifficulty reload` (section 6) re-reads the file at runtime; `epoch` += 1 makes every mob re-apply.
- Single player: an Extensions row `mob_difficulty` (`ExtOptions`, `When::NextWorld`, default off; launcher
  `ext_file.rs` / `extensions_tab.rs` likewise), passed to the integrated server like `enchanting_rework`.
- Settings registry (`crates/mc-settings/src/registry.rs`):
  - Server page: `tog("mob-difficulty", Server, "Dynamic Mob Difficulty", "false", Restart).dedicated().hint("Hostile mobs grow faster, stronger and smarter with the level of the player they chase; the numbers are in mob-difficulty.properties.")`
  - Gameplay page: `tog("mob_difficulty", Gameplay, "Dynamic Mob Difficulty", "off", NextWorld).integrated("mob-difficulty").hint(<same sentence>)`
  - The parameter keys are not registry rows (they are not toggles of the game); the Server Manager's extension
    editor (SET-6b) reads `dmd_ext::config::KEYS` (key, default, tooltip, comment) or the file's comments. Every key in
    section 7 has its one-sentence tooltip.
- Vanilla text: nothing is said in chat by the extension; the only new text is the command replies (operators only).
  `hints` exists for later and is off (7.1).

### 1.3 No protocol additions

Everything a client sees already exists in 1.6.4: Packet 44 (attribute snapshot: the speed modifier), Packet 28
(entity velocity: lunges and leaps, sent at once through `velocity_dirty` like knockback), Packet 23 / arrows (bursts),
plain chat (command replies). A vanilla 1.6.4 client connects and plays unchanged; the Rust client needs nothing.
Checked in DMD-2: the vanilla client's `handleUpdateAttributes` removes all modifiers of the attribute and re-adds the
listed ones by UUID with the name "Unknown synced attribute modifier": an unknown UUID is fine.

---

## 2. Attaching difficulty to the target

### 2.1 The key and the reconcile step

For a mob with `dmd: Some(st)`, its **current target** is `attack_target` (new AI) or `walk_target` (old AI). Its
**difficulty key** is `(target_id, level, epoch)` where `level` is the target's `xp_level` (after `level.cap`), or the
key is `None` when the target is absent, not a player, dead, in creative mode (vanilla never targets those), or exempt.

**Exempt bystanders (user 2026-11-04: leave it).** An exempt player gets no DMD effect from a mob that targets them (vanilla stats, aim, arrows, lunge, blast, detection, tracking; test `a_level_zero_or_exempt_target_leaves_the_mob_exactly_vanilla`). A mob buffed against a non-exempt target can still hit an exempt bystander with its stronger stray arrows or its larger creeper blast; the user chose not to scale those per victim.

`World::dmd_reconcile(e, l, kind, st, target)`: compute the key; if it equals `st.applied`, return (the common case:
one comparison, one `entity_map` lookup for the level). Else remove every DMD modifier, and when the key is `Some`, add
the ones whose amount is not 0.0 (2.2); store the key; reset `st`'s ability state (burst, lunge cooldown stays, leap,
tracking ping timer) when the target id changed.

Call sites (both AIs, so a change is seen before anything uses the new numbers in the same tick):

| AI | Call site | Why |
|---|---|---|
| new | top of `animal_server_tick_ai`, before `target_selector_tick` | catches targets set from outside since the last tick (reinforcements, golem push, revenge from another mob's `target_goal_start`) and level changes (`/xp`, orbs, enchanting) |
| new | right after `target_selector_tick` (before `goal_selector_tick`) | a target picked this tick: the melee / ranged goal of the same tick already moves at the new speed, hits with the new damage |
| old | top of `old_ai_tick` | as above (revenge in `combat.rs`, pigman anger) |
| old | right after the `m.walk_target = self.old_find_target(...)` block | a target found this tick |

Also: the cooldown counters of `st` count down once per tick at the first call.

"Recalculated immediately whenever the target changes" is therefore exact to the AI step: every reader of the
attributes (move control, melee damage, arrow damage, navigation range) runs after a reconcile in the same tick.

### 2.2 Attribute modifiers (vanilla's mechanism, fixed UUIDs)

| Attribute | UUID | Name | Operation | Amount | Kinds |
|---|---|---|---|---|---|
| movementSpeed | `a5d886f6-914a-446e-a56c-82a3feb9d70c` | `DMD speed bonus` | 1 (x base, added) | `bonus(speed, level)` | every eligible kind |
| attackDamage | `36438da1-fbc6-49af-805b-9a289ca36936` | `DMD damage bonus` | 1 | `bonus(damage, level)` | kinds with `attack_damage` Some that melee: zombie, pigman, wither skeleton, spider, cave spider, enderman, silverfish, blaze |
| followRange | `6fc21252-8ea0-4a81-a21c-b9325e9d0d13` | `DMD detection bonus` | 0 (blocks, added) | `detection(level)` (0 below the unlock) | new-AI kinds (zombie, skeleton, wither skeleton, creeper, witch) |

- Applied with `item_attrs::put` semantics (remove by UUID, then push), on `l.speed_mods` (and `speed_dirty = true`,
  so Packet 44 goes out once per change), `l.attack_mods`, `l.follow_mods`.
- Operation 1 multiplies the base after the operation-0 additions: a zombie holding an iron sword gets the bonus on
  base + weapon, a baby zombie's own +50 % speed and the bonus add (both operation 1).
- **A 0.0 amount is never added** (an existing one is removed). A level-0 player therefore produces no modifier, no
  Packet 44 and no change: the "on but nothing unlocked equals vanilla" gate of section 9 depends on it.
- **Not saved**: the three UUIDs are added to `AttrMod::serialized`'s `NOT_SAVED` list (harmless for vanilla: it never
  has them). Targets are not saved in 1.6.4 either, so a loaded mob starts with no target and no bonus; world files
  stay loadable by the original server (hard rule 3) with nothing to strip.
- Skeleton arrows: `damage.arrows=true` multiplies the arrow's damage by `1 + bonus(damage, level)` after vanilla's
  `setDamage` lines (power included), in `skeleton_ranged_attack` (a `dmd_arrow_scale: f64` argument, 1.0 when off: the
  multiplication is skipped, not done with 1.0, so no float path changes).
- Health is never touched (spec).

### 2.3 Per-mob state (`DmdMobState`)

```
applied: Option<(u64, i32, u32)>   // target id, level, epoch of the modifiers now on the mob
lunge_cooldown: i32
burst_left: i32, burst_timer: i32
ping_timer: i32, ping_pos: Option<(f64, f64, f64)>
leap: LeapState { None | Approach { edge, dir, speed, ticks } | Air { dir, ticks } }
parkour_check: i32
```

### 2.4 What counts as a target change

Every write to `attack_target` / `walk_target` anywhere (selector, revenge, reinforcement call, golem push, pigman
anger, a target dying and being dropped) is covered by the reconcile calls; no write site is edited. A mob that
switches from player A (level 50) to player B (level 5) in one tick gets B's numbers before its goals run. A mob that
switches to a villager or iron golem loses every bonus.

---

## 3. Curves

One shape for every scaled number, diminishing returns with a soft cap and no hard cut-off:

```
x        = max(0, L - start)                     L = target's xp level, min(L, level.cap) when level.cap > 0
bonus(L) = max * x / (x + half)                  0 at L <= start, max/2 at L = start + half, -> max as L -> infinity
```

Rational, so IEEE `+ - * /` only (bit-identical on every platform, no libm). The marginal gain per level is
`max * half / (x + half)^2`: it falls with the square of the level.

Defaults (section 7):

| Level | speed (max 0.25, half 30) | damage (max 0.50, half 30) | detection (unlock 20, max 16 blocks, half 20) |
|---|---|---|---|
| 0 | 0 | 0 | 0 |
| 10 | +6.3 % | +12.5 % | 0 |
| 20 | +10.0 % | +20.0 % | 0 |
| 25 | +11.4 % | +22.7 % | +3.2 |
| 30 | +12.5 % | +25.0 % | +5.3 |
| 45 | +15.0 % | +30.0 % | +7.9 |
| 60 | +16.7 % | +33.3 % | +10.7 |
| 100 | +19.2 % | +38.5 % | +12.8 |
| 200 | +21.7 % | +43.5 % | +14.5 |

Around level 60 one more level adds 0.09 % speed and 0.19 % damage: subtle, and still never a cut-off. Examples at 60:
zombie speed 0.23 -> 0.268, damage 3 -> 4 (Normal; the player's difficulty scaling applies after, as vanilla);
skeleton follow range 16 -> 26.7.

---

## 4. Abilities

Applicability (`dmd_ext::eligible`):

| Kind | speed | damage | detection | tracking | parkour | lunge | burst |
|---|---|---|---|---|---|---|---|
| zombie (incl. villager, baby) | yes | yes | follow range | yes | yes | | |
| skeleton | yes | arrows | follow range | yes | yes | | yes |
| wither skeleton | yes | yes | follow range | yes | yes | | |
| creeper | yes | | follow range | yes | yes | yes | |
| witch | yes | | follow range | yes | yes | | |
| spider, cave spider | yes (old AI: at most +25 %, see section 0) | yes | per-player range | (vanilla needs no sight) | (climbs) | | |
| silverfish | yes | yes | per-player range (base 8) | (vanilla needs no sight) | | | |
| zombie pigman (angry) | yes | yes | per-player range | | | | |
| blaze | yes | yes | per-player range | | | | |
| enderman | yes | yes | (stare-based: unchanged) | | | | |

`mobs=` (7.1) can remove kinds. Slime, magma cube, ghast, wither, dragon, iron / snow golems, wolves: never.

### 4.1 Detection range (unlock 20)

New AI: the followRange modifier (2.2) applies once a player is the target, which lengthens how long the target is
kept and the path search range. The acquisition itself happens before there is a target, so the `ActiveTarget`
(`TargetKind::Player`) branch of `target_goal_can_start` (`targets.rs` 333) is changed, only when
`world.dmd.max_detect_bonus > 0` (the largest `detection(level)` among the online non-exempt players, computed once per
world tick at the start of the entity tick; 0 = the vanilla code path, untouched):
- query `entities_in_box_of` with the box grown by `range + max_detect_bonus` (horizontal), 4 (vertical: unchanged);
- keep a candidate only if its bounding box intersects the mob's box grown by `range + detection(its level)` (the
  vanilla test per player with its own range; an exempt player's bonus is 0);
- the rest unchanged (`track_can_target`, the stable distance sort). The candidates for which vanilla's box holds are
  visited in the same relative order (a sub-range of the same chunk iteration), so ties sort as in vanilla.

Old AI (`old_find_target`): the spider / cave spider / silverfish / pigman / blaze calls of
`nearest_player_to_attack(x, y, z, R)` become `dmd_nearest_player(x, y, z, R)` (when on): the same loop with the range
`R + detection(level of that player)` per player (the sneaking 0.8 applies to the sum). `old_path_to_entity`'s 16.0
becomes `16 + detection(target level)`. The enderman (stare) is unchanged.

Cost note: the path search loads chunks within `range + 16` blocks; with the cap of 16 extra blocks a zombie's region
grows from 56 to 72 blocks, inside a normal view distance (160). `detection.max-blocks` is validated <= 32.

### 4.2 Through-wall tracking (unlock 25)

Vanilla already lets a new-AI mob keep an unseen target for 60 ticks and path to its exact position at the melee
goal's start. Tracking extends that window with **pings**, never with continuous exact knowledge:
- `track_should_continue`: for a target whose level unlocks tracking, the limit `time_without_visibility > 60` becomes
  `> tracking.memory-ticks` (default 200), and the target is also dropped when unseen and farther than
  `tracking.max-distance` (default 32).
- After vanilla's own 60 unseen ticks (vanilla behaviour inside its window, unchanged), every
  `tracking.refresh-ticks` (default 40) the mob gets a ping: the target's current feet position plus a uniform offset
  of up to `tracking.inaccuracy` blocks in x and z (two `nextDouble` of the DMD Random, `world.dmd.random`, never a
  vanilla Random). Between pings it walks to the last ping.
- Where the ping is used: the melee goal's re-path branch (`mobs.rs` 3235: `if pause || sees`) gets `|| ping due`, and
  then paths with `nav_move_to(ping)` instead of the exact entity position; the ranged goal (`mobs.rs` 3290) replaces
  `nav_move_to_entity(target)` by `nav_move_to(ping)` once the unseen count passes 60. The creeper's ignite goal still
  needs sight (vanilla).
- Seeing the target again resets the count (vanilla) and the ping timer.
- `tracking.hear-range` (default 0 = off): a player within this distance is acquired without line of sight (the
  `check_visibility` of the player `ActiveTarget` goal is skipped for him). Off by default: tracking keeps a chase going
  through walls, it does not make mobs find players hidden in a base (open question Q2).
- Old AI: spiders and silverfish already pursue without sight in vanilla; pigmen and blazes are left as they are.

### 4.3 Parkour (unlock 30)

**What the reference mod does** (barribob/mobs-attempt-parkour, CC0, Kotlin, Fabric 1.16; read in full, 4 files): a
`JumpToTargetGoal` (controls MOVE + JUMP) injected at priority 0-3, NOT a path-finder change. When the mob is on the
ground and its navigation path does not reach the target (or has obstacles), it casts 19 directions (-45..45 step 5
degrees around the direction to the target), samples 16 points over 2 blocks, classifies each block
(`OPEN / BLOCKED / SOLID_OBSTACLE / PASSABLE_OBSTACLE / WALKABLE`, recursing 2 blocks down), and needs a WALKABLE ->
PASSABLE_OBSTACLE edge (the brink of a gap, water or fire). It then searches landing spots 1..3-5 blocks ahead
(3/4/5 by movement speed < 0.24 / < 0.3 / more) at heights -d..maxJumpHeight, picks the nearest corner of the landing
block's shape, checks head clearance with a ray at height + 1, solves a closed-form ballistic (gravity 0.1, y velocity
x 1.53: empirical constants for modern physics), walks to the edge (up to 40 ticks), sets the velocity (with 10 %
noise), jumps if needed, and holds "forward" for up to 40 ticks until it lands (an event scheduler).

**What applies to 1.6.4** (DMD-7 ports this, adapted):
- The goal-level approach, not an A* change: 1.6.4's `PathFinder.getNeighbors` has no notion of a jump link, and a
  path search runs every 4-10 ticks per chasing mob; jump search only when the path fails is far cheaper. DMD runs it
  as a step **after `goal_selector_tick` and before `nav_tick`** in `animal_server_tick_ai`, not as a goal in the
  selector (adding a goal would renumber the goal list and change `goal_can_use` blocking).
- Trigger: target unlocks parkour, kind eligible, `e.on_ground`, not in water / lava, no leap running, every
  `parkour.check-interval` ticks (default 10), and the navigation does not reach the target: no path, or the path's
  last node is farther than 1.5 blocks (horizontal) from the target's block.
- Block classes from 1.6.4 data: BLOCKED = `blocking_type_raw` 0 / -3 / -4 (solid, fences 85 / 113 / 139, gates,
  walls, closed doors / trapdoors) and leaves (18); SOLID_OBSTACLE = lava (10 / 11), cactus (81), fire (51 is
  PASSABLE in the mod: keep that); PASSABLE_OBSTACLE = water (8 / 9), fire, or an open cell over an open cell (a gap);
  WALKABLE = an open cell over a BLOCKED one. The mod's 1.16 blocks (berry bush, campfire, honey, magma) do not exist.
- Landing: the block's top from its 1.6.4 collision bounds (slabs, snow layers), the corner / edge-midpoint nearest the
  mob (8 candidates, no shuffle: the mod's `shuffled()` is unseeded; DMD takes them in a fixed order, deterministic).
- Clearance: `world.ray_trace` from (mob y + height + 1) along the jump, as the mod.
- Feasibility: instead of the mod's fitted closed form, **simulate the 1.6.4 airborne step** (section 0, row
  "Airborne motion"; the Air phase gives a forward input of 1.0, so the air acceleration is the full `speed_in_air`):
  `v += 0.02 * dir; pos += v; v *= 0.91; vy = (vy - 0.08) * 0.98`, for initial vy 0 (walk off / drop) then 0.42 (jump), and the smallest initial horizontal speed (steps of 0.01) that lands at or past the edge of
  the landing block at or above its top; accept it if <= `speed_attribute() * parkour.max-speed-factor` (default 1.6).
  At most 40 simulated ticks x 2 x 5 offsets: microseconds, and only on a failed path.
- Execution: Approach (move control to the edge block at speed 1.0, at most `parkour.max-attempt-ticks` 40), then the
  leap: `vx, vz = dir * h * (1 + noise)` with `noise` uniform in +-`parkour.speed-noise` (DMD Random), `vy = 0.42` for
  a jump (else unchanged), `velocity_dirty = true` (Packet 28 now, as knockback does), `nav.path = None`; Air: each
  tick until `on_ground` or 40 ticks the move control target is `pos + dir * 3` with `mv.speed = 1 / speed_attribute()`
  (forward input exactly 1.0: the mod's `jumpForwardSpeed` intent in 1.6.4 terms; `nav_tick` is skipped while a leap runs). Then normal navigation resumes.
- Not taken from the mod: the injection priority table, the Gson config, the event scheduler, the 1.16 VoxelShape code.
- Later (not designed here, QUEUE note only): jump links inside the A* (`neighbors` emitting gap-crossing nodes) for
  multi-jump routes; the mod itself does not do it ("not a true jumping navigation AI").

### 4.4 Creeper lunge (unlock 35)

In the `CreeperIgnite` goal tick (`mobs.rs` 3316), right after it sets `creeper_dir = 1`, when the target unlocks the
lunge: if `st.lunge_cooldown == 0`, `e.on_ground`, the fuse (`l.creeper_fuse`) >= `lunge.min-fuse-ticks` (default 10
of 30), and `lunge.min-distance` (2.0) < d < `lunge.max-distance` (6.0) (d = horizontal distance to the target), and
(only when `lunge.chance` < 1.0) a DMD Random float < chance:
```
vx = dx / d * lunge.horizontal * 0.8F + vx * 0.2F      (the spider's formula, horizontal default 0.5)
vz = dz / d * lunge.horizontal * 0.8F + vz * 0.2F
vy = lunge.vertical                                    (default 0.3; the spider uses 0.4)
velocity_dirty = true; st.lunge_cooldown = lunge.cooldown-ticks (default 80)
```
No sound (vanilla text / sound: the fuse hiss is already playing). The cooldown matters when the fuse is cancelled and
re-lit. Only creepers.

### 4.5 Skeleton burst (unlock 45)

In the `ProjectileAttack` goal tick (`mobs.rs` 3274), skeletons only (a wither skeleton has the melee goal):
- Right after the vanilla `skeleton_ranged_attack` (the countdown hit 0 and it shot), when the target unlocks the
  burst: `st.burst_left = burst.shots - 1`, `st.burst_timer = burst.interval-ticks`, and
  `ticks_until_next_attack += burst.extra-cooldown-ticks` (so the burst does not simply triple the fire rate).
- Each tick of the goal, BEFORE vanilla's `ticks_until_next_attack -= 1` (vanilla's `continue` on a failed shot must
  not skip it): if `burst_left > 0`, `burst_timer -= 1`; at 0, if the target is seen and within range, shoot
  `skeleton_ranged_attack(e, l, t, power_now, divergence x burst.divergence-scale, damage x burst.damage-scale)`
  (`power_now` = vanilla's `sqrt(d) / range` clamp 0.1..1 at that tick), `burst_left -= 1`, `burst_timer = interval`;
  if not seen or out of range, `burst_left = 0` (the burst is dropped).
- Goal stop and target change reset the burst.
- Each burst arrow is a vanilla shot (same constructor, gaussian, `random.bow` sound and pitch from the skeleton's own
  Random, flame / power / punch of the bow): vanilla clients see ordinary arrows.

Defaults: 3 shots, 6 ticks apart, +30 ticks cooldown, follow-up divergence x 1.5, damage x 1.0. Rate at long range:
vanilla 1 arrow / 60 ticks, burst 3 / 90 ticks (2x; at short range 3 / 50 vs 1 / 20).

### 4.3a Parkour redone (PT9, 2026-10-26)

The first parkour (4.3 above) walked straight to a brink found within 2 blocks of the mob, planned only landings with a gap
before them and within 3 blocks below, and started a walk-off with the mob still glued to the ground (ground friction ate the
speed). A mob high up never found a landing; a mob at a brink often made a hop in place. The redo follows the mod's search
closely and adds what it lacks:
- **Take-off cells.** The area the mob can walk to within 8 blocks is flooded (4 neighbours; up 1, down 3 as the path finder).
  Cells next to a gap (no standing place, no wall at body height) are take-off cells, cheapest first (steps + half the
  distance left). The mod only jumps from where the mob stands; this is what makes a wall with an opening, or a platform
  corner, work: the mob walks the route (corners and steps stored as up to 10 waypoints) to the take-off cell.
- **Search.** From a take-off cell the mod's rays (within 50 degrees of the target direction; every 1/8 block for 2 blocks)
  find the brink; the columns 1..max-d+1 beyond it (3/4/5 by speed) give the landings: the highest standing place within
  `parkour.max-drop` below and 1 above, headroom, no fence top / lava / fire / cactus, no lava or cactus in the column. A
  place the flood reaches by walking is no landing; a landing must bring the mob 1 block closer (2 for a drop beyond 3).
  The aims are the middle of the block, then the two points nearest the brink. Candidates are scored (walk steps + half the
  distance left + jump length + 0.3 per block of drop) and tried best first.
- **Drops.** A drop costs `ceil(drop - 3)` fall damage; a mob takes it only if that is at most half its health, and not past
  `parkour.max-drop` (16). Vanilla's path finder already walks a full-health mob down about 16 blocks (safe fall = health -
  6.6 + 3), so this matters for wounded mobs and for drops with a gap at the foot.
- **Launch.** As the mod's `leapTowards`: horizontal velocity along the planned direction, vertical 0.42 for a jump and 0.1
  (a hop) for a walk-off, so the mob leaves the ground at once. The speed is the smallest that lands the middle of the block in
  the airborne step (with the first tick on ground friction), then the port's own physics on a copy of the mob at both ends of
  the noise; the mod's closed form is not used. Then a full forward input until it lands, as before.

### 4.5a Improved skeleton aim (PT9, unlock 30, `aim.*`)

Vanilla 1.6.4 (`new_aimed_arrow`) is already the "modern" aim: the target's position now, a third of its height above the
feet, and the shot raised by `0.2 * horizontal distance` for gravity. The raise is only roughly right (at 13 blocks the arrow
passes about 1.5 blocks over a head); and there is no lead. With the improved aim, for a target that unlocks it:
- the flight of the arrow is simulated with the port's own update (speed 1.6, `x += v; v *= 0.99; vy = vy * 0.99 - 0.05`;
  it starts one block from the shooter towards the target) and the launch angle found by bisection, so the arrow passes the aim
  point instead of the fifth-of-distance guess;
- the target's horizontal velocity is an exponential average (weight 0.35) of its per-tick displacement while the skeleton
  has it as target (reset on a target change, a gap in the ticks, or a jump of more than 4 blocks); the aim point is the
  target's position plus `velocity * flight time * aim.lead-strength` (3 rounds, the angle solved for each point), the lead
  clamped to `aim.max-lead` blocks; vertical motion is not predicted;
- the spread (`14 - 4 * difficulty`) is multiplied by `1 - aim.inaccuracy-reduction * level / (level + half-level)`
  (0.6 at level 30, 0.38 at 100); burst arrows use the same aim, then their own divergence scale;
- the same number of Random draws as the vanilla shot (the arrow's three gaussians, the damage gaussian, the sound pitch). A
  shot within 2 blocks or out of the arrow's reach is the vanilla shot.
Below the unlock level (and with `aim.enabled=false`) nothing of this runs: the arrow's motion is bit-identical to the
extension-off run (`crates/mc-server/tests/dmd_aim.rs`, level 10 / 30 / 44 against aim at 45).

---

## 5. Server tick cost

| Item | Cost per tick |
|---|---|
| Off | one `Option::is_none` per hook (a dozen per mob tick); `PathMob` is 1 `Option<DmdMobState>` larger |
| reconcile | per eligible mob with a target: 1 hash lookup (the target's level) + 1 compare; the modifier work only on change |
| detection | per world tick: one pass over the players; per ActiveTarget check (every 3 ticks, while targetless): the player query with a larger box |
| tracking | no extra ray traces (it reuses `mob_can_see_cached`); a path search per ping (one per 40 ticks, replacing vanilla's 4-10-tick re-paths, which stop when unseen) |
| parkour | only on a failed path, every 10 ticks: <= 19 x 16 block classifications (3 reads each) + <= 10 short simulations |
| lunge / burst | O(1) |

Proof in DMD-8: the crowd soak (`oracle_crowdsoak` setup, 200 hostile mobs, 4 players at levels 0 / 30 / 60 / 100)
with the extension on vs off: mean server tick time within 3 % (the A/B harness of PERF), reported in the PR.

---

## 6. Commands and persistence

Operator command (op level 3, like `/whitelist`), registered in `EXTENSION_COMMANDS` (`commands/mod.rs` 145: not in
`/help`, not tab-completed, so vanilla's outputs stay the same), and dispatched **only when the extension is on** (off:
vanilla's "Unknown command" reply, byte-identical):

```
/mobdifficulty exempt add <player>      -> "Exempted <player> from dynamic mob difficulty"
/mobdifficulty exempt remove <player>   -> "<player> is no longer exempt from dynamic mob difficulty"
/mobdifficulty exempt list              -> "Exempt players (<n>): a, b, c"   (or "No player is exempt")
/mobdifficulty info <player>            -> "<player>: level L, speed +x %, damage +y %, detection +z blocks, unlocked: tracking, parkour"
/mobdifficulty reload                   -> "Reloaded mob-difficulty.properties" (or the error lines, the old config kept)
```

- Usernames only (the server's identity model, like `white-list.txt`), matched case-insensitively, stored lower-cased;
  any name is accepted (an offline player too), like `/whitelist add`. Errors: `Usage: /mobdifficulty exempt <add|remove|list> [player]`
  (red, literal text like `/setworldspawn`'s), "<player> is already exempt", "<player> is not exempt".
- Persistence: the key **`exempt.players`** of `mob-difficulty.properties` (comma-separated, sorted). The spec wants
  every setting in the one file; the command rewrites that line in place (`set_key_line`, temp file + rename), so
  hand-written comments and order survive. Editing the file by hand and `/mobdifficulty reload` works too.
- Effect: `epoch += 1`; every mob re-reconciles on its next AI step, so an exempt player's chasers lose their bonuses
  at once. An exempt player counts as level 0 for every ability and for `max_detect_bonus`.
- Single player: the integrated server has the same command (cheats on), file in the game dir.

---

## 7. Configuration reference (`mob-difficulty.properties`)

The file is written in this order with each key's comment lines above it (the comment's first sentence is the
tooltip). Units: levels = experience levels, ticks = 1/20 s, blocks, speeds in blocks per tick, fractions (0.25 = +25 %).

### 7.1 General
| Key | Default | Tooltip (first comment sentence) |
|---|---|---|
| `mobs` | `zombie,skeleton,wither_skeleton,creeper,witch,spider,cave_spider,silverfish,zombie_pigman,blaze,enderman` | The hostile mobs this system scales; remove a name to leave that mob vanilla. |
| `level.cap` | `0` | Levels above this count as this level (0 = no cap); the curves already flatten, so a cap is optional. |
| `exempt.players` | (empty) | Players (usernames, comma-separated) whose mobs always behave as vanilla; /mobdifficulty exempt edits this line. |
| `hints` | `false` | Reserved: extra chat hints about the system; off keeps the game's vanilla text. |

### 7.2 Speed
| Key | Default | Tooltip |
|---|---|---|
| `speed.enabled` | `true` | Mobs move faster against higher-level players. |
| `speed.max` | `0.25` | The speed bonus the curve approaches but never reaches, as a fraction (0.25 = +25 %). |
| `speed.half-level` | `30` | Levels above speed.start-level at which half of speed.max is reached; larger = slower growth. |
| `speed.start-level` | `0` | The level at which the speed bonus starts growing from 0. |

### 7.3 Damage
| Key | Default | Tooltip |
|---|---|---|
| `damage.enabled` | `true` | Melee mobs hit harder against higher-level players (health is never scaled). |
| `damage.max` | `0.50` | The damage bonus the curve approaches, as a fraction of the mob's attack damage (the damage bonus alone, not a cap on the total: arrow speed and bursts stack on top, ~1.7x per arrow at level 60; decision 2026-11-22, kept as designed). |
| `damage.half-level` | `30` | Levels above damage.start-level at which half of damage.max is reached. |
| `damage.start-level` | `0` | The level at which the damage bonus starts growing from 0. |
| `damage.arrows` | `true` | Skeleton arrows get the same damage bonus. |

### 7.4 Detection
| Key | Default | Tooltip |
|---|---|---|
| `detection.enabled` | `true` | Mobs notice and keep chasing higher-level players from farther away. |
| `detection.unlock-level` | `20` | The level from which the detection range starts to grow. |
| `detection.max-blocks` | `16` | The extra detection range, in blocks, the curve approaches (at most 32). |
| `detection.half-level` | `20` | Levels above the unlock level at which half of detection.max-blocks is added. |

### 7.5 Tracking
| Key | Default | Tooltip |
|---|---|---|
| `tracking.enabled` | `true` | Mobs keep chasing a player they lost sight of, following rough position updates through walls. |
| `tracking.unlock-level` | `25` | The level from which mobs track players they cannot see. |
| `tracking.memory-ticks` | `200` | How long, in ticks (20 = 1 s), a mob keeps an unseen target; vanilla gives up after 60. |
| `tracking.refresh-ticks` | `40` | How often, in ticks, an unseen target's position is updated for the mob. |
| `tracking.inaccuracy` | `3.0` | How far off, in blocks, each position update may be. |
| `tracking.max-distance` | `32` | Beyond this distance, in blocks, an unseen target is lost at once. |
| `tracking.hear-range` | `0` | Players closer than this, in blocks, are noticed even without line of sight (0 = off). |

### 7.6 Parkour
| Key | Default | Tooltip |
|---|---|---|
| `parkour.enabled` | `true` | Mobs that cannot reach a player try to jump gaps and onto blocks. |
| `parkour.unlock-level` | `30` | The level from which mobs attempt parkour. |
| `parkour.check-interval` | `10` | How often, in ticks, a stuck mob looks for a jump; lower reacts faster and costs more. |
| `parkour.max-speed-factor` | `1.6` | The fastest leap allowed, as a multiple of the mob's movement speed; higher = longer jumps. |
| `parkour.max-attempt-ticks` | `40` | How long, in ticks, a mob may walk to the edge before giving the jump up. |
| `parkour.speed-noise` | `0.1` | Random variation of the leap speed (0.1 = +-10 %), so not every jump is perfect. |

### 7.7 Creeper lunge
| Key | Default | Tooltip |
|---|---|---|
| `lunge.enabled` | `true` | A lit creeper may leap at its target. |
| `lunge.unlock-level` | `35` | The level from which creepers lunge. |
| `lunge.min-fuse-ticks` | `10` | How far the fuse (30 ticks to explode) must have burned before a lunge. |
| `lunge.min-distance` | `2.0` | No lunge when the target is closer than this, in blocks. |
| `lunge.max-distance` | `6.0` | No lunge when the target is farther than this, in blocks. |
| `lunge.horizontal` | `0.5` | Forward strength of the lunge (the spider's leap uses 0.5). |
| `lunge.vertical` | `0.3` | Upward speed of the lunge, in blocks per tick (the spider's leap uses 0.4). |
| `lunge.cooldown-ticks` | `80` | Ticks before the same creeper can lunge again. |
| `lunge.chance` | `1.0` | Chance per eligible tick to lunge (1.0 = as soon as allowed). |

### 7.8 Skeleton burst
| Key | Default | Tooltip |
|---|---|---|
| `burst.enabled` | `true` | Skeletons fire several arrows in quick succession. |
| `burst.unlock-level` | `45` | The level from which skeletons fire bursts. |
| `burst.shots` | `3` | Arrows per burst, the normal shot included. |
| `burst.interval-ticks` | `6` | Ticks between the arrows of a burst. |
| `burst.extra-cooldown-ticks` | `30` | Extra ticks added to the skeleton's reload after a burst. |
| `burst.divergence-scale` | `1.5` | Spread of the follow-up arrows as a multiple of a normal shot's (1.0 = as accurate). |
| `burst.damage-scale` | `1.0` | Damage of the follow-up arrows as a multiple of a normal shot's. |

### 7.9 Validation
fractions `0 <= max <= 4`; `half-level > 0`; levels `0..=10000`; `detection.max-blocks 0..=32`; ticks `>= 1` (memory
`>= 60`); distances `>= 0`, `lunge.min-distance < lunge.max-distance`; `burst.shots 1..=10`; chances and noise
`0..=1`; scales `0..=10`; `mobs` names from the list above (unknown name = error with the line). Invalid = refuse to
start (dedicated) / the extension row reports the error and stays off (single player).

---

## 8. Slices

Each slice: one branch, `preland.py` green, the off-gate (section 9) green, a mutation run of the new code after it.
Order: DMD-1 -> DMD-2 -> (DMD-3, DMD-5, DMD-6 in parallel) and DMD-4 -> DMD-7 (both edit `animal_server_tick_ai` and the
goal ticks) -> DMD-8.

| Id | Slice | Size | Model | Depends |
|---|---|---|---|---|
| DMD-1 | config + curves + file + plumbing (inert) | S | Sonnet | - |
| DMD-2 | attach on target change: modifiers, reconcile, arrows, exemption set, off-gate tests | M | Sonnet | 1 |
| DMD-3 | `/mobdifficulty` commands, `exempt.players` persistence, reload | S | Sonnet (Haiku possible) | 2 |
| DMD-4 | detection range + through-wall tracking | M | Sonnet | 2 |
| DMD-5 | creeper lunge | S | Sonnet | 2 |
| DMD-6 | skeleton burst | S | Sonnet | 2 |
| DMD-7 | parkour leap | M | Sonnet (Opus review) | 4 |
| DMD-8 | docs, cost proof, playtest checklist (after SPAWN-FIX) | S | Haiku / Sonnet | 3-7 |

### DMD-1 (S): config, curves, file, plumbing (inert)

Files: new `crates/mc-core/src/dmd_ext/{mod,config,curve}.rs` (+ `lib.rs` `pub mod dmd_ext`); new
`crates/mc-server/src/dmd_config_file.rs` (copy `ench_config_file.rs`: `load_or_create`, plus comments in
`default_file_text` / `with_missing_keys`, plus `set_key_line`); `properties.rs` (`mob-difficulty=false`); `host.rs`
`HostConfig.mob_difficulty`; `bin/mc_serve.rs` (load when on, exit on errors as for ENCH); `integrated.rs`;
`lib.rs` `Server::set_mob_difficulty` setting `World.dmd` on the three worlds (`World.dmd: Option<Box<DmdWorld>>`, the
`DmdWorld` struct with `random` seeded `world seed ^ 0x444D_445F_5241_4E44`); `mc-settings/src/registry.rs` (the two
rows of 1.2); `client/src/ext_options.rs` + launcher `ext_file.rs` / `extensions_tab.rs` row `mob_difficulty`
(copy every place `enchanting_rework` appears: `grep -rn enchanting_rework crates/`).
Content: sections 3 and 7 exactly (keys, defaults, comments, tooltips, validation).
Tests: text -> struct -> text identity; the defaults file golden (`crates/mc-core/tests/dmd_config_defaults.properties`);
every key has >= 1 comment line and a tooltip that is one sentence ending with "."; the file has a comment line
directly above every `key=` line; unknown / invalid / missing-key cases with line numbers; `set_key_line` keeps every
other byte; the curve table of section 3 (exact f64 bits for levels 0, 10, 20, 25, 30, 45, 60, 100, 200 and the three
default curves); monotonic, `bonus(start) == 0`, `< max` up to level 10^6; `Unlocks` at 19/20, 24/25, 29/30, 34/35,
44/45; registry tests as for `enchanting_rework`; a server started with the switch off creates no file.
Proof: nothing reads the config; all existing tests unchanged.

### DMD-2 (M): attach difficulty on target change

Files: `dmd_ext/state.rs`, `mod.rs` (UUIDs, `eligible`); `world/dmd.rs` (new: `dmd_reconcile`, `dmd_level_of`,
the modifier add / remove via `item_attrs::put` semantics); `entity.rs` (`PathMob.dmd`, the three UUIDs in
`AttrMod::serialized`'s `NOT_SAVED`, the exhaustive clone lists); `mobs.rs` (`animal_server_tick_ai`: the two calls of
2.1; the state created on the first tick with the extension on); `old_ai.rs` (`old_ai_tick`: the two calls);
`projectiles.rs` (`skeleton_ranged_attack` gains `dmd_arrow_scale: Option<f64>`; callers pass None when off).
Behaviour: sections 2 and 3, `speed` / `damage` / follow range (the follow-range modifier is added here with
`detection(level)`, the acquisition part is DMD-4). Exempt set: `DmdWorld.exempt` from `exempt.players`.
Tests (new `crates/mc-server/tests/dmd_attach.rs`, synthetic worlds with `common::start` setups, no golden):
zombie targets a level-50 player -> `speed_mods` has the UUID with `bonus(speed, 50)`, `attack_mods` likewise,
`follow_mods` `detection(50)`; the hit on the player deals the scaled damage (Normal difficulty); a second player at
level 5 becomes the target (the first goes creative) -> amounts switch in the same AI step; `/xp` style level change
mid-chase -> updated next tick; target a villager -> all removed; exempt -> none; level 0 -> none and NO Packet 44
sent; exactly one Packet 44 per change; the entity NBT has no DMD modifier; a skeleton arrow's damage is scaled; spider
(old AI) at level 50 moves at the scaled `forward_speed`; extension off -> `PathMob.dmd` stays None.
Off-gate (section 9 items 1-3) included here.

### DMD-3 (S): commands and persistence

Files: `crates/mc-server/src/commands/mod.rs` (`EXTENSION_COMMANDS` entry `mobdifficulty`, level 3, dispatched only
when `Net` has the DMD config), new `commands/dmd.rs` (the five forms of section 6, replies as literal `Tx` like
`cmd_setworldspawn`), `dmd_config_file::set_key_line`, `DmdWorld.epoch` / `exempt` updates on the three worlds,
`reload` (parse, on error keep the old config and reply the error lines in red).
Tests: add / remove / list / info / reload replies; case-insensitive names; the file line rewritten and every other
byte kept; restart keeps the list; an exempt player's chasing zombie loses its modifiers on the next tick; with the
extension off `/mobdifficulty` gives vanilla's unknown-command reply (bytes equal to `/nosuchcommand`'s).

### DMD-4 (M): detection range and through-wall tracking

Files: `world/dmd.rs` (`dmd_detect_range`, `dmd_nearest_player`, the per-tick `max_detect_bonus`, pings);
`targets.rs` (ActiveTarget player branch with the larger query when `max_detect_bonus > 0`; `track_should_continue`'s
60 -> memory and the max-distance drop; `hear-range` visibility skip); `old_ai.rs` (`old_find_target` and
`old_path_to_entity` ranges); `mobs.rs` (melee re-path branch and ranged `moveTo` with the ping after 60 unseen ticks).
Section 4.1, 4.2. All randomness from `DmdWorld.random`.
Tests (synthetic worlds): a skeleton 24 blocks away acquires a level-40 player (16 + 8.0) and not a level-10 one; with
two players at 20 blocks (levels 60 and 0) it picks the level-60 one only when the level-0 one is beyond 16; a spider
(old AI) at 20 blocks acquires a level-60 player; a zombie chasing a level-30 player who walks behind a stone wall
keeps the target for 200 ticks (vanilla 60 at level 24), its path targets are pings at 40-tick intervals within 3
blocks of the true position, and it drops the target when the player is 33 blocks away; `hear-range` 0 -> an unseen
player is not acquired. Off-gate.

### DMD-5 (S): creeper lunge

Files: `world/dmd.rs` (`dmd_creeper_lunge`), `mobs.rs` (the `CreeperIgnite` tick call). Section 4.4.
Tests: level 35 player 4 blocks away, fuse at 10 -> velocity per the formula (exact f64), `velocity_dirty`, Packet 28
sent that tick; cooldown 80 respected after a fuse reset; level 34 -> no lunge; distance 1.5 / 6.5 -> none; airborne
-> none; `lunge.chance 0.5` draws the DMD Random only then.

### DMD-6 (S): skeleton burst

Files: `world/dmd.rs` (`dmd_burst_tick`), `mobs.rs` (the `ProjectileAttack` branch: start after the vanilla shot,
the burst step before the decrement; the goal-stop reset in `goal_stop_any`), `projectiles.rs`
(`skeleton_ranged_attack` gains `divergence_scale` / `damage_scale`, 1.0 / 1.0 skipped exactly as `dmd_arrow_scale`).
Section 4.5.
Tests: a level-45 player at 10 blocks in sight -> 3 arrows at ticks T, T+6, T+12, then the next volley after vanilla's
cooldown + 30; the follow-up arrows' divergence and damage scaled; the player stepping behind a wall after the first
arrow -> the burst is dropped; level 44 -> vanilla cadence; wither skeleton never bursts; three `random.bow` sounds.

### DMD-7 (M): parkour leap

Files: `world/dmd.rs` or a new `world/dmd_parkour.rs` (classification, jump search, the airborne simulation, the
leap state machine); `mobs.rs` (`animal_server_tick_ai`: the step after `goal_selector_tick`, `nav_tick` skipped
while a leap runs). Section 4.3. Read the reference mod's `JumpToTargetGoal.kt` / `ModUtils.kt`
(github.com/barribob/mobs-attempt-parkour, CC0) for the structure; constants come from section 0, not from the mod.
Tests (synthetic flat worlds): a 2-block gap (1 deep: the path cannot cross) between a zombie and a level-30 player ->
the zombie jumps it and reaches the player within 200 ticks; level 29 -> it stays; a 1-up-1-across ledge with a gap
-> jump with vy 0.42; a lava gap -> no jump; a fence line -> no jump; head clearance blocked by a ceiling -> no jump;
the simulation lands where the real entity move lands (run the leap through `living_travel` and compare the landing
block); `check-interval` respected (no search on the other ticks; count block reads); creeper and skeleton also jump;
spider never runs the step. Off-gate.

### DMD-8 (S): docs, cost, playtest

`docs/extensions/dynamic-mob-difficulty-config.md` (generated from `KEYS`: a test asserts it is in sync),
`dynamic-mob-difficulty-playtest.md` (what to try at levels 0 / 20 / 30 / 45 / 60, the knobs), the cost proof of
section 5 (crowd soak A/B, `remote.py` on the VM), PROGRESS / NOT_PORTED entries. Runs after SPAWN-FIX lands.

---

## 9. The off-equals-vanilla gate (every slice)

1. `mob-difficulty=false` (default): every existing oracle suite passes unchanged, no golden recaptured (the land's
   full test run is the proof).
2. **On, nothing unlocked**: the mob oracle tests `oracle_zombieattack`, `oracle_skeleton`, `oracle_creeper`,
   `oracle_cavespider`, `oracle_crowdsoak` re-run with the extension ON (defaults; their probe players are level 0)
   in new test files `dmd_offgate_*.rs` (the existing test body with one line: `run.server.set_mob_difficulty(Some(default))`)
   and must match the same goldens byte for byte: no modifier (0.0 amounts are never added), no Packet 44, no
   velocity, no DMD Random draw, `max_detect_bonus == 0` keeps the vanilla query.
3. **On, high level, features off / exempt** (A/B, no golden): one synthetic chase scenario (zombie, skeleton,
   creeper, spider vs a level-60 player, 600 ticks) run three times: extension off; on with every `*.enabled=false`;
   on with the player exempt. Every tick's sent packets and entity states must be identical across the three runs.
4. With the extension on, nothing outside the eligible mobs changes (animals, golems, wolves, slimes, ghasts: covered by
   item 2's soak and a unit test that `eligible()` is empty for them).

---

## 10. Open questions for the user

- Q1. Defaults of the curves (+25 % speed / +50 % damage asymptotes, half at level 30): modest enough? They are one
  config line each.
- Q2. `tracking.hear-range` defaults to 0 (tracking keeps a chase going through walls but never finds a hidden player).
  Should high-level players also be "heard" through walls at a short range (say 8 blocks from level 25)?
- Q3. Exemptions are stored as `exempt.players=` inside `mob-difficulty.properties` (the spec's "all settings in one
  file"), rewritten in place by the commands. A separate `mob-difficulty-exempt.txt` (like `white-list.txt`) is the
  alternative.
- Q4. Creeper lunge, skeleton burst and parkour apply only to the kinds listed in section 4 (no spider parkour: it
  climbs; no burst for witches). Any other pairing wanted?
- Q5. Should the bonuses also follow the target's level for non-player targets (a wolf owned by a level-50 player)?
  The design says no: only player targets scale.
