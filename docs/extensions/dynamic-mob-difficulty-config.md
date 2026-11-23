# Dynamic Mob Difficulty: configuration reference (DMD-8)

Dynamic Mob Difficulty is an extension of this port (not vanilla 1.6.4): hostile mobs grow faster, hit harder, notice you
from farther, track you through walls, jump, lunge, shoot in bursts and blow up a little bigger, the higher the experience
level of the player they chase. Design: `docs/extensions/dynamic-mob-difficulty-design.md`; spec:
`docs/extensions/dynamic-mob-difficulty-spec.md`; the in-game checklist: `docs/extensions/dynamic-mob-difficulty-playtest.md`.

## Turning it on

| Where | What to do | Notes |
|---|---|---|
| Dedicated server (`mc_serve`, server manager) | `server.properties`: `mob-difficulty=true` | Default `false`. Restart the server. Server manager: the Properties tab, or the Extensions tab. |
| Single player (launcher) | Launcher, Extensions page, "Dynamic Mob Difficulty"; in game Options > Extensions carries the same row | Off by default. Takes effect at the next world load. |
| Parameters | `mob-difficulty.properties` next to `server.properties` (dedicated), or in the game folder (single player) | Written on first start with every key and its default, each under its comment. Read only while the extension is on. |

Off means vanilla: no parameter file is created, no mob gets a bonus, `/mobdifficulty` answers that the extension is off.

## How the file works

- A missing file is written with every default. A file without some keys gets them appended with their defaults and comments;
  the rest of the file is kept as it is.
- An unknown key is ignored and reported in the console. An invalid value (a word for a number, a value out of range) refuses
  the start with the file name and the line number; the file is not changed.
- `/mobdifficulty reload` re-reads the file while the server runs. An invalid file reports its problems and the running
  parameters stay as they were.
- Keys are `name=value` lines, one per line. `#` and `!` start comments. The last of a repeated key wins.

## The level

A mob's bonus comes from the experience level of the player it is chasing (its target), not from the level of the nearest
player. A target that gives no bonus:

- a player on `exempt.players` (or `/mobdifficulty exempt add`): its mobs stay vanilla;
- a creative or invulnerable player, which vanilla never targets either;
- a dead or removed player.

A mob keeps its bonus only while it has that target; when it loses the target the bonus is taken off again.

`level.cap` limits the level the curves see: above the cap every bonus is the one at the cap.

## The curves

Speed, damage and detection grow on one curve (design section 7):

    bonus = max * x / (x + half),    x = level - start      (0 when x is 0 or below)

It starts at 0, reaches half of `max` at `start + half` levels and approaches `max` without reaching it. Blast and lunge,
burst and parkour use their own keys (below). With the defaults:

| Level | Speed (max 0.25) | Damage (max 0.5) | Detection (+16 blocks max) | Creeper blast power (+0.02 a level over 30) |
|---|---|---|---|---|
| 10 | +6.3 % | +12.5 % | none (unlock 20) | none |
| 20 | +10.0 % | +20.0 % | none, 0 blocks at 20 | none |
| 30 | +12.5 % | +25.0 % | +5.3 blocks | none (vanilla 3) |
| 40 | +14.3 % | +28.6 % | +8.0 blocks | +0.2 (3.2) |
| 60 | +16.7 % | +33.3 % | +10.7 blocks | +0.6 (3.6) |
| 80 | +18.2 % | +36.4 % | +12.0 blocks | +1.0 (4.0, the cap) |

Speed and damage use `speed.start-level` and `damage.start-level` as their `start`; detection starts at
`detection.unlock-level`. The numbers are for the defaults; the table is the curve, not a promise of a fight.

## Keys, by feature

The Server Manager's Dynamic Mob Difficulty page shows the same explanations as the first line of each comment. Ranges are
the ones the loader checks.

### General (`mobs`, `level.cap`, `exempt.players`, `hints`)

| Key | Default | Range | What it does |
|---|---|---|---|
| `mobs` | all eleven: `zombie,skeleton,wither_skeleton,creeper,witch,spider,cave_spider,silverfish,zombie_pigman,blaze,enderman` | names from that list | The mobs the system scales. Remove a name to leave that mob vanilla. Skeleton and wither skeleton are separate names. |
| `level.cap` | `0` | 0 to 10000 | Levels above this count as this level. `0` = no cap (the curves already flatten, so a cap is optional). |
| `exempt.players` | empty | usernames, comma-separated | Players whose mobs always behave as vanilla. Names are not case sensitive. `/mobdifficulty exempt` edits this line. |
| `hints` | `false` | `true` or `false` | Reserved: read and kept, nothing reads it yet. Leave it `false`. |

### Speed (`speed.*`)

| Key | Default | Range | What it does |
|---|---|---|---|
| `speed.enabled` | `true` | `true` / `false` | Mobs move faster against higher-level players. |
| `speed.max` | `0.25` | 0 to 4 | The speed bonus the curve approaches, as a fraction of the mob's base speed (0.25 = +25 %). |
| `speed.half-level` | `30` | 1 to 10000 | Levels above `speed.start-level` at which half of `speed.max` is reached. Larger = slower growth. |
| `speed.start-level` | `0` | 0 to 10000 | The level at which the speed bonus starts growing from 0. |

### Damage (`damage.*`)

| Key | Default | Range | What it does |
|---|---|---|---|
| `damage.enabled` | `true` | `true` / `false` | Melee mobs hit harder against higher-level players. Health is never scaled. |
| `damage.max` | `0.5` | 0 to 4 | The damage bonus the curve approaches, as a fraction of the mob's attack damage. It is the damage bonus alone, not a cap on the total: skeleton arrows also get `arrow-speed` (hit damage follows the arrow's speed) and `burst` shots on top, so an arrow can hit for about 1.7 times its base damage at level 60 (user decision 2026-11-22: kept as designed). |
| `damage.half-level` | `30` | 1 to 10000 | Levels above `damage.start-level` at which half of `damage.max` is reached. |
| `damage.start-level` | `0` | 0 to 10000 | The level at which the damage bonus starts growing from 0. |
| `damage.arrows` | `true` | `true` / `false` | Skeleton arrows get the same damage bonus. |

### Detection (`detection.*`)

| Key | Default | Range | What it does |
|---|---|---|---|
| `detection.enabled` | `true` | `true` / `false` | Mobs notice and keep chasing higher-level players from farther away. A sneaking player is seen within 0.8 of the range (vanilla rule). |
| `detection.unlock-level` | `20` | 0 to 10000 | The level from which the detection range starts to grow. |
| `detection.max-blocks` | `16.0` | 0 to 32 | The extra detection range, in blocks, the curve approaches. |
| `detection.half-level` | `20` | 1 to 10000 | Levels above the unlock level at which half of `detection.max-blocks` is added. |

### Tracking (`tracking.*`)

| Key | Default | Range | What it does |
|---|---|---|---|
| `tracking.enabled` | `true` | `true` / `false` | A mob keeps chasing a player it lost sight of, following rough position updates through walls. |
| `tracking.unlock-level` | `25` | 0 to 10000 | The level from which mobs track players they cannot see. |
| `tracking.memory-ticks` | `200` | 60 to 1000000 | How long a mob keeps an unseen target, in ticks (20 = 1 s). Vanilla gives up after 60. |
| `tracking.refresh-ticks` | `40` | 1 to 1000000 | How often the unseen target's position is updated for the mob. |
| `tracking.inaccuracy` | `3.0` | 0 to 1000 blocks | How far off each position update may be (uniform, each axis). |
| `tracking.max-distance` | `32.0` | 0 to 1000 blocks | Beyond this distance an unseen target is lost at once. |
| `tracking.hear-range` | `0.0` | 0 to 1000 blocks | Players closer than this are noticed even without line of sight. `0` = off. |

### Parkour (`parkour.*`)

| Key | Default | Range | What it does |
|---|---|---|---|
| `parkour.enabled` | `true` | `true` / `false` | Mobs that cannot reach a player try to jump gaps and onto blocks. |
| `parkour.unlock-level` | `30` | 0 to 10000 | The level from which mobs attempt parkour. |
| `parkour.check-interval` | `10` | 1 to 1000000 ticks | How often a stuck mob looks for a jump. Lower reacts faster and costs more. |
| `parkour.max-speed-factor` | `1.6` | 0 to 10 | The fastest leap allowed, as a multiple of the mob's movement speed. Higher = longer jumps. |
| `parkour.max-attempt-ticks` | `40` | 1 to 1000000 ticks | How long a mob may walk to the take-off before giving the jump up (12 more ticks for every block of walk to the take-off cell). |
| `parkour.speed-noise` | `0.1` | 0 to 1 | Random variation of the leap speed (0.1 = +-10 %), so not every jump is perfect. |
| `parkour.max-drop` | `16` | 0 to 30 blocks | The farthest drop a mob jumps down. It never takes a fall that would cost more than half its health (fall damage is the drop minus 3). |

### Creeper (`lunge.*`, `blast.*`)

| Key | Default | Range | What it does |
|---|---|---|---|
| `lunge.enabled` | `true` | `true` / `false` | A lit creeper may leap at its target. |
| `lunge.unlock-level` | `35` | 0 to 10000 | The level from which creepers lunge. |
| `lunge.min-fuse-ticks` | `10` | 1 to 1000000 ticks | How far the fuse (30 ticks to explode) must have burned before a lunge. |
| `lunge.min-distance` | `2.0` | 0 to 1000 blocks | No lunge when the target is closer than this. |
| `lunge.max-distance` | `6.0` | 0 to 1000 blocks | No lunge when the target is farther than this. |
| `lunge.horizontal` | `0.5` | 0 to 10 blocks a tick | Forward strength of the lunge (a spider's leap uses 0.5). |
| `lunge.vertical` | `0.3` | 0 to 10 blocks a tick | Upward speed of the lunge (a spider's leap uses 0.4). |
| `lunge.cooldown-ticks` | `80` | 1 to 1000000 ticks | Ticks before the same creeper can lunge again. |
| `lunge.chance` | `1.0` | 0 to 1 | Chance per eligible tick to lunge (1.0 = as soon as allowed). |
| `blast.enabled` | `true` | `true` / `false` | A creeper's explosion grows slightly with the level of its target. |
| `blast.unlock-level` | `30` | 0 to 10000 | The level above which explosions start to grow. At this level they are vanilla. |
| `blast.power-per-level` | `0.02` | 0 to 10 | Explosion power added per level above `blast.unlock-level` (vanilla power is 3, charged 6). |
| `blast.max-bonus` | `1.0` | 0 to 20 | The most explosion power the growth can add. |

### Skeleton aim (`aim.*`)

Vanilla 1.6.4 already aims at a third of the target's height and raises the shot by a fifth of the distance for gravity, but at where the
target is, not where it will be, and the fifth is only roughly right. With the improved aim the skeleton leads a moving target (its
velocity is read from its last positions, the flight time of the arrow gives the lead, a few rounds), takes the launch angle from the
arrow's own flight (`x += v; v *= 0.99; vy = vy * 0.99 - 0.05`) and has a smaller spread. Burst arrows use it too. Below the unlock level
the shot is vanilla's, bit for bit.

| Key | Default | Range | What it does |
|---|---|---|---|
| `aim.enabled` | `true` | `true` / `false` | Skeletons lead a moving target and shoot straighter against higher-level players. |
| `aim.unlock-level` | `30` | 0 to 10000 | The level from which skeletons use the improved aim. |
| `aim.lead-strength` | `1.0` | 0 to 2 | How much of the target's motion the skeleton aims ahead for (1.0 = the full predicted position, 0 = no lead). |
| `aim.max-lead` | `4.0` | 0 to 1000 blocks | The farthest a skeleton aims ahead of a moving target. |
| `aim.inaccuracy-reduction` | `0.8` | 0 to 1 | The share of the arrow spread the curve approaches (`reduction = max * level / (level + half-level)`: 40 % at level 30, 62 % at 100). |
| `aim.inaccuracy-half-level` | `30` | 1 to 10000 | The player level at which half of `aim.inaccuracy-reduction` is reached. |

### Skeleton arrow speed (`arrow-speed.*`)

A skeleton's arrow leaves the bow at 1.6 blocks per tick. With this on it leaves at `1.6 * (1 + bonus)`, `bonus = max * x / (x + half-level)`,
`x = level - start-level` (the same curve as speed and damage). The hit damage is 1.6.4's `ceil(speed * damage)` of the speed at the moment
of the hit, so a faster arrow flies flatter and hits harder, on top of `damage.arrows`. The improved aim (above) solves its flight for the
speed the arrow really gets. At the defaults: +0 % up to level 10, +10 % at 20, +17 % at 30, +21 % at 40, +28 % at 60, +35 % at 100 (never above +50 %).

| Key | Default | Range | What it does |
|---|---|---|---|
| `arrow-speed.enabled` | `true` | `true` / `false` | Skeletons shoot faster arrows against higher-level players, which also hit harder. |
| `arrow-speed.max` | `0.5` | 0 to 4 | The arrow speed bonus the curve approaches but never reaches (0.5 = +50 %). |
| `arrow-speed.half-level` | `40` | 1 to 10000 | Levels above `arrow-speed.start-level` at which half of the maximum is reached. |
| `arrow-speed.start-level` | `10` | 0 to 10000 | The level below which skeleton arrows keep their vanilla speed. |

### Skeleton burst (`burst.*`)

| Key | Default | Range | What it does |
|---|---|---|---|
| `burst.enabled` | `true` | `true` / `false` | Skeletons fire several arrows in quick succession. |
| `burst.unlock-level` | `45` | 0 to 10000 | The level from which skeletons fire bursts. |
| `burst.shots` | `3` | 1 to 10 | Arrows per burst, the normal shot included. |
| `burst.interval-ticks` | `6` | 1 to 1000000 ticks | Ticks between the arrows of a burst. |
| `burst.extra-cooldown-ticks` | `30` | 1 to 1000000 ticks | Extra ticks added to the skeleton's reload after a burst. |
| `burst.divergence-scale` | `1.5` | 0 to 10 | Spread of the follow-up arrows as a multiple of a normal shot's (1.0 = as accurate). |
| `burst.damage-scale` | `1.0` | 0 to 10 | Damage of the follow-up arrows as a multiple of a normal shot's. |

### Pathing (`ai.*`)

A mob that cannot reach its target (a player in a space too low for it, on a pillar, behind a wall) walks to the closest spot beside the
player that has a clear line to them (the approach point) and waits there facing them, instead of wandering off. It searches again every
few ticks only when it or the player moved, and keeps a target it lost sight of for `ai.memory-ticks`, walking to where it last saw it.
Applies to every scaled mob but the blaze, for players of `ai.unlock-level` and up (0 = every player). Plan: `dmd-ai-refresh/PLAN.md`.

| Key | Default | Range | What it does |
|---|---|---|---|
| `ai.enabled` | `true` | `true` / `false` | The smarter pursuit. Off = vanilla pursuit. |
| `ai.unlock-level` | `0` | 0 to 10000 | The level from which it applies. |
| `ai.node-budget-factor` | `16` | 0 to 1000 | Path nodes searched per block of follow range (0 = unlimited, vanilla). |
| `ai.approach-sight-checks` | `8` | 0 to 64 | Candidate spots checked for a clear line to the player before the nearest is taken. |
| `ai.hold-repath-ticks` | `20` | 1 to 1000000 ticks | How often a waiting mob looks for a way again (only when it or the player moved). |
| `ai.memory-ticks` | `100` | 60 to 1000000 ticks | How long a mob keeps a player it lost sight of; vanilla gives up after 60. |

## Commands

`/mobdifficulty` is for operators (level 3, like `/whitelist`). With the extension off it answers that it is off.

| Form | What it does |
|---|---|
| `/mobdifficulty exempt add <player>` | Adds the player to `exempt.players` (rewritten in place: the file's comments and order survive). |
| `/mobdifficulty exempt remove <player>` | Removes the player from `exempt.players`. |
| `/mobdifficulty exempt list` | Lists the exempt players. |
| `/mobdifficulty info [player]` | Prints the player's level, speed, damage and detection bonuses, the unlocked abilities, and `(exempt)` when exempt. Default: yourself. |
| `/mobdifficulty reload` | Re-reads `mob-difficulty.properties`. An invalid file prints its problems and keeps the running parameters. |

## Interactions

- `/mobdifficulty reload` replaces the whole config: every mob re-applies its bonus on its next AI step.
- The bonuses are movement-speed, attack-damage and follow-range attribute modifiers. They are removed when the mob loses its
  target, so a mob that is not chasing anyone is vanilla.
- Tracking and detection change what a mob can find; a mob that finds a target by them is then scaled by that target's level.
