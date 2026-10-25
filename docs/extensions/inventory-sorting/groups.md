# Inventory sorting: grouping and order

Data: `groups.csv` (one row per item stack kind). Check: `python -I tools/scripts/check_sort_groups.py`.
Sort key for a stack: `(group position below, order_in_group, meta)`. Groups are listed in display order.

Sources: the registered Item.BY_ID set and names (`crates/mc-core/src/item_display_names.rs`, 333 ids; same ids as
`item_table.rs`), metadata variants (the `Names::Sub` entries, first-occurrence rule), crafting outputs
(`recipe_table.rs`), smelting (`world/redstone.rs`), dungeon / mineshaft / village / temple / stronghold / fortress loot
(`structure/*.rs`, `item_table.rs` DUNGEON_LOOT), mob drops (`world/mobs.rs`), villager trades (`world/trade.rs`),
potion effect lists (`potion.rs`, ported `PotionHelper`), armour and tool tiers (reference `ArmorItem.Tier`, `Item.Tier`),
spawn eggs (reference `Entities.registerWithSpawnEgg`). Nothing here changes vanilla behaviour: it is a display order only.

## Group order

1. `building: natural`
2. `building: stone`
3. `wood`
4. `building: crafted`
5. `colourful blocks`
6. `dyes`
7. `light and glass`
8. `ores and metals`
9. `plants and farming`
10. `redstone`
11. `transport`
12. `tools`
13. `weapons`
14. `armour`
15. `food`
16. `brewing`
17. `mob drops`
18. `materials`
19. `decoration`
20. `storage and utility`
21. `music`
22. `misc`
23. `creative only`

## Ordering rules

- Metadata: `*` means all metas sort together (one name in the registry, or a meta with no visible variant). Explicit metas
  are the distinct-name metas of the registry (a meta that repeats an earlier name is an alias, not a variant).
- Wood: wood type first (oak, spruce, birch, jungle), inside a type log, planks, slab, stairs, then fences, gates, doors,
  trapdoor, plates, buttons, sign. Saplings and leaves sit in `plants and farming` under the same type.
- Block, slab, stairs: a material's block comes first, then its slab, then its stairs, then walls and fences.
- Ore, item, block: ore, then the nugget or gem or dust, then the ingot, then the block (coal: ore, coal, charcoal,
  block; gold: ore, nugget, ingot, block).
- Colour: the wheel is white, light gray, gray, black, brown, red, orange, yellow, lime, green, cyan, light blue, blue,
  purple, magenta, pink. Dyes and wool, carpet and stained clay all use it. Colourful blocks are colour-major (all white
  things, then all light gray things, ...) so one colour is one visual run; dyes are in the same order.
- Tools: by tool type (pickaxe, axe, shovel, hoe, shears, flint and steel, fishing rod, buckets, navigation), then tier.
- Tier order: wooden, golden, stone, iron, diamond. Harvest level (wood 0, gold 0, stone 1, iron 2, diamond 3) is the
  primary key; the tie between wood and gold (both level 0) goes to durability (wood 59 uses, gold 32). Gold is fast
  (mining speed 12) but weak and breaks fast, so it sits with wood, before stone. The same order applies to swords, hoes.
- Armour: by slot (helmet, chestplate, leggings, boots), then material by total protection points: leather 7, gold 11,
  chain 12, iron 15, diamond 20 (chain and iron have equal durability, so protection breaks the tie). Horse armour: gold,
  iron, diamond (the same material order).
- Food: raw before cooked within each meat (beef, pork, chicken, fish). Rotten flesh follows the meats (no cooked pair).
  Then bread, potatoes, carrots, apples, melon and pumpkin, sweets, soups and drinks.
- Potions: by effect family, then effect, then drinkable before splash, then level (I, II, extended). Families in pairs:
  speed/slowness, strength/weakness, instant health/instant damage, regeneration/poison, fire resistance,
  night vision/invisibility. Base potions (water bottle, awkward, thick, no-effect metas) come first.
- Music discs: by vanilla item id (13, cat, blocks, chirp, far, mall, mellohi, stal, strad, ward, 11, wait).
- Spawn eggs: hostile mobs, then passive, each in vanilla entity id order.

## Groups

1. **building: natural**: dirt, grass, mycelium; sand, gravel, clay block; netherrack, soul sand, end stone,
   obsidian; snow block, snow layer, ice, cobweb. Natural terrain blocks a player carries for building.
2. **building: stone**: stone and cobblestone families (block, slab, stairs, wall, mossy), stone bricks (4 variants with
   slab and stairs), sandstone (3 variants, slab, stairs). Infested (silverfish) blocks are creative only.
3. **wood**: every wood type in one run per type: logs, planks, slab, stairs, fences, gate, door, trapdoor, plate, button,
   sign. The legacy stone-slab id 44 meta 2 is an oak plank slab, so it is oak here. Wood sticks and bowls are materials.
4. **building: crafted**: bricks (block, slab, stairs), nether brick (block, slab, stairs, fence), bookshelf.
5. **colourful blocks**: wool, carpet, stained clay for each colour in wheel order; hardened clay (uncoloured) last.
6. **dyes**: the 16 dye metas in wheel order. Bone meal is white, ink sac black, cocoa beans brown, lapis lazuli blue.
7. **light and glass**: glass, glass pane, iron bars; glowstone dust next to the glowstone block; torch, jack o'lantern.
8. **ores and metals**: per material, ore then item then block. Coal (charcoal sits after coal), iron (iron door at the end:
   an iron-made item), gold (nugget before ingot), diamond, emerald, lapis (the lapis lazuli item is a dye), nether quartz
   (ore, item, block, pillar and chiseled blocks, slab, stairs).
9. **plants and farming**: saplings and leaves per tree type; tall grass, fern, shrub, dead bush; flowers; mushrooms
   (silk-touch mushroom blocks too); vines, lily pad; cactus, sugar canes; wheat and seeds; hay, pumpkin, melon block.
10. **redstone**: redstone ore, dust, block; power sources (lever, buttons, plates, tripwire hook); circuits (torch,
    repeater, comparator, daylight sensor); pistons; item movers (dispenser, dropper, hopper); redstone lamp; TNT.
11. **transport**: rails (rail, powered, detector, activator); minecarts (plain, chest, hopper, furnace, TNT); boat;
    riding and leads (saddle, carrot on a stick, lead, name tag).
12. **tools**: pickaxes, axes, shovels, hoes (tier order), shears, flint and steel, fishing rod, buckets, navigation
    (compass, clock, filled map, empty map).
13. **weapons**: swords (tier order), bow, arrow.
14. **armour**: helmets, chestplates, leggings, boots (material order inside each slot); horse armour.
15. **food**: see the food rules above (beef, pork, chicken, fish, rotten flesh, bread, potato, carrot, apple, melon and
    pumpkin, sweets, soups and drinks). Milk is a drink, so it is food, not a bucket tool.
16. **brewing**: glass bottle, brewing stand item, cauldron item; potion bases; 52 effect potions; ingredients (nether
    wart, blaze powder, magma cream, spider eye, fermented spider eye, ghast tear, glistering melon, sugar).
17. **mob drops**: bones and hides (bone, string, feather, leather, slimeball); gunpowder, blaze rod; ender pearl, eye of
    ender; nether star; the wither skeleton skull (see edge cases).
18. **materials**: stick, bowl; flint; clay ball, brick, nether brick item.
19. **decoration**: painting, item frame, flower pot item, ladder; dragon egg (trophies).
20. **storage and utility**: chests (trapped, ender); crafting table, furnace, enchanting table, anvil (3 metas); bed
    item, beacon.
21. **music**: the 12 discs, jukebox, note block.
22. **misc**: books (paper, book, book and quill, written book, enchanted book); throwables (snowball, egg, fire charge);
    bottle o' enchanting; fireworks (star, then rocket).
23. **creative only**: no survival route at all (see definition below).

## Edge cases decided

- **Bucket is a tool.** It is used on the world like the other implements and sorts after the tool types. Milk bucket is
  food (drunk, no tool use).
- **TNT is redstone** (redstone-triggered explosive, lives with redstone). TNT minecart stays with minecarts.
- **Mob heads**: only the wither skeleton skull (397:1) has a survival route in 1.6.4 (`SkeletonEntity`'s rare drop;
  no charged-creeper head drops yet), so it is in `mob drops`; skeleton, zombie, player and creeper heads (397:0, 2, 3,
  4) and the skull block (144) are creative only.
- **Spawn eggs** are creative only: the port's tables have no survival source for them.
- **Spawner** is creative only: it has a block entity, so `Block.hasSilkTouchDrops` is false (drops XP only).
- **Sponge** is creative only: 1.6.4 generates none and nothing drops or crafts it.
- **Infested blocks** (97) are creative only: `InfestedBlock.getSilkTouchDrop` gives plain stone, cobblestone or
  stone bricks.
- **Fireworks** (401, 402) are crafted (`FireworksRecipe`, a special recipe that is not in `recipe_table.rs`): `misc`.
- **Dragon egg**: a falling egg (`DragonEggBlock.tryFall`) that lands on a torch drops as an item: `decoration`.
- **Block forms of items**: where a block does not drop itself (sign, door, redstone wire, repeater and comparator
  blocks, cake, bed, brewing stand, cauldron, flower pot, skull, crops, cocoa, sugar cane, nether wart, tripwire,
  double slabs), the stack id is creative only and the survival item (sign 323, door 324, dust 331, ...) is in its
  theme group. Their names say so in the notes column.
- **Sugar cane**: item 338 is in plants; block 83 is creative only.
- **Golden apple**: meta 0 golden apple; meta 1 enchanted (notch) golden apple. The registry names both "Golden Apple"
  (the golden display table has one name), so the explicit metas come from the vanilla item, and the check allows them.
- **Anvil**: 3 metas (intact, slightly damaged, very damaged); meta 3 is an alias of meta 0.
- **Snow layer**: one row (`*`) for its 8 layer metas (the registry has one name for them). All layers sort together;
  ordering them by layer count is a possible later refinement, not part of this table.
- **Potions**: the creative enumeration of `PotionItem.addToCreativeMenu` dedupes effect lists with a LinkedHashMap, so
  each list keeps its first position but the last meta (for example slowness I is 8234, not 8202). The rows use those
  metas, so the table matches what the creative menu creates. Potions with no effect are the bases.
- **Records**: a creeper killed by a skeleton drops a random disc (`CreeperEntity.die`); dungeon chests drop 13 and cat.
- **Lapis lazuli and cocoa beans** are dyes (meta 4 and 3). They are in `dyes`, not with lapis ore and cocoa block.

## Creative only: definition

A stack is creative only when no survival route produces it: no craft (`recipe_table.rs`), no smelt, no structure or
dungeon loot, no mob drop, no trade, and no drop from breaking its own block. Silk touch counts as a route, which is why
the mushroom blocks stay in their theme groups (`hasSilkTouchDrops`: a cube without a block entity). The group holds bedrock, liquids, fire, portals, piston
heads, lit blocks, redstone wire and repeater or comparator blocks, the block forms of items above, crop blocks, the
command block, spawn eggs, farmland, the April Fools chest, the spawner, sponge, infested blocks and the mob heads
other than the wither skeleton skull. Reviewed against the reference 2026-10-25 (fireworks and the dragon egg moved out).

## Open points (not verified against the jar)

- Creeper record drop (`CreeperEntity.die`): the reference has it; this slice did not check that the port drops discs.
  A possible unported path, to check before relying on the disc rows being survival items.
- Bottle o' enchanting: kept as misc because villager trades (`trade.rs`) give it.
- Rotten flesh and spider eye sit in food and brewing respectively, though both are also mob drops.
- Unknown metas (an id/meta pair not in the table, e.g. a log meta 4): sort after that id's explicit rows, by meta.
