# WG-D3: server game logic over the world's bounds (decisions the spec left open)

- **Build limit**: in a world with bands the limit is `max_y` (the top row is `max_y - 1`, "build.tooHigh" names `max_y`); the `max-build-height` property (vanilla 64..256, default 256)
  does not apply there, because its default would cap an extended world at 256. A vanilla-bounds world keeps the property exactly (`Net::build_limit`). Lower bound: a place or dig
  below `min_y` simply finds no row (the world refuses the write); there is no separate "below the world" message.
- **Void**: `min_y - 64` (-192 in a -128..512 world), for every entity kind that had the -64 rule. The floor at -128 is the bedrock layer D8 will generate; until then the bottom row is air.
- **Band blocks are full blocks**: `set_block_band` now runs the same removed / added callbacks as a core row (shared functions), so chests, redstone, fluids, falling blocks, pistons work
  above 255 and below 0. Light of band rows is still D4's: spawn and plant light read the band section's stored light (open sky above the core band, dark below it).
- **Random ticks** reach loaded band sections (3 LCG draws per section that holds a randomly ticking block, after the core sections); a vanilla-bounds world draws exactly as before.
- **Spawning**: the vanilla attempt per chunk (y from the core band's top section) is unchanged and keeps its draws. An extended world adds ONE extra attempt per chunk and category for the
  deep band (rows from its lowest to its highest non-empty loaded section) and one for the high band (256 up to its highest non-empty section). "High band spawns rare" is not a rate
  knob: a random spot in that tall, mostly empty volume rarely has ground and room. Mob caps are shared with the core band. A band that is only a stored blob (not loaded) gets no attempt:
  D4's tickets decide which bands load.
- **Pathfinding** across the band edges: in an extended world nodes are keyed by the exact cell (vanilla's `PathNode.hash` keeps only `y & 0xFF`, which would merge rows 256 apart);
  vanilla bounds keep vanilla's hash identity (and its collisions).
- **Entity section lists** keep vanilla's clamp to the core band (an entity at y 300 is in the list of section 15). Queries clamp the same way, so results are right; only many
  entities at the edges make the lists longer. Left as is.
- **Commands**: `/setworldspawn` and `/spawnpoint` accept `min_y..=max_y` of the target world (vanilla 0..=256); `/tp` never had a y range; `/spreadplayers` scans the bounds.
  There is no `/setblock`, `/fill` or `/summon` in this 1.6.4 command set.
- **Portals** search from `max_y - 1` of an extended overworld down to `min_y` (2.5x the rows of vanilla's scan, only when someone uses a portal).
- Not done: structures' y rules (generation, core band), cave ambience sound rows (0..127 as vanilla), the vanilla `worldHeight` field of the Respawn packet (the client learns the bounds
  from `MCRS|Proto2`), client-side void and limits (D6).
