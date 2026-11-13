//! VOX librarian books (plan 1.9, with the user's round 14: the price doubles per level, anchored at the top).
//!
//! The highest book level offered for an enchantment of vanilla maximum M at villager level t is `t < 5 ? max(1, min(M - 1, ceil(M t / 5))) : M`.
//! The price of a book of level l is `TOP / step^(M - l)` (TOP 120, step 2: `books.price-base` / `books.price-per-level`), x2 for a rare
//! enchantment, so two lower books never beat buying the higher one. Never above the vanilla maximum (the ENCH bonus levels stay table-only).

use super::config::VoxConfig;
use crate::item::ItemStack;
use mc_jvm::JavaRandom;

/// How an enchantment may be offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookClass {
    /// Any villager level.
    Common,
    /// A single-level enchantment (Aqua Affinity, Flame): from level 4.
    SingleLevel,
    /// Only through the rare roll, from `books.rare-from-level` (Silk Touch, Infinity, Fortune, Looting).
    Rare,
    /// Luck of the Sea and Lure: only with `bp_fishing_enchants` on.
    Fishing,
}

/// An enchantment a librarian can sell: its id, its vanilla maximum level and its class.
#[derive(Clone, Copy, Debug)]
pub struct BookEnch {
    pub id: i32,
    pub max: i32,
    pub class: BookClass,
}

const fn b(id: i32, max: i32, class: BookClass) -> BookEnch {
    BookEnch { id, max, class }
}

use BookClass::*;

/// The enchantments of 1.6.4 (and the two fishing ones) with their vanilla maxima.
pub const TABLE: [BookEnch; 24] = [
    b(0, 4, Common),      // Protection
    b(1, 4, Common),      // Fire Protection
    b(2, 4, Common),      // Feather Falling
    b(3, 4, Common),      // Blast Protection
    b(4, 4, Common),      // Projectile Protection
    b(5, 3, Common),      // Respiration
    b(6, 1, SingleLevel), // Aqua Affinity
    b(7, 3, Common),      // Thorns
    b(16, 5, Common),     // Sharpness
    b(17, 5, Common),     // Smite
    b(18, 5, Common),     // Bane of Arthropods
    b(19, 2, Common),     // Knockback
    b(20, 2, Common),     // Fire Aspect
    b(21, 3, Rare),       // Looting
    b(32, 5, Common),     // Efficiency
    b(33, 1, Rare),       // Silk Touch
    b(34, 3, Common),     // Unbreaking
    b(35, 3, Rare),       // Fortune
    b(48, 5, Common),     // Power
    b(49, 2, Common),     // Punch
    b(50, 1, SingleLevel), // Flame
    b(51, 1, Rare),       // Infinity
    b(61, 3, Fishing),    // Luck of the Sea
    b(62, 3, Fishing),    // Lure
];

/// The highest book level of an enchantment with vanilla maximum `max` at villager level `t` (1..=5).
pub fn book_max_level(max: i32, t: i32) -> i32 {
    if t < 5 {
        1.max((max - 1).min((max * t + 4) / 5))
    } else {
        max
    }
}

/// Whether `e` can be offered at villager level `t` through the common draw.
pub fn common_at(e: &BookEnch, t: i32, fishing: bool) -> bool {
    match e.class {
        Common => true,
        SingleLevel => t >= 4,
        Fishing => fishing,
        Rare => false,
    }
}

/// The emerald price of a book of `level` for an enchantment with vanilla maximum `max`, before the price multiplier.
pub fn book_price(max: i32, level: i32, rare: bool, cfg: &VoxConfig) -> i32 {
    let step = cfg.books_price_per_level.max(1) as f64;
    let e = (cfg.books_price_base as f64 / step.powi((max - level).max(0))).round().max(1.0) as i32;
    if rare {
        e * cfg.books_rare_multiplier.max(1)
    } else {
        e
    }
}

/// The stock of a book offered at villager level `t` before the happiness and mourning factors (plan 1.9: 3 / 3 / 3 / 2 / 1).
pub fn book_stock(t: i32, cfg: &VoxConfig) -> i32 {
    match t {
        ..=3 => cfg.books_stock_low,
        4 => cfg.books_stock_l4,
        _ => cfg.books_stock_l5,
    }
}

/// How many book offers a librarian gets at the villager level `t` (its own tier): 1 / 1 / 1 / 2 / 3.
pub fn book_slots(t: i32, cfg: &VoxConfig) -> i32 {
    match t {
        ..=3 => 1,
        4 => 2,
        _ => cfg.economy_librarian_l5_offers,
    }
}

/// One drawn book: the enchantment (an index into [`TABLE`]), its level and whether it came through the rare roll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pick {
    pub ench: usize,
    pub level: i32,
    pub rare: bool,
}

/// Draws a book for the slot of tier `t`: with chance `rare_chance` (from `books.rare-from-level` up) a rare enchantment, else a common one.
/// `taken` lists the enchantment indices already offered by this villager (no repeats while another one is left).
pub fn pick(rng: &JavaRandom, t: i32, rare_chance: f64, fishing: bool, taken: &[usize], cfg: &VoxConfig) -> Pick {
    let rare_roll = t >= cfg.books_rare_from_level && rng.next_double() < rare_chance;
    let all: Vec<usize> = (0..TABLE.len())
        .filter(|&i| if rare_roll { TABLE[i].class == Rare } else { common_at(&TABLE[i], t, fishing) })
        .collect();
    let fresh: Vec<usize> = all.iter().copied().filter(|i| !taken.contains(i)).collect();
    let from = if fresh.is_empty() { &all } else { &fresh };
    let ench = from[rng.next_int_bounded(from.len() as i32) as usize];
    let level = book_max_level(TABLE[ench].max, t);
    Pick { ench, level, rare: TABLE[ench].class == Rare }
}

/// The enchanted book of a pick.
pub fn make_book(p: &Pick) -> ItemStack {
    let mut s = ItemStack::new(crate::item::ENCHANTED_BOOK, 1, 0);
    crate::item::enchanted_book_add(&mut s, TABLE[p.ench].id, p.level);
    s
}

/// The emerald price of a pick, before the price multiplier.
pub fn pick_price(p: &Pick, cfg: &VoxConfig) -> i32 {
    book_price(TABLE[p.ench].max, p.level, p.rare, cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> VoxConfig {
        VoxConfig::default()
    }

    #[test]
    fn book_max_level_table() {
        let row = |m: i32| (1..=5).map(|t| book_max_level(m, t)).collect::<Vec<_>>();
        assert_eq!(row(5), vec![1, 2, 3, 4, 5]);
        assert_eq!(row(4), vec![1, 2, 3, 3, 4]);
        assert_eq!(row(3), vec![1, 2, 2, 2, 3]);
        assert_eq!(row(2), vec![1, 1, 1, 1, 2]);
        assert_eq!(row(1), vec![1, 1, 1, 1, 1]);
    }

    #[test]
    fn the_price_doubles_per_level_so_merging_never_beats_buying() {
        let c = cfg();
        let sharp: Vec<i32> = (1..=5).map(|l| book_price(5, l, false, &c)).collect();
        assert_eq!(sharp, vec![8, 15, 30, 60, 120]);
        let prot: Vec<i32> = (1..=4).map(|l| book_price(4, l, false, &c)).collect();
        assert_eq!(prot, vec![15, 30, 60, 120]);
        let unb: Vec<i32> = (1..=3).map(|l| book_price(3, l, false, &c)).collect();
        assert_eq!(unb, vec![30, 60, 120]);
        // two books of level l make one of l + 1 on the anvil: never cheaper than the higher book
        for l in 1..5 {
            assert!(2 * book_price(5, l, false, &c) >= book_price(5, l + 1, false, &c) - 1);
        }
        assert_eq!(book_price(3, 3, true, &c), 240, "rare doubles");
    }

    #[test]
    fn book_stock_by_tier() {
        let c = cfg();
        assert_eq!((1..=5).map(|t| book_stock(t, &c)).collect::<Vec<_>>(), vec![3, 3, 3, 2, 1]);
        assert_eq!((1..=5).map(|t| book_slots(t, &c)).collect::<Vec<_>>(), vec![1, 1, 1, 2, 3]);
    }

    #[test]
    fn the_draw_respects_classes_and_never_exceeds_vanilla_max() {
        let c = cfg();
        let rng = JavaRandom::new(42);
        for t in 1..=5 {
            for _ in 0..200 {
                let p = pick(&rng, t, 0.0, false, &[], &c);
                let e = &TABLE[p.ench];
                assert!(!p.rare && matches!(e.class, Common | SingleLevel), "t {t}: {e:?}");
                assert!(p.level <= e.max && p.level == book_max_level(e.max, t));
                if e.class == SingleLevel {
                    assert!(t >= 4, "aqua affinity / flame come from level 4");
                }
            }
        }
        // rare: only from level 4, only with a successful roll
        let mut seen_rare = false;
        for _ in 0..200 {
            let p = pick(&rng, 3, 1.0, false, &[], &c);
            assert!(!p.rare, "no rare book below level 4");
            let p = pick(&rng, 4, 1.0, false, &[], &c);
            assert!(p.rare && TABLE[p.ench].class == Rare);
            seen_rare = true;
        }
        assert!(seen_rare);
        // fishing enchants only with the switch
        for _ in 0..300 {
            let p = pick(&rng, 5, 0.0, false, &[], &c);
            assert_ne!(TABLE[p.ench].class, Fishing);
        }
        assert!((0..300).any(|_| TABLE[pick(&rng, 5, 0.0, true, &[], &c).ench].class == Fishing));
    }

    #[test]
    fn the_draw_avoids_repeats_and_has_eighteen_common_books_at_level_five() {
        let c = cfg();
        let n = TABLE.iter().filter(|e| common_at(e, 5, false)).count();
        assert_eq!(n, 18, "16 plain + 2 single-level at level 5");
        let rng = JavaRandom::new(7);
        let mut taken = Vec::new();
        for _ in 0..n {
            let p = pick(&rng, 5, 0.0, false, &taken, &c);
            assert!(!taken.contains(&p.ench));
            taken.push(p.ench);
        }
        // everything taken: it still draws (from all) instead of panicking
        let _ = pick(&rng, 5, 0.0, false, &taken, &c);
    }

    #[test]
    fn a_pick_makes_an_enchanted_book() {
        let c = cfg();
        let p = Pick { ench: 8, level: 5, rare: false };
        let s = make_book(&p);
        assert_eq!(s.id, crate::item::ENCHANTED_BOOK);
        assert!(s.nbt.is_some());
        assert_eq!(pick_price(&p, &c), 120);
    }
}
