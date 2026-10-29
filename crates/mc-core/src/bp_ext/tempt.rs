//! `bp_tempt`: animals follow food the way modern's `TemptGoal` does (user answer 6: they "often just randomly stop following you and don't
//! start refollowing you for a while").
//!
//! 1.6.4 (`TemptGoal.java`): the goal looks at the nearest player of any kind within 10, and follows only when that one holds the item; when it
//! ends (the player went out of the 10 blocks, or switched the item for a moment) `stop()` sets `delay = 100`, five seconds in which `canStart`
//! returns false even if the player is back at once. Modern (`TemptGoal`, `Attributes.TEMPT_RANGE` = 10): the nearest player *who holds a
//! tempting item* within the range (a nearer player with an empty hand does not mask you) and the wider food lists below.
//!
//! **Decision (docs/decisions/pending/backports-bp5.md)**: modern's `stop()` still has a `calmDown` of 100 ticks; the user's complaint is exactly that
//! pause, so with the switch on the goal has no pause: it starts again at the next selector check (every 3 ticks). Range 10, the stop distance 2.5
//! and the speeds are 1.6.4's (modern's are the same).

use mc_backports::{Backports, Feature};

const WHEAT_SEEDS: i32 = 295;
const PUMPKIN_SEEDS: i32 = 361;
const MELON_SEEDS: i32 = 362;
const CARROT: i32 = 391;
const POTATO: i32 = 392;

/// The goal's own item (what 1.6.4 registered it with) and the item a player holds: does the goal follow it.
/// Chicken: every seed that exists in 1.6.4 (modern: wheat, melon, pumpkin, beetroot seeds, torchflower, pitcher). Pig (the carrot goal): carrot
/// and potato (modern: also beetroot). Cow, sheep, mooshroom: wheat, as before. Horses get their own goals (golden carrot, golden apple) in `new_animal`.
/// With the switch off only the goal's own item matches (1.6.4).
pub fn accepts(b: Backports, goal_item: i32, held: i32) -> bool {
    if held == goal_item {
        return true;
    }
    if !b.is(Feature::Tempt) {
        return false;
    }
    match goal_item {
        WHEAT_SEEDS => matches!(held, PUMPKIN_SEEDS | MELON_SEEDS),
        CARROT => held == POTATO,
        _ => false,
    }
}

/// The two goals a horse gets (modern `AbstractHorse`: golden carrot, golden apple and enchanted golden apple at 1.25, priority 3); 1.6.4's golden apple
/// id 322 covers both apples.
pub const HORSE_ITEMS: [i32; 2] = [396, 322];
pub const HORSE_SPEED: f64 = 1.25;
pub const HORSE_PRIORITY: i32 = 3;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_food_lists_widen_only_with_the_switch_on() {
        let on = Backports::all();
        let off = Backports::none();
        for seed in [295, 361, 362] {
            assert!(accepts(on, 295, seed), "a chicken follows seed {seed}");
        }
        assert!(accepts(off, 295, 295));
        assert!(!accepts(off, 295, 362) && !accepts(off, 295, 361), "1.6.4: wheat seeds only");
        assert!(accepts(on, 391, 392) && !accepts(off, 391, 392), "a pig follows a potato");
        assert!(!accepts(on, 391, 296), "not wheat");
        assert!(!accepts(on, 296, 295) && accepts(on, 296, 296), "a cow wants wheat, not seeds");
        assert!(!accepts(on, 398, 391), "the carrot-on-a-stick goal stays itself");
    }
}
