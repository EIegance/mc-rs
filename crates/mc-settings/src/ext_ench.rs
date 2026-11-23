//! The schema of `enchanting-rework.properties` (ENCH-1, SET-6b): every key with its section, kind, range, default and the explanation that
//! is written above it in the file and shown as the Server Manager's tooltip. The loader (`mc_core::ench_ext::config::EnchConfig`) stays the
//! authority on what the server accepts; `crates/mc-server/tests/ext_schema.rs` pins this table to it (same keys, same defaults, the
//! ranges refused and accepted at their edges, the cross-field rules), so a key added to the loader without a row here fails a test.

use crate::ext::{ExtKey, ExtKind};

pub const FILE_NAME: &str = "enchanting-rework.properties";

/// The defaults version a new file is written with (`# defaults-version=N`); raise it with each entry added to [`OLD_DEFAULTS`].
pub const DEFAULTS_VERSION: u32 = 2;

/// Keys whose default changed: `(key, old default, defaults version that introduced the new one)`; none yet (see `ext_vox::OLD_DEFAULTS`).
pub const OLD_DEFAULTS: &[(&str, &str, u32)] = &[];

/// The default of `key` in the current schema.
pub fn default_of(key: &str) -> Option<String> {
    keys().into_iter().find(|k| k.key == key).map(|k| k.default)
}

/// The comment block at the top of the file.
pub const HEADER: &str = "# Enchanting rework parameters (an extension; read when enchanting-rework is on in server.properties). Flat key=value, one per line.\n\
# Every key is listed with its default and a comment; a missing key is added with its default on start.\n";

/// The 22 enchantments in the loader's order: `(config name, display name, vanilla weight, quality value)`.
const ENCH: [(&str, &str, i64, &str); 22] = [
    ("protection", "Protection", 10, "1.0"),
    ("fire_protection", "Fire Protection", 5, "0.6"),
    ("feather_falling", "Feather Falling", 5, "0.9"),
    ("blast_protection", "Blast Protection", 2, "0.6"),
    ("projectile_protection", "Projectile Protection", 5, "0.6"),
    ("respiration", "Respiration", 2, "0.6"),
    ("aqua_affinity", "Aqua Affinity", 2, "0.6"),
    ("thorns", "Thorns", 1, "0.5"),
    ("sharpness", "Sharpness", 10, "1.0"),
    ("smite", "Smite", 5, "0.6"),
    ("bane_of_arthropods", "Bane of Arthropods", 5, "0.4"),
    ("knockback", "Knockback", 5, "0.5"),
    ("fire_aspect", "Fire Aspect", 2, "0.8"),
    ("looting", "Looting", 2, "1.0"),
    ("efficiency", "Efficiency", 10, "1.0"),
    ("silk_touch", "Silk Touch", 1, "0.9"),
    ("unbreaking", "Unbreaking", 5, "1.0"),
    ("fortune", "Fortune", 2, "1.0"),
    ("power", "Power", 10, "1.0"),
    ("punch", "Punch", 2, "0.5"),
    ("flame", "Flame", 2, "0.7"),
    ("infinity", "Infinity", 1, "1.0"),
];

/// `(config name, display name)` of the repair materials (`repair.m0.<name>`).
const MATERIALS: [(&str, &str); 6] =
    [("diamond", "diamond"), ("iron_ingot", "iron ingot"), ("gold_ingot", "gold ingot"), ("leather", "leather"), ("planks", "planks"), ("cobblestone", "cobblestone")];

/// The enchantments an item class can get at the table; every class needs a positive weight total (the loader's rule).
const ITEM_CLASSES: [(&str, &[&str]); 7] = [
    ("helmet", &["protection", "fire_protection", "blast_protection", "projectile_protection", "respiration", "aqua_affinity"]),
    ("chestplate", &["protection", "fire_protection", "blast_protection", "projectile_protection", "thorns"]),
    ("leggings", &["protection", "fire_protection", "blast_protection", "projectile_protection"]),
    ("boots", &["protection", "fire_protection", "feather_falling", "blast_protection", "projectile_protection"]),
    ("weapon", &["sharpness", "smite", "bane_of_arthropods", "knockback", "fire_aspect", "looting"]),
    ("digger", &["efficiency", "silk_touch", "unbreaking", "fortune"]),
    ("bow", &["power", "punch", "flame", "infinity"]),
];

const BIG: f64 = 1.0e6;

fn int(min: i64, max: i64) -> ExtKind {
    ExtKind::Int { min, max }
}

fn float(min: f64, max: f64) -> ExtKind {
    ExtKind::Float { min, max, min_exclusive: false }
}

fn above(min: f64, max: f64) -> ExtKind {
    ExtKind::Float { min, max, min_exclusive: true }
}

/// Every key of the file, in the order the file lists them (grouped by section).
pub fn keys() -> Vec<ExtKey> {
    let mut v: Vec<ExtKey> = Vec::with_capacity(112);
    let mut add = |section: &str, key: &str, kind: ExtKind, default: &str, help: &[&str]| v.push(ExtKey::new(section, key, kind, default, help));

    let s = "Table cost and lapis";
    add(s, "table.cost.min", int(0, 1000), "1", &["Level cost of the lowest enchanting offer (offer level 1).", "The cost of the offers in between rises evenly from this to table.cost.max; vanilla charges the offer level itself."]);
    add(s, "table.cost.max", int(0, 1000), "10", &["Level cost of an offer at the top of the scale (offer level table.cost.offer-cap, 30 in vanilla).", "Must not be below table.cost.min."]);
    add(s, "table.cost.offer-cap", int(2, 1000), "30", &["The offer level at which the cost reaches table.cost.max; higher offers cost that much too.", "Vanilla's highest offer is level 30."]);
    add(s, "table.lapis.1", int(0, 64), "1", &["Lapis lazuli the first (top) enchanting option takes. Vanilla takes 1."]);
    add(s, "table.lapis.2", int(0, 64), "2", &["Lapis lazuli the second (middle) enchanting option takes. Vanilla takes 2."]);
    add(s, "table.lapis.3", int(0, 64), "3", &["Lapis lazuli the third (bottom) enchanting option takes. Vanilla takes 3."]);
    add(s, "table.unbreaking-any", ExtKind::Bool, "true", &["true: Unbreaking can roll at the table on swords, armour, bows and tools, as in modern versions. false: only on tools, as in 1.6.4."]);
    add(s, "table.books", ExtKind::Bool, "false", &["true: books can be enchanted at the table again, as in vanilla. false: the table refuses books (they are for the anvil)."]);
    add(
        s,
        "table.vanilla-clients",
        ExtKind::Choice(vec!["inventory-lapis".into(), "refuse".into(), "vanilla".into()]),
        "inventory-lapis",
        &[
            "What a vanilla client (one without this port's extension) gets at the enchanting table.",
            "inventory-lapis: it takes lapis from its inventory, since it has no lapis slot. refuse: no table, one chat line. vanilla: the vanilla table, with the cost as its number.",
        ],
    );

    let s = "Selection weights";
    for (name, shown, weight, _) in ENCH {
        add(
            s,
            &format!("weight.{name}"),
            int(0, 1_000_000),
            &weight.to_string(),
            &[
                &format!("How often {shown} is picked at the extended enchanting table, relative to the other enchantments (vanilla {weight})."),
                "0 removes it from the table; every item class (helmet, chestplate, leggings, boots, weapon, digger, bow) must keep a positive total. Mobs and villagers keep vanilla weights.",
            ],
        );
    }

    let s = "Quality bias";
    add(s, "bias.candidates", int(1, 16), "3", &["How many vanilla outcomes the table draws per option before it picks one, favouring the better ones.", "1 is exactly vanilla (no bias). More candidates make single weak enchantments rarer."]);
    add(s, "bias.beta-max", float(0.0, 1000.0), "2.0", &["How strongly the pick favours the best candidate at the top of the bias ramp.", "0 picks uniformly among the candidates (vanilla's distribution); larger values nearly always take the best."]);
    add(s, "bias.start-level", int(0, 1000), "8", &["Offer level below which there is no bias; the bias then grows from here to bias.full-level.", "Must be below bias.full-level."]);
    add(s, "bias.full-level", int(0, 1000), "30", &["Offer level at which the bias reaches bias.beta-max.", "Must be above bias.start-level."]);
    add(s, "bias.exponent", int(1, 8), "2", &["Shape of the bias ramp between the start and full levels: 1 is a straight line, 2 and above start slowly and speed up."]);
    add(s, "quality.level-exponent", int(1, 8), "2", &["Exponent of the level term in the quality score: each enchantment counts value * (level / vanilla maximum) ^ this.", "Higher values reward high levels over many low ones."]);
    add(s, "quality.extra-bonus", float(-BIG, BIG), "0.0", &["Constant added to the quality score for every enchantment beyond the first; 0 adds nothing.", "Positive favours many enchantments, negative favours few."]);

    let s = "Quality values";
    for (name, shown, _, value) in ENCH {
        add(
            s,
            &format!("quality.value.{name}"),
            float(0.0, BIG),
            value,
            &[&format!("How useful {shown} counts as in the quality score that steers the table's offers (default {value}; 1.0 is the best a single enchantment is worth).")],
        );
    }

    let s = "Above-vanilla bonus";
    add(s, "bonus.plus1", int(0, 10_000), "100", &["Chance, out of 10000 rolls, that an eligible enchantment of an offer gets one level above its vanilla maximum (100 = 1.0 %).", "Drawn after the +2 roll. bonus.plus1 + bonus.plus2 must not exceed 10000."]);
    add(s, "bonus.plus2", int(0, 10_000), "10", &["Chance, out of 10000 rolls, that an eligible enchantment gets two levels above its vanilla maximum (10 = 0.1 %).", "Drawn first. bonus.plus1 + bonus.plus2 must not exceed 10000."]);
    add(
        s,
        "bonus.eligible",
        ExtKind::Set(ENCH.iter().map(|e| e.0.to_string()).collect()),
        "protection,feather_falling,sharpness,knockback,efficiency,unbreaking,power,punch",
        &["Which enchantments may roll the above-vanilla bonus. An item that gets one is 'exceptional': no book can be applied to it and it cannot be merged."],
    );

    let s = "Power score";
    add(s, "power.k", above(0.0, BIG), "2.0", &["Softness of the power score P = S / (S + k), where S is the sum of weight * (level / vanilla maximum) squared over the item's enchantments.", "A larger k keeps P low, so repair costs grow more slowly; P runs from 0 (no enchantments) towards 1."]);
    for (name, shown, _, _) in ENCH {
        add(
            s,
            &format!("power.weight.{name}"),
            float(0.0, BIG),
            "1.0",
            &[&format!("How much {shown} adds to an item's power score; higher makes items with it cost more to repair.")],
        );
    }

    let s = "Repair cost";
    for (name, shown) in MATERIALS {
        add(
            s,
            &format!("repair.m0.{name}"),
            above(0.0, BIG),
            "4.0",
            &[&format!("Units of {shown} that restore one full durability bar of an item with no repair history and no enchantments (vanilla restores 25 % per unit, so 4).")],
        );
    }
    add(s, "repair.x0", above(0.0, BIG), "2.0", &["Experience levels one full durability bar costs at the start (no repair history, no enchantments)."]);
    add(s, "repair.material.base-slope", float(0.0, 1000.0), "1.0", &["How much an item's power score raises the material cost: base cost = repair.m0 * (1 + slope * power)."]);
    add(s, "repair.material.growth-base", above(1.0, 10.0), "1.08", &["Growth of the material cost per repaired bar for a weak item; each bar costs this much more than the one before.", "Must be above 1."]);
    add(s, "repair.material.growth-slope", float(0.0, 10.0), "0.5", &["Extra material-cost growth for items with little power: growth = growth-base + slope * (1 - power)."]);
    add(s, "repair.xp.base-slope", float(0.0, 1000.0), "1.0", &["How much an item's power score raises the experience cost: base cost = repair.x0 * (1 + slope * power)."]);
    add(s, "repair.xp.growth-base", above(1.0, 10.0), "1.04", &["Growth of the experience cost per repaired bar for a weak item.", "Must be above 1."]);
    add(s, "repair.xp.growth-slope", float(0.0, 10.0), "0.25", &["Extra experience-cost growth for items with little power: growth = growth-base + slope * (1 - power)."]);

    let s = "Merge debt";
    add(s, "merge.debt", float(0.0, 1000.0), "1.0", &["Repair debt, in durability bars, added to an item each time two items' enchantments are merged at the anvil."]);
    add(s, "merge.material-growth", float(0.0, 10.0), "0.04", &["Growth added to the material-cost curve for each enchantment merge the item has been through."]);
    add(s, "merge.material-growth-max", float(0.0, 10.0), "0.24", &["Cap of the material-cost growth that merges add (merge.material-growth * merges never exceeds this)."]);
    add(s, "merge.xp-growth", float(0.0, 10.0), "0.02", &["Growth added to the experience-cost curve for each enchantment merge the item has been through."]);
    add(s, "merge.xp-growth-max", float(0.0, 10.0), "0.12", &["Cap of the experience-cost growth that merges add (merge.xp-growth * merges never exceeds this)."]);

    let s = "Anvil policy";
    add(s, "policy.book-to-book", ExtKind::Bool, "true", &["Allow combining two enchanted books at the anvil. false: the anvil shows no result for it."]);
    add(s, "policy.book-to-item", ExtKind::Bool, "true", &["Allow applying an enchanted book to an item. false: the anvil shows no result for it."]);
    add(s, "policy.material-repair", ExtKind::Bool, "true", &["Allow repairing an item with its repair material (diamonds for a diamond pickaxe). false: the anvil shows no result for it."]);
    add(s, "policy.item-durability-repair", ExtKind::Bool, "true", &["Allow repairing an item by combining it with an identical item. false: the anvil shows no result for it."]);
    add(s, "policy.item-enchant-merge", ExtKind::Bool, "true", &["Allow merging the enchantments of two items. false: the anvil shows no result for it."]);
    add(s, "anvil.rename-cost", int(0, 1000), "1", &["Levels a name change costs at the anvil: a flat charge, never scaled by the item, its enchantments or its history."]);
    add(s, "anvil.vanilla-chat-quotes", ExtKind::Bool, "true", &["Vanilla clients get one chat line quoting what an anvil operation will cost (they have no screen for it).", "Only used while messages.hints is true."]);

    let s = "Display and messages";
    add(s, "display.lore-marker", ExtKind::Bool, "false", &["Planned: a lore line 'Exceptional' on items with an above-vanilla level.", "Not implemented yet: the key is read and written back, but nothing uses it."]);
    add(s, "messages.hints", ExtKind::Bool, "false", &["true: the server tells players why an operation was refused and what it costs (chat lines for vanilla clients, notices for Rust clients).", "false: the vanilla silence; a refused click does nothing."]);
    v
}

/// The cross-field rules of the loader (`EnchConfig::validate`), over the values as text (`get` gives the file's value or the default):
/// `(key, message)` per broken rule. A value that does not parse is not reported here (the key's own range check does).
pub fn cross_check(get: &dyn Fn(&str) -> String) -> Vec<(String, String)> {
    let int = |k: &str| get(k).trim().parse::<i64>().ok();
    let mut out = Vec::new();
    if let (Some(lo), Some(hi)) = (int("table.cost.min"), int("table.cost.max")) {
        if lo > hi {
            out.push(("table.cost.min".to_string(), format!("{lo} is above table.cost.max ({hi})")));
        }
    }
    if let (Some(start), Some(full)) = (int("bias.start-level"), int("bias.full-level")) {
        if full <= start {
            out.push(("bias.full-level".to_string(), format!("{full} must be above bias.start-level ({start})")));
        }
    }
    if let (Some(a), Some(b)) = (int("bonus.plus1"), int("bonus.plus2")) {
        if a + b > 10_000 {
            out.push(("bonus.plus2".to_string(), format!("bonus.plus1 + bonus.plus2 = {} is above 10000", a + b)));
        }
    }
    for (class, names) in ITEM_CLASSES {
        let total: Option<i64> = names.iter().map(|n| int(&format!("weight.{n}"))).sum();
        if total.is_some_and(|t| t <= 0) {
            out.push((format!("weight.{}", names[0]), format!("the weights of the enchantments of a {class} add up to 0 (every item class needs a positive total)")));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext;

    #[test]
    fn every_key_has_a_tooltip_a_valid_default_and_is_listed_once() {
        let keys = keys();
        assert_eq!(keys.len(), 113);
        let mut seen = std::collections::BTreeSet::new();
        for k in &keys {
            assert!(seen.insert(k.key.clone()), "{} twice", k.key);
            assert!(!k.tooltip().trim().is_empty() && k.comment.len() >= 2, "{}", k.key);
            assert!(k.comment[0].ends_with('.') || k.comment[0].ends_with(')'), "{}: the first line is a sentence: {}", k.key, k.comment[0]);
            assert_eq!(k.kind.check(&k.default), Ok(()), "{}: default {}", k.key, k.default);
            assert!(!k.section.is_empty(), "{}", k.key);
        }
    }

    #[test]
    fn the_defaults_pass_the_cross_field_rules() {
        let keys = keys();
        let get = |k: &str| keys.iter().find(|e| e.key == k).map(|e| e.default.clone()).unwrap_or_default();
        assert_eq!(cross_check(&get), vec![]);
    }

    #[test]
    fn the_cross_field_rules_fire() {
        let keys = keys();
        let names = |over: &[(&str, &str)]| {
            let get = |k: &str| over.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string()).or_else(|| keys.iter().find(|e| e.key == k).map(|e| e.default.clone())).unwrap_or_default();
            cross_check(&get).into_iter().map(|(k, _)| k).collect::<Vec<_>>()
        };
        assert_eq!(names(&[("table.cost.min", "11")]), ["table.cost.min"]);
        assert_eq!(names(&[("bias.full-level", "8")]), ["bias.full-level"]);
        assert_eq!(names(&[("bonus.plus1", "9995")]), ["bonus.plus2"]);
        assert_eq!(names(&[("weight.efficiency", "0"), ("weight.silk_touch", "0"), ("weight.unbreaking", "0"), ("weight.fortune", "0")]), ["weight.efficiency"]);
        // a value that does not parse is the range check's business
        assert!(names(&[("table.cost.min", "x")]).is_empty());
    }

    #[test]
    fn the_written_file_reads_back_as_the_same_schema() {
        let keys = keys();
        let text = ext::default_text(HEADER, &keys);
        // the generic reader, which knows nothing of the schema, finds every key with the section, the comment and the kind
        let back = ext::parse_commented(&text);
        assert_eq!(back.len(), keys.len());
        for (a, b) in keys.iter().zip(&back) {
            assert_eq!((&a.section, &a.key, &a.default, &a.comment), (&b.section, &b.key, &b.default, &b.comment));
            match (&a.kind, &b.kind) {
                (ExtKind::Float { min: m1, max: x1, .. }, ExtKind::Float { min: m2, max: x2, .. }) => assert_eq!((m1, x1), (m2, x2), "{}", a.key),
                (ExtKind::Float { min, max, .. }, ExtKind::Int { min: m2, max: x2 }) => assert_eq!((*min as i64, *max as i64), (*m2, *x2), "{}", a.key),
                (x, y) => assert_eq!(x, y, "{}", a.key),
            }
        }
    }
}
