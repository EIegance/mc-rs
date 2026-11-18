//! VOX alpha 4 (A4-1, "why is my village unhappy"): the price of a trade taken apart. Pure functions; the trade screen's tooltip reads what
//! [`breakdown`] returns and the numbers always add up: `base x 10 + the four steps = shown x 10` (tenths of a unit).
//!
//! The real price is `player_mult(price_mult(adults, happiness), stranger)` = `size x happiness`, clamped to `price.min ..= price.max`, then
//! `x (1 + fee)` for a stranger ([`super::trades`]). VOX has no reputation: who the player is (member or stranger) is the only personal part.

use super::config::VoxConfig;
use super::trades::{self, is_buy};
use super::types::VoxOffer;

/// Whose price it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    /// A member or King of the village's Ledger: no fee.
    Member,
    /// A stranger of a village with a Ledger: the fee.
    Stranger,
    /// A village without a Ledger: everyone pays the fee.
    NoLedger,
    /// A villager outside any village: everyone pays the fee.
    NoVillage,
}

impl Who {
    pub fn pays_fee(self) -> bool {
        self != Who::Member
    }
}

/// The factors of a player's price multiplier, in the order they apply.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PriceFactors {
    pub who: Who,
    /// The village size factor ([`trades::size_mult`]).
    pub size: f64,
    /// The happiness factor ([`super::happiness::price_happy`]).
    pub happy: f64,
    /// `clamped / (size x happy)`: 1 unless the product left `price.min ..= price.max`.
    pub clamp: f64,
    /// The personal step: `1 + fee` for a stranger, else 1.
    pub stranger: f64,
    /// The defender's discount (`moments::defender_mult`; 1.0 for none), its own last step ([`PriceFactors::with_defender`]; audit M2: folded
    /// into the fee it showed as a smaller "stranger fee", and as a negative "rounding" for a member).
    pub defender: f64,
}

impl PriceFactors {
    /// The factors with a defender's discount (`moments::defender_mult`, 1.0 for none).
    pub fn with_defender(mut self, mult: f64) -> PriceFactors {
        self.defender = mult;
        self
    }

    /// The member multiplier (the clamped `size x happiness`), the one [`trades::price_mult`] returns.
    pub fn member_mult(&self) -> f64 {
        self.size * self.happy * self.clamp
    }

    /// The multiplier the player pays; equals [`trades::player_mult`] of the member multiplier.
    pub fn mult(&self) -> f64 {
        self.member_mult() * self.stranger * self.defender
    }
}

/// The factors for a village of `adults` villagers at happiness `h`, for `who`. `mult()` is `trades::player_mult(trades::price_mult(..), who.pays_fee())`.
pub fn price_factors(adults: i32, h: i32, who: Who, cfg: &VoxConfig) -> PriceFactors {
    let size = trades::size_mult(adults, cfg);
    let happy = super::happiness::price_happy(h, cfg);
    let raw = size * happy;
    let clamp = if raw > 0.0 { raw.clamp(cfg.price_min, cfg.price_max) / raw } else { 1.0 };
    PriceFactors { who, size, happy, clamp, stranger: if who.pays_fee() { 1.0 + cfg.price_stranger_fee } else { 1.0 }, defender: 1.0 }
}

/// What a price row counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The player pays emeralds.
    Sell,
    /// The player gives items for one emerald.
    Buy,
    /// A cheap sell whose emerald price stays and the amount the player gets changes.
    Scaled,
}

/// The price of one offer in pieces: `base` whole units, five steps in tenths (size, happiness, clamp, stranger fee, defender discount), `shown` the
/// units the offer really asks for (or gives). `base x 10 + sum of the steps = shown x 10`, always; the last step that is there carries the rounding
/// (the fee step without a discount, so a price without one reads as before; the discount step with one).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Breakdown {
    pub mode: Mode,
    pub base: i32,
    pub steps: [i32; 5],
    pub shown: i32,
}

impl Breakdown {
    pub fn total_tenths(&self) -> i32 {
        self.base * 10 + self.steps.iter().sum::<i32>()
    }
}

/// The breakdown of a stored offer at the player's factors. `shown` is what [`trades::priced_offer`] makes of it (emeralds, items, or the result's count).
pub fn breakdown(o: &VoxOffer, f: &PriceFactors) -> Breakdown {
    let mm = f.mult();
    let (mode, base, shown) = if is_buy(o) {
        let (a, b) = trades::buy_split(o.a.size, mm);
        (Mode::Buy, o.a.size, a + b)
    } else if o.a.size <= 3 && o.r.size >= 4 && o.b.is_none() {
        (Mode::Scaled, o.r.size, (((o.r.size as f64 / mm) + 1e-9).floor() as i32).clamp(1, 64))
    } else {
        (Mode::Sell, o.a.size, ((o.a.size as f64 * mm).round() as i32).max(1))
    };
    // the running value after each factor, in tenths; a scaled offer divides (a dearer village gives fewer items)
    let b = f64::from(base) * 10.0;
    let after = |m: f64| if mode == Mode::Scaled { b / m } else { b * m };
    let fee_end = if (f.defender - 1.0).abs() < 1e-12 { shown * 10 } else { after(f.member_mult() * f.stranger).round() as i32 };
    let c = [
        b.round() as i32,
        after(f.size).round() as i32,
        after(f.size * f.happy).round() as i32,
        after(f.member_mult()).round() as i32,
        fee_end,
        shown * 10,
    ];
    Breakdown { mode, base, steps: [c[1] - c[0], c[2] - c[1], c[3] - c[2], c[4] - c[3], c[5] - c[4]], shown }
}

/// The breakdowns of all stored offers, in order.
pub fn breakdowns(offers: &[VoxOffer], f: &PriceFactors) -> Vec<Breakdown> {
    offers.iter().map(|o| breakdown(o, f)).collect()
}

/// Percent of a factor over 1, rounded (1.1 -> 10, 0.88 -> -12).
pub fn pct(factor: f64) -> i32 {
    ((factor - 1.0) * 100.0).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::ItemStack;
    use crate::vox_ext::trades::EMERALD;

    fn payment_items(a: &ItemStack, b: Option<&ItemStack>) -> i32 {
        a.size + b.map_or(0, |s| s.size)
    }

    fn cfg() -> VoxConfig {
        VoxConfig::default()
    }

    fn sell(e: i32, n: i32) -> VoxOffer {
        VoxOffer { a: ItemStack::new(EMERALD, e, 0), b: None, r: ItemStack::new(297, n, 0), uses: 0, max: 8, tier: 1 }
    }

    fn buy(n: i32) -> VoxOffer {
        VoxOffer { a: ItemStack::new(296, n, 0), b: None, r: ItemStack::new(EMERALD, 1, 0), uses: 0, max: 8, tier: 1 }
    }

    #[test]
    fn the_factors_multiply_to_the_players_multiplier() {
        let c = cfg();
        for adults in [0, 10, 20, 40, 100] {
            for h in [0, 25, 50, 75, 100] {
                for who in [Who::Member, Who::Stranger, Who::NoLedger, Who::NoVillage] {
                    let f = price_factors(adults, h, who, &c);
                    let want = trades::player_mult(trades::price_mult(adults, h, &c), who.pays_fee(), &c);
                    assert!((f.mult() - want).abs() < 1e-9, "{adults} {h} {who:?}: {} vs {want}", f.mult());
                }
            }
        }
    }

    #[test]
    fn every_breakdown_adds_up_to_the_price_the_offer_asks() {
        let c = cfg();
        for adults in [0, 12, 25, 60, 200] {
            for h in [0, 40, 50, 100] {
                for who in [Who::Member, Who::Stranger] {
                    let f = price_factors(adults, h, who, &c);
                    let mm = f.mult();
                    for o in [sell(1, 1), sell(2, 6), sell(9, 1), sell(14, 1), sell(37, 1), buy(10), buy(26), buy(64)] {
                        let b = breakdown(&o, &f);
                        assert_eq!(b.total_tenths(), b.shown * 10, "{o:?} at {adults}/{h}/{who:?}");
                        // the same number the trade menu shows
                        let t = trades::priced_offer(&o, mm, &c);
                        match b.mode {
                            Mode::Sell => {
                                let paid = if t.primary.id == EMERALD { t.primary.size } else { t.primary.size * 9 + t.secondary.as_ref().map_or(0, |s| s.size) };
                                assert_eq!(paid, b.shown, "{o:?}");
                            }
                            Mode::Buy => assert_eq!(payment_items(&t.primary, t.secondary.as_ref()), b.shown, "{o:?}"),
                            Mode::Scaled => assert_eq!(t.result.size, b.shown, "{o:?}"),
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_stranger_fee_is_the_last_step_and_a_member_pays_none() {
        let c = cfg();
        // 20 adults at happiness 50: size +20 %, happiness -5 %, member x1.14
        let o = sell(10, 1);
        let m = breakdown(&o, &price_factors(20, 50, Who::Member, &c));
        assert_eq!((m.base, m.shown), (10, 11));
        assert_eq!(m.steps[0], 20, "size: 10 x 1.2 = 12 -> +2.0");
        assert!(m.steps[1] < 0, "a good mood cuts the price");
        let s = breakdown(&o, &price_factors(20, 50, Who::Stranger, &c));
        assert_eq!(s.shown, 17, "10 x 1.71 = 17.1");
        assert!(s.steps[3] > 50, "the fee is the big last step: {s:?}");
        assert_eq!(m.steps[..3], s.steps[..3], "the same first three steps");
        assert_eq!((m.steps[4], s.steps[4]), (0, 0), "no discount, no discount step");
    }

    #[test]
    fn a_defenders_discount_is_its_own_step_after_the_fee() {
        let c = cfg();
        let o = sell(10, 1);
        for who in [Who::Stranger, Who::Member] {
            let plain = price_factors(20, 50, who, &c);
            let f = plain.with_defender(0.8);
            assert!((f.mult() - plain.mult() * 0.8).abs() < 1e-9);
            assert_eq!(pct(f.stranger), pct(plain.stranger), "the fee reads as the fee: {who:?}");
            assert_eq!(pct(f.defender), -20);
            let b = breakdown(&o, &f);
            assert_eq!(b.total_tenths(), b.shown * 10, "{who:?}");
            assert_eq!(b.shown, trades::priced_offer(&o, f.mult(), &c).primary.size, "{who:?}");
            assert!(b.steps[4] < 0, "the discount takes money off: {b:?}");
            if who == Who::Stranger {
                assert!(b.steps[3] > 50, "the whole fee, not fee x discount: {b:?}");
            } else {
                assert_eq!(b.steps[3], 0, "a member pays no fee: {b:?}");
            }
        }
    }

    #[test]
    fn the_clamp_shows_when_the_limits_held_the_price() {
        // (the defaults never reach their limits: size x happiness tops out at exactly price.max; a tighter config does)
        let c = VoxConfig { price_max: 1.3, price_min: 0.9, ..cfg() };
        let f = price_factors(500, 0, Who::Member, &c);
        assert!(f.clamp < 1.0 && (f.member_mult() - 1.3).abs() < 1e-9);
        let b = breakdown(&sell(20, 1), &f);
        assert!(b.steps[2] < 0, "the cap takes money off the product: {b:?}");
        assert_eq!(b.total_tenths(), b.shown * 10);
        // a happy tiny village is held at price.min
        let low = price_factors(0, 100, Who::Member, &c);
        assert!(low.clamp > 1.0 && (low.member_mult() - 0.9).abs() < 1e-9);
        let b = breakdown(&sell(20, 1), &low);
        assert!(b.steps[2] > 0, "{b:?}");
        assert_eq!(b.total_tenths(), b.shown * 10);
    }

    #[test]
    fn a_scaled_offer_gives_fewer_items_in_a_dear_village() {
        let c = cfg();
        let f = price_factors(30, 20, Who::Stranger, &c);
        let o = sell(1, 8);
        let b = breakdown(&o, &f);
        assert_eq!(b.mode, Mode::Scaled);
        assert!(b.shown < 8, "{b:?}");
        assert_eq!(b.total_tenths(), b.shown * 10);
        assert_eq!(pct(1.1), 10);
        assert_eq!(pct(0.88), -12);
    }
}
