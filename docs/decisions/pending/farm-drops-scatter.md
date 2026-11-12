# farm-drops-scatter: drops "shoot everywhere" at the user's mob farm (0.7.1 / 0.7.2)

**Not reproduced as an item bug; no switch touches items.** Checked on the VM (mc-core, release), 100 zombies crammed in the 3 x 3 pen, with every
combination of the switches (all off + plain push, off + fused push, `crowd-push-cap`, `dormant-mobs`, both):

- `push_away_fused` / `push_away_colliding` visit only the PLAYER / MOB / BOAT / MINECART section classes and then `is_pushable()`, so an item or an XP
  orb is never listed, counted or pushed; the cap's 2x / 4x `scale` is applied only inside `push_apart(mob, mob)`.
- Pinned by `dormant_tests::a_crowds_drops_move_as_if_the_crowd_were_not_there`: 12 items and 6 XP orbs dropped into the crowd (fresh, and after
  40 ticks so the crowd counts are up) move bit for bit as with no mob in the world, for all 5 switch combinations, 60 ticks.
- 0.7.0 -> 0.7.2 changed nothing in item physics, drops, hoppers, the tracker or the client's item code (git log of the touched files).
- A killed crowd's items travel the same in every combination (probe: items max speed 0.26, farthest drift ~2.0 blocks in all of them; that is
  vanilla's spawn kick of +-0.1 and 0.2 up, plus `pushOutOfBlocks` of up to 0.3 in a wall).

**What the cap does change (mobs only).** Peak mob speed in a crammed crowd: 100 zombies in the pen, fastest mob before the kill 2.2 blocks/tick
(vanilla) vs 4.0 (cap on); open floor 1.4 vs 2.0. The average push is the same (the crowd's shape test, within 25 %), the kicks are 2x / 4x as
hard every 2nd / 4th tick. Mobs of a farm pile are thrown about more, and their drops fall where each mob dies.
Not changed: that is a visible effect of the cap, not of items. **DECIDED (user 2026-11-12): `crowd-push-cap` stays default ON** (it buys about 6 % of the farm tick). This is a server-perf / behaviour-changing extension that
defaults on, an exception to the "server-perf extensions default off" rule; the single-player switch (`crowd_push_cap`, Mobs page) stays.

**Work-around now:** Settings > World > Simulation > "Crowd Push Cap" off (single player, next world open), or `crowd-push-cap=false` in
`server.properties` / the server manager. `dormant-mobs` need not be turned off for this.
