## D-pending: T1 tagged item stacks (pickup / hopper merge), held-item slot packet, bat spawn egg

**What.** (1) `PlayerInventory.getSlotWithSpace` (`inventory.rs`) and `HopperBlockEntity.canMergeItems` (`hoppers.rs`) compared
tags only for (none, none) and (none, some) and panicked on every slot that already held a tag: a tick panic (= server stop)
when an item entity was picked up, or a hopper pushed into a chest slot, with a tagged stack of the same id (rockets, stars,
renamed stacks, skulls with an owner, name tags, enchanted swords for the hopper). Both now call `ItemStack.matchesNbt`
(`World::item_nbt_matches`, the routine `menu.rs` already used). (2) `ServerPlayNetworkHandler.handlePlace` ends with
`ItemStack.matches(selected, packet.itemInHand)`; `interact.rs` treated "has a tag" as unequal, so a held tagged stack always got
an extra `InventoryMenuSlotContent` (103); now size, id, damage and tag (`NbtCompound.equals`, the tag name counts: the
packet's tag carries the name it was written under) are compared. (3) The bat spawn egg (65) is ported (`spawn_egg_bat`):
`new BatEntity`, a random yaw from `World.random`, `initialize` (the follow range "Random spawn bonus" gaussian from the
bat's own Random), added, `playAmbientSound` (a roosting bat: `nextInt(4)` first, silent three times in four), custom name.
The dispenser's egg behaviour shares `spawn_egg_entity`, so it is covered too.

**Other merge sites audited (no change needed).** Furnace output (`TileEntityFurnace.smeltItem`) compares ids only in vanilla;
item entity merging (`items.rs`) already compares tags (names included); brewing and dispensers do not merge; the menus
(`menu.rs`) use the full comparison. Creative `handleCreativeSetSlot` does not merge.

**Evidence.** `ScenarioTagstacks` / suite `worldtagstacks` (380 ticks, deterministic) + `oracle_tagstacks`: 18 pickup cases
(rockets flight 1 / 2, stars, renamed stone, skulls, name tags, written book, enchanted sword, nearly full stacks), 8 hopper
lanes (same / other / no tag both ways, size-1 swords, rockets filling a slot, a dropper feeding a hopper, a hopper sucking up
tagged item entities; all containers broken in the end so the contents show up in the per-tick `enbt`), right-clicks with tagged
items (enchanted pickaxe: no slot packet; client tag with another name: slot packet; named stone placed; written book in the
air; rocket), the bat egg (block, water, dispensed twice) and chest-menu rows (cursor merge, swap, shift-click, double-click)
with `pnbt` on. Every tick's packets of the player, the entity states / NBT and the player's NBT are identical.

**Alternatives.** A local `matches_nbt` in each site (rejected: three copies of one vanilla routine).

**Not covered.** Filled maps (the stack's data lives in `map_N.dat`, no tag), a creative player taking the stack out of the
creative menu (the server only sees packet 107, which does not merge), written book editing (D228).
