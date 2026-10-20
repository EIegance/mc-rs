## D-pending: NP5b item `AttributeModifiers` tag (ItemStack.getAttributeModifiers)

What: an item stack's attribute modifiers are its `AttributeModifiers` tag's list when it has the tag, else the item's
defaults (`Item.getDefaultAttributeModifiers`, the tool / weapon attack damage). Ported: `ItemStack.getAttributeModifiers`
(`item_attrs::stack_modifiers`: `EntityAttributes.fromNbt` per compound, an empty name or an operation outside 0..2 throws
(a panic here), a UUID with a zero half is not put, the attribute is `AttributeName`, a missing key reads 0 / ""), the
multimap's `entries()` order (a value equal by UUID under its key is not put twice; keys by `hashCode` bucket, values by
UUID bucket). Applied / removed by `LivingEntity.onUpdate`'s equipment swap (players: `swap_equipment` in `players.rs`;
mobs: `living_sync_equipment`) and by `writeCustomNbt` (a mob's equipment, a player's armour only: `getEquipment()` of a
player is its armour array). An attribute name reaches its instance as `AbstractEntityAttributeContainer.get` does:
case-insensitive, then the display name ("Max Health", "Follow Range", "Knockback Resistance", "Movement Speed"); only the
registered attributes count (follow range: mobs; attack damage: players and monsters; zombie reinforcements: zombies and
pigmen; jump strength: horses, which is not ported and panics). The maximum health is recomputed from its base, the
knockback resistance clamped to 0..1, and the dirty flags of the trackable attributes (maxHealth, movementSpeed) are set on
every add or remove, as `markDirty` does.

Why: NP5 left the tag open ("silent divergence": only an NBT-edited item has it).

Alternatives: keep the id-based default only (the old divergence); a per-attribute `Vec` for every attribute (no: the
existing per-attribute vectors already cover every registered attribute).

Known approximations (documented, not visible in the probe):
- `writeCustomNbt` re-adds the removed modifiers, which moves them to the end of their set. The port saves from a copy of
  the living entity and does not move them, so only equal-bucket ties could differ later.
- A `HashMultimap` value set is assumed to start with 16 buckets (Guava's `Sets.newHashSet()`); only same-key ties depend on it.
- A horse's `horse.jumpStrength` modifier panics (`not ported`): horses have no modifier list in the port.

Evidence: `oracle_attrmod` (`worldattrmod.golden`, ScenarioAttrmod, 160 ticks, two players): identical on the GCP VM,
release (`[testpar] ok ... oracle_attrmod::attrmod_matches_oracle`). Covers: an iron sword with operations 0 and 1 (speed),
a diamond sword without a tag (defaults), a stone sword with an empty list (no defaults), an iron sword with operations 1
and 2, a display name, an unknown name, a zero UUID, a leather helmet (max health, knockback) and a chestplate (operation 2,
followRange ignored) worn by a right-click, a swap between four held stacks, a drop, and a zombie holding a sword (speed
operation 2, maxHealth) that the player hits. The golden's dropped stack came out with zeroed UUIDs in the first capture:
the per-tick entity NBT hash (`EnbtProbe`) writes live stack tags and `zeroUuids` zeroes them in place, a probe side effect;
the scenario turns `enbt()` off, and the test zeroes every UUID of the player's save data as the probe does (`zero_all_uuids`).
No mutation run (per the coordinator's order: one campaign over all NP batches).
