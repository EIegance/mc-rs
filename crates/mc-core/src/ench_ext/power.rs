//! Exceptional items and the power score (design 4.3 / 4.4; reference model `tools/scripts/ench_sim.py` `power`).
//! Both are derived from the actual enchantment list on every use; nothing is stored.

use super::config::{index_of_id, EnchConfig};
use super::num::ipow;
use crate::item::ItemStack;

/// The vanilla maximum level of an enchantment (`Enchantment.getMaxLevel`); `None` for an id 1.6.4 does not have.
pub fn vanilla_max(id: i32) -> Option<i32> {
    index_of_id(id).map(|_| crate::enchant::max_level(id))
}

/// True when any enchantment level is above its vanilla maximum. Read from the stack's real list (`ench`, or
/// `StoredEnchantments` for an enchanted book). An id 1.6.4 does not have has no maximum and never counts.
pub fn is_exceptional(stack: &ItemStack) -> bool {
    crate::anvil::get_enchantments(stack).iter().any(|&(id, level)| vanilla_max(id).is_some_and(|max| level > max))
}

/// `(S, P)`: `S = sum weight(e) * (level / vanillaMax(e))^2`, `P = S / (S + power.k)`. An id 1.6.4 does not have adds nothing.
pub fn power_score(cfg: &EnchConfig, enchantments: &[(i32, i32)]) -> (f64, f64) {
    let mut s = 0.0;
    for &(id, level) in enchantments {
        let Some(i) = index_of_id(id) else { continue };
        s += cfg.power_weight[i] * ipow(f64::from(level) / f64::from(crate::enchant::max_level(id)), 2);
    }
    (s, s / (s + cfg.power_k))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enchant::{add_enchantment, add_stored_enchantment};

    fn pick(ench: &[(i32, i32)]) -> ItemStack {
        let mut s = ItemStack::new(278, 1, 0);
        for &(id, lvl) in ench {
            add_enchantment(&mut s, id, lvl);
        }
        s
    }

    #[test]
    fn exceptional_means_above_a_vanilla_maximum() {
        assert!(!is_exceptional(&pick(&[])));
        assert!(!is_exceptional(&pick(&[(32, 5), (34, 3), (35, 3)])));
        assert!(is_exceptional(&pick(&[(32, 5), (34, 4), (35, 3)])));
        assert!(is_exceptional(&pick(&[(32, 6)])));
        assert!(!is_exceptional(&pick(&[(999, 50)])), "an id without a vanilla maximum never counts");
        let mut book = ItemStack::new(403, 1, 0);
        add_stored_enchantment(&mut book, 34, 4);
        assert!(is_exceptional(&book), "a stored enchantment counts too");
    }

    #[test]
    fn the_design_table_of_power_scores() {
        let cfg = EnchConfig::default();
        let near = |a: f64, b: f64| (a - b).abs() < 5e-4;
        // (set, S, P) of design 4.4
        type Row = (&'static [(i32, i32)], f64, f64);
        let rows: [Row; 8] = [
            (&[], 0.0, 0.0),
            (&[(32, 2)], 0.160, 0.074),
            (&[(32, 3)], 0.360, 0.153),
            (&[(32, 4), (34, 3)], 1.640, 0.451),
            (&[(32, 5), (34, 3), (35, 3)], 3.000, 0.600),
            (&[(16, 5), (19, 2), (20, 2), (21, 3)], 4.000, 0.667),
            (&[(32, 5), (34, 4), (35, 3)], 3.778, 0.654),
            (&[(32, 7), (34, 3), (35, 3)], 3.960, 0.664),
        ];
        for (set, s, p) in rows {
            let (gs, gp) = power_score(&cfg, set);
            assert!(near(gs, s) && near(gp, p), "{set:?}: got ({gs}, {gp}), want ({s}, {p})");
        }
    }

    #[test]
    fn weights_and_k_are_used() {
        let mut cfg = EnchConfig::default();
        cfg.power_weight[14] = 2.0; // efficiency
        cfg.power_k = 1.0;
        let (s, p) = power_score(&cfg, &[(32, 5)]);
        assert_eq!((s, p), (2.0, 2.0 / 3.0));
    }
}
