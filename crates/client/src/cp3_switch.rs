//! CLIENT-PLAN-3 A/B switches (diagnostics, not settings): `MC_CP3_OFF=notify,integ` puts the named streaming optimisations back to the old code path
//! (same picture and behaviour either way, so there is no player-facing option; the switch lets one binary be measured against itself and gives a way
//! back should one of them ever misbehave). Read once.
//!
//! `notify` NOTIFY-DEDUP (`Game::collect_dirty`), `integ` INTEG-SCAN (`Game::integrate`).

use std::sync::OnceLock;

/// Whether the optimisation `name` is switched off.
pub fn off(name: &str) -> bool {
    static LIST: OnceLock<String> = OnceLock::new();
    let list = LIST.get_or_init(|| std::env::var("MC_CP3_OFF").unwrap_or_default());
    !list.is_empty() && list.split(',').any(|t| t.trim() == name)
}

#[cfg(test)]
mod tests {
    #[test]
    fn nothing_is_off_by_default() {
        // (the variable is not set in the test environment; `off` reads it once)
        if std::env::var_os("MC_CP3_OFF").is_none() {
            assert!(!super::off("notify") && !super::off("integ"));
        }
    }
}
