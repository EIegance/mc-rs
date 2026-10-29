//! The extension `stats-survival-only` (STATS-SURVIVAL, not vanilla, default off): a statistic does not count while the player is in creative
//! or adventure mode. Hardcore is survival and counts. Achievements are not paused (their rule is unchanged), and the restart of a timer
//! (`bp_ext::stats::RESET`, time since the last death or rest) is not a count, so it still goes through.
//!
//! Every count reaches the player as packet 200 from `EntityEvent::Stat` (the tracker), so this one check covers the vanilla and the
//! `bp_more_stats` counters. The client pauses its own local counters the same way (`client/src/client_stats.rs`).
//! Off (the core default), the check is a single `false` and nothing changes.

use mc_core::entity::Entity;
use mc_core::world::World;

/// Whether the count `stat += amount` of `player` is paused: the setting is on, the player is in a mode other than survival (`game_mode`
/// 1 creative or 2 adventure), and the count is neither an achievement nor a timer's restart. A player who is not in the world counts.
pub fn paused(on: bool, world: &World, player: u64, stat: i32, amount: i32) -> bool {
    if !on || amount == mc_core::bp_ext::stats::RESET || mc_core::stats::is_achievement(stat) {
        return false;
    }
    matches!(world.entity_map.get(&player), Some(Entity::Player(p)) if p.game_mode != 0)
}
