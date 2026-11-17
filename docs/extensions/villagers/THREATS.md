# Village threats (VOX)

Status: design + code skeletons on `vox-threats` (base `integ-b15c`), 2026-11-17. **Not compiled, not run** (no cargo or VM job was allowed
for this slice). Pure rules with unit tests: `crates/mc-core/src/vox_ext/threat/{mod,aware,damage}.rs`. World side:
`crates/mc-core/src/world/vox/threat.rs` (each function marked REAL or SKELETON; the hooks still to place are listed at its top).

No settings (user 2026-11-16): threats are part of the villager overhaul's village life. Numbers are `const`s in the rule files. With the
overhaul off nothing here is reached; every choice is a hash of (seed, village, day), never a draw from the world's Random.

## 1. The user's decisions (2026-11-17, binding)

1. **Only present monsters.** Zombie / skeleton sieges; creepers only as a planned part of a siege; vanilla witches; vanilla wolves as a
   daytime threat. No bandit raids, deserters or fire for now.
2. **Random, uncommon, certain within one moon month (8 days). Players are not needed:** a loaded village fights live, an unloaded one is
   resolved off-screen (defences against strength). "The villagers should have the chance to defend themselves."
3. **Capped losses, never a wipe. Threat damage is recorded and rebuilt**, player-built blocks included.
4. **The alarm is not automatic. Only the Consul rings the bell, and the player.** A villager that sees a threat runs to safety by itself.
   Guards fight what they see. No Consul, or a Consul who cannot reach the bell: no alarm until the player rings.
5. **Walls:** no skeletons shooting over walls as a mechanic, no monsters spawning inside (assume a lit, walled village). Creeper breaches
   only inside a siege event; a wandering creeper stays vanilla and is not rebuilt.
6. **Masons rebuild.** Repairs cost no materials, only the mason's time. The player's edits always win.
7. Not asked, the recommendation stands: thanks are shown in the world only; strength scales with tier and wealth; hamlets get small threats.

## 2. The director

Per village, in the dawn job (`vox_threat_dawn`), one threat at a time: `Idle -> Tell -> Strike -> Aftermath -> Idle`.

- **When:** the chance at dawn grows with the days since the last threat ended: 0, 0, 4, 8, 12, 20, 35, 100 % (day 1..8). Mean gap about
  6 days, never more than 8. A new village record starts its clock at its first dawn.
- **Which** (weights): siege 50 (+40 at the full moon); wolves 30 with 2+ animals in the pens; witch 20 (50 at the new moon), Village tier
  or larger. A hamlet: wolves 60, siege 40, no witch. Hostile (bandit) villages and villages under 3 adults get none.
- **Strength** (points): siege 6 / 12 / 18 / 26 by tier, up to +25 % for wealth. Zombie 1, skeleton 2, spider 2, sapper 4.
- **Side:** one of 8 compass sides, hashed per day.

| Threat | Tell (visible, nothing lost yet) | Strike | Stakes (capped) |
|---|---|---|---|
| **Siege** | From dusk the horde gathers at a muster point 24-40 blocks out on its side, standing, facing the village | Night. Waves from the muster point, at most 24 alive, all for ONE entry (section 4) | Up to 2 villagers and 2 guards; up to 48 blocks, all rebuilt |
| **Wolves** | Morning: 3-6 wild wolves pace at the field edge | Midday: the pack (angry at livestock, a shared target and a shared retreat) goes for the pens through the open side or gate; it runs when half the cap is eaten or two wolves are dead | Up to half the livestock, at most 4. No villagers |
| **Witch** | Evening: a witch walks the ring; a black-cat look is optional | Night: she walks in by the gate or the entry side to the well and throws her potion in; a guard who sees her first drives her off | The well is fouled for 3 days (villagers slow, no work pose, no trades) or until she is dead. At most 1 guard |

**Loss caps** (`LossCaps`): siege villagers `min(2, civilians / 8)`, guards `min(2, guards / 3)`; none at all below 5 adults. A lethal hit
from a threat mob beyond the cap leaves the victim at 1 HP and running; when every cap is used up the horde turns back.

## 3. Awareness: who knows, and who rings

A village is **Quiet**, **Spotted** (the Consul knows) or **Rung**. The automatic alarm of `events.rs` (`vox_alarm_look`: any monster in the
radius rings, the nearest awake adult is the ringer) is removed; this rule covers ordinary night monsters too, so there is one alarm.

- **Sight only.** A guard on watch or on its round looks every 40 ticks for the threat's *anchor* (the muster point, the pack, the witch:
  one point, not every mob): 48 blocks from a high post, 24 on the ground, 60 % of that at night, with a line of sight. No anchor within
  64 blocks of the village = no look = no cost.
- **Villagers** notice a monster within 10 blocks that they can see, or a hit. They run home (the vanilla panic). They ring nothing, fetch
  nobody, and their running alerts nobody.
- **Guards** fight. The first guard to spot a threat that is still 12+ blocks away, when the Consul does not know yet and is within 64
  blocks, runs to the Consul instead (to his door at night; he gets up), then returns to the fight. A wall archer stays on the wall.
  Guards never ring.
- **The Consul**, once he knows (his own eyes, a hit, or the fetching guard), runs to the bell and rings: the visible moment. If the walk
  gives up (bell walled off, monsters in the plaza) or he is below 35 % health, he hides like anyone and there is no alarm.
- **The player** ringing the bell while a threat is near is the full alarm at once. A ring with nothing there: villagers near the bell look
  around for 8 s; a second false ring that day is ignored.
- **Rung:** today's alarm behaviour for 2 minutes (home, doors shut), and the alarm carries the threat's side so TACTICS "man the wall"
  prefers posts on that side.
- **Unaware village:** people sleep, work and stroll while the horde is at the gate; each house learns when its own door is attacked.

## 4. Walls: worth building, never immunity

`plan_assault(points, defences)`. The defences are measured once at the strike: 16 ring probes (closed share = `wall_pct`), the wall's
height and weakest block at the entry column, gate / outer doors, guards, archers, high posts, gear, morale.

What a wall gives:
- **A smaller assault:** minus 40 % for a closed ring, minus 3 % per high post (up to 4). Floor: 50 % of the strength always arrives.
- **One entry.** The whole ground force goes for a single place, where the guards stand on top and behind it.
- **A slower, smaller way in**, by what the wall is:

| The village | Entry | What happens | Damage |
|---|---|---|---|
| under 50 % walled | Open | they walk in from their side | none |
| a gate in the wall | Gate | zombies break it (siege zombies break wooden doors and gates on every difficulty) | the gate |
| a house door reachable from outside | Door | the same, at that door | the door |
| sealed, weak blocks (dirt, wood, glass, wool) | Weak wall | zombies beat a 1x2 hole (200-300 ticks per block, shared) | at most 6 blocks |
| sealed, strong, up to 4 high | Ramp | zombies with dirt in the hand pile a stair against the wall and walk over | at most 10 dirt added, dug away afterwards |
| sealed, strong (Village tier or larger) | Breach | the horde waits 8 blocks back while a sapper walks at the wall section | at most 12 blocks per sapper |
| a hamlet behind a high strong wall | (none) | the horde stands at the wall till dawn. The wall won | none |

Against a wall 10-20 % of the points are spiders (they climb, vanilla). Skeletons are a flat 15 % and come through the entry like the rest.
Wolves and the witch do not siege: the wolves come by day for the pens, the witch walks in by the gate while it is open in the evening; a
wall does little against either, watchers and guards do.

### The creeper's balance (`threat::sapper`)
A creeper appears in a threat only as a **sapper**, planned by the director; any other creeper is untouched vanilla.
- **How many:** 0 against an open village, a weak wall or a ramp; 1 against a sealed strong wall (2 for a City); against a gate or door 1,
  only for a Town or larger and one siege in four. Never more than half the points; none for hamlets.
- **Weaker and slower:** power 2.0 (vanilla 3.0), fuse 45 ticks (vanilla 30): a longer hiss to shoot it in.
- **It goes for the wall, not for people:** it arms only within 2 blocks of the entry cell, or when a guard or player blocks it within 3.
  Villagers and guards take 50 % of its blast.
- **It can be stopped:** archers on the wall shoot it first (TACTICS already stands against a creeper). All sappers dead = no breach; the
  horde falls back to a ramp, or stands at a high wall till dawn.
- **Its hole is bounded and rebuilt:** at most 12 blocks, nearest first, recorded before they go, no drops, no fire.

## 5. Off-screen resolution (`resolve_offscreen`)

When the village's centre chunk is not loaded at strike time (or the players leave in the middle), the rest is decided at once:
`ratio = assault points x 400 / (defence power + 10) + luck(-20..20)`, defence power from guards x gear x morale, archers, high posts and
the wall. Grades: repelled / held / breached / overrun, each with fixed losses, all under the caps. Walls count twice (a smaller assault and
more defence), and a walled village's breach breaks more blocks but lets fewer through.
The result is stored as pending counters on the record and applied when the chunks load (`vox_threat_apply_pending`): entry blocks go
through the ledger like live damage; deaths go through the normal death path (mourning, chronicle, funeral), one unit at a time so a save
in the middle neither repeats nor loses one. Wolves: livestock by guards near the pens. Witch: fouled unless watchers and guards see her.

## 6. The memory of a build: the damage ledger

**It is not a snapshot of the village.** It is a short list of the blocks a threat event changed, each written the moment before it changes.

- **Where:** in the village's record in `mcrs_villages.dat` (key `Threat`, an int array: the threat state, then the ledger). Versioned;
  an absent or unknown array is "no threat, empty ledger".
- **One entry:** position (x, y, z); the original block id and meta; the cause (beaten, blast, ramp, off-screen); whether the threat
  *added* the block (ramp dirt, removed by the repair); the event (the day the threat was rolled); the tick it broke; the state (waiting /
  in repair). "Done" and "dropped for the player" are not stored: such an entry is deleted.
- **Size:** 6 ints = 24 bytes per entry. Caps: 48 entries per event, 192 per village. Worst case 4616 bytes per village.
- **At the cap** the block is simply not broken: the zombie gives up on it, the blast leaves it standing. Nothing is ever destroyed that
  could not be rebuilt.
- **Lifetime:** an entry is deleted when the mason repaired it, when the player changed that cell, or 16 days after it broke.
- **No items, no contents.** Breaking a recorded block drops nothing (the ledger is where the block is), so a rebuilt wall duplicates
  nothing and a player's diamond wall comes back as diamond. A container in a sapper's blast (chest, furnace, ...) drops its *contents* as
  items, as vanilla does; the container block is recorded and comes back empty. No contents are stored anywhere.
- **Never broken by a threat:** bedrock, obsidian, beds, the bell, the villagers' workstations.
- **Chunks need not stay loaded.** A mason works on what is loaded. For an unloaded village each dawn credits its masons' day of work
  (16 blocks per mason), and the credited entries are restored the moment the chunks load, through the same checks.

## 7. Repair: the masons

- **Only masons repair** (the essentials weighting: no mason = a minor lack). No mason: the damage stays until one is hired, the player
  fixes it, or it expires.
- **No materials.** The mason walks to the spot, works there visibly for 10 s (tool swing; the block in the hand is a look), then the
  original block appears. Nobody carries anything; porters are not involved.
- **Pace:** 16 blocks per mason per day. One mason and a sapper's hole (12): closed on the first work day. One mason and a full event (48):
  three days. Two masons take different entries (claims are runtime only).
- **Order:** the wall first, bottom up (the breach closes), then doors and gates, then containers and the rest, last the ramp dirt (top
  down). Inside a class: nearest to the bell.
- **The player always wins** (`damage::check`, `vox_threat_player_edit`):
  - a block the player placed in a recorded cell stays; the entry is deleted the moment it is placed; nothing is ever overwritten;
  - a repaired block the player breaks again is not repaired again (its entry is gone);
  - blocks the player breaks around the damage were never recorded and are ignored;
  - a wall the player demolished: an entry with no block and no open entry on any of its 6 sides is deleted;
  - ramp dirt the player dug away or replaced: the entry is deleted.
- **Save / load mid-repair:** claims are not saved; "in repair" loads as "waiting"; the mason picks the entry again. Nothing is in flight,
  so nothing can be lost or doubled.

## 8. Cost

- No threat, empty ledgers: one hash per village per day.
- A running threat: one 20-tick step per village (group level: one budgeted path for the leader, the rest follow); at most 24 attackers;
  one sight check per on-duty guard per 40 ticks while an anchor is near; defences measured once (about 400 block reads).
- A player's block edit: a look into the villages with a non-empty ledger (usually none).

## 9. What is code and what is a skeleton

| Part | State |
|---|---|
| Director roll, strength, side; assault plan and entries; sapper rules; loss caps; off-screen resolution; save form | real, unit tests written |
| Awareness state machine, sight ranges, guard fetch rule, Consul steps, ring rule | real, unit tests written |
| Ledger: record, caps, order, player rules, expiry, credit, save form | real, unit tests written |
| World: dawn director, act clock, off-screen call, `vox_threat_break`, ramp place, sapper blast (block side), mason pick, `repair_do`, player edit, credit on load, NBT key, dawn hook | real, not compiled |
| World: tells, live strike (waves, muster goal, leader path, door / wall / ramp work), defence probes, pending deaths, watch look, Consul / fetch / flee errands, bell hook, mason walk + claim + quota, container contents drop, hooks 2-10 | skeleton with the algorithm in the doc comment |
| Client: the dirt in a zombie's hand, the fouled well's tint, the sick walk | not started (one state byte; COMPAT bump when it lands) |

## 10. Open for the user

1. **The ramp** (zombies piling dirt against a strong low wall): keep it, or should a strong wall only ever be answered by a sapper?
2. **Sappers and containers:** the blast drops a chest's contents on the ground and the chest returns empty. Or should containers be blast-proof
   in an event?
3. **A hamlet behind a high strong wall is safe from sieges** (wolves still come). Accept, or give hamlets one sapper too?
4. **Siege zombies break doors on every difficulty** (vanilla: hard only). Accept?
5. **The witch's sickness** (slow, no work, no trades for up to 3 days): is that the stake you want, or something milder?
