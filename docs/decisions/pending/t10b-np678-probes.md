## D-pending: T10b - stronger NP6 / NP7 / NP8 probes (survivors of the NP campaign)

**What.** New scenarios (the existing goldens are untouched): `npmob2` (clicks and shift-clicks in the horse menu over a dead chested donkey and over a live horse),
`np7endtail2` (armoured pigman pricked by a cactus, burning-pig-in-water-and-lava fizz in the End tail), `np7endlow` (player at 0.05 health on an end
portal), `np7endrain` (burning cows cross an end portal block IN the End, the tail runs in the rain in the overworld, second player hears it; needs
`EndPortalBlock.forcePlace` set, recorded as `endforce`), `np8push` (a piston moves falling sand and a firework rocket), `np8far` (pending block entities
700 blocks from the spawn: chunk `x >> 5` unloaded). Harness: `pdmg2`, `xmobfire`, `wweather`, `endforce`, second player (`clientpkt2` / `sent2`) in
`common/end.rs`; `oent` extra 2 (health 1, diamond armour); `n8ent` in `stage/np8.rs`. Mutants: `tests/mutants/t10b-np678.py`.

**Real divergence found and fixed.** A horse's flags (data watcher 16) that change and change back between two tracker passes (saddle in, saddle out) left
the entry dirty in vanilla (`update` marks it on any change); the port only diffed against the last sent value. `HorseState::flags_version` +
`tracker_tick` (like the wolf's `flags_version`). Found by npmob2 (metadata packet 40 missing at the tick after the clicks).

**Killed (NP tests + new ones).** #59 splice, #69 truncate, #75 rain `||`, #76 fire push, #77 armour bypass, #78 fizz, #88 health 0.1, #110 piston assert, #112 `x >> 5`;
#58 by npmob2's shift-click; #92 by oracle_left / oracle_leftthrown (older tests, not in the NP list).

**Equivalent / unreachable (one line each).**
- #61-66 horse partner search (`age <= 0`, box, flag, distance): the path it makes is never read by a horse and `World.findPath` reads only chunks that a ticking entity
  already has (tick needs 32 around loaded, the path cache is 24).
- #68 `set_flag(33)`: bit 1 of the horse flags is never set. #53/54/71 as in the campaign table.
- #74 arrow arm `return true`: the `_ => return` after it does the same. #79, #102, #109: as in the table.
- #82 update_all on dawn wake: `all_players_sleeping` is recomputed on every join, leave, sleep and wake, and `can_skip_night` needs every player asleep.
- #94 `be_pending_notify.retain`: a position set twice in one pass (furnace relight, container `onAdded` + explicit set) had its block changed (flagged) first, so
  the duplicate / reordered notification is a no-op in the chunk watcher.
- #97 part fire 1 vs 0 and #100 damage 4.0 vs 4.1: the timer is read only as `> 0 && % 20 == 0` and as a maximum; `DragonDamage::Other` only turns the dragon.
- #108 `piston_tnt_ops`: the TNT's own move in the same tick already touches the cactus (a cactus next to the arriving moving block pops; with the cactus placed later
  the TNT's box is already pushed into the cell before its own move), so `damaged` is set by `tnt_tick_rest` at the same tick.
- #111 `&&` -> `||`: a pending block entity that left its chunk map was removed with a block change that is flagged anyway.

**Left.** #90 (`fx - 33` in the sleeping-player second tick): needs a Nether arrival with `fx % 16 == 0` (np7psleep arrives at x 30: shift the portal 16 blocks east) and the
21 overworld chunks x 0..3 / z -1..3 `getChunk`-loaded with column -1 not; the End arrival (x 100) cannot tell the boxes apart. #55/#56 are client-crate mutants (not run).
