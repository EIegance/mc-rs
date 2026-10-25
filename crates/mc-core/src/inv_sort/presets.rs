//! The built-in presets of the layout editor (design 5.3).

use super::rank::{Prefer, ToolType};
use super::rules::{Layout, Rule};

/// The preset names in the editor's order. `Standard` is the default for a new player.
pub const PRESET_NAMES: [&str; 5] = ["Standard", "Fighter", "Miner", "Builder", "Farmer"];

const TORCH: Rule = Rule::Item { id: 50, meta: 0 };
const WATER_BUCKET: Rule = Rule::Item { id: 326, meta: 0 };
const BUCKET: Rule = Rule::Item { id: 325, meta: 0 };
const BONE_MEAL: Rule = Rule::Item { id: 351, meta: 15 };
/// Wheat seeds.
const SEEDS: Rule = Rule::Item { id: 295, meta: 0 };

fn put(l: &mut Layout, slot: &str, rules: Vec<Rule>) {
    let i = super::rules::parse_slot_name(slot).expect("a preset names real slots");
    l.set_rules(i, rules).expect("a preset has at most three rules per slot");
}

/// The preset called `name`, `None` for any other name.
pub fn preset(name: &str) -> Option<Layout> {
    let mut l = Layout::empty();
    let food = Rule::Food;
    match name {
        "Standard" => {}
        "Fighter" => {
            put(&mut l, "h1", vec![Rule::tool(ToolType::Sword)]);
            put(&mut l, "h2", vec![Rule::tool(ToolType::Bow)]);
            put(&mut l, "h3", vec![food]);
            put(&mut l, "h4", vec![Rule::tool(ToolType::Pickaxe)]);
            put(&mut l, "h5", vec![Rule::tool(ToolType::Axe)]);
            put(&mut l, "h9", vec![TORCH]);
        }
        "Miner" => {
            put(&mut l, "h1", vec![Rule::tool_preferring(ToolType::Pickaxe, Prefer::Fortune)]);
            put(&mut l, "h2", vec![Rule::tool_preferring(ToolType::Pickaxe, Prefer::SilkTouch)]);
            put(&mut l, "h3", vec![Rule::tool(ToolType::Shovel)]);
            put(&mut l, "h4", vec![Rule::tool(ToolType::Sword)]);
            put(&mut l, "h8", vec![TORCH]);
            put(&mut l, "h9", vec![food]);
            put(&mut l, "m27", vec![WATER_BUCKET, BUCKET]);
        }
        "Builder" => {
            put(&mut l, "h1", vec![Rule::tool(ToolType::Pickaxe)]);
            put(&mut l, "h2", vec![Rule::tool(ToolType::Axe)]);
            put(&mut l, "h3", vec![Rule::tool(ToolType::Shovel)]);
            for s in ["h4", "h5", "h6", "h7", "h8"] {
                put(&mut l, s, vec![Rule::BuildingBlock]);
            }
            put(&mut l, "h9", vec![food]);
        }
        "Farmer" => {
            put(&mut l, "h1", vec![Rule::tool(ToolType::Hoe)]);
            put(&mut l, "h2", vec![BONE_MEAL]);
            put(&mut l, "h3", vec![SEEDS]);
            put(&mut l, "h4", vec![Rule::group("plants and farming").expect("the table has this group")]);
            put(&mut l, "h9", vec![food]);
        }
        _ => return None,
    }
    Some(l)
}

/// Every preset with its name.
pub fn presets() -> Vec<(&'static str, Layout)> {
    PRESET_NAMES.iter().map(|n| (*n, preset(n).expect("every listed name is a preset"))).collect()
}
