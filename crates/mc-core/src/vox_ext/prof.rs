//! VOX professions: which villager may take which job (plan 1.1: families, the lock, the claim rules). Pure functions.

use super::types::Prof;

/// Whether a villager of the 1.6.4 `family` may take the profession `p`.
///
/// A villager born or spawned under VOX has no family limit (`converted` false); a converted 1.6.4 villager may only take the workstations of
/// its family (a 1.6.4 smith can become an armorer, weaponsmith, toolsmith, mason or guard). The generic family 5 (unemployed, nitwit,
/// Consul) may take any profession except the nitwit, which nobody takes.
pub fn can_take(family: i32, converted: bool, p: Prof) -> bool {
    match p {
        Prof::Unemployed | Prof::Nitwit | Prof::Bandit => false,
        // the Consul's workstation (the Ledger) is open to every villager
        Prof::Consul => true,
        _ => !converted || family == 5 || p.family() == family,
    }
}

/// Every profession a villager of `family` may claim a workstation for (in id order).
pub fn claimable(family: i32, converted: bool) -> Vec<Prof> {
    Prof::ALL.iter().copied().filter(|p| can_take(family, converted, *p)).collect()
}

/// Whether the profession is locked: from level 2 on, or after its first trade (plan 1.1).
pub fn is_locked(level: i32, traded: bool) -> bool {
    level >= 2 || traded
}

/// Whether the profession has levels, offers and a workstation role (the nitwit, the unemployed and the Consul have no trades).
pub fn trades(p: Prof) -> bool {
    !matches!(p, Prof::Unemployed | Prof::Nitwit | Prof::Consul | Prof::Bandit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_converted_smith_may_only_take_smith_family_jobs() {
        for p in [Prof::Armorer, Prof::Weaponsmith, Prof::Toolsmith, Prof::Mason, Prof::Guard] {
            assert!(can_take(3, true, p), "{p:?}");
        }
        assert!(!can_take(3, true, Prof::Farmer));
        assert!(!can_take(3, true, Prof::Librarian));
        assert!(can_take(3, false, Prof::Farmer), "no family limit for a villager born under VOX");
        assert!(!can_take(0, false, Prof::Nitwit));
        assert!(can_take(0, true, Prof::Consul));
        assert_eq!(claimable(2, true), vec![Prof::Cleric, Prof::Consul]);
    }

    #[test]
    fn the_lock_comes_at_level_two_or_a_first_trade() {
        assert!(!is_locked(1, false));
        assert!(is_locked(2, false) && is_locked(1, true));
        assert!(trades(Prof::Farmer) && !trades(Prof::Nitwit) && !trades(Prof::Consul));
    }
}
