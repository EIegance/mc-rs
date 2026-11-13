# Parity reading audit: item use and item data (2026-11-11, read-only)

Scope: the Rust server (`crates/mc-server/src/interact.rs`, `menu_net.rs`, `crates/mc-net/src/lib.rs`,
`crates/mc-core/src/world/` item files, `item.rs`, `chunk.rs`) against `reference/src/server` (1.6.4), every extension
off. No cargo, no oracle run: every item below needs a probe before any fix (parity lane, `docs/ref/PARITY.md`).

Crash containment, for reading the table: a panic inside one connection's packet handler is contained and kicks that
player with "Internal server error" (`crash.rs`, `handler.rs::with_player`), like vanilla's `ConnectionListener.tick`.
A panic in the world tick crashes the server. A "crash path" below therefore means: Rust panics or kicks where 1.6.4
does not, or the other way round.

## Coverage found (oracle suites `oracle/suites/world*.json`)
- Covered: `buckets`, `useitems`, `bow`, `bowench`, `pvpbow*`, `fishing`, `fishing2`, `lead`, `leader`, `maps`,
  `mapframe`, `b4cmap`, `b4qmap*`, `viewdistmap*` (maps at view-distance 3), `book`, `eggnamed`, `eggdisp`, `eggmenu`,
  `caveegg`, `eggbaby`, `armortag`, `itemmenu`, `silverfish`.
- Thin or none: creative-mode use of items that consume themselves in `startUsing` (armour); filled maps without
  `map_N` data far from the origin; malformed item NBT from a creative client (custom potion effects, `ench`,
  `display`, `RepairCost` of the wrong type); a bow released after it left its slot.

## Ranked suspected mismatches (crash paths first)

| # | Rust | Java | What differs | How a player notices | Confidence | Probe |
|---|------|------|--------------|----------------------|------------|-------|
| 1 | `world/maps.rs:630` `map_paint` | `FilledMapItem.update` (`world.getChunk(x, z)`, then `!isEmpty()`) | Vanilla's `getChunk` loads or generates any chunk the map covers. Rust asserts the chunk is loaded ("a map over an unloaded chunk is not ported"). A held map at scale 0 reads up to 129 blocks along z (`var18` starts at `var10 - var11 - 1`, before the circle test), so it needs chunk radius 9. At scale 4 the reach is 159 blocks, so it needs radius 10. Below that radius, or for a chunk the Rust server has not loaded yet (a teleport, a chunk-border crossing before the chunk map updates), Rust panics in the player tick. Vanilla also keeps the chunks the map loaded. `oracle_viewdist.rs` passes at view-distance 3. It may pass only because the harness mirrors the oracle's chunk loads, so check it. | Kicked ("Internal server error") while holding a map with `view-distance` 8 or lower, or right after a teleport. If the player tick runs outside a packet handler, the whole server crashes. | medium (the code is certain; it is unknown whether production ever reaches it) | Rust-only first: a dedicated Rust server at `view-distance=3`, a player with a scale-0 map and a scale-4 map selected, walking 200 blocks and `/tp` 1000 blocks. Then oracle: the `loadmap` scenario with `lchunks` recorded on the Rust side without the harness pre-loading chunks. |
| 2 | `world/mining.rs:285` `player_equip_armor` (called from `interact.rs:679`) | `ArmorItem.startUsing` (`stack.size = 0`), then `ServerPlayerInteractionManager.useItem` | In creative mode vanilla gives back the old size (`var6.size = var4`). A creative player who right-clicks armour into an empty armour slot keeps it in hand, and the armour slot gets a copy. Rust always clears the hand slot (`items[sel] = None`) and has no creative restore. Every other `startUsing` port does the restore (`creative_use_item_restore`). | In creative, right-click armour: vanilla equips it and the hotbar still holds it. Rust equips it and the hotbar slot empties (after the menu resend). | high | Extend `armortag` or `useitems`: a creative player right-clicks iron and leather helmets, chestplates and boots (main hand, armour slot empty, then full). Record the inventory and `estate` every tick. |
| 3 | `world/maps.rs:349` `map_saved_data` (centre Z) | `FilledMapItem.getSavedMapData`: `centerZ = Math.round(world.getData().getSpawnZ() / var5) * var5` | Vanilla divides two ints for Z (truncation toward zero), then rounds. X uses a float division. Rust uses float division and rounding for both. When `|spawnZ| mod 1024 >= 512` (scale 3, 1024 blocks) a new map's centre Z is off by 1024. Vanilla's centre comes from `trunc(spawnZ / 1024)`, Rust's from `round(...)`. This applies to `FILLED_MAP` stacks whose `map_N` data does not exist (`/give` of map damage N, a missing data file, `map_is_scaling` crafted from a map without data). | A `/give`n filled map in a world whose spawn Z is 512..1023 (or -1023..-512) shows a different area. The map packet bytes differ. | high | A world with `/setworldspawn 0 64 700` (and a variant with -700), `/give` map 358 with damage 40 (no data), hold it 100 ticks. Compare the MapData packets and the saved `map_40.dat` `zCenter`. |
| 4 | `world/projectiles.rs:1258` `player_stop_using_item` | `PlayerEntity.stopUsingItem` (`this.itemInUse.stopUsing(...)` on the stack object) | Rust tracks the item in use as a slot index. If the slot emptied before the release packet (Q drops the drawn bow, or a click picks it up, in the same client tick as the release, before the next movement packet runs the player tick), Rust panics ("releasing an item that left its slot"). Vanilla shoots from the stack object wherever it is now: an arrow, wear on the dropped bow, an arrow taken. If another item was moved into the slot, Rust releases that item instead (a different bow, or nothing for food). | A rare kick when dropping a drawn bow at the moment of release. Otherwise a missing arrow or wear on the wrong bow. | medium-low | Bot script: draw a bow 25 ticks, then in one tick send action 4 (drop) and action 5 (release). A variant sends a hotbar-swap click instead of the drop. |
| 5 | `world/potions.rs:20` `potion_effects_of`, `effects.rs:280` `add_effect` | `LivingEntity.addStatusEffect` -> `onStatusEffectApplied` -> `StatusEffect.BY_ID[id].onApplied` | A creative-sent potion with `CustomPotionEffects` `Id` outside 1..23: vanilla puts it in the map, then throws a NullPointerException or ArrayIndexOutOfBoundsException at once, inside `finishUsingItem`. So the stack is not decremented, no bottle is given and the item in use is not cleared, and the player is kicked. Rust stores the effect and finishes the drink. Its first effect tick then asserts (`effects.rs:41` `should_apply`). Splash potions hit mobs in the world tick, so both crash the server there (equal). | A drunk potion: vanilla kicks with the potion kept. Rust kicks a tick later with the potion gone and a bottle given. The difference is in the saved player file. | low-medium | `useitems` variant: a creative `CreativeMenuSlot` potion with `CustomPotionEffects:[{Id:50,...}]`, drink it. Compare the kick tick and the saved inventory. |
| 6 | `world/monsters.rs:121` `ench_entries` / `ench_level` | `EnchantmentHelper.getLevel` | Vanilla returns at the first matching `id` and never reads the later entries. Rust parses the whole list first and panics on any malformed entry, even one after the match. Vanilla also throws (ClassCastException) when `ench` is not a list. Rust treats that as no enchantments. | Only with creative-made NBT (`ench:[{id:34,lvl:3},"x"]`): vanilla works, Rust kicks. With `ench:"x"`: vanilla kicks on use, Rust works. | low | `armortag` variant with these two stacks: mine with them, take damage. |
| 7 | `anvil.rs:66/76/81`, `spawn_eggs.rs:17`, `vehicles.rs:1420` (`get_int` / `get_compound` returning None) | `NbtCompound.getInt` / `getCompound` throw `CrashException` on a wrong tag type | Rust is lenient where vanilla throws. A `RepairCost` that is not an int counts as 0. A `display` that is not a compound means no custom name. Vanilla kicks on the anvil, the name tag, the spawn egg or the cart. | Creative-made NBT only: vanilla kicks, Rust carries on. | low (known pattern; it may be wanted) | Not worth a probe. List it under "vanilla crashes we do not copy" if that is accepted. |
| 8 | `nbt.rs:53` `NET_MAX_BYTES` 2 MiB / `NET_MAX_DEPTH` 64 (`mc-net/src/lib.rs:209`) | `Packet.readCompound` -> `NbtIo.read` (no size tracker in 1.6.4) | This is intentional hardening (`robustness-audit-fixes.md`). A gzip item tag that decodes to more than 2 MiB or nests deeper than 64 levels is rejected. Vanilla accepts it, or dies with OutOfMemory or StackOverflow. | Never in regular play (a 50-page book is far below the limit). | n/a (decided) | none |

## Read and found matching (probe ideas only where coverage is thin)
- Packets: `Packet.readItem` / `writeItem` / `readCompound` (`mc-net/src/lib.rs:203-311`): a negative damage clamps to
  0, a negative length is a null tag, the short length of the written tag wraps, an unregistered id throws on write.
  `handleCreativeMenuSlot` (`menu_net.rs:300`): slot 1..44, id 0..31999 and registered, 0 < size <= 64, a drop slot
  < 0 with the cooldown of 20 out of 200 and `resetAge`. `MC|BEdit` / `MC|BSign` (`menu_net.rs:1014`): `isValid` (pages
  a list of strings <= 256, title <= 16 plus an author), the id checks (an edit needs the payload and held stack both to
  be book and quill; a signature needs a written book in the payload and a book and quill in hand), every exception
  swallowed. The sign update (`signs.rs:82`): editable and editor check, 15 characters, the `!?` replacement,
  `markDirty`, `notifyBlockChanged`.
- `ItemStack.fromNbt` (`chunk.rs:1594`): short id, byte Count (negative kept), Damage clamped, `tag` named "tag", an
  unregistered id gives null.
- `handlePlayerUse` / `useItem` / `useBlock` (`interact.rs:552`): the face 255 dispatch covers every `startUsing` of
  1.6.4. Also: the build-height check, the 64-block distance and `teleported` checks, spawn protection, sneaking with an
  item skipping `Block.use`, the creative damage and size restore after `useOn`, the stats, the two block updates, and
  the cooldown sync limited to items whose `getUseDuration` is 0 (food, bow, swords, milk, every potion).
- `BlockItem.useOn` and friends (`mining.rs:1828`): snow-layer, vine, tall-grass and dead-bush handling, y == 255 with
  a solid block, `canPlace`, `getPlacementMetadata` (only `faceY` is used by 1.6.4's blocks), `onPlaced` and the
  tripwire hook's `onPlaced(meta)`, the place sound, `SlabItem` merge and `combineSlabs`, `SnowLayerItem`,
  `PlaceableItem` (canPlace with a null entity), `RedstoneItem` (snow layer of any height), `SeedItem` (and
  `SeedFoodItem`, nether wart), every block id below 256 placeable (`PLACEABLE_ITEMS`).
- `DoorItem` (yaw formula, hinge rule, canBePlaced y < 255), `BedItem`, `SignItem` (wall versus standing, editor),
  `SkullItem` (rotation, SkullOwner, wither check), `MusicDiscItem` plus `JukeboxBlock.setRecord` (copy before the
  decrement), `MinecartItem` (float +0.5F, custom name).
- `BucketItem.startUsing` / `place` (`tools.rs:122`): a still source only, `canModify`, creative keeps the stack, the
  `--size` and `addItem` / drop path, the Nether: `random.fizz` from `World.random` plus 24 `Math.random` draws, the
  non-solid block broken with drops. `GlassBottleItem` (decrement even in creative, restored by `useItem`),
  `LilyPadItem`, `BoatItem`, `CarrotOnAStickItem`.
- `FlintAndSteelItem` / `FireChargeItem` (`Item.random` pitch, wear after the fire), `HoeItem` (step sound before the
  multiplayer return), `TntBlock.use`.
- `DyeItem.useOn` / `fertilize` (`hoppers.rs:671`): sapling 0.45 and mushroom 0.4 from `World.random` with the decrement
  even in creative, stems and crops (`nextInt(4) + 2`), cocoa stage, the grass loop on the static `Item.random` (128
  tries, `i / 16` hops), cocoa beans on a jungle log.
- `SpawnEggItem` (`spawn_eggs.rs`): the egg table, the fence +0.5, the water use at the block corner, the
  yaw from `World.random`, `initialize(null)`, the ambient sound, the custom name after `addEntity`. `NameTagItem` and
  `DyeItem.interact` (creative uses a copy). `SaddleItem` (combat.rs).
- `LeadItem` and `LeadKnotEntity` (`leash.rs:211-290`): render type 11, the 7-block box from the integer corner, the
  knot made at the first mob, knot interact and creative release.
- `EnderEyeItem.useOn` (`the_end.rs:29`, 32 `Item.random` draws, ring check, portal fill) and `startUsing` (frame
  look-through, stronghold target, `nextInt(5)` drop roll, sound, event 1002, creative keeps it). Snowball, egg, pearl
  (none in creative) and bottle o' enchanting.
- `EmptyMapItem` (`maps.rs:392`, `Math.round(double)` to a long), `FilledMapItem.onResult` (scale capped at 4),
  `update` (the whole colour algorithm, no-sky hash, water shading, dirty columns), `tickHolder` (the skip-next
  removal quirk, `contains` by id and damage over armour plus main).
- `FishingRodItem` / bobber: the cast sound on `Item.random`, `retrieve` (pull 0.1 plus `sqrt(d) * 0.08`, the fish with
  its velocity, the stat, `nextInt(6) + 1` xp, wear 3 / 1 / 2 with in-ground last, wear 0 still able to break an
  over-damaged rod), the bite roll 500 / 300 in rain, `nextInt(30) + 10`.
- `BowItem.stopUsing` (power curve, < 0.1 return, crit, Power `+ lvl * 0.5 + 0.5`, Punch, Flame 100 s, wear before the
  sound, Infinity and creative pickup 2, `removeOne` from the main inventory).
- `FoodItem.finishUsing` (decrement even in creative, the hunger, `random.burp` to everyone, the effect roll),
  `GoldenAppleItem` (absorption always, damage > 0 means the four effects without the roll), `StewItem` (a new bowl),
  `MilkBucketItem` (decrement outside creative, clear, bucket), `PotionItem.finishUsing` (bottle on `addItem` with
  the result ignored), `onConsumeItem` particle draws.
- `ItemStack.takeDamageAndBreak` / `takeDamage` (`mining.rs:191`): creative skip, Unbreaking `nextInt(level + 1) > 0`
  with the armour 0.6 roll first on the holder's Random, `onBrokenItem` draws, the size and damage reset, a broken bow
  clearing the hand. Tools 1, swords 2, shears only on their five blocks.
