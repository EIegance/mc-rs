//! `GameRules`: the named rules of a world (a `TreeMap` of strings), as `/gamerule` reads and sets them and level.dat keeps them.
//!
//! Our rules that vanilla does not have and whose default is not written to level.dat (`announceSleep`, `doWeatherCycle`) are listed by
//! [`GameRules::all`] and read with their default by [`GameRules::get`], but they are in the map, and so in level.dat, only once
//! they are set (or loaded from a level.dat that has them). A fresh world's level.dat therefore has the nine vanilla keys only.

use std::collections::{BTreeMap, BTreeSet};

/// Our rules with a default, not written to level.dat until set: `name` -> default text.
const UNWRITTEN_DEFAULTS: [(&str, &str); 2] = [("announceSleep", "true"), ("doWeatherCycle", "true")];

fn unwritten_default(name: &str) -> Option<&'static str> {
    UNWRITTEN_DEFAULTS.iter().find(|(k, _)| *k == name).map(|(_, v)| *v)
}

/// The rules of a world: `name` -> value text. The gameplay code reads the bools it needs through [`GameRules::get_bool`].
#[derive(Clone, Debug)]
pub struct GameRules {
    values: BTreeMap<String, String>,
    /// Rules that are read but not listed or found by [`GameRules::contains`] (see [`GameRules::hide`]).
    hidden: BTreeSet<String>,
}

impl Default for GameRules {
    fn default() -> Self {
        Self::new()
    }
}

impl GameRules {
    /// `new GameRules()`: the nine rules of 1.6.4 with their defaults (`announceSleep` is not among them: see the module doc).
    pub fn new() -> Self {
        let mut r = Self { values: BTreeMap::new(), hidden: BTreeSet::new() };
        for (k, v) in [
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

    /// `get(name)`: the value, or the default of one of ours that is not set; "" for a rule that is not there.
    pub fn get(&self, name: &str) -> String {
        self.text(name).to_string()
    }

    fn text(&self, name: &str) -> &str {
        match self.values.get(name) {
            Some(v) => v.as_str(),
            None => unwritten_default(name).unwrap_or(""),
        }
    }

    /// `getBoolean(name)`: `Boolean.parseBoolean` of the text (true for "true" in any case), false when the rule is not there.
    pub fn get_bool(&self, name: &str) -> bool {
        self.text(name).eq_ignore_ascii_case("true")
    }

    pub fn contains(&self, name: &str) -> bool {
        !self.hidden.contains(name) && (self.values.contains_key(name) || unwritten_default(name).is_some())
    }

    /// Takes a rule out of `/gamerule`'s view (`contains`, `all`) while its value still reads: the oracle harness does this for
    /// `announceSleep`, as the vanilla golden servers have no such rule.
    pub fn hide(&mut self, name: &str) {
        self.hidden.insert(name.to_string());
    }

    /// Puts a rule hidden by [`GameRules::hide`] back in view.
    pub fn unhide(&mut self, name: &str) {
        self.hidden.remove(name);
    }

    /// `getAll()`: the names in order (ours with a default included, set or not).
    pub fn all(&self) -> Vec<String> {
        let names: BTreeSet<String> = self.values.keys().cloned().chain(UNWRITTEN_DEFAULTS.iter().map(|(k, _)| k.to_string())).collect();
        names.into_iter().filter(|k| !self.hidden.contains(k)).collect()
    }

    /// The rules in order, for level.dat: only the ones in the map (see the module doc).
    pub fn iter(&self) -> impl Iterator<Item = (&String, &String)> {
        self.values.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::GameRules;

    #[test]
    fn a_fresh_set_of_rules_has_no_announce_sleep_key_until_it_is_set() {
        let mut r = GameRules::new();
        assert!(r.iter().all(|(k, _)| k != "announceSleep"), "level.dat keys: {:?}", r.iter().collect::<Vec<_>>());
        assert_eq!(r.iter().count(), 9);
        // read: its default, listed, but not in the map
        assert!(r.get_bool("announceSleep"));
        assert_eq!(r.get("announceSleep"), "true");
        assert!(r.contains("announceSleep"));
        assert!(r.all().iter().any(|k| k == "announceSleep"));
        assert!(r.all().iter().any(|k| k == "doDaylightCycle"));
        // set: now it is written, with the value given
        r.set("announceSleep", "false");
        assert!(!r.get_bool("announceSleep"));
        assert!(r.iter().any(|(k, v)| k == "announceSleep" && v == "false"));
    }

    #[test]
    fn an_unknown_rule_is_not_there() {
        let r = GameRules::new();
        assert!(!r.contains("noSuchRule"));
        assert!(!r.get_bool("noSuchRule"));
        assert_eq!(r.get("noSuchRule"), "");
    }

    #[test]
    fn a_hidden_rule_is_not_listed_but_still_reads() {
        let mut r = GameRules::new();
        r.set("announceSleep", "false");
        r.hide("announceSleep");
        assert!(!r.contains("announceSleep"));
        assert!(r.all().iter().all(|k| k != "announceSleep"));
        assert!(!r.get_bool("announceSleep"));
    }
}
