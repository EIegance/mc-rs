# Decision: hoes in the enchanting rework (ENCH)

Owner request (2026-10-29): hoes cannot be repaired and have no enchantments in the rework; they mine leaves, hay and sponges
with BP-1 and lose durability, so they need the rework like the other tools.

Decisions (rework on only; vanilla and rework off unchanged):

1. Repair: a hoe repairs at the anvil with its tier's material, the tools' materials (wood planks, stone cobblestone, iron
   ingot, diamond, gold ingot). The rework's price and debt formulas apply unchanged. Two hoes of one kind merge like tools.
2. Class: a hoe is a `Tool` of the digger class (`enchant::ItemClass::Tool`), so the table offers the digger set
   (Efficiency, Silk Touch, Unbreaking, Fortune). Modern's hoe set minus Mending (1.6.4 has none). No config row changes: the
   `digger` entry of `ITEM_CLASSES` already lists 32-35.
3. Enchantability: the tier's tool value (wood 15, stone 5, iron 14, diamond 10, gold 22), as the other tools of the tier.
4. Anvil books: a book of a digger enchantment applies to a hoe (`hoes::can_enchant`); vanilla's `can_enchant` is unchanged
   (`anvil::update_result_with` takes the applicability rule; vanilla passes `anvil::can_enchant`).
5. Efficiency / Fortune / Silk Touch on a hoe: no new code. They read the held stack's level (`ench_level`) like any tool, so
   they act on what the hoe mines fast (BP-1's speed > 1 blocks: leaves, hay, sponge). Without BP-1 a hoe is slow on those
   blocks and Efficiency adds nothing there, as for a pickaxe on stone without the right tool.
6. Not done: a hoe is not a Mending target (no Mending in 1.6.4); no hoe-specific sounds or tooltips.
