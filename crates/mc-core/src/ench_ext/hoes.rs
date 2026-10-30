//! Hoes in the enchanting rework (ENCH; design doc, tool classes; decision `docs/decisions/pending/ench-hoes.md`). The vanilla
//! 1.6.4 hoes (290-294) have no repair material and no enchantability. With the rework on they are tools of their tier: repaired
//! at the anvil with the tier's material, enchantable at the table with the tier's enchantability, and they take the digger
//! enchantments (Efficiency, Silk Touch, Unbreaking, Fortune: modern's hoe set without Mending, which 1.6.4 lacks). Nothing here
//! is reached with the rework off.

use crate::anvil;
use crate::enchant::{self, Category, ItemClass};
use crate::item::ItemStack;

/// The hoes: wood, stone, iron, diamond, gold.
pub fn is_hoe(id: i32) -> bool {
    (290..=294).contains(&id)
}

/// `tier.getRepairIngredient()` of a hoe: planks, cobblestone, iron ingot, diamond, gold ingot (the materials of the tools of
/// the same tiers).
pub fn repair_ingredient(id: i32) -> Option<i32> {
    Some(match id {
        290 => 5,
        291 => 4,
        292 => 265,
        293 => 264,
        294 => 266,
        _ => return None,
    })
}

/// `(class, enchantability)` of the rework: a hoe is a tool of its tier's enchantability (wood 15, stone 5, iron 14, diamond 10,
/// gold 22: the enchantability of the tools of the same tiers); any other item as `enchant::item_class`.
pub fn rework_class(id: i32) -> (ItemClass, i32) {
    let tier = match id {
        290 => 15,
        291 => 5,
        292 => 14,
        293 => 10,
        294 => 22,
        _ => return enchant::item_class(id),
    };
    (ItemClass::Tool, tier)
}

/// `Enchantment.canEnchant(stack)` of the rework: vanilla's rule, plus the digger enchantments on a hoe (its class is a tool).
pub fn can_enchant(ench: i32, s: &ItemStack) -> bool {
    anvil::can_enchant(ench, s) || (is_hoe(s.id) && enchant::category(ench) == Category::Digger)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ench_ext::config::EnchConfig;
    use crate::ench_ext::table;
    use mc_jvm::JavaRandom;

    const EFFICIENCY: i32 = 32;
    const SILK_TOUCH: i32 = 33;
    const UNBREAKING: i32 = 34;
    const FORTUNE: i32 = 35;

    #[test]
    fn each_hoe_has_its_tiers_enchantability_and_material() {
        // the tools of the same tiers: wood pickaxe 270, stone 272, iron 257, diamond 278, gold 285
        for (hoe, tool) in [(290, 270), (291, 272), (292, 257), (293, 278), (294, 285)] {
            assert_eq!(rework_class(hoe), (ItemClass::Tool, enchant::item_class(tool).1), "hoe {hoe}");
            assert_eq!(anvil::repair_ingredient(tool), repair_ingredient(hoe), "hoe {hoe} repairs like tool {tool}");
        }
        assert_eq!(rework_class(278), enchant::item_class(278), "other items are vanilla's");
        assert_eq!(repair_ingredient(278), None);
    }

    #[test]
    fn the_table_offers_digger_enchantments_on_a_hoe() {
        let cfg = EnchConfig::default();
        for hoe in 290..=294 {
            let stack = ItemStack::new(hoe, 1, 0);
            assert!(table::table_accepts(&cfg, &stack), "hoe {hoe} is enchantable at the table");
            for seed in 0..20 {
                let entries = table::generate(&cfg, &JavaRandom::new(seed), hoe, 30).expect("offers at level 30");
                assert!(!entries.is_empty());
                assert!(entries.iter().all(|e| [EFFICIENCY, SILK_TOUCH, UNBREAKING, FORTUNE].contains(&e.id)), "hoe {hoe}: {entries:?}");
            }
            let costs = enchant::required_xp_level_as(&JavaRandom::new(3), 2, 15, rework_class(hoe).1);
            assert!(costs > 0, "the table's costs are offered for hoe {hoe}");
        }
    }

    #[test]
    fn rework_off_is_vanilla_no_repair_and_not_enchantable() {
        let hoe = ItemStack::new(293, 1, 10);
        assert!(anvil::repair_ingredient(293).is_none(), "vanilla: no repair material");
        assert!(enchant::enchantment_entries(&JavaRandom::new(1), 293, 30).is_none(), "vanilla: enchantability 0, no offers");
        let planks = ItemStack::new(5, 4, 0);
        let (res, _) = anvil::update_result(&mut anvil::AnvilState::default(), &Some(hoe.clone()), &Some(planks), false);
        assert!(res.is_none(), "vanilla: planks do not repair a hoe");
        let book = {
            let mut b = ItemStack::new(403, 1, 0);
            crate::enchant::add_stored_enchantment(&mut b, EFFICIENCY, 3);
            b
        };
        let (res, _) = anvil::update_result(&mut anvil::AnvilState::default(), &Some(hoe), &Some(book), false);
        let got = res.map(|r| anvil::get_enchantments(&r)).unwrap_or_default();
        assert!(!got.iter().any(|e| e.0 == EFFICIENCY), "vanilla: Efficiency does not apply to a hoe");
    }
}
