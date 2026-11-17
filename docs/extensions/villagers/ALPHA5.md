# VOX alpha 5 - a village that works (plan, 2026-11-15)

> **Removed (user 2026-11-16): the village kit and the well bell. Villages generate vanilla (block for block, VOX on or off); the player places beds, workstations and bells. Hostile villages (ALPHA2.md E5) are kept. The old-world bell migration stays.** (PLAN.md section 1.13.) Villagers of a fresh village are unemployed until stations are placed; a village with no bell uses the Ledger setup flow (V15).


Code-first alpha (`alpha` skill): this plan -> builders with light tests (each tests its own behaviour) -> one INTEG + preland -> the user checklist (section 5).
Inputs: PLAN.md (all decisions so far), the user's playtest notes 0.7.13 (V2, V7-V14), `vox-alpha4-proposal.md`, the code on main (A4-0/1/2/3/6/7)
and on the unlanded integration branch `worktree-agent-a3ac5972798622629` (A4-4 daily life, A4-5 perf: `walk.rs` path budget, `town_bench.rs`).

**Already decided / covered elsewhere (not in this plan):**
- V1, V3-V6 (bell mounts, work animation and held item, unemployed look, sleep pose, sleep sounds): being fixed on another branch.
- **V15 (user 2026-11-15, via the coordinator):** the Ledger has **no bell / banner distance rule** any more; right-clicking a Ledger that is not set up opens a
  **setup screen** listing each requirement (inside a village, room size, Consul). A builder is doing this now. Alpha 5 only restyles that screen (A5-7) and keeps
  its rules. Also found while reading: the Consul's family is 5 (`types.rs:101`), so a Consul looks exactly like an unemployed villager; A5-8 gives it its own look
  (hat), which answers "no Consul seen" once the setup works.
- User rules that bind every slice: no ingots from players for guard gear (round 17: smiths forge, time is the cost); no new text/sounds/looks that assume the
  heart block is a bell (PLAN 2.4, 2026-11-15) - the plaza below speaks of "the village's meeting point"; extension UI reads like vanilla (memory); the
  audience rule (LIVING-VILLAGE 6: a show is only computed when a player is within `beats.player-range`).

**Branch order:** every alpha-5 package branches from main **after** the A4-4/A4-5 integration and the V1/V3-V6 branch have landed (memory "no spawning during
a land"). A5-7 also waits for the Ledger-setup branch (V15).

## 0. Switches (registry rows; server + single-player switch, same default; `.needs("villager_overhaul")`, `Apply = NextWorld`)
| key (client / `server.properties`) | label | default | covers |
|---|---|---|---|
| `vox_village_work` / `vox-village-work` | Village Work | on (as every VOX part so far) | meeting area and groups (V2), food hand-outs, station stores and deliveries (V13), 1.14 farming (V12), visible pens (V7) |
| existing `vox_guards` | Guards | on | adds duty / gear-up / fight-back (V10) |
| existing `vox_levels` | Needs & Levels | on | adds trade XP (V14), key `levels.trade-xp` |
| (client) `vox_looks` in the Villagers page | Villager Looks | on | hats and faces (V9); off = the plain profession textures |
- Off = the alpha-4 behaviour of that part, byte for byte (each new hook starts with its `cfg.parts.*` check). The numbers are keys in `villagers.properties`
  (section 1 tables, all **(tunable)**), schema in `mc-settings/src/ext_vox.rs`, pinned by `ext_schema.rs`.

## 1. Design per ask

### 1.1 V2 - the meeting area (not a point) with groups
- **Area** (`plaza`): computed in the village's dawn slot (and lazily at the first gather after a load) by a flood from the standable cell next to the heart
  block over walkable cells (solid below, 2 air above), `plaza.radius` 10 horizontally, y +-2, at most `plaza.max-cells` 400 cells; cells under a roof count
  (a market hall works). Cells within 1 of the heart block are not spots (nobody walks into it). Runtime only (`VoxWorld.plazas: Vec<Plaza>` by village index),
  never saved. Reads are billed to the A4-5 dawn read budget.
- **Spots**: from the area, greedy in a fixed order (distance to the heart, then x, z) pick cells at least `plaza.spot-spacing` 3 apart (cap 24 spots); the
  two spots on the edge nearest the food roles' stations become **stalls**.
- **Groups**: at gather start each adult gets `group = hash(uuid, day) % max(1, gatherers / plaza.group-size)` (group-size 3, so groups of 2-4); the A3-6
  friend pairs share their pair's group. Group g stands at spot `g % spots`; members on a 1.2-block circle around it (angle by member index), looking at the
  circle's centre; every `plaza.mingle-ticks` 600 (+-hash) a group moves to the next spot. No `Random` draw; one hash per villager per gather.
- Fallback (no area: heart indoors, walled in): the alpha-4 loiter, but on a ring of radius 3 around the heart, never into it.
- **Food hand-outs** (butcher, farmer, fisherman = the food roles): at gather start a food role takes up to `handout.carry` 8 food items from its station store
  (1.3) into its inventory and stands at the nearest stall holding the best item (slot 0, `show.rs` held item). Every 40 ticks it gives one item to the nearest
  adult within 6 whose food points are below `food.share-take`, at most one per receiver per day (`flag::FED`). With a player within `beats.player-range` the
  item is **tossed** (a real item entity, 1.14 `throwItem`, the receiver's existing pickup takes it); without an audience it moves directly. Left-overs go back
  to the store the next work start. The alpha-4 sharing and the bell chest stay as the fallback (no store, or the store empty).

### 1.2 V10 - guards on and off duty, and a fight that happens
- **The bug first** (A5-1 starts with a failing test): a level-1 guard at its post by day, a zombie spawned 4 blocks away; expected: the guard targets it and
  kills it within 400 ticks. Today it dies standing. Read before fixing: guards have no revenge target goal (`vox_ensure_guard` adds only MeleeAttack(1) and
  ActiveMonster(3), `guards.rs:44`); ActiveMonster runs `check_can_navigate` (a guard pressed against its post may fail it); the schedule goal's `PHASE_WORK`
  hold at the post; `attack_damage` after load. Fix minimally, and add `TargetGoal::HurtBy` (priority 1) for every guard.
- **Duty** (`Duty:b` saved): `off -> gearing (at the post, 20 ticks) -> on -> ungearing (at the post, 20 ticks) -> off`. The post is a brief visit, not a place
  to stand.
  - On duty: the muster through the night patrol (12000-23000, existing windows), any alarm, and the **day watch** (Q2): a rota of
    `duty.day-watch-share` 1/3 of the guards (hash of uuid and day), who walk rounds by day: every 400 ticks a waypoint among the heart, the plaza spots
    and the village doors within the village radius (paths through the A4-5 budget).
  - Off duty: the plain villager day (meeting area, meal, wander, sleep at the billet or bed), arms folded, no armour.
  - Gear-up: the guard walks to its post, equips from the post's store (1.3) the best helmet, chest, legs, boots and weapon, sound `mob.horse.armor`
    (1.6.4, vol 0.5); gear-down puts them back. Equipment changes go out by the vanilla equipment packet (5 per change, 2 changes a day).
  - Alarm while off duty: post within `duty.gear-range` 24 -> run, gear up, fight; else fight unarmed. Hit while off duty: always fights back (HurtBy).
  - Unarmed damage `guard.unarmed-damage` 2 + (level - 1); armed: the existing `damage_of`. Off-duty target range 8, on duty the existing 16/24.
- **Gear is real items** (1.3): a guard's gear tier is what is in its post store / on its body. The free starter kit (leather + stone sword, today's free tier)
  goes into the post's store when the guard is hired. The forge caps (`barracks.rs`, `vox_ext/forge.rs`) now cap what smiths **make**, not what guards wear.
- **Look (client, A5-2):** the normal villager model (head 10 tall with nose, body, robe, legs) with two separate arms when it holds a weapon: the weapon arm in
  the biped held-item pose (pitch x0.5 - 0.31, the attack swing from the swing packet), the other hanging with the walk swing; no held item = the folded
  arms box of the plain villager. Armour: the existing `armor_zombie_villager` humanoid layers (they already fit the 10-tall head). A helmet hides the hat
  (1.6). The rank badge stays (on the helmet, else the head). Arms UV: see 1.6 (guard template, region 40,46).

### 1.3 V13 - workstations as villager-only stores, and deliveries
- **Store** = a record per workstation position in `VoxWorld.stores: HashMap<BlockPos, Store>` (`Store { prof, items: Vec<ItemStack> (stores.slots 9),
  compost: u8 }`), saved in the dimension's `mcrs_villages.dat` (2.1), sorted by position on write. Not a block entity: no chunk-format change, no client sync.
  Players cannot open it; they see it on the Ledger's Economy tab and in the trade screen's Village tab (2.2). Breaking the workstation: Q4 (rec: drops the
  items like a chest). The POI hook already sees the break; it removes the record.
- **Producers** (once per work day, after `flag::WORKED`, inside the work bursts of A4-3 so the work is seen):
  | role | makes | into |
  |---|---|---|
  | farmer | harvest (1.4); 3 wheat -> 1 bread at deposit | composter store |
  | butcher | the culled animals' cooked meat (1.5) | butcher-block store |
  | fisherman | `1 + level` cooked fish (today's rule) | barrel store |
  | armorer | `smith.pieces` per day: 1 at L1-2, 2 at L3-4, 3 at L5; the next missing piece of the most under-geared guard, tier = forge cap | kiln store |
  | weaponsmith | the same for swords (tier = weapon cap) | grindstone store |
  | fletcher (V11, A5-9 later) | 1 bow + 16 arrows per day | fletching-table store |
- **Deliveries** (`PHASE_DELIVER`): a smith with a finished piece walks, holding it, to the post of the guard it was made for and puts it in that post's store
  (sound `random.pop` 0.3). Food roles carry to the stalls (1.1). The carried stack is saved on the carrier (`Carry`, `To`), so a reload loses nothing. One
  delivery walk per smith per work day (+ the way back), through the A4-5 path budget. A guard gears up with the new piece at its next gear-up; the replaced
  piece is "melted" (gone): stores never grow past 9 slots.
- Food that does not fit the store goes to the bell chest (the alpha-2 larder walk), then is dropped as today.
- **Migration** (Vox V3 -> V4 load): each existing guard's current tier kit is put into its post store once (no guard loses gear on update).

### 1.4 V12 - farmers tend fields like 1.14
- **Field list**: the farmer's role scan at dawn (`scan.rs`, the farmland count it already does) records up to `farm.max-cells` 128 farmland positions
  (runtime only; lazily rebuilt after a load). No more random sampling of 24 cells per 20 ticks.
- **Work loop** (`farm.rs`, moved out of `schedule.rs`): every 20 ticks the farmer checks the next 8 cells of its list (a cursor) and walks to the first one that
  needs work: a ripe crop -> harvest (block break event 2001: particles and sound for players), replant the same crop from its inventory; empty farmland with
  air above -> plant the crop it holds most of; at L3+, an unripe crop and bone meal in its store -> bone meal (the 1.6.4 crop fertilise step, +2..5 stages
  with the villager's own Random, event 2005 particles). Arm swing (animation packet) on every action.
- **Composting**: at the end of work, seeds above `farm.keep-seeds` 16 go into the composter's store fill (`compost`, 1.14 chance 30 % per seed); at 8 the
  store gets 1 bone meal and the fill restarts. No block-state change (the composter's meta is its facing; a visible fill level is a later look item).
- No tilling (1.14 farmers do not till); the player makes the fields.

### 1.5 V7 - butchers breed and kill their livestock (visibly)
- Today (`pens.rs`) the keeper sets a pair in love and the butcher's cull is `removed = true` at the goal's first tick: nothing to see. Keep the rules
  (only adult `VoxBred`, unnamed animals; never below `pens.min-kept`; the player's own animals are never culled).
- With an audience: the keeper walks to the pair **holding wheat** (seeds for chickens, carrots for pigs) and the hearts show (existing in-love); the butcher
  walks to the victim, swings, and the animal dies through the normal damage path (red flash, hurt and death sound, death animation) with a `vox_culled` mark
  that drops nothing; the meat goes to the butcher's inventory, then its store. Without an audience: today's instant removal (cheap).
- The butcher's cull moves from "at goal start" to "after the walk" so it happens in the pen, in the work window.

### 1.6 V9 - hat and face templates (the user draws them)
- **Layout**: the 1.6.4 villager texture, 64 x 64 (head 0,0 8x10x8; nose 24,0; body 16,20; robe 0,38; legs 0,22; folded arms 44,22 + 40,38). Added regions,
  the 1.14 ones where they exist:
  | layer | region | used for |
  |---|---|---|
  | hat | 32,0: a head box 8x10x8 inflated 0.5 | every hat |
  | hat rim | 30,47: a 16x16x1 plane (1.14 rim) | hats with a brim (`rim` flag) |
  | face | the head's front face 8,8 - 16,18 (+ nose 24,0) | face overlays, alpha-blended over the base |
  | guard arms | 40,46: a 4x12x4 arm (both arms, the left mirrored) | the guard's unfolded arms (guard texture only: guards wear helmets, so no rim) |
- **Files** (the user's folder, the `user` asset source of the manifest, copied by `backport_assets.py` into personal builds only, never committed):
  `.gib/Textures/Villagers/hats/<name>.png`, `faces/<name>.png`, `professions/<prof>.png` (full looks, optional), `guard.png`, and
  `.gib/Textures/Villagers/looks.txt`: lines `hat <profession> <name> [rim]` and `face <name>` (a face pool). Missing files fall back to today's looks.
- **Templates**: `tools/scripts/vox_templates.py` (pure Python, writes PNGs with zlib, `python -I`) draws labelled colour-coded guides of the regions above into
  `.gib/Textures/Villagers/templates/` (`hat_template.png`, `face_template.png`, `guard_template.png`), each over a faint copy of the base texture when present.
- **Loading** (client `vox_looks.rs`): a look = base(profession) + face, composited on the CPU once per (profession, face) pair into a texture cache (at most
  18 x 16 = 288 textures of 16 KB, built lazily on first draw); the hat is one extra pass (hat box, optional rim) with the hat file, skipped under a helmet.
  The face is chosen by metadata index 19 (byte `look`, a hash of the uuid; the client uses `look % faces`), so faces stay stable and new face files just
  widen the pool. Consul: its own hat line (`hat consul ...`), so a Consul is recognisable.

### 1.7 V14 - building unlocks a level, trading gives the XP
- `levels.trade-xp` (default per Q3). Each trade use gives XP by the offer's tier: `levels.xp-per-trade` = 2 / 5 / 10 / 15 / 20 (tiers 1-5). Thresholds
  (1.14): `levels.xp.2..5` = 10 / 70 / 150 / 250 (total).
- **Level-up** happens when XP reaches the next threshold **and** the next level's needs were met at the last dawn (the cached need report, no scan): at the
  close of the trade screen (40 ticks later, 1.14) or at the next dawn (building after trading). The A4-2 level show plays.
- **Locked**: XP keeps filling up to the threshold; the bar shows locked and its tooltip lists what to build ("Needs 20 bookshelves (12)").
- **Decay** stays (3 bad days -> -1 level); XP then drops to the lower level's threshold. Good days no longer add progress for trading professions (Q3 a).
  Guards earn XP from kills (`levels.xp-per-kill` 3, witch 6) and their loot trades; the Consul and anyone with no trades keep the good-day progress.
- Save: `Xp:i` on the villager; the V3 `Prog` converts once: `xp = thr(L) + Prog / days(L+1) x (thr(L+1) - thr(L))`.

### 1.8 V8 - a cleaner, vanilla-styled villager UI (Q5)
- **Panel, not a dirt list.** The Ledger (and the Consul, the setup screen of V15, the Guards view) become one 248 x 190 grey bevelled panel drawn from
  1.6.4's own `gui/demo_background.png` (248 x 166, nine-sliced taller) over the darkened world, like the inventory. Title in vanilla's container grey
  `0x404040`, no shadow. **Tabs** on top in the creative inventory's style (`gui/container/creative_inventory/tabs.png`) with an item icon each and a tooltip:
  Overview (emerald), Villagers (villager spawn egg), Economy (chest, new), Guards (iron sword), People (name tag), History (book).
- **Overview**: "Name, Kingdom" title; three short bars (the XP-bar sprite of `icons.png`) for Needs / Safety / Leisure with the A4-1 hovers; a two-column grid of
  icon + value: population (head), beds free (bed), prices % (emerald), mourning (bone), guards and morale (sword), Consul (Ledger), new offers in N days (clock).
- **Villagers**: 18-px rows like slots: workstation icon, "Journeyman Librarian", 5 level pips (filled emerald / grey), then one 9x9 icon per need (bed,
  bread, workstation, heart block, door = freedom, flower = decor, ...) on a green or red slot background; hover = the A4-1 need tooltip. Unhappiest first.
  A click opens a one-line detail under the row (the two worst hints, XP x/y).
- **Economy** (V13): one row per station: icon, profession, the store's items as slot icons with counts; a "delivering" arrow on rows with a carrier on the way.
- **Guards**: the alpha-2 table as icon columns (rank crest, level pips, armour piece icons, weapon icon, morale bar, duty dot on/off/day-watch).
- **People / History**: vanilla buttons and lists inside the panel; History rows "Day 41" in grey + the line.
- **Trade screen** (1.14 layout stays): the progress bar becomes the XP bar (green fill, a grey lock segment and tooltip when locked, 1.7); the Needs tab uses
  the same need icons as the Ledger; the Village tab the same three bars, plus the villager's station store as slots.
- Shared widgets in one new file `vox_panel.rs` (panel, tabs, icon grid, bars, slot row) so every VOX screen looks the same.

### 1.9 V11 - fletchers make bows for guards (A5-9, after the alpha-5 playtest, "later")
- The fletcher makes 1 bow + 16 arrows a day into its store and delivers them like the smiths (1.3). A guard whose post store holds a bow and arrows is an
  archer at night: the skeleton's ranged goal (ArrowAttack, 60-tick interval) with its own arrows (1 per shot, picked up = no), melee by day.

## 2. Data, save format, network
### 2.1 Save (versioned, our format)
- Villager `Vox`: `VERSION` 3 -> 4: `Xp:i`, `Duty:b`, `Carry:{stack}`, `To:[I;x,y,z]`. A V3 compound loads (Prog -> Xp, 1.7; guards' kit -> post store, 1.3).
  A V5+ compound stays raw (existing rule).
- `mcrs_villages.dat`: `VILLAGES_VERSION` 3 -> 4: top-level `Stores:[{P:[I;x,y,z], Prof:b, Items:[stacks], Fill:b}]` (sorted by P). A V3 file loads with no
  stores; a newer one loads read-only (existing rule).
- Runtime only (not saved): plazas, groups, field lists, the day's hand-out flags.

### 2.2 Network (`MCRS|Vox`, COMPAT 36 -> 37 once, in A5-0; older clients ignore unknown kinds)
| dir | kind (next free after the V15 branch) | body |
|---|---|---|
| S2C | Progress | `[window i8][entity i32][xp i32][from i32][to i32][locked u8][n u8]{need u8, have i16, want i16}` - with Offers and after each trade |
| S2C | Stores | `[village i32][n u8]{x i32, y i32, z i32, prof u8, carrying u8, k u8 {item i16, dmg i16, count u8}}` (n <= 64, k <= 9) |
| C2S | Ask | `[what u8]` (0 = Stores of the open Ledger's village; 1 = the open trader's station) - answered with Stores |
- Villager metadata index 19 (byte `look`), the next free villager index (A5-0 confirms against `tracker.rs`). Guards' gear goes by the vanilla equipment packet.
- The V15 placement hints are the other branch's (setup screen); nothing here.

## 3. Performance budget (200-400 villagers; server perf = tick-thread instructions)
| item | bound |
|---|---|
| plaza flood | at dawn only, <= 400 cells / about 2,000 reads, inside the A4-5 dawn budget |
| groups, spots | one hash per gatherer per gather start; no scans |
| hand-outs | one `vox_villagers_near` per food role per 40 ticks while gathering; item entities only with an audience |
| farming | 8 block reads per farmer per 20 ticks (from today's 24-cell random sample: cheaper) |
| stores | a HashMap lookup per deposit / take; sorted only when saved |
| deliveries | <= 2 paths per smith per work day, through the A4-5 path budget (2 per village per tick) |
| guards | 2 equipment changes a day; one HurtBy goal; day-watch rounds 1 path per 400 ticks per day-watch guard |
| client | guard model +2 boxes; hat pass +1-2 boxes per villager in view; <= 288 composited 64x64 textures, lazily |
Targets (rerun A4-5's `town_bench.rs` once on INTEG, VM): steady VOX instructions per villager within +5 % of the pre-A5 run, no VOX tick above 2 ms
(dawn and an alarm night included), PLAN 3's 2 us per villager holds.

## 4. Slices (disjoint files; max 2 working agents; A5-0 first)
| # | slice | size | files (owned) | needs |
|---|---|---|---|---|
| A5-0 | **Contract**: switch row, keys + loader + schema, `Xp/Duty/Carry/To`, `Stores` save, Store API (`stores.rs`: `store_put/take/count/drop_at`), phase constants `PHASE_DELIVER/PLAZA/FARM` and their dispatch lines + empty bodies in new files, dawn hook stubs (`vox_plaza_dawn`, `vox_fields_dawn`), channel kinds + codec + round-trip test, metadata 19, COMPAT 37 | S | `vox_ext/{config,types}.rs`, `mc-settings/src/{ext_vox.rs,registry rows}`, `world/vox/{nbt,schedule,eval,mod}.rs`, NEW `world/vox/{stores,plaza,farm,deliver,duty}.rs` (stubs), `mc-net/src/vox_channel.rs`, `mc-update/src/lib.rs`, `mc-server/src/tracker.rs` | landed A4-4/5, V1-V6 |
| A5-1 | **Guards fight back + duty** (1.2 server): the failing test first, HurtBy, duty states, gear-up/down from the post store, day watch, alarm gear-up, unarmed | M | `world/vox/{guards,gear,duty}.rs`, `world/villagers.rs` (guard goal lines only), `world/vox/barracks.rs` (caps -> production caps) | A5-0 |
| A5-7 | **UI redesign** (1.8): `vox_panel.rs`, Ledger tabs, Economy tab, setup screen restyle, trade XP bar, need icons | L | client `vox_ledger_screen.rs`, `container_screens/{ledger_guards,trade_vox}.rs`, `vox_ui.rs`, NEW `vox_panel.rs`, `mc-server/src/vox_net.rs` (Ask -> Stores, Progress send) | A5-0, V15 branch |
| A5-3 | **Stores + deliveries** (1.3): producers, deposit, smith pieces, `PHASE_DELIVER`, guard-post handover, migration, drops on break | L | `world/vox/{stores,deliver,larder}.rs`, `world/vox/food.rs` (deposit), `vox_ext/forge.rs` | A5-0 (A5-1 for the post-store reads: same API, no file overlap) |
| A5-2 | **Guard look** (1.2 client): villager model + arms, poses, swing, armour layers, badge | M | client `mob_models.rs`, `entity_render.rs` (villager/guard branch), `vox_show.rs` (pose) | A5-0, V1-V6 landed |
| A5-4 | **Meeting area + groups + hand-outs** (1.1) | M | `world/vox/plaza.rs`, `world/vox/beats.rs` (friend spot -> group), `world/vox/food.rs` hand-out fn (A5-3 done first: same file, sequential) | A5-3 |
| A5-5 | **Farmers 1.14 + visible pens** (1.4, 1.5) | M | `world/vox/{farm,pens,scan}.rs`, `world/vox/show.rs` (held wheat) | A5-0 |
| A5-6 | **Trade XP levels** (1.7 server) | M | `vox_ext/levels.rs`, `world/trade.rs` (`villager_trade`), `world/vox/eval.rs` (level step) | A5-0; A5-7 draws the bar |
| A5-8 | **Looks: templates, hats, faces** (1.6) | M | `tools/scripts/vox_templates.py`, `crates/mc-backports/assets.tsv` (user rows), client NEW `vox_looks.rs`, `entity_render.rs` hat pass (after A5-2: same file) | A5-2 |
| A5-9 | Fletcher bows (1.9), after the playtest | S | `world/vox/deliver.rs`, `world/vox/duty.rs`, ranged goal hook | A5-3, A5-1 |
Waves: A5-0 -> {A5-1 + A5-7} -> {A5-3 + A5-2} -> {A5-4 + A5-5} -> {A5-6 + A5-8} -> one INTEG branch + `preland.py --quick` + the town bench -> the Haiku writes
the checklist into TEST-PLAN.md from the reports. Each builder: tests of its own behaviour only (code-first alpha), decision note in
`docs/decisions/pending/vox-a5-<n>.md`.

## 5. User checklist (one line per slice; a new survival world with a generated village, plus a 0.7.13 world copy)
| slice | try | expected |
|---|---|---|
| A5-0 | open the 0.7.13 world copy | it loads; villagers keep levels (XP bar partly filled), guards keep their gear |
| A5-1 | by day, spawn a zombie next to a guard at its post | the guard fights and kills it; hit an off-duty guard's zombie: it fights back with fists |
| A5-1 | watch a guard at dusk and dawn | walks to its post, gears up with a clank, patrols; at dawn takes armour off at the post, folds its arms, joins the village |
| A5-1 | ring an alarm by day | off-duty guards run to their posts, gear up, then fight |
| A5-2 | look at guards | villager body and head; one arm down, the other holding the sword, a swing on each hit; armour and helmet fit; off duty: folded arms, no armour |
| A5-3 | Ledger > Economy | each station lists its store; the farmer's composter holds bread, the butcher block meat |
| A5-3 | an L3 armorer and a new guard | the armorer works, then walks to the guard's post holding a chestplate; the guard wears it after its next gear-up |
| A5-4 | ring the heart block by day / watch the gather | villagers spread over the open ground around it in small groups facing each other, change spots now and then; nobody pushes into the block |
| A5-4 | watch a gather with a butcher and a farmer | they stand at the edge holding food and toss it to villagers |
| A5-5 | a 9x9 wheat field with a farmer | it harvests ripe wheat (break particles), replants, plants empty farmland; at L3 uses bone meal (green particles) |
| A5-5 | a pen with 10 cows near a butcher | the keeper holds wheat, hearts show; later the butcher walks in, hits a cow, it dies (no drops); your named cows are never touched |
| A5-6 | trade with a Novice librarian that has 10 bookshelves | the XP bar fills, it becomes Apprentice when you close the screen |
| A5-6 | trade a villager whose next level needs more building | the bar fills to full and shows locked, tooltip names what to build; build it -> level-up at dawn |
| A5-7 | open the Ledger and a trade screen | grey panel, icon tabs, bars and icon rows; every hover explains |
| A5-8 | run `python -I tools/scripts/vox_templates.py`, draw a hat and a face, add `looks.txt` lines, build | the hats and faces show; a helmet hides the hat; the Consul wears its own hat |

## 6. Questions for the user (recommendation first)
1. **Meeting area (V2):** (a) automatic: the open ground connected to the heart block within 10 blocks *rec*; (b) player-marked: only path-like ground
   (gravel, cobble, planks, stone bricks) connected to it; (c) a fixed radius around it.
2. **Guards by day (V10):** (a) a day watch: a third of the guards armed, walking rounds, the rest off duty; all on duty from dusk to dawn and at an alarm *rec*;
   (b) armed all day, off duty only to eat and sleep; (c) off duty all day, armed only at night and at an alarm.
3. **XP (V14):** (a) only trades give XP (1.14 numbers), building unlocks each level *rec*; (b) trades plus a little XP per good day, so a village nobody
   trades with still grows.
4. **Breaking a workstation that holds items (V13):** (a) the items drop like a chest's *rec*; (b) they move to the next station of that profession; (c) lost.
5. **Villager UI look (V8):** (a) the grey vanilla panel with icon tabs like the creative inventory *rec*; (b) an open book (the Ledger as a book); (c) keep
   the dirt-list screens, tidied.
6. **Hats (V9):** (a) one hat per profession, faces vary per villager *rec*; (b) also a level badge or rim per level (1.14 style); (c) hats random per villager.

## User answers (2026-11-15, questionnaire; these override the recommendations above where they differ)
- Meeting area: open walkable ground within ~10 blocks of the heart block; groups spread over it.
- Broken workstation holding items: the items are LOST (not dropped).
- UI: exactly like the 1.14 villager UI, plus the extra info and tabs we added ("aesthetically right now it's terrible").
- Hats: one per profession + a level badge.
- XP: trades only; the building requirement unlocks each level.
- Village days: one shared frame (wake, work, gather, home, sleep) + profession hours + a per-villager duty of the day.
- Moon week: "something involving the moon schedule sounds great" -> rest day at new moon + doubled watch at full moon (Fable proposal), more moon flavour welcome.
- Stores: players can look (read-only) but not take.
- Guard gear: smiths craft sets over days into the armoury, a set is lost only when its guard dies, fletchers supply bows; ALSO a durability system so smiths stay valuable (worn gear goes back for repair).
- Guard hours: rotating watches, MORE guards at night than by day; armour on duty only, off + arms folded otherwise.
- Broken links: essentials matter in proportion - an unfed village has BIG consequences (production suffers), no guards has consequences (smaller), a missing mason is no big deal. Weight each role by importance.
- Elders: Masters act as elders (no ageing).
- Porters: unemployed villagers (NOT nitwits) carry deliveries between stations; children follow workers to learn their trade; baby villagers take generally LONGER to grow up than most mobs.
- Ledger: no bell distance requirement; an unset Ledger opens a setup screen (built 2026-11-15, branch worktree-agent-abcaa8af14d95519d).
