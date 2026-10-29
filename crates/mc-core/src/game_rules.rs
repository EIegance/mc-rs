//! `GameRules`: the named rules of a world (a `TreeMap` of strings), as `/gamerule` reads and sets them and level.dat keeps them.

use std::collections::BTreeMap;

/// The rules of a world: `name` -> value text. The gameplay code reads the bools it needs through [`GameRules::get_bool`].
#[derive(Clone, Debug)]
pub struct GameRules {
    values: BTreeMap<String, String>,
}

impl Default for GameRules {
    fn default() -> Self {
        Self::new()
    }
}

impl GameRules {
    /// `new GameRules()`: the nine rules of 1.6.4 with their defaults, and `announceSleep` (ours, default on: a world
    /// saved without it reads this default).
    pub fn new() -> Self {
        let mut r = Self { values: BTreeMap::new() };
        for (k, v) in [
            ("announceSleep", "true"),
            ("doFireTick", "true"),
            ("mobGriefing", "true"),
            ("keepInventory", "false"),
            ("doMobSpawning", "true"),
            ("doMobLoot", "true"),
            ("doTileDrops", "true"),
            ("commandBlockOutput", "true"),
            ("naturalRegeneration", "true"),
            ("doDaylightCycle", "true"),
        ] {
            r.add(k, v);
        }
        r
    }

    pub fn add(&mut self, name: &str, value: &str) {
        self.values.insert(name.to_string(), value.to_string());
    }

    /// `set(name, value)`: an unknown rule is added.
    pub fn set(&mut self, name: &str, value: &str) {
        self.values.insert(name.to_string(), value.to_string());
    }

    /// `get(name)`: "" for a rule that is not there.
    pub fn get(&self, name: &str) -> String {
        self.values.get(name).cloned().unwrap_or_default()
    }

    /// `getBoolean(name)`: `Boolean.parseBoolean` of the text (true for "true" in any case), false when the rule is not there.
    pub fn get_bool(&self, name: &str) -> bool {
        self.values.get(name).is_some_and(|v| v.eq_ignore_ascii_case("true"))
    }

    pub fn contains(&self, name: &str) -> bool {
        self.values.contains_key(name)
    }

    /// `getAll()`: the names in order.
    pub fn all(&self) -> Vec<String> {
        self.values.keys().cloned().collect()
    }

    /// The rules in order, for level.dat.
    pub fn iter(&self) -> impl Iterator<Item = (&String, &String)> {
        self.values.iter()
    }
}
