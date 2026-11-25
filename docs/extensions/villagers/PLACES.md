# VOX places: one spot reservation service per village (spec, 2026-11-23)

Source: `U:/mcwt/reports/vox-life-audit-1123.md` (F1-F13 and its recommendation). Builds on the branch `vox-bell-spread` (3d0f93f26, not landed):
its bell floor (`vox_bell_floor`), roof-free area flood that grows with the crowd, 2-3 centres for a big village, seats 2 blocks apart held for the day,
`Slot.none` ("no seat: keep your own schedule"), the CARRY skip, the neighbour face, the show's `nav.path` clear and `vox_alarm_of` (F9) are kept as they are.
This spec moves the seat part of that work (`Plaza.held`, `plaza_seat`, `Slot.cell/none`) and every other claim into one service. **Slice P1 starts only
after `vox-bell-spread` has landed** (it edits the same functions).

## 1. User decisions encoded here (2026-11-23)
- **Gatherings are attended "most, by need".** Everyone comes unless busy with urgent work (section 6); a big village spreads over 2-3 open spots.
- **A hanging bell is the normal case.** Every bell-hung place is planned from the bell's floor, never from the bell block (F1).
- **Behaviour only.** Who waits, who gives up and who is busy shows by where a villager stands, walks and faces. No text, no particles, no GUI.
- **Full never means the anchor.** When a place is full a villager queues on a cell nearby or goes about its own day (wanders, works, goes home).
  No seat is ever the anchor block or its floor cell (rule S0).

## 2. What it replaces
| today | file | becomes |
|---|---|---|
| `StandRt.cells` / `of` (ring round the bell, beside a block, exact cell; 100-tick TTL) | `stand.rs` | places claims. `stand.rs` keeps only the giving way (`nudge`, `aside`, `vox_blocker`, `vox_crowd_tick`) |
| plaza seats `held`, `plaza_seat`, `Slot.cell/none`, stall pick with `unwrap_or(stalls[0])` | `plaza.rs` | `Heart` and `Stall` anchors. `plaza.rs` keeps the flood, the growth, centres, spots, stalls, groups, the stall hand-out |
| ring fallback `stand_far_pick` / `unwrap_or(c)` (F2) | `stand.rs` | `Claim::Full` |
| chest stand `vox_chest_stand` (4 sides, no claim, F6) | `larder.rs` | `Chest` anchor: 2 users, 3 queue cells |
| show and alarm targets = bell block (F5) | `events.rs`, `moments.rs` | `Heart` seats (shows), `Rope` seat (ringer, Consul) |
| `beat_area_spot` `.or(Some(s))`, `beat_play_spot` `unwrap_or(spot)` (F2) | `beats.rs` | `Heart` seat near the spot / `Play` anchor |
| child family bed foot (F11), friend door visit | `beats.rs` | `BedFoot` (cap 2), `Door` (cap 1 + 1 queue) |
| `field_claims` (farm), `fish_taken` (fisher), `PLAY_CAP` (kids) | `farm.rs`, `fisher.rs`, `kids_play.rs` | P5 adapters, behaviour identical |
Beds (sleep) stay out: one owner, saved in `VoxVillager.bed`.

## 3. Data model (`crates/mc-core/src/world/vox/places.rs`, runtime only)
```
VoxRuntime.places: PlacesRt { villages: HashMap<i32 /*VOX village id; -1 = no village*/, VillagePlaces>, builds: (i64 tick, u8 heart, u8 small) }
VillagePlaces { day: i64, anchors: Vec<Anchor>, index: HashMap<AnchorKey, u16>, holds: HashMap<u64 /*entity id*/, Hold>,
                taken: HashMap<Cell, (u64 holder, u16 group)>, pruned: i64 }
AnchorKey { kind: Kind, at: Cell }   // at = the anchor block (bell, chest, station, door, bed, spot cell)
Kind: Heart | Rope | Stall(u8) | Chest | Station | Door | BedFoot | Play | Field | Shore
Anchor { key, floor: Cell, seats: Vec<Seat>, by_centre: Vec<Vec<u16>>, queue: Vec<Cell>, cap: u8, spaced: bool, day: i64, dead: Vec<bool> }
Seat { cell: Cell, face: Face, holder: Option<u64> }
Face: Anchor | Point(Cell) | Neighbour | Outward          // Neighbour = bell-spread's nearest villager, re-read every 40 ticks
Hold { anchor: u16, slot: Slot (Seat(u16) | Queue(u8)), prio: Prio, group: u16, last: i64 }
Prio: Social=0 (gather, meal, shows, beats, play) < Need=1 (chest, stall customer) < Role=2 (ringer, Consul, wedding pair, garrison) < Owner=3 (station worker, stall keeper)
Claim: Seat { cell, face } | Queue { cell, n } | Full | Later
```
- **One hold per villager.** A new claim releases the old one (a villager is at one place at a time). Holds live `TTL = 100` ticks without a refresh.
- **`taken` is the village-wide occupancy grid** of held seat cells (queue cells too): the spacing test is 9 lookups, no entity query, no area scan (F13).
- **Iteration order.** Picks walk `Vec`s only (`seats`, `by_centre`, `queue`); `HashMap`s are only looked up, never iterated for a decision (Rust's
  `HashMap` order changes per process; a pick that depends on it is not reproducible in a test). No `Random` draw anywhere: ties break by (cell x, z, y).

## 4. Seat lists (built once a day per anchor, lazily at the first claim, or in the village's dawn slot for the heart)
| kind | floor | seats (order = claim order) | queue | cap / spaced |
|---|---|---|---|---|
| Heart | `vox_bell_floor` | bell-spread's grown area, thinned once to a lattice: greedy in flood order, Chebyshev >= 2 apart, >= `seat_keep` (3-4) from the bell column. `by_centre[i]`: centre 0 = flood order (nearest by the walk), centres 1-2 = by distance. Face `Neighbour` | none | all lattice seats / spaced. With `vox-village-work` off (no flood): the alpha-4 ring `stand::ring_order` cells round the floor, even cells only |
| Rope | bell floor | the 1-2 standable cells beside the floor cell, facing `Anchor` (never the floor cell itself) | none | 1 / no |
| Stall(i) | stall cell | [0] keeper: the stall cell's side (Owner); [1..=2] customers 1-2 blocks in front, face `Point(stall)`; extra food roles: the 4 nearest Heart lattice seats (F3) | 2 cells 3 blocks out | 1 keeper + 2 + 4 / spaced except keeper |
| Chest | chest | `beside_order` tier 0 standable, at most 2, face `Anchor` | 3 cells 2-4 blocks out on the side nearest the heart, 2 apart, face `Anchor` | 2 / queue spaced |
| Station | job block | `beside_order` tiers 0-2 standable (as `vox_stand_beside` today) | none | all / no (a work pair stands shoulder to shoulder) |
| Door | door | the cell one deeper than the doorway (the K_DOOR beat cell) | the cell 2 out in front | 1 + 1 / no |
| BedFoot | bed | foot cell, then the side cell at the foot | none | 2 / no |
| Play | pack spot | `beat_ring_spot` ring 0..=2, grouped (a pack is one group) | none | `PLAY_CAP` / spaced between packs only |
| Field, Shore (P5) | farmland cell / fishing stand | the cell itself | none | 1 / no |

**Rule S0:** no seat or queue cell equals the anchor block or the floor cell. **Validation:** a seat is checked with `vox_step_cell_ok` when it is
claimed; a failing seat is `dead` for the rest of the day (a player put a block there), never re-tested. **Rebuild:** a new day, or the anchor block is
gone (one block read at claim).

## 5. API (every activity uses these five calls; `World` methods in `places.rs`)
```
fn place_claim(&mut self, e: &EntityBase, ax: &AnimalCtx, a: AnchorKey, prio: Prio, group: u16, centre: u8) -> Claim
fn place_refresh(&mut self, id: u64) -> Option<Claim>   // the running goal, every 20 ticks; may return a promotion (Queue -> Seat) or None (lost)
fn place_release(&mut self, id: u64)                     // vox_goal_stop, death, unload
fn place_of(&self, id: u64) -> Option<(AnchorKey, Claim)>
fn place_face(&mut self, e: &EntityBase, id: u64) -> Option<Cell>  // the look target of a standing holder (F4)
```
- **claim:** the held seat if still valid (O(1)); else walk `by_centre[centre]` (or `seats`) from its first entry, skip held, dead or crowded seats,
  at most `TRIES = 64` seats; then the queue (single-use kinds only); then `Full`. `Later` = the anchor is not built yet and this tick's build budget is
  spent (the caller keeps its current goal and asks at its next pick, 10 ticks later; it is not an unreach).
- **Priority:** a claim of higher prio may take a seat of a lower-prio holder only for `Rope` and `Station`/`Stall` keeper seats (the ringer, the worker
  at its own block). The evicted holder's next refresh returns `None` and its goal re-picks. Equal prio never evicts (first come keeps it).
- **Queue promotion:** at a refresh, the queue head takes a seat freed since; the others move up one cell. A villager whose queue wait passes
  `QUEUE_WAIT = 600` ticks gives up: release, the unreach kind of that target for the day (the existing `walk.rs` mechanism), its own schedule.
- **Spacing:** for `spaced` kinds a cell is crowded when `taken` holds a cell within Chebyshev 1 of another group. Same-group neighbours are allowed
  (a kid pack, the wedding pair). Unspaced kinds ignore the grid but still enter it (so a gather seat never lands beside a station worker's side).
- **Caller rule:** `Full` -> the activity returns `PHASE_NONE` (or the next item of its own pick chain); no caller may substitute the anchor or its
  floor. `vox_goto` keeps its shape: it returns the seat/queue cell from the claim made at pick time.

## 6. Attendance (gather, meal, shows): "most, by need"
A villager skips (keeps its own schedule) when one of these holds, checked at the pick from its own record (no query):
1. it carries a work visit's goods (`flag::CARRY`, bell-spread);
2. a farmer with ripe or dry fields left (`vox_farm_wanted`), a fisherman landing a catch, a mason on its scaffold, a smith or fletcher with an open order;
3. a guard on duty or post (its own pick already wins), except garrison at the alarm (Role seat on the Heart's outer seats, face `Outward`);
4. hurt (health below half) or sick: it goes home (bed);
   **Healing at rest (audit M1, user decision 2026-11-24):** "Heal while resting, and it can be pretty quick to basically by the next day they are full hp". A villager at
   its bed (the sick rest of the work hours, the hurt's walk home from a gathering, the night's sleep) regains 1 health every 600 ticks (30 s; 20 health in 12000 ticks, so a
   night's sleep fills it from near 0). It works again once above half its health (the threshold is unchanged) and keeps healing at night. No healing while an alarm rings
   (the walk to the bed of a raid is a flight) or away from the bed. Code: `attend.rs` `REST_HEAL_TICKS`, `vox_rest_heal`; overhaul only (`village_life`). Not a registry key:
   the rate is a constant.
5. meal only: it has pocket food and the chest is out of reach (eats where it is, today's rule).
No random thinning. The seat cap does the rest: past the lattice the villager gets `Full` and keeps its day. Expected: 70-90 % of adults present
in an ordinary village; 100 % at a funeral except guards on duty. Shows add per kind: CALL = the bell's own villagers; a moment = its `joins` rule;
wedding = the pair on `Rope`-side front seats (group = pair), the cleric or Consul facing them; funeral faces `Anchor` (the bell); ringer and toll
face the bell; everyone else faces `Neighbour`.

## 7. Timing (F7)
Seats are held for the day (bell-spread). A triggered move replaces the old 600-tick wave: when a villager's nearest neighbour leaves (refresh sees
its neighbour seat free) or a stall hand-out ends, it may move one seat along its centre's list (the next free seat by angle round the centre, never
across the heart), at most once per `plaza.mingle-ticks`, the tick offset by its uuid hash over the whole period. One move = one path search; the
village's `PATH_BUDGET` (2/tick) is untouched.

## 8. Cost budget (server tick thread)
| work | bound |
|---|---|
| Heart build (flood up to 4096 cells + lattice + 3 sorted index lists) | 1 per tick per world; in the dawn slot it bills the dawn read budget |
| other anchor builds (<= 25 block reads each) | 8 per tick per world; past it `Later` |
| claim | <= 64 seat tries x (1 grid lookup per held neighbour, 9 max) + 3 block reads for the seat validation |
| refresh / release / face | O(1); face = one `vox_villagers_near` of 8 blocks every 40 ticks (bell-spread) |
| prune (holds past TTL) | per village, at most once per 200 ticks and only when `holds` > 64 |
Acceptance (P5 bench, `town_bench.rs`, instruction counts): a 40-villager village at gather start costs at most half of bell-spread's `plaza_seat` scan.

## 9. Save / load
Never saved, like `plazas` and `StandRt`. After a load every anchor rebuilds lazily (day mismatch), every running goal re-picks and claims again; the
first come keeps its seat. No world format, no packet, no COMPAT bump. No new `mc-settings` row: it is internal to `vox-village-life` /
`vox-village-work` (with both off nothing runs). New tuning keys in `VoxConfig` (defaults = today): `places.tries`=64, `places.ttl`=100,
`places.queue-wait`=600, `places.chest-users`=2, `places.queue-len`=3.

## 10. Slices (each: builder, its own tests in `places_tests.rs` unless named, `preland.py --quick`; one after the other, same files)
**P1 - Core + gather/meal/stalls** (`places.rs` new, `plaza.rs`, `schedule.rs` `vox_goto`/stop/tick, `vox_ext/mod.rs` field, `stand.rs` ring removed).
Heart, Rope, Stall kinds; lattice + `by_centre`; `place_claim/refresh/release/face`; bell-spread's `held`/`plaza_seat`/`Slot.none` removed.
Tests: all `plaza_spread_tests.rs` and `plaza_big_tests.rs` pass unchanged in meaning; `places_no_seat_is_the_anchor_or_the_floor` (every
placing of `placing_seats`); `places_two_held_seats_are_never_adjacent_across_groups` (40 villagers); `places_full_heart_returns_full_and_the_villager_keeps_its_day`;
`places_third_food_role_gets_a_seat_near_the_stall` (F3); `places_claim_order_is_the_same_on_two_runs` (determinism); `places_rebuilt_after_reload`.
**P2 - Single-use places and the overflow rule** (`larder.rs`, `beats.rs`, `stand.rs` `vox_stand_beside` -> Station, Door, BedFoot).
Chest users 2 + queue 3 (F6), Station, Door, BedFoot cap 2 (F11), `beat_area_spot`/`beat_play_spot` fallbacks removed (F2). `StandRt.cells/of` deleted.
Tests: `chest_meal_five_hungry_two_at_the_chest_three_queued_none_on_it`; `queue_head_takes_the_freed_seat`; `queue_wait_gives_up_to_own_day`;
`station_owner_evicts_a_visitor`; `five_kids_one_bed_two_at_the_foot`; existing `stand_tests.rs` / `station_tests.rs` / `beats_tests.rs` green.
**P3 - Shows on seats** (`events.rs`, `moments.rs`, `show.rs`). Every `PHASE_EVENT` target = a Heart seat (or Rope for ringer and Consul); faces per
section 6; alarm garrison on outer seats facing out (F5). Tests: `festival_crowd_on_seats_none_within_keep_of_the_bell`; `ringer_on_the_rope_seat_faces_the_bell`;
`wedding_pair_adjacent_front_seats`; `garrison_faces_outward`; the `events.rs` tests that asserted the walk to the bell rewritten to the seat.
**P4 - Attendance and triggered moves** (`schedule.rs` `vox_meet_pick`, `vox_ext/work.rs`, `plaza.rs`). Section 6 rules 2-5 for gather, meal and shows;
section 7 moves. Tests: `busy_farmer_with_ripe_fields_skips_the_gather`; `hurt_villager_goes_home`; `ordinary_village_70_to_90_percent_present`
(20 adults, scripted needs); `funeral_everyone_but_guards`; `a_move_is_one_seat_along_never_across_the_heart`. Record the 70-90 % default in the
pending decision file (it is a builder default, not a user number).
**P5 - Adapters and bench** (`farm.rs`, `fisher.rs`, `kids_play.rs`, `town_bench.rs`). `field_claims`, `fish_taken`, `PLAY_CAP` as Field/Shore/Play
kinds with identical behaviour (their existing tests unchanged); the section 8 bench row. Optional: stop here if the bench shows no gain
(memory "don't land what isn't good": the adapters then stay on their branch).
