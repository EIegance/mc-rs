//! `bp_witch_spawn`: witches join the overworld's hostile spawn pool, as in modern Minecraft (weight 5 there against 100 for the common mobs;
//! here 1 against the 10 of the zombie, skeleton, creeper and spider: about 1 in 50 of the picks with the slime and the enderman in the list).
//! Not in the Nether (biome 8), the End (9) or on mushroom islands (14, 15), whose lists are empty or their own. Witch huts keep their own list
//! (`World::pick_spawn_entry` takes it before this runs).

/// The witch's entry: name, weight, minimum and maximum group size.
pub const WITCH_ENTRY: (&str, i32, i32, i32) = ("Witch", 1, 1, 1);

/// Adds the witch to a biome's monster list (the vanilla list, built by `monster_entries`), at the end. A biome with no monsters or a dimension's own list
/// keeps its list.
pub fn add_witch(entries: &mut Vec<(&'static str, i32, i32, i32)>, biome: i32) {
    if matches!(biome, 8 | 9 | 14 | 15) {
        return;
    }
    entries.push(WITCH_ENTRY);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_witch_is_added_at_the_end_with_weight_one_except_in_the_nether_the_end_and_on_mushroom_islands() {
        let base = vec![("Spider", 10, 4, 4), ("Zombie", 10, 4, 4)];
        let mut with = base.clone();
        add_witch(&mut with, 1);
        assert_eq!(with, [("Spider", 10, 4, 4), ("Zombie", 10, 4, 4), ("Witch", 1, 1, 1)]);
        for biome in [8, 9, 14, 15] {
            let mut v = base.clone();
            add_witch(&mut v, biome);
            assert_eq!(v, base, "biome {biome}");
        }
    }
}
