# Parity read: redstone machinery (2026-11-13, read-only)

Scope: wire, torches, repeaters, comparators, pistons / sticky pistons, hoppers (blocks and minecarts), droppers,
dispensers (all `Bootstrap` behaviours + minecarts), rails (powered / detector / activator), tripwire, daylight
sensor, note blocks, pressure plates, buttons, TNT minecart, scheduled ticks, block events. Java in
`reference/src/client/net/minecraft/{block,Bootstrap.java,entity/vehicle,world/World.java}` against
`crates/mc-core/src/world/{redstone,redstone_io,pistons,hoppers,dispense,rails,tick,vehicles,chests,block_entities}.rs`
and `crates/mc-server/src/tracker.rs` (block event range). No cargo, no VM.

## Verdict

The class is in good shape. Every method checked line by line matched vanilla, including the quirks players build
on: wire `doUpdatePower` and its `HashSet` update order, repeater locking (`isDiode` sides), priorities -1/-2/-3
and comparator -1/0, `willTickThisTick`, comparator subtract / container / through-solid-block input, cauldron, end
frame, jukebox, command block, detector rail cart inventories, `updateNeighborComparators`, quasi-connectivity
(`shouldExtend` y+1 / y+2), push limit 12, sticky 0-tick drop (`finish()` of an extending moving block), block event
double-buffer, hopper push-then-pull, cooldown 8 / cart 4, item pickup box (y+1..y+2), sided furnace / brewing slots,
`canMergeItems`, dropper push vs drop, the static `ignited` / `dyed` flags, fire charge y-offset slip, bucket
`insertItem` fallback, torch burnout (8 in 60), daylight formula, note instrument / pitch, weighted plates
(items only, 64 / 640), stone plate (living only), detector rail box, powered rail 8-deep propagation, activator
rail (only hopper and TNT carts react in 1.6.4; a rideable cart does nothing - correct), TNT cart fuse / wall /
fall explosions, `doScheduledTicks` 1000 cap. The panic sites in these files are all listed and justified in
`docs/NOT_PORTED.md` (np0 / np1 rules); none is reachable from regular play.

## Findings (ranked)

| # | Where | Impact | Repro | Fix | Size |
|---|---|---|---|---|---|
| F1 | `redstone_io.rs:443` `tripwire_update_output_state` | Low-Med: a ground string (bit 2 clear) detects only entities whose box reaches below y+0.09375; vanilla reads the block's shared bounds (`this.minY..maxY`, `TripwireBlock.java:150`), which are the constructor's 0..0.15625 until a ray trace (`updateShape`, mob line of sight, the SP crosshair) stores another string's shape. An entity standing on a 2-layer snow (0.125) or similar next to a string, or a jump crossing at y+0.1..0.15, trips vanilla and not the port; an attached hanging string (0.0625..0.15625 here) misses entities just under it that vanilla's default catches. | Ground string between two hooks; a pig / item on snow layers meta 1 overlapping the string's cell: vanilla powers the hooks, Rust does not. | Use `self.block_bounds.get(&132).unwrap_or(props.shape)` (the shared bounds the ray code already stores: 132 is in `RAY_STORED`, `explosion.rs:1326`) instead of the per-metadata shape. | S |

## Deferred (not seen in regular play)

- D1 `entities.rs:817` ticks the non-moving block entities (`be_list`) before all moving blocks (`moving_list`);
  vanilla has one `blockEntities` list in insertion order. Moving blocks are almost always the newest entries, and
  no non-moving block entity reads what a finishing moving block writes in the same tick (pistons cannot move
  block entities), so the order is only observable with a block entity added while a piston moves (e.g. a furnace
  relit by its `updateLitState` re-add) and a neighbour reaction in the same tick. Probe before any change.
- D2 `dispense_ignited` / `dispense_dyed` are per `World`; vanilla's flags are fields of one JVM-wide behaviour
  object, so a failed flint-and-steel in the Nether also silences an Overworld dispenser. Cross-dimension only.
- D3 `pistons.rs:1-15` and `redstone.rs:7-10` module docs still say moving pistons / TNT ignition "panic (not
  ported)"; both are ported. Doc-only (fold into the next commit touching those files).
- D4 `hoppers.rs:576` `dispenser_pick_slot` draws `next_live_seed()` on every pick even when the dispenser's
  Random exists (advances the live seed stream; unseeded in vanilla, so not observable).

## Fix packages

**P1 - tripwire shared shape (porter, Haiku-sized).** Files: `crates/mc-core/src/world/redstone_io.rs` only
(+ a new probe file and suite). Brief: in `tripwire_update_output_state`, replace the metadata-derived `(y0, y1)`
box with the block's shared bounds: `let s = self.block_bounds.get(&132).unwrap_or(block::by_id(132).unwrap().shape);`
and build `Aabb::new(x + s[0], y + s[1], z + s[2], x + s[3], y + s[4], z + s[5])` (values are doubles of the
stored floats; keep the int + double arithmetic of `x + this.minX`). Do not write `block_bounds` here (vanilla's
`updateOutputState` does not call `updateShape`). Observable effects: hook metadata (flags 3), the hook clicks
(`random.click` 0.4 / pitch 0.6 or 0.5, `random.bowhit` draws `World.random`), neighbour updates, the string's
10-tick reschedule. Probe: `ScenarioTripwireShape.java` + `oracle/suites/worldtripwireshape.json` (pattern of
`worldtripwire.json`): two hooks 4 apart on stone, a ground string between; in the cell beside the middle string a
snow layer meta 1; place an item entity (zero velocity) on the snow so its box overlaps the string cell; record
hook metadata and sounds for 40 ticks. Variant 2: a suspended attached string with an item resting on a block
whose top is y-0.03 below it (box top inside 0..0.0625 of the string cell). Run the existing tripwire and
contraption suites too (`-k tripwire`, `-k contraption`): they must stay identical (items at rest on the ground
are caught by both shapes). May panic: nothing new.

No second package: D1 needs a probe that shows a difference before any code change; D2-D4 are below the bar.
