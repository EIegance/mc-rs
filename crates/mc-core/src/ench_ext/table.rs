//! The enchanting table of the rework (design 4.1 - 4.3; reference model `tools/scripts/ench_sim.py`): cost in levels, lapis,
//! which stacks the table accepts, the quality-biased generator and the above-vanilla roll. Pure: the caller owns the
//! `Random` (the table menu's own), every draw is made in the order of the design, and nothing here is reached with the
//! extension off.

use super::config::{index_of_id, EnchConfig};
use super::num::{exp2, ipow, LOG2_E};
use crate::enchant::{self, Entry};
use crate::item::ItemStack;
use mc_jvm::JavaRandom;

/// The book item id (`Item.book`); the table does not enchant books while `table.books` is false.
const BOOK: i32 = 340;

/// Levels taken for an offer of level `offer`: `floor(1 + 9 (L - 1) / 29 + 0.5)` in integers (no ties exist for the
/// defaults; for any config it is the rounded half up linear interpolation from `table.cost.min` at L = 1 to
/// `table.cost.max` at `table.cost.offer-cap`), `L` clamped to `1..=offer-cap`.
pub fn table_cost(cfg: &EnchConfig, offer: i32) -> i32 {
    let (lo, hi, cap) = (i64::from(cfg.table_cost_min), i64::from(cfg.table_cost_max), i64::from(cfg.table_cost_offer_cap));
    let l = i64::from(offer).clamp(1, cap);
    let num = 2 * ((cap - 1) * lo + (hi - lo) * (l - 1)) + (cap - 1);
    (num / (2 * (cap - 1))) as i32
}

/// Levels a player must HAVE to take an offer of level `offer`: the offer's level itself (a level 30 offer needs level 30),
/// though only [`table_cost`] levels are taken. Never below the cost (for configs whose cost exceeds the offer).
pub fn table_required(cfg: &EnchConfig, offer: i32) -> i32 {
    offer.max(table_cost(cfg, offer))
}

/// Lapis taken by option `option` (0, 1, 2 = the three buttons, by position).
pub fn lapis_cost(cfg: &EnchConfig, option: usize) -> i32 {
    cfg.table_lapis[option]
}

/// What one option of the table asks and what the player has (the client's disabled state and tooltip; the server's click checks the same
/// numbers: `table_required` levels held, `table_cost` levels taken, `lapis_cost` lapis; a creative player pays neither).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptionCheck {
    pub levels: i32,
    pub required: i32,
    pub lapis: i32,
    pub have_levels: i32,
    pub have_lapis: i32,
    pub creative: bool,
}

impl OptionCheck {
    pub fn levels_ok(&self) -> bool {
        self.creative || self.have_levels >= self.required.max(self.levels)
    }

    pub fn lapis_ok(&self) -> bool {
        self.creative || self.have_lapis >= self.lapis
    }

    pub fn ok(&self) -> bool {
        self.levels_ok() && self.lapis_ok()
    }
}

/// [`OptionCheck`] of option `option` offering level `offer` for a player with `have_levels` levels and `have_lapis` lapis in reach.
pub fn option_check(cfg: &EnchConfig, offer: i32, option: usize, have_levels: i32, have_lapis: i32, creative: bool) -> OptionCheck {
    OptionCheck { levels: table_cost(cfg, offer), required: table_required(cfg, offer), lapis: lapis_cost(cfg, option), have_levels, have_lapis, creative }
}

/// `is_enchantable(stack)` and not a book (unless `table.books`): a refused stack gets costs `[0, 0, 0]` (design 2.4).
pub fn table_accepts(cfg: &EnchConfig, stack: &ItemStack) -> bool {
    enchant::is_enchantable(stack) && (cfg.table_books || stack.id != BOOK)
}

/// `q = sum value(e) * (level / vanillaMax(e))^a + extraBonus * (n - 1)` (summed in entry order, from 0.0).
pub fn quality(cfg: &EnchConfig, entries: &[Entry]) -> f64 {
    let mut q = 0.0;
    for e in entries {
        // (an enchantment the rework knows nothing of - Luck of the Sea, Lure - adds nothing to the quality)
        let Some(i) = index_of_id(e.id) else { continue };
        q += cfg.quality_value[i] * ipow(f64::from(e.level) / f64::from(enchant::max_level(e.id)), cfg.quality_level_exponent);
    }
    q + cfg.quality_extra_bonus * (entries.len() as i64 - 1) as f64
}

/// `beta(L) = betaMax * t^p`, `t = clamp((L - start) / (full - start), 0, 1)`.
pub fn beta(cfg: &EnchConfig, offer: i32) -> f64 {
    let (s, f) = (cfg.bias_start_level, cfg.bias_full_level);
    let t = (f64::from(offer - s) / f64::from(f - s)).clamp(0.0, 1.0);
    cfg.bias_beta_max * ipow(t, cfg.bias_exponent)
}

/// The quality-biased generator (design 4.2): `bias.candidates` outcomes from the unchanged vanilla generator, one after
/// another from the same `Random`; K = 1 returns the first with no further draw (vanilla, draws included). Otherwise one
/// `nextInt(sum)` picks among the live candidates with weight `max(1, floor(1024 * 2^((q - qMax) * beta / ln 2)))`.
/// `None` when no candidate exists (nothing enchantable at this level: the click fails and nothing is consumed).
pub fn generate(cfg: &EnchConfig, random: &JavaRandom, item_id: i32, offer: i32) -> Option<Vec<Entry>> {
    let k = cfg.bias_candidates;
    let class = super::hoes::rework_class(item_id);
    let mut cands: Vec<Option<Vec<Entry>>> = (0..k).map(|_| enchant::enchantment_entries_as(random, item_id, offer, class, if cfg.table_unbreaking_any { &[34] } else { &[] })).collect();
    if cands.iter().all(Option::is_none) {
        return None;
    }
    if k == 1 {
        return cands.swap_remove(0);
    }
    let b = beta(cfg, offer);
    let qs: Vec<Option<f64>> = cands.iter().map(|c| c.as_ref().map(|e| quality(cfg, e))).collect();
    let q_max = qs.iter().flatten().copied().fold(f64::NEG_INFINITY, f64::max);
    let weights: Vec<i64> = qs
        .iter()
        .map(|q| match q {
            None => 0,
            Some(q) => ((1024.0 * exp2(b * (q - q_max) * LOG2_E)) as i64).max(1),
        })
        .collect();
    let mut r = i64::from(random.next_int_bounded(weights.iter().sum::<i64>() as i32));
    for (c, w) in cands.into_iter().zip(weights) {
        r -= w;
        if r < 0 {
            return c;
        }
    }
    unreachable!("the weighted pick ran past the candidates")
}

/// The above-vanilla roll (design 4.3). Eligible = entries whose enchantment is in `bonus.eligible` and whose level equals
/// its vanilla maximum. None: no draw. Else `r = nextInt(10000)`: `r < plus2` -> +2, `r < plus2 + plus1` -> +1, else
/// nothing; a bonus with several eligible entries draws `nextInt(count)` to pick which (pick order). Returns the entries and
/// the bonus (0, 1 or 2).
pub fn bonus_roll(cfg: &EnchConfig, random: &JavaRandom, entries: &[Entry]) -> (Vec<Entry>, u8) {
    let eligible: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| index_of_id(e.id).is_some_and(|i| cfg.bonus_eligible[i]) && e.level == enchant::max_level(e.id))
        .map(|(n, _)| n)
        .collect();
    if eligible.is_empty() {
        return (entries.to_vec(), 0);
    }
    let r = random.next_int_bounded(10_000);
    let plus: u8 = if r < cfg.bonus_plus2 {
        2
    } else if r < cfg.bonus_plus2 + cfg.bonus_plus1 {
        1
    } else {
        0
    };
    if plus == 0 {
        return (entries.to_vec(), 0);
    }
    let n = if eligible.len() == 1 { eligible[0] } else { eligible[random.next_int_bounded(eligible.len() as i32) as usize] };
    let mut out = entries.to_vec();
    out[n].level += i32::from(plus);
    (out, plus)
}
