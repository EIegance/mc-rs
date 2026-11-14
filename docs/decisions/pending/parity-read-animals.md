# Parity reading audit: passive and tameable animals (2026-11-12, read-only)

Scope: the Rust server (`crates/mc-core/src/world/`) against `reference/src/server` for animals with every extension
off: `AnimalEntity` / `PassiveEntity` (love, breeding, growth, XP), the goals (`AnimalBreedGoal`, `TemptGoal`,
`FollowParentGoal`, `EscapeDangerGoal`, `EatGrassGoal`, `SitGoal`, `FollowOwnerGoal`, `WolfBegGoal`,
`OcelotSitOnBlockGoal`, `HorseBondWithPlayerGoal`, `PlayerControlGoal`), sheep, cows / mooshrooms, pigs, chickens,
wolves, ocelots, `HorseBaseEntity` (interact, initialize, makeChild, mobTick / tick, moveRelative, jump, NBT, menu),
leads (`MobEntity.interact`, `PathFinderMobEntity.updateLeashStatus`). No cargo, no oracle run: every row needs a
probe before any fix (parity lane, `docs/ref/PARITY.md`).

## Read and found matching (no row)
Love timer 600 / reset when age != 0 / heart draws every 10 ticks; breeding items per kind (wheat, seeds incl. nether
wart, carrot, meats incl. rotten flesh, raw fish, horse foods); `findMate` (strictly nearer, wolf / ocelot / horse
`canBreedWith`); `breed` order (6000 / -24000, 7 hearts' draws, orb `nextInt(7) + 1`); no wheat growth for babies (age
must be 0); sheep colours (`pickColor` on World.random), dye mixing via crafting + World.random fallback, shearing
`1 + nextInt(3)` with the per-item velocity draws, grass eating (1/50 lamb, 1/1000 adult, tick 4, regrowth, `growUp(60)`);
milk / stew / mooshroom shearing (no shear wear, 5 red mushrooms); saddle via interact and `SaddleItem.attack`; carrot
on a stick (0.006 wear, boost `nextInt(841) + 140`, 7 wear, rod replacement); chicken egg timer and flutter; wolf
taming 1/3 + particles' draws, collar dye `~meta & 15`, sit toggle, beg, shake, health copy, damage halving, tamed bite
4 / 2; ocelot tempt-gated taming, `world.random` skin, kittens 1/7, sit-on-block; horse initialize (group data, 1/10
donkey, 1/5 foal, stats), makeChild (incl. the `< 4 / < 8` markings bug), temper / bond goal, feeding table, chest,
menu slots, jump strength, fall damage with the `lastYaw` bug, sounds and rearing; leash 4 / 6 / 10 distances.

## Crashes
None credible in regular play. Panics only reachable with crafted NBT or commands: a bat riding a horse
(`horses.rs:202`, `horse_ride.rs:62`, `horse_ride.rs:86`), a chest block without its block entity under an ocelot's
search (`ocelot.rs:215`, vanilla throws an NPE there too).

## Suspected mismatches (most severe first)

| # | Rust (file:line) | Java method | What differs | How a player notices | Confidence | Suggested probe |
|---|---|---|---|---|---|---|
| 1 | `horses.rs:377-383`, `horses.rs:410-413` | `HorseBaseEntity.interactMob` (`var2.interact(player, this)` before `playAngrySound` / `putPlayerOnBack`) | The held item's own `interact` is assumed to do nothing on a horse. A **name tag** with a custom name does (`NameTagItem.interact`: name, persistent, size--). Wild horse + name tag: vanilla names it (no anger); Rust angers it (rearing, angry sound, Random draw) and never names it. Tame adult unridden horse + name tag: vanilla names it; Rust mounts the player. | Naming a horse with a name tag (the main use of name tags in 1.6.4) mounts you or makes the horse rear; the horse stays unnamed and despawn-protection via persistence is missing. | high | `ScenarioHorseNameTag.java` + `oracle/suites/worldhorsetag.json`: one wild, one tame adult (`Tame:1`), one tame foal; a player with a renamed name tag (`display.Name`) right-clicks each; record `estate` custom name / persistent, rider, horse flags 16 (rearing 64), slot contents, sounds. |
| 2 | `leash.rs:150` | `MobEntity.interact` -> `HorseBaseEntity.isTameable()` = `!isAngryHorse() && super.isTameable()` | Rust tests the **rearing flag** (synced flag 64, `isAngry`) instead of `isAngryHorse()` = type 3 or 4 (zombie / skeleton horse). A rearing horse refuses the lead in Rust (and the click falls into `horse_interact`: a wild one is angered again, re-arming the 20-tick rear); a zombie / skeleton horse accepts a lead in Rust, never in vanilla. | A lead clicked on a wild horse within 1 s after it bucked you off (or after its idle 1/10 rear) fails and makes it rear again; undead horses (commands / NBT) can be led. | high | `ScenarioHorseLead.java` + `worldhorselead.json`: horse made to rear (`setJumpStrength` via a mounted tame saddled horse, or a failed bond throw-off), lead clicked on ticks 1..25 after; a `Type:3` and a `Type:4` horse clicked with a lead; record leashed, lead count, flags. |
| 3 | `mobs.rs:300`, `:309`, `:320` (fire, lava, void), `mobs.rs:418` (in wall), `:444` (drowning), `mobs.rs:1679` (cactus / fire block contact), `effects.rs:532-545` (poison, wither, instant damage), `potions.rs:195` (splash with no thrower) | `AnimalEntity.takeDamage` (`fastMovementCooldown = 60; walkTarget = null; inLoveTimer = 0` before `super`) | The animal reset is applied only on the attacker paths (`combat.rs:134`, `pathmob_take_damage_src`, `ocelot.rs:141`, `projectiles.rs:358`) and the fall (`animal_fall_reset`). Damage through `living_take_damage` (no attacker) leaves `in_love` running. Vanilla ends love on any accepted call (even one later refused by the invulnerability window). The love countdown keeps drawing 3 gaussians + 3 floats every 10 ticks from the animal's Random, so its later AI rolls diverge too. | An animal fed wheat that brushes a cactus, burns, or is squeezed into a wall in a crowded pen still breeds in Rust (vanilla: the hearts stop, no calf). | high (code), medium-low impact | `ScenarioLoveHurt.java` + `worldlovehurt.json`: two cows fed wheat 3 blocks apart; one variant per source (cactus beside it, fire tick via `Fire:40`, pushed into a wall, poison potion effect, lava edge); record `InLove`, age, child count, and the cow's next 200 ticks of positions (Random drift). |
| 4 | `mobs.rs:4032` | `FollowParentGoal.canStart` -> `World.getEntitiesOfType(childAnimal.getClass(), ..)` (`Class.isAssignableFrom`) | Rust filters parents by the exact kind. In vanilla a baby **cow** (`CowEntity.class`) also finds adult **mooshrooms** (`MooshroomEntity extends CowEntity`) and follows the nearest one; a baby mooshroom only finds mooshrooms (matches). `AnimalBreedGoal.findMate` is unaffected (`canBreedWith` compares classes). | A calf next to a mooshroom walks after the mooshroom in vanilla and not in Rust (rare: needs cows and mooshrooms together, e.g. a mixed pen). | medium-high (code), low impact | `ScenarioCalfMooshroom.java` + `worldcalfmoo.json`: a baby cow, an adult mooshroom 6 blocks away, an adult cow 12 blocks away (both within 8 x 4); record the calf's path target and positions for 300 ticks. |

Counts: high 3, medium-high 1 (no crash suspects).
