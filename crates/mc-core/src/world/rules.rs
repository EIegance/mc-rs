//! `/gamerule`: the rules the port acts on are mirrored into the world's fields (`GameRules.set` -> `do_mob_spawning`, ...).

use super::World;

impl World {
    /// After `game_rules.set(name, ..)`: the fields that mirror the rule follow it.
    pub fn apply_game_rule(&mut self, name: &str) {
        let v = self.game_rules.get_bool(name);
        match name {
            "doMobSpawning" => self.do_mob_spawning = v,
            "mobGriefing" => self.mob_griefing = v,
            _ => {}
        }
    }
}
