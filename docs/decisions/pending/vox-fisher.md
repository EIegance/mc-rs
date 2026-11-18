## D-pending: VOX fisher - the fisherman fishes from the shore

Branch `vox-fisher` from `vox-h12` (f27a1ddac). User idea 2026-11-17: "Having AI for a fisherman to actually fish sounds really fun." Part of the villager
overhaul under `vox-village-work` (no new setting; constants in code). Code-only slice: written without a compile or a test run, a builder compiles it.

1. **The bobber is no entity.** It is one synced int of the villager, metadata index 21 (`vox_ext::view::META_HOOK`, `vox_ext::fishing::pack`): the throw's
   stage (none, cast, float, bite, reel, landed), a stance bit, and the hook's place relative to the villager's feet in eighths of a block (signed bytes). The
   client draws the 1.6.4 bobber sprite and the 16-segment line from it (`entity_render::render_vox_bobber`, the sprite code shared with `render_bobber` through
   `draw_bobber_sprite`) and times the cast's and the reel's flight with `VoxVillager::hook_tick` (client only: the rebuild keeps it while the int is the same).
   Why not the vanilla `FishingBobberEntity` with a villager owner: it is a parity-tested entity whose tick, removal and client spawn (type 90 needs a player
   thrower) all assume a player; a villager owner would touch oracle code and need save/unload handling. The int needs no entity lifecycle, survives nothing
   it should not (never saved), and an older client simply stores an unknown index and shows no bobber (no kick, no crash; the fisherman still holds the rod).
2. **The activity stays `WORK`** while fishing (index 18): a new activity code would be clamped to `SURRENDER` by older clients. The new client draws the fishing
   stance instead of the work strokes when the stance bit is set (`vox_show::fish_pose`) and skips the work bursts' particles/sounds then.
3. **Spots**: one scan of the 25 x 25 square around the station (`SPOT_RADIUS` 12, heights station -4..+2): the top water source of each column with open
   top, then the 4 banks of each such cell (a shore or dock at the water's level, or a pier/high bank one above). A spot needs 3 open surface cells in a row in
   front (counted to 6); score = 2 x reach + side room (0..4), ties by distance to the station; up to 4 spots, 3 blocks apart. Kept per fisherman in
   `VoxRuntime::fishing` (runtime); made again only when the station moves, or next day when none was found; a spot is checked with 2 reads per cast and
   dropped when its water is gone or its walk fails (600 ticks, or the walk's give-up). Two fishermen never stand on one spot (dead/unloaded ones hold none).
   Worst case about 6k block reads once per fisherman, not per tick.
4. **The day's catch is the station's old number**: `1 + level` fish (3 without `vox-village-life`), thinned by the village's missing links
   (`fisher::day_quota`, the same hash as before). Fish caught with the rod count (`VoxVillager::fish` + `fish_day`, saved as `Fish`/`FishDay`, `Vox` V5 -> V6);
   with the day's catch in, `work_day` is set, the line comes in and the fisherman works at its station (store, deliveries) as before. The station's own
   production now makes up only the rest (`day_quota - fish_today`), so a fisherman whose spot vanished mid-day is not paid twice. Fishing does not need the
   role's dawn report (the spot is the proof of water); the station's production still does.
5. **The catch**: `World::fishing_loot()` (a content pack's `gameplay/fishing`, else the `bp_fishing` backport's modern table with junk and treasure, using the
   spot's open-water check; else 1.6.4's one raw fish), rolled with the villager's Random. Raw fish go into the pocket as **cooked fish** (what the village
   eats and the station stored before); the raw fish is what the hand shows. Junk and treasure go into the pocket as they are (they count for nothing);
   `add_item` drops a stack's NBT, so an enchanted book from the treasure table arrives plain (left as is: rare, and only with the backport). A full pocket
   drops the rest at the fisherman's feet. The catch is pocketed at the strike, so an interrupted reel loses nothing.
6. **Timing** (constants in `vox_ext::fishing`): settle 20-59 ticks; cast flight 10; wait modern's 100-600 (`bp_ext::fishing::initial_wait`, no Lure), x 3/5 in
   rain at the bobber (1.6.4's 1/300 vs 1/500); bite window 1.6.4's 10-39; strike after 3-26 ticks (a strike at or after the window misses: about 21 %);
   1 bite in 12 is a big one that fights 40-79 ticks (a tug and splash every 8) and lands one extra fish; reel 6; catch held up 30. After 3 empty casts in a row,
   or 1 in 6 after a catch, it moves to another free spot. Sounds: `random.bow` (cast, 1.6.4's rod pitch), `liquid.splash` (landing), `random.splash` (bite,
   tugs), `random.pop` (catch); particles `splash` / `bubble` (packet 63). All Random draws are the fisherman's own, only with the overhaul on.
7. **Save/load mid-fishing**: the hook int and the runtime state are not saved; a reloaded fisherman re-makes its list, walks to a spot (already there) and
   casts again; the day's catch so far is saved. `hook` is cleared whenever the schedule goal stops (alarm, end of window), so no bobber is left on the water.
8. **Rendering on workers**: a villager with a non-zero hook int is not handed to the entity worker threads (`entity_par::eligible`), since the bobber binds the
   particle sheet with the game's context.
9. **Shared files touched**: `vox_ext/types.rs` (4 fields), `vox_ext/view.rs` (index 21), `vox_ext/mod.rs` (module + runtime map), `world/vox/schedule.rs`
   (`PHASE_FISH` = 18, the pick, the dispatch, the stop), `rules.rs` (class 4), `show.rs` (intent TO_WORK; `tick_held` keeps the catch in hand), `stores.rs`
   (the station's make-up), `nbt.rs` (V6), `mc-server/src/tracker.rs` (index 21, int), client `net_client/entities.rs`, `scene_entities.rs`, `vox_show.rs`,
   `entity_render.rs`, `entity_par.rs`. Merge hazard: any other branch that bumps `Vox` `VERSION` or takes metadata index 21 / phase 18.
10. **Not done**: no Lure/Luck on the villager (it holds a plain rod); no fishing from a boat; no XP orbs; the rod's tip is a fixed point ahead of the model (not
    the drawn rod's tip, as `rod_fix` does for players).
