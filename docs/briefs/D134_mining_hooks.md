# D134 brief: mining hooks of the 1.6.4 blocks that override them

Research only (read-only pass, no builds, no tests, no commits). Reference: `reference/src/server/net/minecraft/` (deobfuscated; the names in this tree are the ones the port's comments use).

## 0. Name mapping (the request's names vs the reference)

The request named methods that do not exist in `reference/src`. The reference names are used below.

| request name | reference name | where |
|---|---|---|
| `tryHarvestBlock` | `ServerPlayerInteractionManager.tryMineBlock` | `server/ServerPlayerInteractionManager.java` (~176) |
| `removeBlockByPlayer` / `harvestBlock` | `mineBlock` (removeBlock, onBroken) | same file, 155-168 |
| `onBlockHarvested` / `onBlockDestroyedByPlayer` | `Block.beforeMinedByPlayer` | `block/Block.java:1178` |
| `onBreak` / `breakBlock` | `Block.onBroken` (player) and `World.breakBlock` (flags 3, `dropItems`) | `Block.java:832`, `world/World.java:373` |
| `onBlockRemoved` | `Block.onRemoved` (after removal) and `Block.beforeRemoved` (before; no class overrides it) | `WorldChunk.java:347-355` |
| `getDrops` / `getDropItem` / `getDropCount` | `getBaseDropCount` (1), `getDropItem` (id), `getDropCount` (= base), `getDropItemMetadata` | `Block.java:848-852, 1122, 906` |
| `dropBlockAsItemWithChance` | `Block.dropItems(world,x,y,z,meta,luck,fortune)` | `Block.java:869` |
| `canSilkHarvest` | `Block.hasSilkTouchDrops` (`isCube() && !hasBlockEntity`) + `getSilkTouchDrop` | `Block.java:1109, 1113` |
| `startMining` | `Block.startMining` (called before the speed is read) | `Block.java:1044` |
| `getMiningSpeed` / `getMiningTime` | same names | `Block.java:856, 776` |
| `harvestBlock` (the drop after mining) | `Block.afterMinedByPlayer` | `Block.java:1095` |

Server call order (survival, empty or tool hand). Port equivalents in brackets.

- Left click, action 0: `startMiningBlock` (`ServerPlayerInteractionManager.java:96`). `extinguishFire`; `miningStartTime = ticks`; if the block id `var6 > 0`: `Block.BY_ID[var6].startMining(...)` then `var5 = Block.BY_ID[var6].getMiningSpeed(...)`; if `var6 > 0 && var5 >= 1.0` then `tryMineBlock` at once, else the progress is set. `var6` is read BEFORE `startMining`. [port: `interact.rs:212 start_mining_block`, which reads the block again AFTER `player_start_mining`, see section 6, finding 1.]
- Every tick: `tick()` (line 56) re-reads the block at the target; air means the progress is cleared (`BY_ID[0]` is null).
- Finish, action 2: `finishMiningBlock` (line 127). Target must match; `speed * (elapsed + 1) >= 0.7` gives `tryMineBlock`. Otherwise the `wasMiningBlock` path in `tick()` mines when `speed*(ticks-start+1) >= 1.0`.
- Stop, action 1: `stopMiningBlock` (line 150).
- `tryMineBlock` (line ~176): creative returns early or sends the block update; survival does `world.doEvent(2001, id + (meta << 12))`, then `mineBlock`, then (survival) `var8 = player.canMineBlock(BY_ID[var4])` (held item not yet damaged), then `ItemStack.mineBlock` (tool damage), an emptied stack leaves the hand, then `if (var6 && var8) afterMinedByPlayer(meta read before)`.
- `mineBlock` (line 155):

```java
Block var4 = Block.BY_ID[this.world.getBlock(x, y, z)];
int var5 = this.world.getBlockMetadata(x, y, z);       // read first
if (var4 != null) var4.beforeMinedByPlayer(world, x, y, z, var5, player);
boolean var6 = this.world.removeBlock(x, y, z);          // flags 3
if (var4 != null && var6) var4.onBroken(world, x, y, z, var5);
return var6;
```

- Removal (`WorldChunk.setBlockWithMetadataAt`, lines 347-355): `beforeRemoved(old, meta)` (no-op everywhere), set the new id, `onRemoved(old, current meta)`, then `onAdded(new)`, then the neighbour updates from `World.setBlockWithMetadata` (flags 3: `updateNeighbors(x,y,z,oldId)`).
- Random: every drop uses `world.random` (the `World.random` field) unless a row says otherwise. `Block.dropItem` (`Block.java:884`) draws three `nextFloat` for the position and sets `pickUpDelay = 10` when `doTileDrops`. `Math.random()` is the static generator (the port's `math_random`). `Entity.random` is `new Random()` (unseeded, `Entity.java:115`), so anything drawn from it is not observable.

Enchantments are not ported (the port panics on enchanted tools), so silk touch and fortune are never reached. Creative mining panics in the port (`interact.rs:216`), so the creative branches below are noted but out of scope.

## 1. Summary table

Complexity: S = small (a hook plus existing helpers), M = medium (new helper or ordering change in the shared path), L = large (new entity or new NBT / block entity behaviour).

"Needs player" = the hook reads the held item, the player's abilities, the food level or the player's random. "Port" column: what mc-core already has for that block (`OVERRIDING` = the port's panic list in `crates/mc-core/src/world/mining.rs:12`).

| id | class (port name) | overridden mining methods (reference) | needs player | complexity | port state |
|---|---|---|---|---|---|
| 18 | LeavesBlock | afterMinedByPlayer (shears branch), dropItems (7-arg), getBaseDropCount, getDropItem, getDropItemMetadata, getSilkTouchDrop, onRemoved | yes (shears) | S | onRemoved + dropItems (`Drop::Leaves`) ported; shears branch missing; in OVERRIDING |
| 25 | NoteBlock | startMining (plays the note, no advance) | no | S | `note_use`/`note_play` ported (right click); startMining missing; no drop rule (25) |
| 31 | TallPlantBlock | afterMinedByPlayer (shears), getDropItem, getDropCount | yes (shears) | S | drops ported (`Drop::TallGrass`); shears branch missing |
| 32 | DeadBushBlock | afterMinedByPlayer (shears), getDropItem | yes (shears) | S | drops ported (`Drop::NoItem`); shears missing |
| 34 | PistonHeadBlock | beforeMinedByPlayer (creative only), onRemoved, getBaseDropCount | creative only | S (survival) | onRemoved ported (`piston_head_on_removed`); drops ported (`Nothing`) |
| 46 | TntBlock | onBroken (ignite when meta & 1), getBaseDropCount (1) | no | S (M for the velocity fix in finding 2) | `tnt_ignite` ported but without the Math.random velocity; no drop rule (46) |
| 53, 67, 108, 109, 114, 128, 134, 135, 136, 156 | StairsBlock | startMining, onBroken (both delegate to the base block), onRemoved (delegate) | no | S | removal and drops ported; startMining/onBroken missing (all 7 base blocks have no such override, so a delegation to a no-op is exact) |
| 64, 71 | DoorBlock | startMining (empty), beforeMinedByPlayer (creative only), getDropItem | creative only | S | use, neighbour and the drop from the neighbour (`door_neighbor_changed`) ported; only the list guard blocks it |
| 73, 74 | RedstoneOreBlock | startMining (interact: 18 nextFloat draws, LIT if 73), getDropItem, getDropCount, getBaseDropCount, dropItems (+ xp) | pickaxe for the drop only | S | drops ported (`Drop::RedstoneOre`); tick ported (`random_ticks.rs:135`); startMining missing; right click (`use`) is in USABLE and panics |
| 77, 143 | StoneButtonBlock, WoodenButtonBlock (`ButtonBlock`) | startMining (empty) | no | none | the list has the stale name `ButtonBlock`; buttons do not panic and onRemoved is ported (`button_on_removed`) |
| 78 | SnowLayerBlock | afterMinedByPlayer (snowballs, only when canMine: material `SnowLayer` requires a tool), getDropItem, getBaseDropCount | yes (tool decides canMine) | S | removal ported; drops ported as `Nothing` (dropItems); afterMined missing; needs a stack count (see finding 8) |
| 79 | IceBlock | afterMinedByPlayer (stat, fatigue, silk, dropItems = nothing, water when below blocks movement or is liquid), getBaseDropCount 0 | no | S | drops ported (`Nothing`); afterMined missing |
| 92 | CakeBlock | startMining (eat), getBaseDropCount 0, getDropItem 0 | yes (food level, invulnerable) | M (finding 1 affects it) | `cake_use` ported (right click, `block_use.rs:13`), reusable; startMining missing |
| 93, 94 | RepeaterBlock | onBroken (only the powered 94: 6 updateNeighbors), getDropItem (356), onRemoved (ported) | no | S | removal and drops ported; onBroken missing; "Repeater" caught by the `contains` guard |
| 96 | TrapdoorBlock | startMining (empty), use, neighborChanged | no | S | use/neighbour ported; startMining is a no-op: remove from list |
| 97 | InfestedBlock | onBroken (spawns a SilverfishEntity, then super), getBaseDropCount 0, getSilkTouchDrop | no | L | drops ported (`Nothing`); Silverfish entity does not exist in the port |
| 106 | VineBlock | afterMinedByPlayer (shears), getDropItem 0, getBaseDropCount 0 | yes (shears) | S | drops ported (`Nothing`); shears branch missing |
| 122 | DragonEggBlock | startMining (tryTeleport, 1000 tries, 6 world.random draws each), use (same) | no | M | `dragon_egg_teleport` ported (`block_use.rs:129`), reusable; startMining missing; finding 1 applies (the egg moves) |
| 132 | TripwireBlock | beforeMinedByPlayer (shears: meta \| 8, flags 4), onRemoved (ported), getDropItem (287) | yes (shears) | S | onRemoved (`tripwire_on_removed`) and drop ported; beforeMined missing |
| 144 | SkullBlock | dropItems (empty, no draws), beforeMinedByPlayer (creative only), onRemoved (drops the skull with the block entity's type, plus SkullOwner NBT for type 3), getDropItem | creative only | L | not in REMOVABLE/PLACEABLE (`world.rs:89,105`) and not in `drop_rule` (`drops.rs:56`): removal panics today; block entity type exists (`block_entity.rs:198`) |
| 26 | BedBlock (not in OVERRIDING) | beforeMinedByPlayer (creative only) | creative only | done | beds ported (`beds.rs`); no survival mining hook |

Not overriding any mining hook (the port's plain path is right): leaves-like `TranslucentBlock`, wool, glass, sand, gravel, planks, bricks, stone, ores, mineral blocks, etc. (`Block` defaults).

Summary by complexity: S = 18, 25, 31, 32, 34, 46, the stairs row, 64, 71, 73, 74, 78, 79, 93, 94, 96, 106, 132; M = 92, 122; L = 97, 144. Buttons (77, 143) need nothing. Bed (26) is done.

## 2. Per-block details

Reference paths are under `reference/src/server/net/minecraft/block/` unless noted. Line numbers are the reference's.

### 18 LeavesBlock (`LeavesBlock.java`)
- `afterMinedByPlayer` (172-179): `if (!isMultiplayer && held != null && held.id == SHEARS.id) { incrementStat(BLOCKS_MINED[id], 1); dropItem(world,x,y,z, new ItemStack(LEAVES.id, 1, metadata & 3)); } else super.afterMinedByPlayer(...)`. The shears branch does NOT call `addFatigue`; the else branch does (`Block.java:1095`).
- Bare hand: `Block.afterMinedByPlayer` -> `dropItems(world,x,y,z,meta,fortune)` -> the leaves override (138-170): `nextInt(20)` (40 when `meta & 3 == 3`) picks a sapling (6, meta & 3) via `dropItem`; then when `meta & 3 == 0`, `nextInt(200) == 0` gives an apple (260). No `nextFloat` chance roll (the luck argument is ignored). Port's `Drop::Leaves` matches.
- `onRemoved` (29-45): every leaves block (id 18) in the 3x3x3 around gets `metadata | 8` with `setBlockMetadata(..., 4)`, if the 5x5x5 area is loaded. Ported (`world.rs:1200`).
- Needs the player: yes (held item id 359). Shears on leaves: `getMiningSpeed` = 15 (`ShearsItem.java:32`): speed 15/0.2/30 = 2.5, instant.

### 25 NoteBlock (`NoteBlock.java`)
- `startMining` (45-52): `if (!isMultiplayer) { BE = getBlockEntity; if (BE != null) BE.playNote(world,x,y,z); }`. No change of the note (only `use`, lines 30-43, tunes it). `playNote` (`block/entity/NoteBlockBlockEntity.java:36`): instrument from the material below, sound event (block event 25 in the port: `note_play`, `redstone_io.rs:466`).
- No overridden drop: `getBaseDropCount` 1, `getDropItem` id: the note block item (25, meta 0). Port has NO drop rule for 25 (`drops.rs`): add `Drop::Item(25, 0)`.
- Random: none. Needs player: no.

### 31 TallPlantBlock (`TallPlantBlock.java`), 32 DeadBushBlock (`DeadBushBlock.java`)
- TallPlant `getDropItem` (21): `nextInt(8) == 0 ? WHEAT_SEEDS(295) : -1`. `getDropCount` (26): `1 + nextInt(fortune*2 + 1)`, which at fortune 0 is `1 + nextInt(1)` (one draw). The loop in `dropItems` then draws `nextFloat` (chance, luck 1) and `getDropItem` for each count. Port's `Drop::TallGrass` matches.
- TallPlant `afterMinedByPlayer` (31-37): shears -> `incrementStat`, `dropItem(new ItemStack(TALLGRASS, 1, metadata))` (three draws); no fatigue. Else super.
- DeadBush `getDropItem` (24): -1; base count 1: one `nextFloat` (chance), nothing dropped. Port `Drop::NoItem`.
- DeadBush `afterMinedByPlayer` (29-36): shears -> stat + `dropItem(DEADBUSH, 1, metadata)`; no fatigue.
- Needs the player: yes (shears). Shears on tallgrass/deadbush: speed 1.0 (no table entry, `tool_table.rs`), hardness 0 -> instant.

### 34 PistonHeadBlock (`PistonHeadBlock.java`)
- `beforeMinedByPlayer` (21-32): creative only: the base piston at head minus `Directions` offset is removed. Then super.
- `onRemoved` (34-48): `super.onRemoved`; `var7 = Directions.OPPOSITE[getFacing(metadata)]`; the neighbour at head + that offset: if it is a piston (29/33) and `PistonBaseBlock.isExtended(meta)`: `Block.BY_ID[var8].dropItems(world, var9,var10,var11, metadata, 0)` then `removeBlock`. Note: `metadata` here is the base's metadata re-read.
- `getBaseDropCount` (76): 0. Port: `onRemoved` ported (`pistons.rs:285`); drops `Nothing` (`drops.rs`, 34 listed).
- Needs the player: only in creative.

### 46 TntBlock (`TntBlock.java`)
- No `startMining`. `onBroken(world,x,y,z,metadata)` (53-55) -> `ignite(world,x,y,z,metadata,null)` (58-66): `if (!isMultiplayer && (metadata & 1) == 1) { PrimedTntEntity e = new PrimedTntEntity(world, x+0.5F, y+0.5F, z+0.5F, null); world.addEntity(e); world.playSound(e, "random.fuse", 1.0F, 1.0F); }`. The metadata is the one read before `beforeMinedByPlayer` (`mineBlock` line 157). The block is already removed (`removeBlock` ran first).
- The 5-arg `PrimedTntEntity` constructor (`PrimedTntEntity.java:18-30`):

```java
this.setPosition(x, y, z);
float var9 = (float)(Math.random() * (float) Math.PI * 2.0);   // static Math.random: one draw
this.velocityX = -((float)Math.sin(var9)) * 0.02F;
this.velocityY = 0.2F;
this.velocityZ = -((float)Math.cos(var9)) * 0.02F;
this.fuseTimer = 80;
```

- `getBaseDropCount` (39): 1. `getDropItem` default: TNT item 46 meta 0. So the mined TNT always drops one TNT (`nextFloat` chance + three for position), ignited or not. Port has no drop rule for 46 (`drops.rs`).
- Random: `Math.random` for the velocity (ignite only), `world.random` for the drop. Needs player: no.
- Port: `tnt_ignite` (`explosion.rs:76`) and `tnt_on_exploded` (`explosion.rs:63`) call `PrimedTntEntity::new(x, y, z)`, which sets only `velocity_y = 0.2`. No `math_random` draw, no X/Z velocity. This is the vanilla 5-arg constructor's behaviour missing: see section 6, finding 2.

### 53, 67, 108, 109, 114, 128, 134, 135, 136, 156 StairsBlock (`StairsBlock.java`)
- `startMining` (262-265): `baseBlock.startMining(...)`. `onBroken` (267-270): `baseBlock.onBroken(...)`. `onRemoved` (308-310): `baseBlock.onRemoved(...)`. Constructor (29): `setStrength(baseBlock.miningTime)`, so the stairs have the base's hardness (2.0 for planks, cobblestone, bricks, sandstone, quartz; the table's 2.0 for 53 and 67 confirmed).
- Base blocks: PLANKS (5), COBBLESTONE (4), BRICKS (45), STONE_BRICKS (98), NETHER_BRICKS (112), SANDSTONE (24), QUARTZ_BLOCK (155). None of their classes (`PlanksBlock`, `StonebrickBlock`, `SandstoneBlock`, `QuartzBlock`, `Block`) overrides startMining, beforeMinedByPlayer, onBroken, afterMinedByPlayer or getMiningSpeed (checked by grep over `block/`), so delegation is exact.
- Drops: itself, damage 0 (`getDropItemMetadata` default 0). Port has them (`drops.rs`: 53, 67, 108, 109, 114, 128, 134-136, 156 as `Item(id, 0)`).
- Needs the player: no. Material: from the base (`baseBlock.material`), so stone stairs need a tool (STONE material `setRequiresTool`, `Material.java:8`).

### 64, 71 DoorBlock (`DoorBlock.java`)
- `startMining` (111-112): empty. `beforeMinedByPlayer` (235-239): `if (player.abilities.creativeMode && (metadata & 8) != 0 && world.getBlock(x, y-1, z) == id) world.removeBlock(x, y-1, z)`. Creative only.
- `getDropItem` (193-199): `(meta & 8) != 0 ? 0 : (material == IRON ? IRON_DOOR(330) : WOODEN_DOOR(324))`. Base count 1: one `nextFloat` per half that goes through `dropItems`.
- The drop of a mined door normally comes from the neighbour update, not from `afterMinedByPlayer`: `neighborChanged` (154-190) on the other half: when the lower half loses its upper half (or the reverse), it calls `removeBlock` and `dropItems(world,x,y,z,var6,0)` with the lower half's metadata (`var6`, read before the removal), so the door item drops from the LOWER half's metadata either way. Then the mined half's own `afterMinedByPlayer` runs with its own metadata: the upper half (bit 8) draws one `nextFloat` and gives nothing; the lower half gives 324/330 a second time only if it is still there (it is not: it was removed by the neighbour update). Port: `door_neighbor_changed` (`village_blocks.rs:42`) already does this (`drop_items(x,y,z,id,m)`). The port's `drop_rule` for 64/71 matches.
- Needs the player: no (creative only for beforeMined).

### 73, 74 RedstoneOreBlock (`RedstoneOreBlock.java`)
- `startMining` (29-33): `interact(world,x,y,z)` then `super.startMining` (no-op). `interact` (private, ~line 80): `addParticles` (six iterations, each three `world.random.nextFloat()` for x, y, z; the server's `addParticle` listener is empty, `ServerWorldEventListener.java:22`), then `if (id == 73) world.setBlock(x,y,z, 74)`. So each start draws 18 values and lights an unlit ore. Also `use` (41-45) calls `interact` and then returns `super.use` (false).
- Drops (61-80): `getDropItem` REDSTONE (331); `getDropCount` = `getBaseDropCount + nextInt(fortune+1)`; `getBaseDropCount` = `4 + nextInt(2)`; `dropItems` = super (chance per item) then `if (getDropItem != id)`: `1 + nextInt(5)` XP via `dropXp`. Port `Drop::RedstoneOre` matches.
- `tick` (54-58): lit (74) -> unlit (73). Port: `random_ticks.rs:135`.
- Material STONE: needs a tool to be canMine; with the iron pickaxe (257) the table gives 6.0 (`tool_table.rs`, canMine true): speed 6/3/30 = 0.0667.
- Needs the player: only the tool (for canMine).

### 77, 143 ButtonBlock (`ButtonBlock.java`, `StoneButtonBlock`, `WoodenButtonBlock`)
- `startMining` (165-166): empty. `onRemoved` (186-192): `if ((metadata & 8) > 0) updateNeighbors(x,y,z, metadata & 7)` then super. Port: `button_on_removed` (`redstone_io.rs:194`) ported. The `OVERRIDING` entry `"ButtonBlock"` matches no class (the real classes are `StoneButtonBlock` and `WoodenButtonBlock`); buttons are simply not guarded. Harmless, but the list entry is dead.

### 78 SnowLayerBlock (`SnowLayerBlock.java`)
- Material `SNOW_LAYER` (`Material.java:27`) `setRequiresTool()`: bare hand canMine false, so `afterMinedByPlayer` is NOT called (`tryMineBlock`'s `var8`). Speed bare: 1/0.1/100 = 0.1. Shovel (256): table 6.0, canMine true, speed 6/0.1/30 = 2.0, instant.
- `afterMinedByPlayer` (85-91): `dropItem(world,x,y,z, new ItemStack(SNOWBALL(332), (metadata & 7) + 1, 0))` (ONE item entity, a stack of 1-8; three draws, no chance roll); `world.removeBlock(x,y,z)` (already air: no change); `incrementStat(BLOCKS_MINED)`; NO `addFatigue`.
- `getDropItem` (94) SNOWBALL, `getBaseDropCount` (99) 0. Port: `drops.rs` has `78 => Nothing` (correct for dropItems). Needs a stack count in `drop_item` (see finding 8).
- Needs the player: yes (held tool decides canMine and the speed).

### 79 IceBlock (`IceBlock.java`)
- `afterMinedByPlayer` (22-44): `incrementStat`; `addFatigue(0.025)`; if silk touch: the ice item (no enchantments in the port). Else: `if (world.dimension.yeetsWater) { removeBlock; return; }` (overworld: false); `dropItems(world,x,y,z,metadata,fortune)` (base count 0: no draws); `Material var8 = world.getMaterial(x, y-1, z); if (var8.blocksMovement() || var8.isLiquid()) world.setBlock(x, y, z, Block.FLOWING_WATER.id);` (flags 3, metadata 0: neighbours update, flowing water's onAdded).
- `getBaseDropCount` (46): 0. `tick` (51-): `if (light > 11 - opacity(3)) { dropItems(...); setBlock(WATER) }`: the melting, not part of mining.
- Material ICE (not requiresTool): bare hand canMine. Speed 1/0.5/30 = 0.0667.
- Port: `drops.rs` `79 => Nothing`. afterMined and the flowing water placement missing. Needs `setBlock` to flowing water (id 8 is in PLACEABLE).

### 92 CakeBlock (`CakeBlock.java`)
- `startMining` (58-60): `eat(world,x,y,z,player)`. `use` (52-56) also eats. `eat` (private, ~63): `if (player.canEat(false)) { player.getHungerManager().add(2, 0.1F); meta = getBlockMetadata + 1; if (meta >= 6) removeBlock(x,y,z); else setBlockMetadata(x,y,z,meta,2); }`. Each left-click start (action 0) eats one slice while the player is hungry (`canEat(false)`: food below 20 and not invulnerable).
- The sixth slice removes the block. After that `startMiningBlock` still computes `getMiningSpeed` on the cake object it captured (finding 1): speed 1/0.5/30 = 0.0667, not instant, so the progress is set and the block is air.
- `getBaseDropCount` (92): 0; `getDropItem` (97): 0 (nothing is dropped, and `dropItems` draws nothing).
- Port: `cake_use` (`block_use.rs:13`) implements `eat` (`FoodLevel + 2`, saturation +0.4, metadata, removal); reuse it from `player_start_mining` (the signature must take the player).
- Needs the player: yes (food level, invulnerable).

### 93, 94 RepeaterBlock; 149, 150 ComparatorBlock (`DiodeBlock.java` base)
- `DiodeBlock.onBroken` (201-211), inherited:

```java
if (this.powered) {                      // the instance field: 94 / 150 only
    world.updateNeighbors(x + 1, y, z, this.id);
    world.updateNeighbors(x - 1, y, z, this.id);
    world.updateNeighbors(x, y, z + 1, this.id);
    world.updateNeighbors(x, y, z - 1, this.id);
    world.updateNeighbors(x, y - 1, z, this.id);
    world.updateNeighbors(x, y + 1, z, this.id);
}
super.onBroken(...);
```

  Order matters: each `updateNeighbors` runs six `neighborChanged` calls in the order -x, +x, -y, +y, -z, +z around that point (`World.updateNeighbors`, `World.java`). Port: `update_neighbors` (world.rs) uses the same six-neighbour order; the six calls here must be done in this exact order.
- Removal: `RepeaterBlock.onRemoved` (62-65): super, then `updateNeighbors(world,x,y,z)` (the diode's 3-arg version, facing based). `ComparatorBlock.onRemoved` (170-174): super, `removeBlockEntity`, `updateNeighbors`. Port: `repeater_on_removed` (`redstone.rs:1344`) and `comparator_on_removed` (`redstone.rs:1231`) ported.
- Drops: `RepeaterBlock.getDropItem` (42): REPEATER (356). `ComparatorBlock.getDropItem` (20): COMPARATOR (404). Base count 1: one `nextFloat` + three for the position. Port `drops.rs` `93|94 -> Item(356,0)`, `149|150 -> Item(404,0)` match.
- Material DECORATION (no tool): bare hand canMine; hardness 0: instant.
- Port: removal and drops ported; the `OVERRIDING` guard catches them only through `b.class.contains("Repeater"|"Comparator")`. The list entry `"DiodeBlock"` does not exist as a class (dead entry).
- Needs the player: no.

### 96 TrapdoorBlock (`TrapdoorBlock.java`)
- `startMining` (86-87): empty. No `beforeMinedByPlayer`, no `onBroken`, no `onRemoved`, no drop override: the trapdoor drops itself (96, meta 0), base 1 (`Item(96,0)` in `drops.rs`).
- `use` (90-107) and `neighborChanged` (111-) are ported (`trapdoor_use`, `redstone_io.rs:216`). Hardness 3.0, WOOD (no tool). Speed 1/3/30 = 0.0111.
- Needs the player: no. Remove the list entry: it is a no-op.

### 97 InfestedBlock (`InfestedBlock.java`)
- `onBroken` (20-30): `if (!isMultiplayer) { SilverfishEntity e = new SilverfishEntity(world); e.setPositionAndAngles(x + 0.5, y, z + 0.5, 0.0F, 0.0F); world.addEntity(e); e.animateSpawn(); } super.onBroken(...)`. Called after the removal, in `mineBlock`.
- `animateSpawn` (`living/mob/MobEntity.java:165`): 20 iterations of `nextGaussian` x3 and `nextFloat` x3 on the entity's `Entity.random` (`new Random()`, unseeded: not observable), plus `world.addParticle("explode", ...)` (server listener: no-op). So the only observable effects are the new entity (its network id, which the next entities use) and whatever the silverfish does afterwards.
- `getBaseDropCount` (32): 0, so `afterMinedByPlayer` (default) drops nothing. `getSilkTouchDrop` (49): stone / cobblestone / stone bricks by metadata (not reachable without enchantments).
- Material CLAY (no tool): bare canMine; hardness 0.75: speed 1/0.75/30 = 0.0444.
- Port: removal and drops ported (`drops.rs` `97 => Nothing`; `REMOVABLE` contains 97). Silverfish does not exist in the port (`grep -rln Silverfish crates/mc-core/src` finds only the stronghold structure). L.
- Needs the player: no.

### 106 VineBlock (`VineBlock.java`)
- `afterMinedByPlayer` (307-315): shears -> `incrementStat`, `dropItem(new ItemStack(VINE, 1, 0))`; else `super.afterMinedByPlayer` (fatigue, base count 0: nothing).
- `getDropItem` (297): 0; `getBaseDropCount` (302): 0. `neighborChanged` (163-169): no connections -> `dropItems` (nothing) + `removeBlock`. Port: `drops.rs` `106 => Nothing`.
- Material REPLACEABLE_PLANT (no tool): bare canMine; hardness 0.2: speed 1/0.2/30 = 0.1667.
- Needs the player: yes (shears; shears on a vine: `ShearsItem.mineBlock` damage 1, speed 1.0; `ShearsItem.java:16`).

### 122 DragonEggBlock (`DragonEggBlock.java`)
- `startMining` (57-): `tryTeleport`. `use` (51-) also calls it. `tryTeleport` (private): `if (world.getBlock(x,y,z) == id) for 1000 tries: tx = x + nextInt(16) - nextInt(16); ty = y + nextInt(8) - nextInt(8); tz = z + nextInt(16) - nextInt(16); if (air at (tx,ty,tz)) { if (!isMultiplayer) { world.setBlockWithMetadata(tx,ty,tz, id, world.getBlockMetadata(x,y,z), 2); world.removeBlock(x,y,z); } return; }`. Client particles are skipped on the server. Six draws per try, in this order (Java left-to-right operand order).
- Hardness 3.0, EGG material (no tool): speed 1/3/30 = 0.0111. The egg is removed from its position by the start itself, so the mining is cancelled the next tick (`tick()`: block 0 -> progress -1, `isMiningBlock = false`). Finishing at the old position does nothing.
- Drop: base 1, `getDropItem` default = the egg item 122, but the egg is never mined at its position (the block has moved), so the drop rule is unreachable except when all 1000 tries fail.
- Port: `dragon_egg_teleport` (`block_use.rs:129`) implements the tries exactly (order checked). Startmining uses it after the speed capture problem (finding 1).
- Needs the player: no.

### 132 TripwireBlock (`TripwireBlock.java`)
- `beforeMinedByPlayer` (89-96): `if (!isMultiplayer && held != null && held.id == SHEARS.id) world.setBlockMetadata(x,y,z, metadata | 8, 4);`. Flags 4 only: no neighbour update, no light. The `metadata` argument is the one read at the start of `mineBlock`, but the block's stored metadata is changed.
- The removal then calls `onRemoved` with the CURRENT metadata (`WorldChunk` line 354 reads the metadata at removal, `var9`), i.e. with bit 8 set: `updateTripwireHooks(world, x, y, z, metadata | 1)` (84-86). So the hooks see bit 8 for a shears-cut tripwire. The port's `tripwire_on_removed(old_meta)` reads the metadata at removal time too, so it is right if `beforeMined` runs first (finding 3).
- `getDropItem` (47): STRING (287). Base count 1: default `dropItems`. Shears on tripwire: `ShearsItem.mineBlock` damage 1 (list includes 132), speed 1.0 (`tool_table`: `(359,132,1.0,true)`), hardness 0: instant.
- `updateTripwireHooks` (99+): for each of two directions, up to 41 blocks along X/Z: finds a TRIPWIRE_HOOK with the opposite facing and calls `updateState(..., true, distance, metadata)`.
- Needs the player: yes (shears only).

### 144 SkullBlock (`SkullBlock.java`)
- `dropItems` (90-92): EMPTY override. No chance draws at all. Port: needs a `drop_rule` entry that is "Nothing with no draws" (none exists).
- `beforeMinedByPlayer` (94-101): `if (creative) { metadata |= 8; setBlockMetadata(x,y,z, metadata, 4); } super.beforeMinedByPlayer(...)`.
- `onRemoved` (104-119): `if (!isMultiplayer) { if ((metadata & 8) == 0) { ItemStack s = new ItemStack(SKULL(397), 1, getPickItemMetadata(world,x,y,z)); SkullBlockEntity e = (SkullBlockEntity) world.getBlockEntity(x,y,z); if (e.getType() == 3 && e.getExtraType() != null && e.getExtraType().length() > 0) { s.setNbt(new NbtCompound()); s.getNbt().putString("SkullOwner", e.getExtraType()); } dropItem(world,x,y,z,s); } super.onRemoved(...); }`. `getPickItemMetadata` (~80): the block entity's type (or super). The `(SkullBlockEntity)` cast is unchecked: a skull without a block entity would throw (ClassCastException on null is not raised; `getType()` on null is an NPE). Not reachable in the normal flow.
- `dropItem` = 3 draws (world.random) for the position.
- `getDropItem` (122): SKULL (397). `getDropItemMetadata` (85): metadata (not used by the override path).
- `onPlaced` (68-72) sets the metadata from the entity's yaw: placement, not mining.
- Port: `block_entity.rs:198,251` has `BlockEntity::Skull { skull_type, rotation, extra_type }`, so the type is there. Missing: 144 in REMOVABLE/PLACEABLE (`world.rs:89,105`), a `drop_rule` entry, and the item NBT (`SkullOwner`) on the dropped stack (the port's `ItemStack` has an `nbt` field, `mining.rs` uses `h.nbt`; the SkullOwner write needs `NbtCompound` support for a type-3 head).
- Hardness 1.0, DECORATION (no tool): bare canMine, speed 1/1/30 = 0.0333.
- Needs the player: creative only (beforeMined); no for survival.

### 26 BedBlock (done, not in OVERRIDING)
- `beforeMinedByPlayer` (197-206): creative only. Survival bed mining passes `props()` (BedBlock is not in the list). Port `beds.rs`. No change needed for survival; creative mining is globally ported-to-panic.

### Shears (`item/ShearsItem.java`)
- `mineBlock` (16-24): LEAVES (18), WEB (30), TALLGRASS (31), VINE (106), TRIPWIRE (132): `stack.takeDamageAndBreak(1, entity); return true;`. Any other block: `Item.mineBlock` (false). Port: `held_item_mine_block` (`mining.rs:~111`): `359 => if matches!(block, 18 | 30 | 31 | 106 | 132)`: matches.
- `getMiningSpeed` (32-38): LEAVES 15, WEB 15, WOOL 5, else super (1.0). Port `tool_table.rs` (359,18,15.0,false), (359,30,15.0,true), (359,35,5.0,false), (359,55,1.0,true), (359,132,1.0,true). Matches (the `canMine` flag is from `canMineBlock`, which for shears is WEB, REDSTONE_WIRE, TRIPWIRE).

## 3. Where the port is already partly there (grep summary)

- Removal callbacks (`world.rs:1270-1345`, `set_block_in_chunk`): leaves/log `onRemoved`, chest/furnace/dispenser/hopper/note/mob spawner block entities (`block_entities.rs`), rail, wire, tripwire, tripwire hook, lever, plates, comparator, repeater, piston head, moving block, buttons (`redstone_io.rs:194`). Missing for the blocks in this brief: 144 (skull) and any `beforeRemoved` (none exist).
- Drops (`drops.rs`): present for 18, 31, 32, 34, 64, 71, 73, 74, 78, 79, 92, 93, 94, 96, 97, 106, 132, 149, 150, 53, 67, 108-156 stairs etc. Missing: 25 (note), 46 (TNT), 122 (egg; unreachable), 144 (skull; empty `dropItems`).
- Teleport and use: `dragon_egg_teleport` (`block_use.rs:129`), `cake_use` (`block_use.rs:13`), `note_use` / `note_play` (`redstone_io.rs:446,466`), `door_use`, `trapdoor_use`, `door_neighbor_changed` (`village_blocks.rs:42`), `tnt_ignite` (`explosion.rs:76`, see finding 2), `tripwire_on_removed`, `hook_on_removed` (`redstone.rs:503,582`).
- Mining path: `mining.rs` `props()` (line 35) panics for `OVERRIDING` (line 12) and for classes containing `Repeater` or `Comparator`. `player_start_mining` (158), `player_mine_block` (164, removal only: no beforeMined/onBroken), `player_after_mined` (174: always `exhaustion += 0.025`, then `drop_items`). Server: `interact.rs:212` (start), `266` (finish), `297` (`try_mine_block`).

## 4. Guard list audit (`mining.rs:12-33`)

- Entries that match a real class: CakeBlock, DeadBushBlock, DoorBlock, DragonEggBlock, IceBlock, InfestedBlock, LeavesBlock, NoteBlock, PistonHeadBlock, RedstoneOreBlock, SkullBlock, SnowLayerBlock, StairsBlock, TallPlantBlock, TntBlock, TrapdoorBlock, TripwireBlock, VineBlock (18 entries).
- Dead entries: `ButtonBlock` (real: `StoneButtonBlock`, `WoodenButtonBlock`), `DiodeBlock` (real: `RepeaterBlock`, `ComparatorBlock`, guarded by the `contains` test instead).
- Missing but harmless: `StoneButtonBlock`, `WoodenButtonBlock` (no-op startMining); `BedBlock` (survival-only, correct).
- Once the S rows are implemented, the guard keeps the entries that still need a hook: 18 (shears branch), 25, 31, 32, 46, 73, 74, 78, 79, 92, 93, 94, 97, 106, 122, 132, 144, 149, 150. Stairs (53, 67, ...), 64, 71, 34 and 96 only delegate to no-ops (or to creative-only code), so they can come off the list.

## 5. Oracle scenario (a suggested `ScenarioMining.java`, suite `worldmining`)

Style: `oracle/java/server-src/oracle/ScenarioBlocks2.java` (`put`/`fill` recorded as `put i:x i:y i:z i:id i:meta` / `fill`, `before(c)` sets the stage at `c.i == 2`, `standStill`, inventory and food set at the same tick in the test). Mining is driven with `PlayerProbe.hand(action, x, y, z, face)` queued through `PlayerProbe.queue(c.conn, c.lines, c.i, ...)`: action 0 = start (`startMiningBlock`), 2 = finish (`finishMiningBlock`), 1 = abort (`stopMiningBlock`). Survival only (creative panics). Suite file: `oracle/suites/worldmining.json` with `"mode": "players 480 mining"` (N ticks; confirm the N semantics in `PlayerProbe.run`).

Finish ticks: a block with speed s (per the formula in section 1) breaks at the finish tick `E` after the start, where `E` is the smallest integer with `(E+1)*s >= 0.7` (float). Where the product is within 0.01 of 0.7 the plan adds 1 tick (noted). Instant blocks (s >= 1) break on the start itself and need no finish.

Inventory set at tick 2: slot 0 shears (359), slot 1 iron pickaxe (257), slot 2 iron shovel (256), slot 5 empty; food 12.

Layout (player at px, py, pz; the stage is cleared as in ScenarioBlocks2 with a stone floor at py-1; tall grass needs grass, dirt or farmland under it (`PlantBlock.java:27-29`), dead bush needs sand; the vine needs a solid block on the face its metadata names (check `hasConnections`); trapdoor and stairs need their support; doors need the solid block under the lower half):
- Row A (z+2, py): x-4 leaves 18 m0; x-3 tall grass 31 m1 (grass, dirt or farmland floor: `PlantBlock.canBePlacedOn`); x-2 vine 106 (stone wall at z+1); x-1 tripwire 132 m0; x0 leaves 18 m1; x+1 tall grass 31 m2 (same floor rule); x+2 dead bush 32 (sand floor); x+3 tripwire 132 m0; x+4 cake 92 m0.
- Row B (z+3, py): x-4 TNT 46 m0; x-3 TNT 46 m1; x-2 snow layer 78 m0; x-1 snow layer 78 m2; x0 ice 79 (stone below); x+1 ice 79 at py+1 with AIR at py below; x+2 note block 25 m0; x+3 repeater 93 m1; x+4 repeater 94 m1.
- Row C (z+4, py): x-4 comparator 149 m1; x-3 comparator 150 m1; x-2 stone stairs 67 m0; x-1 oak stairs 53 m0; x0 trapdoor 96 m0 (support for its facing); x+1 iron door 71 lower m0 at py + upper m8 at py+1; x+2 wood door 64 lower m0 at py + upper m8 at py+1; x+3 redstone ore 73; x+4 redstone ore 74.
- Row D (z+5): x-1 piston base 33 m9 at py-1 (extended, facing up) with piston head 34 m1 at py (put the base first); x+1 skull 144 m1 (block entity type 0); x+2 infested stone 97 m0; x+3 dragon egg 122 m0.

Tick plan (start = action 0, finish = 2, abort = 1; the list gives the held slot where it changes):

1. t=2: setup (`put`/`fill` lines, inventory, food 12, `standStill`).
2. t=10: select slot 0 (shears).
3. t=12: start leaves x-4 (instant, shears 2.5). Expect: leaves drop path (shears), stat, no fatigue, shears -1.
4. t=14: start tall grass x-3 (instant, shears). Expect: TALLGRASS m1 drop, shears -1, no fatigue.
5. t=16: start vine x-2 (shears, s = 0.1667, E = 4). finish t=20. Expect: vine item, no fatigue.
6. t=22: start tripwire x-1 (shears, instant). Expect: beforeMined sets bit 8 (flags 4), hook update with bit 8, string drop, shears -1.
7. t=24: select slot 5 (empty hand).
8. t=26: start leaves x0 m1 (bare, s = 0.1667, E = 4). finish t=30. Expect: sapling/apple draws, fatigue 0.025, exhaustion.
9. t=32: start tall grass x+1 (bare, instant). Expect: count draw, chance, seeds 1/8.
10. t=34: start dead bush x+2 (bare, instant). Expect: one chance draw, nothing.
11. t=36: start tripwire x+3 (bare, instant). Expect: string, no bit-8 change.
12. t=40: start TNT x-4 m0 (instant). Expect: TNT item, no ignite.
13. t=42: start TNT x-3 m1 (instant). Expect: primed TNT (5-arg constructor: Math.random draw, velocity), `random.fuse` sound, TNT item.
14. t=44: start snow layer x-2 (bare: canMine false, s = 0.1, E = 7). finish t=51. Expect: no drop, no stat, no fatigue.
15. t=54: select slot 2 (iron shovel). start snow layer x-1 m2 (shovel, instant, s = 2.0). Expect: one SNOWBALL stack of 3 (`dropItem`, 3 draws), stat, no fatigue; shovel -1.
16. t=56: select slot 5. start ice x0 (bare, s = 0.0667, E = 10). finish t=66. Expect: ice removed, flowing water at the position (stone below).
17. t=68: start ice x+1 (at py+1, air below) (bare, E = 10). finish t=78. Expect: no water, fatigue.
18. t=80: start note block x+2 (bare: startMining plays the note), abort t=81 (the note is not removed), start t=82, finish t=98 (E = 16, s = 0.0417). Expect: two note plays (block event 25 each), removal, note item 25.
19. t=100: select slot 1 (iron pickaxe). start stone stairs x-2 (pickaxe, s = 0.1, E = 7). finish t=107. Expect: stairs drop (67), fatigue.
20. t=110: select slot 5. start oak stairs x-1 (bare, s = 0.0167, E = 42). finish t=152. Expect: stairs drop (53).
21. t=154: select slot 1 (iron pickaxe). start iron door x+1 LOWER (lower mined first; pickaxe on iron, s = 0.04, E = 17). finish t=171. Expect: lower removed, the upper half removed by the neighbour update, one 330 drop from the lower half's metadata.
22. t=174: start redstone ore x+3 (73, pickaxe, s = 0.0667, E = 10). finish t=184. Expect: 18 draws on start, light to 74, then 4-5 redstone (331), 1-5 XP.
23. t=186: start redstone ore x+4 (74, pickaxe, E = 10). finish t=196. Expect: no light change, drops as above.
24. t=198: select slot 5. start wood door x+2 UPPER (bare, s = 0.0111, E = 63). finish t=261. Expect: upper removed, the lower half removed by the neighbour update, one 324 drop from the lower's metadata; upper draws one chance and gives nothing.
25. t=263: start trapdoor x0 (bare, s = 0.0111, E = 63). finish t=326. Expect: trapdoor item 96.
26. t=328: start piston head x-1 (bare, s = 0.0667, E = 10). finish t=338. Expect: base piston (33) dropped and removed (dropItems with the extended base's metadata), head removed.
27. t=340: start skull x+1 (bare, s = 0.0333, E = 21). finish t=362. Expect: skull item 397 (type 0), 3 draws, nothing from dropItems.
28. t=364: start infested stone x+2 (bare, s = 0.0444, E = 15). finish t=380. Expect: silverfish spawned (NOT ported: this step panics until the Silverfish entity exists; keep it last in its row or drop it from the first port run).
29. t=382: start dragon egg x+3 (bare, starts the teleport). abort t=383. Expect: egg moved (the teleport draws), no drop, no finish effect.
30. t=386: start repeater x+3 (row B, m1 unpowered, instant). Expect: REPEATER drop (356), no onBroken.
31. t=388: start repeater x+4 (row B, m1 powered 94, instant). Expect: six updateNeighbors in the order of section 2, REPEATER drop.
32. t=390: start comparator x-4 (row C, 149, instant). Expect: COMPARATOR drop (404), no onBroken.
33. t=392: start comparator x-3 (row C, 150 powered, instant). Expect: six updateNeighbors, COMPARATOR drop.
34. t=394: start cake x+4 (row A, bare hand: eats). Abort t=395. start t=396, abort t=397, start t=398, abort t=399, start t=400, abort t=401 (four slices, food 12 to 20).
35. t=402: `setFood 0`.
36. t=404: start cake (fifth slice), abort t=405. start t=406, abort t=407 (sixth slice removes the cake; the captured speed is still the cake's: finding 1).
37. t=408: start cake (nothing: air) and abort t=409 (the port today panics here: expected).

Total: about 410 ticks; `players 420 mining` gives room. Creative mode is not covered; silk touch and fortune are not covered (no enchantments in the port).

Notes for the test:
- Record the drops with `dropped` lines (as ScenarioBlocks2 uses `put`/`fill` for the set-up).
- Steps 28 and 37 are expected to panic in the port until the Silverfish entity and finding 1 are fixed; the oracle can still record them.
- The redstone ore lit state reverts through random ticks (`random_ticks.rs:135`), so the step 23 start may or may not find an unlit ore; the oracle is the truth.

## 6. Divergences seen while reading (NOT fixed; verify with the oracle before acting)

1. `start_mining_block` (`crates/mc-server/src/interact.rs:212-230`) calls `world.player_start_mining(x,y,z)` and then `world.player_mining_speed(p,x,y,z)`, which re-reads the block (`mining.rs:64`, `props(self.get_block(x,y,z))`). Vanilla computes the speed on the block captured before `startMining` (`var6`, `ServerPlayerInteractionManager.java:106`). For the cake (sixth slice) and the dragon egg (teleport) the block is air afterwards, so `props(0)` panics ("a registered block"; `block::by_id(0)` is None). Fix shape: pass the captured id into the speed function (the server function is `interact.rs:212`, the speed is `mining.rs:64`). Also `finishMiningBlock` reads the current block, which matches vanilla.
2. `tnt_ignite` (`explosion.rs:76`) and `tnt_on_exploded` (`explosion.rs:63`) use `PrimedTntEntity::new(x,y,z)` (`entity.rs:439`), which sets only `velocity_y = 0.2`. The vanilla constructor used by `TntBlock.ignite` and `TntBlock.onExploded` (`PrimedTntEntity.java:18-30`) draws `Math.random()` once and sets X/Z velocity `-sin(a)*0.02` and `-cos(a)*0.02`. So a primed TNT from mining, a redstone signal, fire, a hopper or an explosion chain would not drift the way vanilla does, and the static generator is one draw short. Looks like a real divergence; check against the oracle (the existing TNT suite may not record motion).
3. `try_mine_block` (`interact.rs:297`) and `player_mine_block` (`mining.rs:164`) do not call `beforeMinedByPlayer` or `onBroken`. Needed for tripwire + shears (beforeMined before removal), TNT meta 1 (onBroken after removal), infested (onBroken), repeater/comparator 94/150 (onBroken), skull creative (beforeMined). Required order: `doEvent 2001` -> beforeMined(meta read first) -> removeBlock -> onBroken(meta read first) -> held item `mineBlock` -> `afterMinedByPlayer`.
4. `player_after_mined` (`mining.rs:174`) always adds `0.025` fatigue. Vanilla does not for the shears branches (leaves 18, tallgrass 31, deadbush 32, vine 106) or for the snow layer (78). Ice (79) does add it. Needs the branch when implemented.
5. `drop_item` (`drops.rs:187`) creates one item with `count = 1`. The snow layer's `ItemStack(SNOWBALL, (meta & 7) + 1, 0)` needs a count parameter (one entity, a stack).
6. Drop-rule gaps (`drops.rs:56`): 25 (note block), 46 (TNT), 122 (egg, unreachable), 144 (skull: `dropItems` is empty, so the rule must be "no item, no draws").
7. `REMOVABLE` / `PLACEABLE` (`world.rs:89,105`) lack 144. Removing or placing a skull panics.
8. The `OVERRIDING` list (`mining.rs:12`) has two names that match no class (`ButtonBlock`, `DiodeBlock`) and misses the two button classes (harmless). Trapdoor (96) and stairs (53, 67, ...) only delegate to no-ops, so they can come off the list once the no-op hooks are written.
9. `TripwireBlock` shears: vanilla writes bit 8 with flags 4 BEFORE the removal, and the removal's hook update uses that metadata. The port's `tripwire_on_removed` reads the metadata at removal, so it stays correct once finding 3 is done; do not read the metadata before `beforeMined`.
10. `PlayerProbe` hand actions: 0 start, 1 stop (abort), 2 finish. The port's `handle_hand_action` (interact.rs) covers 0-2 as well.

## 7. The three hardest blocks

1. **Infested stone (97)**: `onBroken` spawns a `SilverfishEntity`, a mob the port does not have (no class, no AI, no `animateSpawn` path). Its network id and its later behaviour are observable, so a stub is not faithful; the mob system has to come first. Everything else in the row (drops `Nothing`, removal, the silk table) is small.
2. **Skull (144)**: the drop depends on the block entity's type (`getPickItemMetadata`) and, for type 3, writes `SkullOwner` into the dropped stack's NBT. It is not in REMOVABLE, PLACEABLE or `drop_rule`, and `dropItems` is an empty override that must still draw nothing. The creative `beforeMined` adds a flags-4 metadata write. Needs block-entity type plumbing and NBT on a dropped stack.
3. **Dragon egg (122) and cake (92)**: both change the block inside `startMining`, and vanilla keeps reading the speed from the block it captured before the hook ran (finding 1). The port reads the air afterwards and panics. The egg's teleport has 1000 tries of six `World.random` draws each, so the RNG order must match exactly; the existing `dragon_egg_teleport` looks right, but the start path is the hard part.

Honourable mention: the TNT velocity (finding 2) is small in code but affects every primed TNT the port spawns.
