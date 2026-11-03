//! LIGHT-HELMET: the helmet enchantment **Illumination** (id 8, levels I to III; **not vanilla**; setting `illumination_enchant`, default on).
//!
//! The enchantment is a helmet-only row of `Enchantment.ALL` (weight 2, rare), appended after the 22 of 1.6.4 and the backports' two while the process
//! switch is on ([`set_active`]: the server sets it from its setting, the client from its own). The table costs are Respiration's (`10 * level` to
//! `10 * level + 30`); it is compatible with every other helmet enchantment. What a wearer does with it (the light cone) is the client's
//! `dyn_lights` module; this file is only the data: the id, the levels, the reach of each level. The enchanting rework knows nothing of it, like Luck of
//! the Sea and Lure: it gets no quality value and no above-vanilla bonus, and the rework's table picks it with the weight here.

use crate::item::ItemStack;
use crate::item_table::EnchantmentProps;
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

/// The enchantment id: 1.6.4 uses 0-7, 16-21, 32-35 and 48-51, the backports 61 and 62.
pub const ID: i32 = 8;
/// The highest level.
pub const MAX_LEVEL: i32 = 3;
/// `Enchantment.getWeight()`: rare, like Respiration.
pub const WEIGHT: i32 = 2;
/// The translation key (`Enchantment.getTranslationKey`) and its English text.
pub const KEY: &str = "enchantment.illumination";
pub const NAME: &str = "Illumination";

static ACTIVE: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// A test's own value for its thread (the tests of one process run in parallel and must not see each other's).
    static SCOPED: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Sets the process-wide switch (the server when it starts, the client from its setting).
pub fn set_active(on: bool) {
    ACTIVE.store(on, Ordering::Relaxed);
}

/// Whether Illumination can be had (the enchanting table, books in loot, `/enchant`, the creative inventory).
pub fn active() -> bool {
    SCOPED.with(Cell::get).unwrap_or_else(|| ACTIVE.load(Ordering::Relaxed))
}

/// Runs `f` with the switch at `on` for this thread only (tests).
pub fn scoped<R>(on: bool, f: impl FnOnce() -> R) -> R {
    let old = SCOPED.with(|s| s.replace(Some(on)));
    let r = f();
    SCOPED.with(|s| s.set(old));
    r
}

/// The `Enchantment.ALL` row.
pub static ROW: EnchantmentProps = EnchantmentProps { id: ID, min_level: 1, max_level: MAX_LEVEL, weight: WEIGHT };

/// `base` (`Enchantment.ALL` as the backports leave it) with Illumination after it while the switch is on.
pub fn extend(base: &'static [EnchantmentProps]) -> &'static [EnchantmentProps] {
    if !active() {
        return base;
    }
    static WITH: [OnceLock<Vec<EnchantmentProps>>; 2] = [OnceLock::new(), OnceLock::new()];
    let slot = usize::from(base.len() > crate::item_table::ENCHANTMENTS_ALL.len());
    WITH[slot].get_or_init(|| base.iter().chain(std::iter::once(&ROW)).map(|e| EnchantmentProps { id: e.id, min_level: e.min_level, max_level: e.max_level, weight: e.weight }).collect())
}

/// `getMinXpRequirement(level)`: `10 * level` (Respiration's).
pub fn min_xp(level: i32) -> i32 {
    10 * level
}

/// `getMaxXpRequirement(level)`: `min + 30`.
pub fn max_xp(level: i32) -> i32 {
    min_xp(level) + 30
}

/// The level of Illumination on a helmet stack (0: none, or nothing worn).
pub fn level_of(helmet: Option<&ItemStack>) -> i32 {
    helmet.map_or(0, |s| crate::bp_ext::fishing::level_on(s, ID)).clamp(0, MAX_LEVEL)
}

/// How far the cone of each level reaches, in blocks (level 0: none).
pub fn reach(level: i32) -> f32 {
    match level {
        1 => 12.0,
        2 => 20.0,
        l if l >= 3 => 28.0,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enchant;

    #[test]
    fn the_id_is_free_and_the_row_is_appended_only_while_active() {
        let vanilla: Vec<i32> = crate::item_table::ENCHANTMENTS_ALL.iter().map(|e| e.id).collect();
        assert!(!vanilla.contains(&ID) && ![61, 62].contains(&ID));
        scoped(false, || {
            crate::bp_ext::fishing::scoped_enchants(false, || assert_eq!(crate::item::enchantments_all().len(), 22));
        });
        scoped(true, || {
            crate::bp_ext::fishing::scoped_enchants(false, || {
                let all = crate::item::enchantments_all();
                assert_eq!(all.len(), 23);
                assert_eq!((all[22].id, all[22].min_level, all[22].max_level, all[22].weight), (8, 1, 3, 2));
                assert_eq!(&all[..22], &crate::item_table::ENCHANTMENTS_ALL[..]);
            });
            crate::bp_ext::fishing::scoped_enchants(true, || {
                let all = crate::item::enchantments_all();
                assert_eq!(all.iter().map(|e| e.id).collect::<Vec<_>>()[22..], [61, 62, 8], "after the fishing pair");
            });
        });
    }

    #[test]
    fn it_is_a_helmet_enchantment_with_respirations_costs() {
        assert_eq!(enchant::category(ID), enchant::Category::ArmorHead);
        scoped(true, || {
            assert_eq!((enchant::weight(ID), enchant::min_level(ID), enchant::max_level(ID)), (2, 1, 3));
        });
        for l in 1..=3 {
            assert_eq!(enchant::min_xp(ID, l), enchant::min_xp(5, l), "level {l}");
            assert_eq!(enchant::max_xp(ID, l), enchant::max_xp(5, l), "level {l}: Respiration's max is min + 30, ours too");
        }
        // leather, chain, iron, diamond, gold helmets can have it; chestplates, boots, a sword, a bow cannot
        for id in [298, 302, 306, 310, 314] {
            assert!(enchant::category(ID).can_enchant(id), "helmet {id}");
        }
        for id in [299, 300, 301, 267, 261, 280] {
            assert!(!enchant::category(ID).can_enchant(id), "item {id}");
        }
        // compatible with the other helmet enchantments, not with itself
        for b in [0, 1, 3, 4, 5, 6, 7] {
            assert!(enchant::is_compatible(ID, b) && enchant::is_compatible(b, ID), "{b}");
        }
        assert!(!enchant::is_compatible(ID, ID));
    }

    #[test]
    fn the_table_offers_it_to_helmets_and_books_only_while_active() {
        scoped(false, || {
            for xp in 1..=60 {
                assert!(enchant::available_entries(xp, 306).is_none_or(|v| v.iter().all(|e| e.id != ID)));
            }
        });
        scoped(true, || {
            let at = |xp| enchant::available_entries(xp, 306).and_then(|v| v.into_iter().find(|e| e.id == ID)).map(|e| e.level);
            assert_eq!(at(5), None);
            assert_eq!(at(10), Some(1));
            assert_eq!(at(25), Some(2));
            assert_eq!(at(45), Some(3));
            // not a chestplate, a sword, a bow
            for item in [307, 267, 261] {
                assert!(enchant::available_entries(30, item).is_none_or(|v| v.iter().all(|e| e.id != ID)), "item {item}");
            }
            assert!(enchant::available_entries(30, 340).unwrap().iter().any(|e| e.id == ID), "a book can have it");
        });
    }

    #[test]
    fn the_table_sometimes_rolls_it_on_a_helmet() {
        let mut seen = [0u32; 4];
        scoped(true, || {
            for seed in 0..4000 {
                let r = mc_jvm::JavaRandom::new(seed);
                if let Some(v) = enchant::enchantment_entries(&r, 306, 30) {
                    for e in v.iter().filter(|e| e.id == ID) {
                        seen[e.level as usize] += 1;
                    }
                }
            }
        });
        assert!(seen[1] + seen[2] + seen[3] > 20, "{seen:?}");
        assert!(seen[3] > 0, "level III is reachable at a level 30 table: {seen:?}");
    }

    #[test]
    fn the_level_is_read_from_the_helmet_and_the_reach_follows() {
        assert_eq!(level_of(None), 0);
        let with = |l: i32| {
            let mut h = ItemStack::new(306, 1, 0);
            enchant::add_enchantment(&mut h, ID, l);
            h
        };
        assert_eq!(level_of(Some(&ItemStack::new(306, 1, 0))), 0);
        for (l, r) in [(1, 12.0), (2, 20.0), (3, 28.0)] {
            assert_eq!(level_of(Some(&with(l))), l);
            assert_eq!(reach(level_of(Some(&with(l)))), r);
        }
        // a hacked level is clamped; level 0 has no reach
        assert_eq!(level_of(Some(&with(9))), MAX_LEVEL);
        assert_eq!(reach(0), 0.0);
    }

    #[test]
    fn a_book_in_loot_can_be_illumination() {
        scoped(true, || {
            let mut found = false;
            for seed in 0..400 {
                let l = crate::item::enchanted_book_loot(&mc_jvm::JavaRandom::new(seed));
                found |= crate::anvil::get_enchantments(&l.item).iter().any(|x| x.0 == ID && (1..=3).contains(&x.1));
            }
            assert!(found);
        });
    }
}
