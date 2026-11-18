//! Names for ids (COMMANDS, the `modern_commands` extension; not vanilla): items and blocks, potion effects, enchantments, entities,
//! biomes and structures as `/give`, `/effect`, `/enchant`, `/summon`, `/locate`, `/setblock` and the like take them. A name is case
//! insensitive, `minecraft:` is optional, spaces and dashes count as underscores; a number keeps meaning the id (the callers try the
//! number first).

use mc_core::biome::Biome;

/// A name as it is compared: lower case, without the `minecraft:` prefix, `-` and ` ` as `_`.
pub fn norm(s: &str) -> String {
    let t = s.trim().to_ascii_lowercase();
    let t = t.strip_prefix("minecraft:").unwrap_or(&t);
    t.replace(['-', ' '], "_")
}

// ---------------------------------------------------------------------------------------------------------------- items

/// Modern names that 1.6.4's display names (`mc_content::item_names`) spell differently: `(modern, 1.6.4 name)`.
const ITEM_ALIASES: &[(&str, &str)] = &[
    ("leather_helmet", "leather_cap"),
    ("leather_chestplate", "leather_tunic"),
    ("leather_leggings", "leather_pants"),
    ("chainmail_helmet", "chain_helmet"),
    ("chainmail_chestplate", "chain_chestplate"),
    ("chainmail_leggings", "chain_leggings"),
    ("chainmail_boots", "chain_boots"),
    ("golden_horse_armor", "gold_horse_armor"),
    ("cooked_beef", "steak"),
    ("beef", "raw_beef"),
    ("porkchop", "raw_porkchop"),
    ("chicken", "raw_chicken"),
    ("cod", "raw_fish"),
    ("cooked_cod", "cooked_fish"),
    ("oak_planks", "oak_wood_planks"),
    ("spruce_planks", "spruce_wood_planks"),
    ("birch_planks", "birch_wood_planks"),
    ("jungle_planks", "jungle_wood_planks"),
    ("planks", "oak_wood_planks"),
    ("oak_log", "oak_wood"),
    ("spruce_log", "spruce_wood"),
    ("birch_log", "birch_wood"),
    ("jungle_log", "jungle_wood"),
    ("log", "oak_wood"),
    ("oak_slab", "oak_wood_slab"),
    ("spruce_slab", "spruce_wood_slab"),
    ("birch_slab", "birch_wood_slab"),
    ("jungle_slab", "jungle_wood_slab"),
    ("oak_stairs", "oak_wood_stairs"),
    ("spruce_stairs", "spruce_wood_stairs"),
    ("birch_stairs", "birch_wood_stairs"),
    ("jungle_stairs", "jungle_wood_stairs"),
    ("cobblestone_stairs", "stone_stairs"),
    ("oak_door", "wooden_door"),
    ("oak_fence", "fence"),
    ("oak_fence_gate", "fence_gate"),
    ("oak_trapdoor", "trapdoor"),
    ("oak_sign", "sign"),
    ("oak_button", "button"),
    ("stone_button", "button"),
    ("oak_pressure_plate", "pressure_plate"),
    ("stone_pressure_plate", "pressure_plate"),
    ("light_weighted_pressure_plate", "weighted_pressure_plate_light"),
    ("heavy_weighted_pressure_plate", "weighted_pressure_plate_heavy"),
    ("enchanting_table", "enchantment_table"),
    ("spawner", "monster_spawner"),
    ("iron_block", "block_of_iron"),
    ("gold_block", "block_of_gold"),
    ("diamond_block", "block_of_diamond"),
    ("emerald_block", "block_of_emerald"),
    ("coal_block", "block_of_coal"),
    ("redstone_block", "block_of_redstone"),
    ("lapis_block", "lapis_lazuli_block"),
    ("quartz_block", "block_of_quartz"),
    ("quartz", "nether_quartz"),
    ("ender_eye", "eye_of_ender"),
    ("experience_bottle", "bottle_o_enchanting"),
    ("fireworks", "firework_rocket"),
    ("daylight_detector", "daylight_sensor"),
    ("comparator", "redstone_comparator"),
    ("repeater", "redstone_repeater"),
    ("writable_book", "book_and_quill"),
    ("slime_ball", "slimeball"),
    ("wheat_seeds", "seeds"),
    ("melon_slice", "melon_360"),
    ("hay_block", "hay_bale"),
    ("terracotta", "hardened_clay"),
    ("red_dye", "rose_red"),
    ("yellow_dye", "dandelion_yellow"),
    ("green_dye", "cactus_green"),
    ("furnace_minecart", "minecart_with_furnace"),
    ("chest_minecart", "minecart_with_chest"),
    ("tnt_minecart", "minecart_with_tnt"),
    ("hopper_minecart", "minecart_with_hopper"),
    ("milk_bucket", "milk"),
    ("redstone_wire", "redstone_dust"),
];

/// The colours of the dye, wool and clay items by name, in metadata order for wool and clay (`mc_backports::...::COLOURS`).
const COLOURS: [&str; 16] = [
    "white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan", "purple", "blue", "brown", "green", "red", "black",
];

/// The `(id, metadata)` of an item or block name; `None` when it is none. A `:<damage>` after the name is the metadata (`wool:14`).
pub fn item(name: &str) -> Option<(i32, i32)> {
    let n = norm(name);
    if let Some(r) = item_exact(&n) {
        return Some(r);
    }
    // `stone:1`, `minecraft:wool:14`
    let (base, damage) = n.rsplit_once(':')?;
    let damage = damage.parse::<i32>().ok().filter(|d| (0..=32767).contains(d))?;
    // `5:2` (a number with a damage) or `planks:2` (a name with one)
    let id = match base.parse::<i32>() {
        Ok(id) => mc_core::item::registered(id).map(|_| id)?,
        Err(_) => item_exact(base)?.0,
    };
    Some((id, damage))
}

fn item_exact(n: &str) -> Option<(i32, i32)> {
    if let Some(r) = backport_item(n) {
        return Some(r);
    }
    if let Some(r) = mc_content::item_names::by_name(n) {
        return Some(r);
    }
    // the modern spelling of a 1.6.4 name
    if let Some((_, to)) = ITEM_ALIASES.iter().find(|(a, _)| *a == n) {
        return mc_content::item_names::by_name(to);
    }
    // `<colour>_terracotta`, `<colour>_dye` (the item table calls the dyes by their old names for some colours), `<colour>_bed`
    for (i, c) in COLOURS.iter().enumerate() {
        if n.strip_prefix(c).is_some_and(|r| r == "_terracotta") {
            return Some((159, i as i32));
        }
        if n.strip_prefix(c).is_some_and(|r| r == "_dye") {
            // dye metadata is the reverse of the wool's
            return Some((351, 15 - i as i32));
        }
    }
    // the content of `item_<id>` for a bare number is the caller's (a number is an id)
    None
}

/// The names the backports and the custom art add: blocks by their key, stained glass by colour, the wet sponge, the art items.
fn backport_item(n: &str) -> Option<(i32, i32)> {
    if let Some(b) = mc_backports::ids::block_by_key(n) {
        return Some((b.id as i32, 0));
    }
    for (i, c) in COLOURS.iter().enumerate() {
        let Some(rest) = n.strip_prefix(c).and_then(|r| r.strip_prefix('_')) else { continue };
        match rest {
            "stained_glass" => return Some((mc_backports::ids::STAINED_GLASS as i32, i as i32)),
            "stained_glass_pane" => return Some((mc_backports::ids::STAINED_GLASS_PANE as i32, i as i32)),
            _ => {}
        }
    }
    use mc_core::custom_art as art;
    match n {
        "wet_sponge" => Some((mc_backports::ids::SPONGE as i32, mc_backports::ids::WET_SPONGE_DAMAGE as i32)),
        "coarse_dirt" => Some((mc_backports::ids::DIRT as i32, mc_backports::ids::COARSE_DIRT_DAMAGE as i32)),
        "easel" => Some((art::EASEL, 0)),
        "disc_lathe" => Some((art::DISC_LATHE, 0)),
        "custom_painting" => Some((art::CUSTOM_PAINTING, 0)),
        "blank_disc" => Some((art::BLANK_DISC, 0)),
        "custom_disc" => Some((art::CUSTOM_DISC, 0)),
        _ => None,
    }
}

/// Every item name offered by tab completion (the name table, the backports and the art items).
pub fn item_names() -> Vec<String> {
    let mut v: Vec<String> = mc_content::item_names::ITEM_NAMES.iter().map(|e| e.0.to_string()).collect();
    v.extend(mc_backports::ids::BLOCKS.iter().map(|b| b.key.to_string()));
    v.extend(["wet_sponge", "coarse_dirt", "easel", "disc_lathe", "custom_painting", "blank_disc", "custom_disc"].map(String::from));
    v.extend(ITEM_ALIASES.iter().map(|(a, _)| a.to_string()));
    v.sort();
    v.dedup();
    v
}

// ---------------------------------------------------------------------------------------------------------------- effects

/// The modern names of the 23 potion effects, id order, and the 1.6.4 key suffix that is also taken.
const EFFECTS: [(&str, &str); 23] = [
    ("speed", "movespeed"),
    ("slowness", "moveslowdown"),
    ("haste", "digspeed"),
    ("mining_fatigue", "digslowdown"),
    ("strength", "damageboost"),
    ("instant_health", "heal"),
    ("instant_damage", "harm"),
    ("jump_boost", "jump"),
    ("nausea", "confusion"),
    ("regeneration", "regeneration"),
    ("resistance", "resistance"),
    ("fire_resistance", "fireresistance"),
    ("water_breathing", "waterbreathing"),
    ("invisibility", "invisibility"),
    ("blindness", "blindness"),
    ("night_vision", "nightvision"),
    ("hunger", "hunger"),
    ("weakness", "weakness"),
    ("poison", "poison"),
    ("wither", "wither"),
    ("health_boost", "healthboost"),
    ("absorption", "absorption"),
    ("saturation", "saturation"),
];

/// The id (1 to 23) of a potion effect name.
pub fn effect(name: &str) -> Option<i32> {
    let n = norm(name);
    let n = n.replace('_', "");
    EFFECTS.iter().position(|(a, b)| a.replace('_', "") == n || *b == n).map(|i| i as i32 + 1)
}

/// The modern names (for tab completion).
pub fn effect_names() -> Vec<String> {
    EFFECTS.iter().map(|e| e.0.to_string()).collect()
}

// ---------------------------------------------------------------------------------------------------------------- enchantments

/// The id of an enchantment name (`sharpness`, `fire_aspect`, `illumination` while it is on ...): the English name in snake case.
pub fn enchantment(name: &str) -> Option<i32> {
    let n = norm(name);
    (0..=255).find(|&id| super::player::enchantment_name(id).is_some_and(|e| norm(e) == n))
}

/// The names the game offers now (the extension enchantments only while on).
pub fn enchantment_names() -> Vec<String> {
    (0..=255).filter_map(super::player::enchantment_name).map(norm).collect()
}

// ---------------------------------------------------------------------------------------------------------------- biomes

/// The id of a biome name (`plains`, `extreme_hills`, `mountains`, `mushroom_fields` ...), vanilla's 23.
pub fn biome(name: &str) -> Option<i32> {
    let n = norm(name);
    let alias = match n.as_str() {
        "mountains" | "extreme_hill" => "extreme_hills",
        "swamp" => "swampland",
        "mushroom_fields" | "mushroom" => "mushroomisland",
        "snowy_tundra" => "ice_plains",
        "snowy_mountains" => "ice_mountains",
        "badlands" => "mesa",
        other => other,
    };
    (0..23).find(|&id| Biome::by_id(id).is_some_and(|b| norm(b.name).replace('_', "") == alias.replace('_', "")))
}

/// `FrozenOcean` / `Ice Plains` as `frozen_ocean` / `ice_plains`.
fn snake(name: &str) -> String {
    let mut out = String::new();
    let mut prev_lower = false;
    for c in name.chars() {
        if c == ' ' {
            out.push('_');
            prev_lower = false;
        } else {
            if c.is_ascii_uppercase() && prev_lower {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
            prev_lower = c.is_ascii_lowercase();
        }
    }
    out
}

pub fn biome_names() -> Vec<String> {
    (0..23).filter_map(Biome::by_id).map(|b| snake(b.name)).collect()
}

/// The name of a biome id as `/locate` prints it.
pub fn biome_name(id: i32) -> String {
    Biome::by_id(id).map_or_else(|| id.to_string(), |b| snake(b.name))
}

// ---------------------------------------------------------------------------------------------------------------- structures

/// What `/locate` finds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Structure {
    Village,
    Stronghold,
    Mineshaft,
    Fortress,
    /// The temple generator's start chunks: a desert pyramid, a jungle temple or a witch hut.
    Temple,
    DesertPyramid,
    JungleTemple,
    WitchHut,
}

pub fn structure(name: &str) -> Option<Structure> {
    Some(match norm(name).as_str() {
        "village" => Structure::Village,
        "stronghold" => Structure::Stronghold,
        "mineshaft" => Structure::Mineshaft,
        "fortress" | "nether_fortress" => Structure::Fortress,
        "temple" => Structure::Temple,
        "desert_pyramid" | "desert_temple" => Structure::DesertPyramid,
        "jungle_temple" | "jungle_pyramid" => Structure::JungleTemple,
        "witch_hut" | "swamp_hut" => Structure::WitchHut,
        _ => return None,
    })
}

pub fn structure_names() -> Vec<&'static str> {
    vec!["village", "stronghold", "mineshaft", "fortress", "temple", "desert_pyramid", "jungle_temple", "witch_hut"]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_by_name_prefix_case_and_damage() {
        assert_eq!(item("diamond_sword"), Some((276, 0)));
        assert_eq!(item("minecraft:Diamond_Sword"), Some((276, 0)));
        assert_eq!(item("MINECRAFT:stone:1"), Some((1, 1)));
        assert_eq!(item("stone"), Some((1, 0)));
        assert_eq!(item("cocoa_beans"), Some((351, 3)));
        assert_eq!(item("oak_planks"), Some((5, 0)));
        assert_eq!(item("cooked_beef"), Some((364, 0)));
        assert_eq!(item("leather_helmet"), Some((298, 0)));
        assert_eq!(item("red_terracotta"), Some((159, 14)));
        assert_eq!(item("not_an_item"), None);
        assert_eq!(item("stone:x"), None);
        assert_eq!(item(""), None);
    }

    #[test]
    fn the_backports_and_the_art_items_have_names() {
        assert_eq!(item("stonecutter"), Some((200, 0)));
        assert_eq!(item("red_stained_glass"), Some((201, 14)));
        assert_eq!(item("light_blue_stained_glass_pane"), Some((202, 3)));
        assert_eq!(item("observer"), Some((203, 0)));
        assert_eq!(item("wither_rose"), Some((204, 0)));
        assert_eq!(item("wet_sponge"), Some((19, 1)));
        assert_eq!((item("packed_ice"), item("coarse_dirt")), (Some((219, 0)), Some((3, 1))));
        assert_eq!(item("easel"), Some((232, 0)));
        assert_eq!(item("blank_disc"), Some((2401, 0)));
    }

    #[test]
    fn every_listed_item_name_resolves() {
        for n in item_names() {
            assert!(item(&n).is_some(), "{n}");
        }
    }

    #[test]
    fn effects_by_modern_and_old_name() {
        assert_eq!(effect("speed"), Some(1));
        assert_eq!(effect("minecraft:instant_health"), Some(6));
        assert_eq!(effect("INSTANT_DAMAGE"), Some(7));
        assert_eq!(effect("movespeed"), Some(1));
        assert_eq!(effect("jump_boost"), Some(8));
        assert_eq!(effect("saturation"), Some(23));
        assert_eq!(effect("fire_resistance"), Some(12));
        assert_eq!(effect("flying"), None);
        for (i, (modern, _)) in EFFECTS.iter().enumerate() {
            assert_eq!(effect(modern), Some(i as i32 + 1));
        }
    }

    #[test]
    fn enchantments_by_name() {
        assert_eq!(enchantment("sharpness"), Some(16));
        assert_eq!(enchantment("minecraft:Fire_Aspect"), Some(20));
        assert_eq!(enchantment("bane_of_arthropods"), Some(18));
        assert_eq!(enchantment("silk_touch"), Some(33));
        assert_eq!(enchantment("protection"), Some(0));
        assert_eq!(enchantment("mending"), None);
    }

    #[test]
    fn biomes_and_structures_by_name() {
        assert_eq!(biome("plains"), Some(1));
        assert_eq!(biome("minecraft:desert"), Some(2));
        assert_eq!(biome("mountains"), Some(3));
        assert_eq!(biome("swamp"), Some(6));
        assert_eq!(biome("jungle"), Some(21));
        assert_eq!(biome("mushroom_fields"), Some(14));
        assert_eq!(biome("atlantis"), None);
        assert_eq!(biome("frozen_ocean"), Some(10));
        assert_eq!(biome_name(14), "mushroom_island");
        assert_eq!(biome_name(12), "ice_plains");
        assert_eq!(structure("Village"), Some(Structure::Village));
        assert_eq!(structure("minecraft:desert_pyramid"), Some(Structure::DesertPyramid));
        assert_eq!(structure("fortress"), Some(Structure::Fortress));
        assert_eq!(structure("ocean_monument"), None);
    }
}
