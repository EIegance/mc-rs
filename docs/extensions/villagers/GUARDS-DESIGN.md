# Guard ranks and patrol groups - design options (VOX alpha 2, 2026-11-11)

Input: PLAN.md 1.8 (guards), villager-design-answers.md rounds 5, 10, 14. User (round 14): "I love the idea of ranks, maybe guards
could even be set into patrol groups that go together with a few ranks. This deserves some thought."

## 0. Constraints carried over
- Kills are a real NEED (morale), so guards must reach monsters: patrol beyond the light at night, not too far (ring radius..radius+24).
- Outside access needs almost no setup: any walkable route from the post to beyond the village (door, gate, gap) counts.
- Smith levels set the gear tier; supply is spent at dawn. Master needs 1 guard per 12 villagers with average morale >= 30.
- Encourage MORE guards. Guard deaths on patrol: half mourning (-15 % for 3 days).
- Cheap on the server (PLAN 3: no per-tick scans; dawn work in the sliced dawn job).
- Minecraft-like: 1.14 pillager patrols already do "a captain with a banner + 2-4 followers walking to the captain's target". We copy
  that shape: one leader paths, the others follow.

## 1. Two separate axes (all designs except C)
- **Level (1-5, existing):** how well the VILLAGE supports the guard (needs). Sets base health 20..40, trades, Master requirement.
- **Rank (new):** what the GUARD has done (deeds). Small personal bonuses, leadership, a visible badge. A Recruit in a Master village
  is tough but plain; a Centurion in a poor village is a famous veteran in leather.

## 2. Rank ladder (classical, to match Consul / King)
| rank | display | merit | other condition | slots | badge (helmet plume / tunic band) |
|---|---|---|---|---|---|
| 1 | Recruit (Tiro) | 0 | - | any | none |
| 2 | Legionary | 10 | 3 nights patrolled | any | grey band |
| 3 | Decanus | 30 | morale >= 50 at the promotion dawn | 1 per 4 guards | red plume |
| 4 | Optio | 60 | morale >= 60 | 1 per 8 guards | red plume + white band |
| 5 | Centurion | 100 | morale >= 70, village has >= 8 guards | 1 per village | transverse crest (Roman centurion) |

- **Merit:** +1 per hostile kill (+2 witch / spider jockey), +1 per night patrolled and returned alive, +1 to every group member
  within 16 blocks when the group kills (shared credit). Merit counts x (1 - mourning) like level progress.
- **Promotion:** in the dawn job, highest merit first, when a slot is free. Slots scale with the guard count: more guards = more
  officers (the "encourage more guards" lever).
- **Demotion:** 3 dawns in a row with morale < 30 -> -1 rank (mirrors level decay; never below Recruit). Slot loss (guards died)
  does not demote; the officer stays until the next free-slot check.
- **Death:** the rank is lost with the guard. A dead officer: group morale -10, the half mourning as today.

## 3. What ranks give (kept small so levels and smiths stay the main power)
- **Stats:** +2 max health and +0.5 melee damage per rank above Recruit (Centurion +8 HP, +2 dmg).
- **Gear priority:** dawn upgrades spend the village supply highest rank first (today's order is unspecified).
- **Badge:** one rank byte in the existing VOX metadata; the client draws a plume/crest cuboid on the guard head (and over the helmet)
  plus a tunic band. Cheap: two extra model boxes, tinted.
- **Leadership (group within 12 blocks of its leader):** Decanus: shared morale; Optio: + the group may go 8 blocks wider;
  Centurion: + regeneration I pulse (5 s) every 30 s on followers below 50 % health, ring +16 wider. Leaders never retreat first.

## 4. Designs

### A. Veterans only (ranks, solo patrol)
Ranks, merit, badges and stats as above; patrol stays PLAN 1.8 (each guard alone). No groups, no new UI beyond a rank column.
- Cost: S. Server cost: zero extra (a byte per guard). Fun: low-medium; guards still scatter and die alone in the dark.

### B. Contubernium: automatic patrol groups around ranked leaders (RECOMMENDED)
Ranks as above, plus groups formed by the Consul at dusk (13000), with Ledger overrides for Kings.
- **Forming:** guards with morale >= 30 sorted by rank, then merit. Each Decanus+ leads one group; Recruits and Legionaries fill the
  groups round-robin. Max size: Decanus 4, Optio 6, Centurion 8 (leader included). Without officers: pairs led by the higher-merit
  guard; a lone leftover joins the smallest group. Morale < 30: garrison at the post (as today).
- **Sectors:** the patrol ring is split into 4 sectors (8 when radius >= 48). Groups take free sectors, largest group first, and the
  leader picks its hunting spot inside its sector (same rule: block light < 8, path <= 48, 64 for Optio+). Sectors rotate each night.
- **Movement (copy of the 1.14 pillager patrol):** only the leader pathfinds to the spot. Followers hold a slot (behind-left,
  behind-right, behind, 2.5 blocks, rotated by the leader yaw) and repath only when > 3 blocks from it, every 20 ticks staggered, with
  a short path (<= 16). More than 24 blocks away: path to the leader.
- **Combat:** the leader scans for hostiles every 20 ticks (16 / 24 blocks) and hands targets out, nearest unassigned member first.
  Members fight on a 12-block leash around the leader, then fall back into their slot.
- **Retreat:** a member below 40 % health walks home alone; the group goes home when the leader drops below 40 % or half the group
  has retreated; everyone at dawn. Leader death: the next rank takes over for the night.
- **Outside access:** the group needs the village exit (PLAN 1.3); the leader's path finds the gate/gap, followers follow it. No exit:
  the group garrisons, the role need is unmet (unchanged rule, no extra setup).
- **Coverage:** covered sectors / all sectors each night. Rewards: safety +5 at full coverage (on top of PLAN 1.6), and the inner band
  (radius..radius+16) of a covered sector refuses 50 % of hostile spawn attempts (a per-chunk flag set at dusk, one lookup per
  attempt). More guards -> more groups -> more sectors -> fewer monsters at the walls. This is the "wider ring, fewer spawns" lever.
- **Ledger (Guards tab):** list (rank, merit, morale, group, level, gear). Kings can: move a guard to another group, pin a group to a
  sector, mark a guard as garrison, rename groups ("I Century"). Default: fully automatic, so it works with zero setup.
- Cost: M (server L-ish: group goal + slot follow + sector picker + Ledger tab). Fun: high; readable at a glance (plumes in front).

### C. Legion: player-commanded groups and routes, rank = level
Ranks REPLACE guard levels (the guard's level is its rank; needs only gate promotion). Groups are set by hand at the Ledger or a
guard post (posts within 8 blocks form one group). Routes: a craftable patrol standard block (waypoints, up to 8 per route); a group
walks its route then hunts at the end. Formations selectable (column, line, wedge).
- Cost: L+ (new block, route editor, formation code, rework of levels). Server: per-waypoint paths. Fun: high for builders, but needs
  setup (against round 10) and duplicates the levels system.

## 5. Recommendation
**B**, built in two slices: B1 = ranks + merit + badge + stats + gear priority (A, ships alone); B2 = groups, sectors, coverage,
Ledger tab. Take from C later only the patrol standard as an OPTIONAL route (a group whose sector holds a standard walks to it first).

## 6. Performance budget (B)
- Per tick: one group costs about one guard plus cheap slot checks; 1 target scan per group per 20 ticks (saves N-1 scans);
  1 leader path per 400 ticks; follower paths <= 16 nodes, only off-slot. Target: a 4-guard group <= 2 solo guards' tick cost.
- Dusk: group forming and sector flags O(guards + ring chunks), once. Dawn: merit/promotion O(guards) inside the sliced dawn job.
- Spawn suppression: one chunk-flag lookup per hostile spawn attempt near villages (cleared at dawn).
- Data: rank u8, merit u16, group u8 in `Vox` NBT; `Group { id, name, leader, sector_pin, garrison }` ~48 B in mcrs_villages.dat
  (versioned). Network: the rank byte in VOX metadata; groups only in the Ledger message.
- Bench (PLAN 3): 3 villages x 12 guards, night window within +5 % tick instructions vs solo patrol.

## 7. Questions for the user (questionnaire; recommendation first)
1. Design? **B automatic groups + Ledger overrides** / A ranks only, solo patrol / C player-commanded groups, routes, rank = level.
2. Rank names? **Recruit, Legionary, Decanus, Optio, Centurion** / all Latin (Tiro, Miles, Decanus, Optio, Centurio) / your four
   (Recruit, Legionary, Optio, Centurion).
3. How are ranks earned? **Merit (kills + nights patrolled, shared group credit) + officer slots per guard count** / kills only /
   merit without slots (any number of Centurions).
4. Can ranks be lost? **Yes, 3 dawns of low morale = -1 rank (like levels)** / never, only by death / reset when the whole group dies.
5. What do ranks give? **Small stats + gear priority + badge + leader aura** / badge + gear priority only (cosmetic) / bigger stats
   (+4 HP and +1 dmg per rank).
6. Group sizes? **Decanus 4, Optio 6, Centurion 8** / fixed groups of 3 / one group for all guards.
7. Who forms groups? **The Consul automatically at dusk, Kings can override at the Ledger** / guards of the same guard post (placed
   together) form a group / only players, at the Ledger.
8. Where do groups go? **Automatic ring sectors (Kings can pin one)** / player-placed patrol standards (waypoint block) / anywhere in
   the ring, no sectors.
9. Coverage reward? **Safety +5 and half the hostile spawns in the inner band of covered sectors** / safety only / none (kills are
   reward enough).
10. Badge look? **Helmet plume/crest + tunic band by rank** / a small banner on the back of officers / rank in the name tag only.

## 8. Playtest 0.7.16 rules (user 2026-11-18; branch vox-guard-fix; consts in world/vox/guards.rs, no settings)
- **The post is a brief visit.** A guard on duty never stands at its post: after the gear visit it musters and patrols; a guard that does not go out (garrison, low morale, no way out) walks the watch's rounds. The gear visit of a patrol is made together at ONE post per patrol (the post of its best-ranked member that has one, picked at the muster, runtime only: VoxRuntime.patrol_post); each guard's own post stays the store of its gear. A guard in no patrol, or after a reload, gears up at its own post.
- **Alert.** A monster that hurts a villager, a siege, or a monster inside the village raises the village's guard alert for 600 ticks (VoxRuntime.guard_alert, renewed by each attack; a ringing alarm counts too). Every guard wakes (a sleeper leaves its bed), puts its gear on in 6 ticks where it stands (not the 20-tick visit at the post), and goes at combat speed to the cell of the attack; a geared guard out on its patrol goes on with it. The guards' own target goals do the fighting.
- **A guard fights back at any activity** (work, asleep, gearing): the revenge and monster target goals and the attack goal outrank the schedule goal.
- **Range:** target range on duty 16 -> 20, off duty 8 -> 10 (also applied to guards loaded from older saves).
- **Speed:** the attack goals' and tactics' speed factor 1.0 / 1.2 -> 0.68 (COMBAT_SPEED): about 5.0 blocks/s (a zombie 2.3, a walking villager 4.0, a sprinting player 5.6).
- **Arms:** a guard with an attack target is drawn with the attacking arms whatever it holds (metadata index 17, bit 17).
- **Doors:** a door or gate a villager moves plays at volume 0.5 (VILLAGER_DOOR_VOLUME) with the overhaul on; players' doors are unchanged.

## 9. Guard shifts (user 2026-11-19: "it is fine if they do not really sleep, but they still need beds; an easy, intuitive shift-like solution"; branch vox-guard-shifts; consts and code in world/vox/shifts.rs, no settings, only with vox-patrols)
- **Two watches.** The village's guards (the list counted at each dawn, sorted by uuid hash, `VoxVillage::guard_watch`) alternate by place: even places the NIGHT watch, odd places the DAY watch. A guard hired since the dawn count, and a village's only guard, is the night watch. A full-moon night has no shifts (every guard out, as before; the morning after they all sleep in until `moon.full-sleep-until`).
- **Night watch:** gears up at the muster (12000, one post per patrol), patrols to `guard.patrol-end` (23000), ungears at the post (the outgoing watch walks home), and rests in its bed from 23000 to 6000 (NIGHT_REST_END, about midday); then the plain villager day, off duty and unarmed, until the next muster. Only the night watch forms patrols.
- **Day watch:** holds the day duty (the rota of `duty.day-watch-share` of the village's guards, taken from the day watch alone, at least one), ungears at 12000 (the muster: no night's wear is booked for it), goes to bed and rests until 23000, then gears up at its post: the incoming watch gears up while the outgoing one comes home. One-guard village: that guard is the night watch, naps by day, and no guard holds the day duty.
- **Beds.** Every guard still claims a bed as any villager. A sleeping guard lies in its own bed (the billet first). A resting guard with no bed (or no way to it) naps at its post, ungeared, in the seated pose (activity SIT); a guard with neither post nor bed just carries on with its day (it never patrols in the other watch's night).
- **Alarm / alert.** An alert (a monster hurting a villager, a siege, a monster inside the village, a ringing alarm) wakes the resting watch as before: both watches arm in 6 ticks where they stand and go to the attack; after it the rest window applies again.
- Nothing is saved (the watch is a function of the dawn list); an older world loads unchanged.

## 10. Guard combat (playtest 0.7.17 items 17, 19-22, user 2026-11-19: "the whole combat AI is really rough and inefficient"; branch vox-guard-combat; consts and code in world/vox/combat.rs, no settings)
- **Gear commitment (17).** Cause of the on/off loop: a guard's watch and alert were read from the vanilla village lookup, which comes and goes every 70-120 ticks at the edge of the village (a post at the edge, the rounds, a chase); without it the guard counted as a new one (on duty, no rest, no alert), so the wanted duty flipped with each lookup and every flip was a gear visit. Now the guard's own village record (by its post or bell) answers, a gear change is kept 400 ticks (an alert or the alarm still arms at once), and no gear comes off while the guard has a target or its village is alert.
- **Detection (20).** On duty: 24 blocks at Novice, +10 per level, 64 at Master; the box height a quarter of it. A monster within 8 blocks is sensed through walls; further away it must be in sight to be picked, and one out of sight is kept 60 ticks. Off duty 10 as before. The long range is the path range too; a guard's search above 32 blocks stops after 1500 nodes.
- **Spreading (21).** A guard counts the guards on each monster in its range: a monster's share is 2 swordsmen + 1 archer per threat (a witch or a blaze counts 2). It takes the cheapest: the distance, 8 blocks less near a villager (or after one), 12 near a child, 32 more when no guard fights it yet, +1000 for a monster that has its share (taken only when all have). Every 20 ticks a guard not striking its target hands over: to a monster at the villagers that nobody fights when another guard shares its target (one peels off to the other side), or to a free monster when its own has more than its share; a dead target means a new choice at once. A patrol follower keeps what its leader gave it.
- **Focus (22).** The attack goal looks at its target every tick and nothing outranks it; a second monster's blow does not turn a guard that is striking its target within 3 blocks (it answers after); a target the patrol leash drops is not picked again for 100 ticks (it was re-picked and dropped every 3 ticks: the target, the arms and the look flickered).
- **The patrol comes back.** Under an alert every geared guard answers it, the patrol out beyond the light too (before, it went on with its round and the village fell behind it: in the siege test 4 guards on patrol left 3 villagers dead and 9 zombies standing); the patrol's leash and the leader's assignments are off while the village is alert.
- **Sides.** An alert keeps up to 4 attack cells per village (attacks within 12 blocks are one cell); each guard answers the nearest cell + 12 blocks per guard already going there and keeps its choice: attacked from two sides the guards split, instead of all running to the latest attack and back.
- **Doors in single file (19).** A guard whose path runs through a door or gate in its next 3 nodes claims it; another guard stands behind until the first is through (1.6 blocks past), at most 80 ticks; a higher rank (the patrol's leader) takes the claim from a guard that has not reached the door.
- **Siege test** (`combat_tests.rs`, flat village, 11 villagers with 3 children in beds near the heart, guards level 1-3 round the bell, zombies from the east and the west at 13490; before = the branch base, after = this branch):

| guards v zombies | villagers dead | guards dead | cleared (ticks) | look-aways / fighting guard-s | target switches / s |
|---|---|---|---|---|---|
| 6 v 6 | 0 -> 0 | 1 -> 0 | 1233 -> 481 | 0.277 -> 0.062 | 0.031 -> 0.062 |
| 6 v 10 | 2 -> 0 | 6 -> 0 | never (1 left) -> 449 | 0.151 -> 0.043 | 0.007 -> 0.054 |
| 4 v 8 | 3 -> 0 | 2 -> 2 | never (9 left) -> 1171 | 0.574 -> 0.026 | 0 -> 0 |
| 6 v 10, at the muster (after only) | 0 | 0 | 354 | 0.094 | 0.056 |

  Guards on one zombie (mean of the most): 0.85 / 0.58 / 0.20 -> 1.56 / 1.74 / 0.69; share of the zombies with a guard on them 0.14 / 0.16 / 0.03 -> 0.55 / 0.50 / 0.24. The switches after are the hand-overs (a guard peels off to the other side), not flicker. Gear changes during the sieges: 0 before and after (the loop needs the edge of the village; `voxcombat_a_guard_outside_the_village_lookup_keeps_its_watch_and_its_gear` covers it). Door test: 4 guards, 2 zombies in a one-door house: never two guards in the door cell, 276 guard-ticks queued, both dead in 163 ticks.

## 11. Creepers, craters and infested houses (user 2026-11-21, branch vox-guard-defend-2; code in world/vox/menace.rs, no settings, overhaul on only)
- **USER DECISION 2026-11-21 (creepers).** Archer guards shoot creepers at range (a creeper is a target only for a guard with a bow kit; the arrows fly at any distance up to 20, never the sword). Melee guards never run up to one:
  they keep out of its blast range (6.5 blocks; 9 once its fuse burns) and step back, also while they fight something else, and a guard with no target steps out of the range before it does anything else. Villagers and
  children flee a hissing creeper, or one that hunts a villager (the vanilla zombie flee goal, range 8). The vanilla iron-golem rule (a golem never attacks a creeper) is unchanged; with the overhaul off nothing differs.
- **USER DECISION 2026-11-21 ("Masons should be able to rebuild a guard-caused explosion").** A creeper that blows inside a village with one of its guards within 24 blocks records the blocks it destroys in the village's damage
  ledger (the sapper's machinery: block + meta, no item drop, repairs cost the masons' time only, 16 blocks per mason per day, cap 48 per event and 192 per village, saved with the village, forgotten after 16 days). Only
  blocks of village structures count: within 9 blocks (horizontal) and 10 (vertical) of a door of the village; a player's build elsewhere is vanilla (destroyed, never rebuilt); protected blocks (bedrock, obsidian, beds,
  the bell, workstations) are never recorded. At a full ledger the rest of the blast is vanilla.
- **Hostile in a house.** A door-registered house with a monster inside (4.5 blocks of the point 2.5 inside its door) or at its door (2.5) is infested: villagers' picks that lead into it go to the bell instead, the vanilla
  stay-indoors goal skips its door, the guards are alerted to the cell of the monster (every 100 ticks) and the monsters of the house come first in their choice.
