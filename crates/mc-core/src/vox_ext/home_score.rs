//! VOX alpha 2, package E3: pure rules (no world access) of moving house: the score of a home, the move test, the cooldown, the role tier.
//! (`docs/extensions/villagers/ALPHA2.md` E3.)

/// The score of a home: `space_score` when its space is met, plus the decor categories (at most `decor_cap`).
pub fn home_score(space_score: i32, decor_cap: i32, space_ok: bool, cats: u32) -> i32 {
    (if space_ok { space_score } else { 0 }) + (cats.count_ones() as i32).min(decor_cap)
}

/// A candidate home is worth moving to: it passes space and scores higher than the current one.
pub fn moves_to(current: i32, candidate: i32, candidate_space_ok: bool) -> bool {
    candidate_space_ok && candidate > current
}

/// At most one move per `cooldown` days (`moved_day` -1: never moved).
pub fn cooled_down(day: i64, moved_day: i64, cooldown: i32) -> bool {
    moved_day < 0 || day - moved_day >= cooldown as i64
}

/// The tier of a workstation's role: 0 none, 1 basic, 2 advanced.
pub fn role_tier(basic: bool, adv: bool) -> i32 {
    if adv {
        2
    } else if basic {
        1
    } else {
        0
    }
}

/// A stable stagger in `0..span` from a block position (the pens' work does not start for every keeper at the same tick).
pub fn stagger(p: [i32; 3], span: i32) -> i32 {
    let h = (p[0].wrapping_mul(73856093) ^ p[1].wrapping_mul(19349663) ^ p[2].wrapping_mul(83492791)) as u32;
    (h % span.max(1) as u32) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_decorated_room_beats_a_bare_one_and_space_is_required() {
        let bare = home_score(10, 4, true, 0);
        let deco = home_score(10, 4, true, 0b1011);
        assert_eq!((bare, deco), (10, 13));
        assert_eq!(home_score(10, 4, true, 0b11_1111), 14);
        assert!(moves_to(bare, deco, true));
        assert!(!moves_to(deco, bare, true));
        // a lavishly decorated closet that fails space never wins
        assert!(!moves_to(0, home_score(10, 4, false, 0b1111), false));
        // an equal score is not worth the walk
        assert!(!moves_to(13, 13, true));
    }

    #[test]
    fn the_cooldown_and_the_tiers() {
        assert!(cooled_down(5, -1, 2));
        assert!(!cooled_down(5, 4, 2));
        assert!(cooled_down(6, 4, 2));
        assert!(role_tier(true, true) > role_tier(true, false) && role_tier(true, false) > role_tier(false, false));
        assert!(stagger([1, 2, 3], 4000) < 4000);
    }
}
