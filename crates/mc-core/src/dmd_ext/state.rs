//! The world-side runtime of Dynamic Mob Difficulty (design 1.1): the shared config, the reload epoch, the exempt set and the
//! extension's own Random. `World.dmd` is `None` (the default) with the extension off.

use super::config::DmdConfig;
use mc_jvm::JavaRandom;
use std::collections::HashSet;
use std::sync::Arc;

/// Mixed into the world seed for [`DmdWorld::random`] (the extension never draws a vanilla Random).
pub const RANDOM_SEED_MIX: i64 = 0x444D_445F_5241_4E44;

/// The key of the modifiers now on a mob: the target's entity id, its (capped) level and the reload epoch (design 2.1).
pub type AppliedKey = (u64, i32, u32);

/// Per mob state (design 2.3; `Copy`, never saved, never part of an estate dump). Later slices add the ability state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DmdMobState {
    /// The index of the mob's kind in [`super::MOBS`].
    pub mob: u8,
    /// The key the modifiers on the mob were computed for (`None`: none are on it).
    pub applied: Option<AppliedKey>,
    /// The damage bonus its arrows get (0 = vanilla arrows): `damage.arrows` and a skeleton.
    pub arrow_bonus: f64,
}

impl DmdMobState {
    /// The state of a fresh mob of the kind at `mob` in [`super::MOBS`]: nothing applied.
    pub fn new(mob: u8) -> DmdMobState {
        DmdMobState { mob, applied: None, arrow_bonus: 0.0 }
    }
}

#[derive(Debug)]
pub struct DmdWorld {
    pub config: Arc<DmdConfig>,
    /// Bumped by every config or exemption change: each mob re-applies its modifiers when it differs from the one it applied.
    pub epoch: u32,
    /// The exempt usernames, lower-cased.
    pub exempt: HashSet<String>,
    /// The extension's own Random (tracking pings, leap noise, lunge chance); seeded `world seed ^ RANDOM_SEED_MIX`.
    pub random: JavaRandom,
    /// The largest detection bonus (blocks) among the online non-exempt players this tick; 0 = the vanilla query.
    pub max_detect_bonus: f64,
}

impl DmdWorld {
    /// The runtime of a world with `seed`, starting from `config` (its `exempt.players` become the exempt set).
    pub fn new(config: Arc<DmdConfig>, seed: i64) -> DmdWorld {
        let exempt = config.exempt_players.iter().map(|n| n.to_lowercase()).collect();
        DmdWorld { config, epoch: 0, exempt, random: JavaRandom::new(seed ^ RANDOM_SEED_MIX), max_detect_bonus: 0.0 }
    }

    /// Replaces the config (a `/mobdifficulty reload`): the exempt set follows it and every mob re-applies.
    pub fn set_config(&mut self, config: Arc<DmdConfig>) {
        self.exempt = config.exempt_players.iter().map(|n| n.to_lowercase()).collect();
        self.config = config;
        self.epoch = self.epoch.wrapping_add(1);
    }

    /// Is this username exempt (case-insensitive)?
    pub fn is_exempt(&self, name: &str) -> bool {
        self.exempt.contains(&name.to_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_runtime_takes_the_exempt_list_and_a_seeded_random() {
        let cfg = DmdConfig { exempt_players: vec!["alice".into()], ..DmdConfig::default() };
        let d = DmdWorld::new(Arc::new(cfg), 12345);
        assert!(d.is_exempt("Alice") && !d.is_exempt("bob"));
        assert_eq!((d.epoch, d.max_detect_bonus), (0, 0.0));
        let same = JavaRandom::new(12345 ^ RANDOM_SEED_MIX);
        assert_eq!(d.random.internal_seed(), same.internal_seed());
        assert_ne!(DmdWorld::new(Arc::new(DmdConfig::default()), 1).random.internal_seed(), DmdWorld::new(Arc::new(DmdConfig::default()), 2).random.internal_seed());
    }

    #[test]
    fn set_config_bumps_the_epoch_and_replaces_the_exempt_set() {
        let mut d = DmdWorld::new(Arc::new(DmdConfig { exempt_players: vec!["alice".into()], ..DmdConfig::default() }), 0);
        d.set_config(Arc::new(DmdConfig { exempt_players: vec!["bob".into()], ..DmdConfig::default() }));
        assert_eq!(d.epoch, 1);
        assert!(!d.is_exempt("alice") && d.is_exempt("BOB"));
    }
}
