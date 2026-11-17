# Village threats (VOX)

Status: code on `vox-threats`, 2026-11-17. **Written without a compile or a run** (code-only jobs: Fable's stage 1, then stage 2); a builder
compiles and tests it. Pure rules with unit tests: `crates/mc-core/src/vox_ext/threat/{mod,aware,damage}.rs`. World side with world tests:
`crates/mc-core/src/world/vox/threat.rs` (the hooks in shared files are listed at its top, each marked `VOX-THREATS hook`).

No settings (user 2026-11-16): threats are part of the villager overhaul's village life (`parts.village_life`). Numbers are `const`s and tables in
the rule files. With the overhaul off nothing here is reached; every choice is a hash of (seed, village, day) or an order, never a draw from the
world's Random.

## 1. The user's decisions (2026-11-17, binding)

1. **Only present monsters.** Zombie / skeleton sieges, with spiders and witches joining; creepers only as a planned sapper of a siege; vanilla
   wolves as a daytime threat on the pens. No bandit raids, deserters or fire for now.
2. **Random, uncommon, certain within one moon month (8 days). Players are not needed:** a loaded village fights live, an unloaded one is
   resolved off-screen. "The villagers should have the chance to defend themselves."
3. **Capped losses, never a wipe. Threat damage is recorded and rebuilt**, player-built blocks included.
4. **The alarm is not automatic. Only the Consul rings the bell, and the player.** Other villagers run to safety; guards fight or fetch the
   Consul. No Consul, or one who cannot reach the bell: no alarm until the player rings.
5. **Walls:** no skeletons shooting over walls, no monsters spawning inside. Creeper breaches only inside a siege; a wandering creeper stays vanilla.
6. **Masons rebuild**, with time, not materials. The player's edits always win.
7. Stage 2 (2026-11-17):
   - **The ramp stays, and everything is balanced by village size and strength** (ramp, sappers, horde, breach): a big village stays
     interesting, a new or small one is not frustrated (section 4, the scale table).
   - **Hamlets are not immune:** a walled hamlet can get one small sapper, one siege in three.
   - **Siege zombies break doors on every difficulty** (event zombies only; any other zombie is vanilla).
   - **Witches: no well poisoning, no sickness.** A witch is just one more enemy that may join a siege.
   - **Chests in a blast:** the contents drop as items (vanilla), the chest is rebuilt empty.
   - **Unrepaired damage expires after 16 days.**
   - **The pre-siege assessment** (user note, 2026-11-17): before a siege is sent it is judged against the village (section 3).
8. Not asked, the recommendation stands: thanks are shown in the world only.

## 2. The director

Per village, in the dawn job (`vox_threat_dawn`; also for villages with no villager loaded), one threat at a time:
`Idle -> Tell -> Strike -> Aftermath -> Idle`.

- **When:** the chance at dawn grows with the days since the last threat ended: 0, 0, 4, 8, 12, 20, 35, 100 % (day 1..8). Mean gap about 6
  days, never more than 8. A new village record starts its clock at its first dawn.
- **Which** (weights): siege 50 (+40 at the full moon); wolves 30 with 2+ animals in the pens. A hamlet: siege 40, wolves 60. Hostile (bandit)
  villages and villages under 3 adults get none.
- **Side:** one of 8 compass sides, hashed per day.
- **Young village:** a record younger than 16 days gets a 60 % horde, the hamlet's ways in and no sapper.

| Threat | Tell (visible, nothing lost yet) | Strike | Stakes (capped) |
|---|---|---|---|
| **Siege** | From dusk (13 000) the horde gathers at a muster point 24-40 blocks outside the ring on its side, standing, facing the village | From 14 000: waves from the muster point (the village's live budget at once), all for ONE entry (section 4); over at 23 000 | Up to 2 villagers and 2 guards; up to 48 blocks, all rebuilt |
| **Wolves** | Morning (4 000): 3-6 wild wolves pace at the field edge | Midday (6 000): the pack is set on the livestock (each wolf on the nearest animal); it runs when its cap is eaten or half the pack (two at least) is dead | Up to half the livestock, at most 4. No villagers |

**Loss caps** (`LossCaps`): siege villagers `min(2, civilians / 8)`, guards `min(2, guards / 3)`; none at all below 5 adults. A lethal blow from a
threat mob beyond the cap leaves the victim at 1 HP (it flees, the vanilla panic); when every cap is used up the horde turns back to its muster
point.

## 3. The pre-siege assessment (`assess`)

Before a siege is sent it is judged against the village; the result (an `Assault`) is stored on the threat record, so the live siege and the
off-screen fight spend the same numbers. It is judged at the roll (with the last measured walls; a loaded village is measured then) and once more
when the muster starts in a loaded village (today's walls).

- **Inputs:** adults, guards, their gear and morale, archers, high posts; the wall: ring cover (16 probes), gaps, gates and wall doors near the
  side, height, thickness and material at the entry.
- **Size** from the village's size and strength: `3 + adults / 2` (4..36), +25 % for wealth at most, + `defence power / 40` (at most half
  again: a strong garrison gets a fight worth having). Young: 60 %.
- **The wall's cut:** a closed ring takes 40 %, each high post 3 % more (up to 4); never below 50 % of the size.
- **Composition from the defences:** an open village gets plain zombies and skeletons (15 % of the points). A wall gets get-around mobs in
  proportion: climbing spiders (10 % + 5 % per block of height over 2 + 5 % for a thick wall; 30 % when the horde can only hold at the wall),
  ramping zombies against a strong wall it can ramp (`2 + ramp blocks / 3` of the zombies carry dirt), sappers against a thick or high strong
  wall. A witch joins a siege of a Village or larger one time in three (always at the new moon, two for a City then). Gates, wall doors and gaps
  are the way in when there is one.
- **Balance:** every count is capped by the village's scale (section 4); there is always a way for a few to try, and a small walled village gets
  a small, beatable siege.

Representative villages (`the_assessment_of_representative_villages`): an open hamlet (6 adults) gets about 6 zombies; a walled hamlet a ramp
of 3 blocks by 4 zombies, or one small sapper; a big open town (36 adults) about 27 points of zombies, a skeleton and maybe a witch, walking in;
a big city behind a thick 6-high wall 2 sappers, a few spiders and the rest waiting for the breach, half the size it would send against an open
city; the same city with one gate: the gate.

## 4. Walls: worth building, never immunity

What a wall gives: a smaller assault (the cut), **one entry** (the whole ground force goes for one place, where the guards stand on top and
behind it), and a slower, smaller way in:

| The village | Entry | What happens | Damage |
|---|---|---|---|
| under 50 % walled | Open | they walk in from their side | none |
| a wall with a gap | Gap | they walk to the gap nearest their side and in | none |
| a fence gate in the wall | Gate | zombies beat it down (300 ticks, shared by up to 3) | the gate |
| a house door in the wall | Door | the same (240 ticks, vanilla's break time) | the door (both halves, one entry) |
| sealed, weak blocks (dirt, wood, glass, wool), thin enough for the horde | Weak wall | zombies beat a 1 x 2 hole through every layer (200-300 ticks per block, shared) | the hole, at most the scale's blocks |
| sealed, strong, low enough for the horde's ramp | Ramp | zombies with dirt in the hand pile a one-wide stair (h(h-1)/2 blocks) against the wall, one block per 60 ticks, and walk over | the dirt, dug away afterwards |
| sealed, strong, thick or too high to ramp | Breach | the horde waits 8 blocks back while the sapper walks at the wall | the sapper's blocks |
| no sapper today and too high to ramp | Hold | the horde stands at the wall till dawn; only the spiders climb. The wall won | none |

A zombie that meets any other wooden door inside a siege breaks it on every difficulty (the vanilla door goal; the break goes through the
ledger). Wolves do not siege: they come by day for the pens; a wall does little against them, guards do.

### The scale: balanced by village size (`scale`)

| Village (adults) | Live at once | Ramp blocks (highest wall ramped) | Sappers | Sapper blocks / power | Weak-wall blocks | Spiders at most | Siege size (base .. with wealth and strength) |
|---|---|---|---|---|---|---|---|
| Hamlet (6) | 8 | 3 (3 high) | 1, one siege in 3 | 4 / 1.5 | 2 | 1 | 6 .. 10 |
| Village (14) | 10 | 4 (3 high) | 1 | 8 / 1.8 | 4 | 2 | 10 .. 17 |
| Town (28) | 15 | 7 (4 high) | 1 | 12 / 2.0 | 6 | 4 | 17 .. 29 |
| City (48) | 22 | 10 (4 high) | 2 | 12 / 2.0 | 6 | 6 | 27 .. 46 |
| Young (first 16 days) | by adults | by adults | none | hamlet's | hamlet's | hamlet's | 60 % |

Live budget `6 + adults / 3` (6..24); ramp blocks `2 + adults / 5` (at most 10). Vanilla creeper: power 3.0.

### The creeper's balance (`threat::sapper`)
A creeper appears in a threat only as a **sapper**, planned by the assessment; any other creeper is untouched vanilla.
- **How many:** 0 against an open village, a gap, a weak wall or a ramp; against a sealed strong wall the scale's number (a hamlet's one only
  one siege in three); against a gate or door 1, only for a Town or larger and one siege in four. Never more than half the points.
- **Weaker and slower:** the scale's power (1.5..2.0), fuse 45 ticks (vanilla 30): a longer hiss to shoot it in. It spawns first in the strike and
  leads.
- **It goes for the wall, not for people:** it has no goals and no targets; it lights only within 2 blocks of the entry cell, or when a guard or
  player stands within 3. Villagers and guards take 50 % of its blast.
- **It can be stopped:** all sappers dead before the wall = no breach; the horde falls back to a ramp, or holds at a high wall till dawn.
- **Its hole is bounded and rebuilt:** at most its blocks, nearest first, recorded before they go, no block drops, no fire.

## 5. Awareness: who knows, and who rings

A village is **Quiet**, **Spotted** (the Consul knows) or **Rung**. The automatic ring of `events.rs` is gone: the alarm look still keeps a
ringing alarm up while monsters are inside, but a new alarm comes only from the Consul or a player.

- **Guards on watch** look every 40 ticks (staggered) for the threat's *anchor* (the muster point in the tell, the leading mob in the strike):
  48 blocks from a high post (3+ above the village's ground), 24 on the ground, 60 % of that at night, with a line of sight. No live threat = no
  look = no cost.
- **Villagers** that see a threat mob within 10 blocks run home (to bed at night, to their bed's room by day). They ring nothing and fetch nobody.
- **Guards** fight (their vanilla and VOX targeting). The first guard to spot a threat that is still 12+ blocks away, when the Consul does not
  know and was seen within 64 blocks, runs to the Consul (to his bed at night); there, he knows. A wall archer stays on the wall.
- **The Consul**, once he knows (his own eyes on a threat mob within 10, an ordinary monster inside the village within 10 that he can see, or the
  fetching guard), runs to the bell and rings: the visible moment; he then tolls on as the alarm's ringer. If the walk gives up (walled off,
  monsters between) or he arrives below 35 % health, he goes home and there is no alarm.
- **The player** ringing the bell while a threat is near (its anchor within 64 blocks, or a monster seen inside in the last 2 s) is the full
  alarm at once. A ring with nothing there at night: villagers within 16 of the bell stop and look around for 8 s; a second false ring that day
  is ignored. By day a ring still calls the gather (unchanged).
- **Rung:** today's alarm behaviour for 2 minutes (home, doors shut, guards to the bell), kept up while monsters are inside; the awareness
  carries the threat's side for TACTICS "man the wall".
- **Unaware village:** people sleep, work and stroll while the horde is at the gate; each villager learns when it sees one.

## 6. Off-screen resolution (`resolve_offscreen`)

When the village's centre chunk is not loaded at strike time (or the players leave in the middle), the stored assessment (what is left of it) is
fought at once: `ratio = points x 400 / (defence power + 10) + luck(-20..20)`. Grades: repelled / held / breached / overrun, fixed losses, all
under the caps; a horde that can only hold never gets past "held". Entry blocks: the gate or door (1), the weak wall's hole (half when held, all
when breached), the sappers' blocks; ramps, gaps and holds break nothing.
The result is stored as pending counters (villagers, guards, animals, blocks) and applied when the centre chunk is loaded (the 20-tick step looks
every 10 s): blocks through the ledger like live damage; deaths through the normal damage and death path (mourning, chronicle, funeral), one unit
at a time, never below 5 adults, never the Consul, so a save in the middle neither repeats nor loses one.

## 7. The memory of a build: the damage ledger

**It is not a snapshot of the village.** It is a short list of the blocks a threat event changed, each written the moment before it changes.

- **Where:** in the village's record in `mcrs_villages.dat` (key `Threat`, an int array, version 2: the threat state, the assessment, the last
  measured defences, the counts, then the ledger). An absent or unknown array is "no threat, empty ledger".
- **One entry:** position; the original block id and meta; the cause (beaten, blast, ramp, off-screen); whether the threat *added* the block
  (ramp dirt); the event day; the tick it broke; waiting / in repair. 6 ints = 24 bytes. Caps: 48 per event, 192 per village (4616 bytes).
- **At the cap** the block is simply not broken: the zombie gives up on it (the horde holds), the blast leaves it standing.
- **Lifetime:** an entry is deleted when the mason repaired it, when somebody else's block is written into that cell, or **16 days** after it broke.
- **No items:** breaking a recorded block drops nothing (the ledger is where the block is), so a rebuilt wall duplicates nothing and a player's
  diamond wall comes back as diamond. **A container in a blast drops its contents** as items (vanilla, when its block goes); the container comes
  back empty. No contents are stored anywhere.
- **Never broken by a threat:** bedrock, obsidian, beds, the bell, the villagers' workstations and stores.
- **Chunks need not stay loaded.** A mason works on what is loaded. For an unloaded village each dawn credits its masons' day of work (16 blocks per
  mason, the masons counted at its last loaded dawn); the credited entries are rebuilt once the chunks load, through the same checks.

## 8. Repair: the masons

- **Only masons repair.** No mason: the damage stays until one is hired, the player fixes it, or it expires.
- **No materials.** In its work hours, before its own work, the mason walks to a stand cell beside the entry (`PHASE_REPAIR`, work class),
  works there visibly for 10 s (the work pose, the arm swinging), then the original block appears. Not during a strike or an alarm.
- **Pace:** 16 blocks per mason per day. Two masons take different entries (claims are runtime only, 60 s without progress frees one).
- **Order:** the wall first, bottom up, then doors and gates, then containers and the rest, last the ramp dirt (top down). Inside a class:
  nearest to the village centre.
- **The player always wins:** every block write into a ledger cell is looked at (one set lookup while any ledger has entries): somebody else's
  block there deletes the entry at once; ramp dirt that is no longer the threat's dirt deletes its entry; a repaired block the player breaks is
  not repaired again (its entry is gone); blocks broken beside the damage were never recorded; an entry with nothing around it (the wall was
  demolished) is dropped when the mason comes.
- **Save / load mid-repair:** claims are not saved; "in repair" loads as "waiting"; the mason picks the entry again.

## 9. Cost

- No threat, empty ledgers: one hash per village per day; a few field compares per village every 20 ticks; one empty-set check per block write.
- The day a threat is rolled for a loaded village, and when its muster starts: 16 ring probes (about 600 block reads).
- A running threat: one 20-tick step per village; at most the live budget of mobs (24); path searches only for a steered mob whose path ran out
  or on its third step; one sight check per on-duty guard per 40 ticks; the villagers' own look over at most 24 positions in their pick.

## 10. What is code and what is left

| Part | State |
|---|---|
| Director, assessment and scale, sappers, loss caps, off-screen resolution, save form | code, unit tests |
| Awareness rules, ledger rules | code, unit tests |
| World: dawn director (also unloaded villages), counts (masons, livestock, wealth), defence probes, tells, live strike (waves, steering, gate / door / weak wall / ramp / breach / gap / hold), retreat, door break hook, sapper blast, loss caps and death count, off-screen and pending results, credit, watch look, Consul / fetch / flee errands, bell hook, mason pick / walk / pose / quota, player edits | code, world tests (not compiled) |
| Client | nothing new: a ramper's dirt is its vanilla held item; a sapper is a creeper with a longer fuse |
| Later | a chronicle row for a night nobody saw; TACTICS reading the rung side; pathing quality of the steered horde to be judged in play |

## 11. For the playtest

1. Watch a siege on a walled Town: the muster at dusk, the gate beaten, the Consul's run to the bell, the masons the next day.
2. A low stone wall: the dirt in the zombies' hands, the stair, the dig-away after.
3. A thick high wall: the sapper's long hiss, archers shooting it, the hole rebuilt.
4. Leave the village before dusk and come back: the off-screen result, the dead counted, the rebuilt wall on a later day.
