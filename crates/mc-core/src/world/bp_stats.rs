//! `bp_more_stats` (BP-4): the hooks that count the modern statistics (`bp_ext::stats`). Each one is a call of [`World::bp_stat`], which does
//! nothing with the backport off, in a client's world (the server counts; the client's body counts only the local ones) and for an amount of 0.

use super::*;
use crate::bp_ext::stats as bs;
use mc_backports::Feature;

impl World {
    /// Whether the new counters are being kept in this world (a server's world with `bp_more_stats` on).
    pub fn more_stats(&self) -> bool {
        self.backports.is(Feature::MoreStats) && !self.is_multiplayer
    }

    /// `player.incrementStat(stat, amount)` of a counter in the `bp_ext::stats` range: the server sends it as packet 200.
    pub fn bp_stat(&mut self, player: u64, stat: i32, amount: i32) {
        if amount != 0 && self.more_stats() {
            self.entity_notify(EntityEvent::Stat { player, stat, amount });
        }
    }

    /// The counter of an item in a block of ids (`bp_ext::stats::PICKED_UP` ...), counted for the player.
    pub fn bp_item_stat(&mut self, player: u64, block_base: i32, item: i32, amount: i32) {
        if let Some(stat) = bs::of(block_base, item) {
            self.bp_stat(player, stat, amount);
        }
    }

    /// A kill of the player: the mob type of the victim (`bp_ext::stats::KILLED`).
    pub(super) fn bp_killed(&mut self, player: u64, mob_type: i32) {
        self.bp_item_stat(player, bs::KILLED, mob_type, 1);
    }

    /// The death of a player: killed by the mob type of the last attacker (if there is one) and the "time since death" counter back to 0.
    pub(super) fn bp_player_died(&mut self, player: u64, attacker: Option<u64>) {
        if !self.more_stats() {
            return;
        }
        if let Some(t) = attacker.and_then(|a| self.entity_or_ghost(a)).and_then(bs::type_of) {
            self.bp_item_stat(player, bs::KILLED_BY, t, 1);
        }
        self.bp_stat(player, bs::TIME_SINCE_DEATH, bs::RESET);
    }
}
