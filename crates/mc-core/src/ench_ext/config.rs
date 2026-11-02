//! `EnchConfig`: every number and switch of the enchanting rework (design section 7), its defaults, the flat
//! `key=value` text form (`enchanting-rework.properties`, also what the server sends to Rust clients) and the validation.
//!
//! `to_text` is canonical: every key, sorted, floats in Rust's shortest round-trip form, so text -> struct -> text is the
//! identity and both sides of a connection get bit-identical numbers. The defaults are the reference model's
//! (`tools/scripts/ench_sim.py` `DEFAULTS`); `tests/ench_config_defaults.properties` pins the text and
//! `tools/scripts/test_ench_sim.py` compares it with the script.

use std::collections::BTreeSet;
use std::fmt;

/// The 22 enchantments of 1.6.4: (id, config name), in id order. The per-enchantment arrays of [`EnchConfig`] use this order.
pub const ENCHANTMENTS: [(i32, &str); 22] = [
    (0, "protection"),
    (1, "fire_protection"),
    (2, "feather_falling"),
    (3, "blast_protection"),
    (4, "projectile_protection"),
    (5, "respiration"),
    (6, "aqua_affinity"),
    (7, "thorns"),
    (16, "sharpness"),
    (17, "smite"),
    (18, "bane_of_arthropods"),
    (19, "knockback"),
    (20, "fire_aspect"),
    (21, "looting"),
    (32, "efficiency"),
    (33, "silk_touch"),
    (34, "unbreaking"),
    (35, "fortune"),
    (48, "power"),
    (49, "punch"),
    (50, "flame"),
    (51, "infinity"),
];

/// The repair materials of `repair.m0.<material>`.
pub const MATERIALS: [&str; 6] = ["diamond", "iron_ingot", "gold_ingot", "leather", "planks", "cobblestone"];

/// Vanilla selection weights (`Enchantment.getWeight`), in [`ENCHANTMENTS`] order.
const DEFAULT_WEIGHT: [i32; 22] = [10, 5, 5, 2, 5, 2, 2, 1, 10, 5, 5, 5, 2, 2, 10, 1, 5, 2, 10, 2, 2, 1];
/// Identity values of the quality score (design 4.2).
const DEFAULT_QUALITY: [f64; 22] = [1.0, 0.6, 0.9, 0.6, 0.6, 0.6, 0.6, 0.5, 1.0, 0.6, 0.4, 0.5, 0.8, 1.0, 1.0, 0.9, 1.0, 1.0, 1.0, 0.5, 0.7, 1.0];
/// `bonus.eligible`: Protection, Feather Falling, Sharpness, Knockback, Efficiency, Unbreaking, Power, Punch.
const DEFAULT_ELIGIBLE: [i32; 8] = [0, 2, 16, 19, 32, 34, 48, 49];

/// The enchantments an item class can get at the table (design 7: every class keeps a positive weight total).
const ITEM_CLASSES: [(&str, &[i32]); 7] = [
    ("helmet", &[0, 1, 3, 4, 5, 6]),
    ("chestplate", &[0, 1, 3, 4, 7]),
    ("leggings", &[0, 1, 3, 4]),
    ("boots", &[0, 1, 2, 3, 4]),
    ("weapon", &[16, 17, 18, 19, 20, 21]),
    ("digger", &[32, 33, 34, 35]),
    ("bow", &[48, 49, 50, 51]),
];

/// `table.vanilla-clients`: what a client without the extension gets at the table (design 2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VanillaClients {
    InventoryLapis,
    Refuse,
    Vanilla,
}

impl VanillaClients {
    fn name(self) -> &'static str {
        match self {
            VanillaClients::InventoryLapis => "inventory-lapis",
            VanillaClients::Refuse => "refuse",
            VanillaClients::Vanilla => "vanilla",
        }
    }
}

/// Every number and switch of the rework. `Default` is the table of design section 7.
#[derive(Clone, Debug, PartialEq)]
pub struct EnchConfig {
    pub table_cost_min: i32,
    pub table_cost_max: i32,
    pub table_cost_offer_cap: i32,
    /// Lapis per option position 1, 2, 3.
    pub table_lapis: [i32; 3],
    pub table_books: bool,
    /// `table.unbreaking-any`: Unbreaking can roll at the table on every damageable item (modern), not only tools.
    pub table_unbreaking_any: bool,
    pub table_vanilla_clients: VanillaClients,
    /// Selection weight per enchantment ([`ENCHANTMENTS`] order).
    pub weight: [i32; 22],
    pub bias_candidates: i32,
    pub bias_beta_max: f64,
    pub bias_start_level: i32,
    pub bias_full_level: i32,
    pub bias_exponent: i32,
    pub quality_level_exponent: i32,
    pub quality_extra_bonus: f64,
    pub quality_value: [f64; 22],
    pub bonus_plus1: i32,
    pub bonus_plus2: i32,
    /// Which enchantments may get the above-vanilla bonus ([`ENCHANTMENTS`] order).
    pub bonus_eligible: [bool; 22],
    pub power_weight: [f64; 22],
    pub power_k: f64,
    /// Material units per full bar ([`MATERIALS`] order).
    pub repair_m0: [f64; 6],
    pub repair_x0: f64,
    pub repair_material_base_slope: f64,
    pub repair_material_growth_base: f64,
    pub repair_material_growth_slope: f64,
    pub repair_xp_base_slope: f64,
    pub repair_xp_growth_base: f64,
    pub repair_xp_growth_slope: f64,
    pub merge_debt: f64,
    pub merge_material_growth: f64,
    pub merge_material_growth_max: f64,
    pub merge_xp_growth: f64,
    pub merge_xp_growth_max: f64,
    pub policy_book_to_book: bool,
    pub policy_book_to_item: bool,
    pub policy_material_repair: bool,
    pub policy_item_durability_repair: bool,
    pub policy_item_enchant_merge: bool,
    pub anvil_vanilla_chat_quotes: bool,
    /// `anvil.rename-cost` (default 1): the flat levels of a name change, rename-only or combined with an operation. Never scaled.
    pub anvil_rename_cost: i32,
    pub display_lore_marker: bool,
    /// `messages.hints` (user 2026-10-23, default false): the chat quote lines, the refusal texts and the Notice packets the server sends
    /// players. Off: vanilla's silence (a refused operation just shows no result).
    pub messages_hints: bool,
}

impl Default for EnchConfig {
    fn default() -> Self {
        let mut bonus_eligible = [false; 22];
        for id in DEFAULT_ELIGIBLE {
            bonus_eligible[index_of_id(id).expect("an enchantment id")] = true;
        }
        Self {
            table_cost_min: 1,
            table_cost_max: 10,
            table_cost_offer_cap: 30,
            table_lapis: [1, 2, 3],
            table_books: false,
            table_unbreaking_any: false,
            table_vanilla_clients: VanillaClients::InventoryLapis,
            weight: DEFAULT_WEIGHT,
            bias_candidates: 3,
            bias_beta_max: 2.0,
            bias_start_level: 8,
            bias_full_level: 30,
            bias_exponent: 2,
            quality_level_exponent: 2,
            quality_extra_bonus: 0.0,
            quality_value: DEFAULT_QUALITY,
            bonus_plus1: 100,
            bonus_plus2: 10,
            bonus_eligible,
            power_weight: [1.0; 22],
            power_k: 2.0,
            repair_m0: [4.0; 6],
            repair_x0: 2.0,
            repair_material_base_slope: 1.0,
            repair_material_growth_base: 1.08,
            repair_material_growth_slope: 0.50,
            repair_xp_base_slope: 1.0,
            repair_xp_growth_base: 1.04,
            repair_xp_growth_slope: 0.25,
            merge_debt: 1.0,
            merge_material_growth: 0.04,
            merge_material_growth_max: 0.24,
            merge_xp_growth: 0.02,
            merge_xp_growth_max: 0.12,
            policy_book_to_book: true,
            policy_book_to_item: true,
            policy_material_repair: true,
            policy_item_durability_repair: true,
            policy_item_enchant_merge: true,
            anvil_vanilla_chat_quotes: true,
            anvil_rename_cost: 1,
            display_lore_marker: false,
            messages_hints: false,
        }
    }
}

/// Position of an enchantment id in [`ENCHANTMENTS`].
pub fn index_of_id(id: i32) -> Option<usize> {
    ENCHANTMENTS.iter().position(|(i, _)| *i == id)
}

fn index_of_name(name: &str) -> Option<usize> {
    ENCHANTMENTS.iter().position(|(_, n)| *n == name)
}

/// One problem of a config text. `line` is 1-based; 0 for a problem of the whole (a cross-field rule, a struct built in code).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigError {
    pub line: usize,
    pub key: String,
    pub message: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line > 0 {
            write!(f, "line {}: {}: {}", self.line, self.key, self.message)
        } else {
            write!(f, "{}: {}", self.key, self.message)
        }
    }
}

/// A successfully parsed text: the config, the keys ignored as unknown (line, key) and the canonical keys the text did not have.
#[derive(Clone, Debug, PartialEq)]
pub struct Parsed {
    pub config: EnchConfig,
    pub unknown: Vec<(usize, String)>,
    pub missing: Vec<String>,
}

// ---- value parsing -------------------------------------------------------------------------------------------------

fn parse_int(v: &str, lo: i32, hi: i32) -> Result<i32, String> {
    let n: i32 = v.parse().map_err(|_| format!("'{v}' is not an integer"))?;
    if (lo..=hi).contains(&n) {
        Ok(n)
    } else {
        Err(format!("{n} is outside {lo}..={hi}"))
    }
}

fn parse_float(v: &str, lo: f64, hi: f64) -> Result<f64, String> {
    let x: f64 = v.parse().map_err(|_| format!("'{v}' is not a number"))?;
    if !x.is_finite() {
        return Err(format!("'{v}' is not a finite number"));
    }
    if (lo..=hi).contains(&x) {
        Ok(x)
    } else {
        Err(format!("{x:?} is outside {lo:?}..={hi:?}"))
    }
}

fn parse_bool(v: &str) -> Result<bool, String> {
    if v.eq_ignore_ascii_case("true") {
        Ok(true)
    } else if v.eq_ignore_ascii_case("false") {
        Ok(false)
    } else {
        Err(format!("'{v}' is not true or false"))
    }
}

fn parse_eligible(v: &str) -> Result<[bool; 22], String> {
    let mut out = [false; 22];
    for part in v.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let i = index_of_name(part).ok_or_else(|| format!("'{part}' is not an enchantment name"))?;
        out[i] = true;
    }
    Ok(out)
}

fn fl(x: f64) -> String {
    format!("{x:?}")
}

fn flag(b: bool) -> String {
    b.to_string()
}

const BIG: f64 = 1.0e6;

impl EnchConfig {
    /// Sets one key from its text. `Ok(false)`: not a key of this config (nothing changed).
    fn set(&mut self, key: &str, v: &str) -> Result<bool, String> {
        // keys with an enchantment / material suffix
        for (prefix, which) in [("weight.", 0), ("quality.value.", 1), ("power.weight.", 2)] {
            if let Some(name) = key.strip_prefix(prefix) {
                let Some(i) = index_of_name(name) else { return Ok(false) };
                match which {
                    0 => self.weight[i] = parse_int(v, 0, 1_000_000)?,
                    1 => self.quality_value[i] = parse_float(v, 0.0, BIG)?,
                    _ => self.power_weight[i] = parse_float(v, 0.0, BIG)?,
                }
                return Ok(true);
            }
        }
        if let Some(name) = key.strip_prefix("repair.m0.") {
            let Some(i) = MATERIALS.iter().position(|m| *m == name) else { return Ok(false) };
            self.repair_m0[i] = parse_float(v, f64::MIN_POSITIVE, BIG)?;
            return Ok(true);
        }
        match key {
            "table.cost.min" => self.table_cost_min = parse_int(v, 0, 1000)?,
            "table.cost.max" => self.table_cost_max = parse_int(v, 0, 1000)?,
            "table.cost.offer-cap" => self.table_cost_offer_cap = parse_int(v, 2, 1000)?,
            "table.lapis.1" => self.table_lapis[0] = parse_int(v, 0, 64)?,
            "table.lapis.2" => self.table_lapis[1] = parse_int(v, 0, 64)?,
            "table.lapis.3" => self.table_lapis[2] = parse_int(v, 0, 64)?,
            "table.books" => self.table_books = parse_bool(v)?,
            "table.unbreaking-any" => self.table_unbreaking_any = parse_bool(v)?,
            "table.vanilla-clients" => {
                self.table_vanilla_clients = match v {
                    "inventory-lapis" => VanillaClients::InventoryLapis,
                    "refuse" => VanillaClients::Refuse,
                    "vanilla" => VanillaClients::Vanilla,
                    _ => return Err(format!("'{v}' is not inventory-lapis, refuse or vanilla")),
                }
            }
            "bias.candidates" => self.bias_candidates = parse_int(v, 1, 16)?,
            "bias.beta-max" => self.bias_beta_max = parse_float(v, 0.0, 1000.0)?,
            "bias.start-level" => self.bias_start_level = parse_int(v, 0, 1000)?,
            "bias.full-level" => self.bias_full_level = parse_int(v, 0, 1000)?,
            "bias.exponent" => self.bias_exponent = parse_int(v, 1, 8)?,
            "quality.level-exponent" => self.quality_level_exponent = parse_int(v, 1, 8)?,
            "quality.extra-bonus" => self.quality_extra_bonus = parse_float(v, -BIG, BIG)?,
            "bonus.plus1" => self.bonus_plus1 = parse_int(v, 0, 10_000)?,
            "bonus.plus2" => self.bonus_plus2 = parse_int(v, 0, 10_000)?,
            "bonus.eligible" => self.bonus_eligible = parse_eligible(v)?,
            "power.k" => self.power_k = parse_float(v, f64::MIN_POSITIVE, BIG)?,
            "repair.x0" => self.repair_x0 = parse_float(v, f64::MIN_POSITIVE, BIG)?,
            "repair.material.base-slope" => self.repair_material_base_slope = parse_float(v, 0.0, 1000.0)?,
            "repair.material.growth-base" => self.repair_material_growth_base = parse_float(v, 1.0 + f64::EPSILON, 10.0)?,
            "repair.material.growth-slope" => self.repair_material_growth_slope = parse_float(v, 0.0, 10.0)?,
            "repair.xp.base-slope" => self.repair_xp_base_slope = parse_float(v, 0.0, 1000.0)?,
            "repair.xp.growth-base" => self.repair_xp_growth_base = parse_float(v, 1.0 + f64::EPSILON, 10.0)?,
            "repair.xp.growth-slope" => self.repair_xp_growth_slope = parse_float(v, 0.0, 10.0)?,
            "merge.debt" => self.merge_debt = parse_float(v, 0.0, 1000.0)?,
            "merge.material-growth" => self.merge_material_growth = parse_float(v, 0.0, 10.0)?,
            "merge.material-growth-max" => self.merge_material_growth_max = parse_float(v, 0.0, 10.0)?,
            "merge.xp-growth" => self.merge_xp_growth = parse_float(v, 0.0, 10.0)?,
            "merge.xp-growth-max" => self.merge_xp_growth_max = parse_float(v, 0.0, 10.0)?,
            "policy.book-to-book" => self.policy_book_to_book = parse_bool(v)?,
            "policy.book-to-item" => self.policy_book_to_item = parse_bool(v)?,
            "policy.material-repair" => self.policy_material_repair = parse_bool(v)?,
            "policy.item-durability-repair" => self.policy_item_durability_repair = parse_bool(v)?,
            "policy.item-enchant-merge" => self.policy_item_enchant_merge = parse_bool(v)?,
            "anvil.rename-cost" => self.anvil_rename_cost = parse_int(v, 0, 1000)?,
            "anvil.vanilla-chat-quotes" => self.anvil_vanilla_chat_quotes = parse_bool(v)?,
            "display.lore-marker" => self.display_lore_marker = parse_bool(v)?,
            "messages.hints" => self.messages_hints = parse_bool(v)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Every key with its canonical value text, sorted by key.
    pub fn entries(&self) -> Vec<(String, String)> {
        let mut e: Vec<(String, String)> = Vec::with_capacity(160);
        let mut put = |k: &str, v: String| e.push((k.to_string(), v));
        put("table.cost.min", self.table_cost_min.to_string());
        put("table.cost.max", self.table_cost_max.to_string());
        put("table.cost.offer-cap", self.table_cost_offer_cap.to_string());
        for (i, l) in self.table_lapis.iter().enumerate() {
            put(&format!("table.lapis.{}", i + 1), l.to_string());
        }
        put("table.books", flag(self.table_books));
        put("table.unbreaking-any", flag(self.table_unbreaking_any));
        put("table.vanilla-clients", self.table_vanilla_clients.name().to_string());
        for (i, (_, n)) in ENCHANTMENTS.iter().enumerate() {
            put(&format!("weight.{n}"), self.weight[i].to_string());
            put(&format!("quality.value.{n}"), fl(self.quality_value[i]));
            put(&format!("power.weight.{n}"), fl(self.power_weight[i]));
        }
        put("bias.candidates", self.bias_candidates.to_string());
        put("bias.beta-max", fl(self.bias_beta_max));
        put("bias.start-level", self.bias_start_level.to_string());
        put("bias.full-level", self.bias_full_level.to_string());
        put("bias.exponent", self.bias_exponent.to_string());
        put("quality.level-exponent", self.quality_level_exponent.to_string());
        put("quality.extra-bonus", fl(self.quality_extra_bonus));
        put("bonus.plus1", self.bonus_plus1.to_string());
        put("bonus.plus2", self.bonus_plus2.to_string());
        let eligible: Vec<&str> = ENCHANTMENTS.iter().enumerate().filter(|(i, _)| self.bonus_eligible[*i]).map(|(_, (_, n))| *n).collect();
        put("bonus.eligible", eligible.join(","));
        put("power.k", fl(self.power_k));
        for (i, m) in MATERIALS.iter().enumerate() {
            put(&format!("repair.m0.{m}"), fl(self.repair_m0[i]));
        }
        put("repair.x0", fl(self.repair_x0));
        put("repair.material.base-slope", fl(self.repair_material_base_slope));
        put("repair.material.growth-base", fl(self.repair_material_growth_base));
        put("repair.material.growth-slope", fl(self.repair_material_growth_slope));
        put("repair.xp.base-slope", fl(self.repair_xp_base_slope));
        put("repair.xp.growth-base", fl(self.repair_xp_growth_base));
        put("repair.xp.growth-slope", fl(self.repair_xp_growth_slope));
        put("merge.debt", fl(self.merge_debt));
        put("merge.material-growth", fl(self.merge_material_growth));
        put("merge.material-growth-max", fl(self.merge_material_growth_max));
        put("merge.xp-growth", fl(self.merge_xp_growth));
        put("merge.xp-growth-max", fl(self.merge_xp_growth_max));
        put("policy.book-to-book", flag(self.policy_book_to_book));
        put("policy.book-to-item", flag(self.policy_book_to_item));
        put("policy.material-repair", flag(self.policy_material_repair));
        put("policy.item-durability-repair", flag(self.policy_item_durability_repair));
        put("policy.item-enchant-merge", flag(self.policy_item_enchant_merge));
        put("anvil.rename-cost", self.anvil_rename_cost.to_string());
        put("anvil.vanilla-chat-quotes", flag(self.anvil_vanilla_chat_quotes));
        put("display.lore-marker", flag(self.display_lore_marker));
        put("messages.hints", flag(self.messages_hints));
        e.sort();
        e
    }

    /// The canonical text: `key=value` per line (`\n`), every key, sorted. Parsing it gives back an equal config.
    pub fn to_text(&self) -> String {
        let mut out = String::with_capacity(4096);
        for (k, v) in self.entries() {
            out.push_str(&k);
            out.push('=');
            out.push_str(&v);
            out.push('\n');
        }
        out
    }

    /// The cross-field rules (design section 7); also checks a struct built in code.
    pub fn validate(&self) -> Vec<ConfigError> {
        let mut errs = Vec::new();
        let mut bad = |key: &str, message: String| errs.push(ConfigError { line: 0, key: key.to_string(), message });
        if self.table_cost_min > self.table_cost_max {
            bad("table.cost.min", format!("{} is above table.cost.max ({})", self.table_cost_min, self.table_cost_max));
        }
        if self.bias_full_level <= self.bias_start_level {
            bad("bias.full-level", format!("{} must be above bias.start-level ({})", self.bias_full_level, self.bias_start_level));
        }
        if self.bonus_plus1 + self.bonus_plus2 > 10_000 {
            bad("bonus.plus2", format!("bonus.plus1 + bonus.plus2 = {} is above 10000", self.bonus_plus1 + self.bonus_plus2));
        }
        for (class, ids) in ITEM_CLASSES {
            let total: i64 = ids.iter().map(|id| i64::from(self.weight[index_of_id(*id).expect("an enchantment id")])).sum();
            if total <= 0 {
                bad("weight", format!("the weights of the enchantments of a {class} add up to 0 (every item class needs a positive total)"));
            }
        }
        // (the numeric ranges are checked as each value is read; a struct built in code gets the checks that can fail without them)
        if !self.bias_beta_max.is_finite() || self.bias_beta_max < 0.0 {
            bad("bias.beta-max", format!("{:?} is not a finite number >= 0", self.bias_beta_max));
        }
        if !(self.repair_material_growth_base > 1.0 && self.repair_xp_growth_base > 1.0) {
            bad("repair.material.growth-base", "the growth bases must be above 1.0 (the curve divides by g - 1)".to_string());
        }
        errs
    }

    /// Parses the text and reports what it ignored and what it lacked. A value that does not parse or breaks a rule is an error
    /// (all of them are collected); an unknown key is not (listed in [`Parsed::unknown`]); a missing key keeps its default
    /// (listed in [`Parsed::missing`], so the caller can write it back). Syntax: Java-properties style lines `key=value`
    /// (or `key:value`), `#` / `!` comments, surrounding blanks trimmed; the last of a repeated key wins.
    pub fn parse_report(text: &str) -> Result<Parsed, Vec<ConfigError>> {
        let mut cfg = EnchConfig::default();
        let mut errors = Vec::new();
        let mut unknown = Vec::new();
        let mut present: BTreeSet<String> = BTreeSet::new();
        for (n, raw) in text.lines().enumerate() {
            let line_no = n + 1;
            let line = raw.trim_start_matches('\u{feff}').trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
                continue;
            }
            let (key, value) = match line.find(['=', ':']) {
                Some(p) => (line[..p].trim(), line[p + 1..].trim()),
                None => (line, ""),
            };
            match cfg.set(key, value) {
                Ok(true) => {
                    present.insert(key.to_string());
                }
                Ok(false) => unknown.push((line_no, key.to_string())),
                Err(message) => errors.push(ConfigError { line: line_no, key: key.to_string(), message }),
            }
        }
        if errors.is_empty() {
            errors = cfg.validate();
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        let missing = EnchConfig::default().entries().into_iter().map(|(k, _)| k).filter(|k| !present.contains(k)).collect();
        Ok(Parsed { config: cfg, unknown, missing })
    }

    /// [`parse_report`](Self::parse_report) without the report.
    pub fn parse(text: &str) -> Result<EnchConfig, Vec<ConfigError>> {
        Self::parse_report(text).map(|p| p.config)
    }

    /// The selection weight of an enchantment id (the extended table only).
    pub fn weight_of(&self, id: i32) -> Option<i32> {
        index_of_id(id).map(|i| self.weight[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOLDEN: &str = include_str!("../../tests/ench_config_defaults.properties");

    #[test]
    fn defaults_text_is_the_golden() {
        assert_eq!(EnchConfig::default().to_text(), GOLDEN.replace("\r\n", "\n"));
    }

    #[test]
    fn text_struct_text_is_the_identity() {
        let text = EnchConfig::default().to_text();
        let cfg = EnchConfig::parse(&text).expect("the defaults parse");
        assert_eq!(cfg, EnchConfig::default());
        assert_eq!(cfg.to_text(), text);
    }

    #[test]
    fn a_changed_config_round_trips() {
        let mut c = EnchConfig {
            table_cost_max: 12,
            table_lapis: [2, 3, 5],
            table_books: true,
            table_vanilla_clients: VanillaClients::Refuse,
            bias_beta_max: 0.1 + 0.2, // 0.30000000000000004
            quality_extra_bonus: -1.5e-7,
            bonus_eligible: [true; 22],
            policy_item_enchant_merge: false,
            display_lore_marker: true,
            messages_hints: true,
            ..EnchConfig::default()
        };
        c.weight[3] = 0;
        c.power_weight[5] = 3.25;
        c.repair_m0[2] = 1.5e-7; // printed in exponent form
        let text = c.to_text();
        let back = EnchConfig::parse(&text).unwrap();
        assert_eq!(back, c);
        assert_eq!(back.to_text(), text);
        assert_eq!(back.bias_beta_max.to_bits(), c.bias_beta_max.to_bits());
    }

    #[test]
    fn the_text_has_every_key_once_and_sorted() {
        let entries = EnchConfig::default().entries();
        // 3 + 3 + 2 + 22 weights + 5 bias + 2 quality + 22 values + 3 bonus + 22 power + 1 k + 6 m0 + 1 x0 + 6 + 5 merge + 5 policy + 2 + 1 messages
        // + 1 anvil.rename-cost + 1 table.unbreaking-any
        assert_eq!(entries.len(), 3 + 3 + 2 + 22 + 5 + 2 + 22 + 3 + 22 + 1 + 6 + 1 + 6 + 5 + 5 + 2 + 1 + 1 + 1);
        let keys: Vec<&String> = entries.iter().map(|(k, _)| k).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(keys, sorted);
        assert_eq!(GOLDEN.lines().count(), entries.len());
    }

    #[test]
    fn every_default_key_is_known_to_the_parser() {
        let p = EnchConfig::parse_report(&EnchConfig::default().to_text()).unwrap();
        assert!(p.unknown.is_empty(), "{:?}", p.unknown);
        assert!(p.missing.is_empty(), "{:?}", p.missing);
    }

    #[test]
    fn the_vanilla_weights_are_the_ported_enchantments_weights() {
        let c = EnchConfig::default();
        for (i, (id, name)) in ENCHANTMENTS.iter().enumerate() {
            assert_eq!(c.weight[i], crate::enchant::weight(*id), "{name}");
        }
    }

    #[test]
    fn empty_text_is_the_defaults_with_everything_missing() {
        let p = EnchConfig::parse_report("").unwrap();
        assert_eq!(p.config, EnchConfig::default());
        assert_eq!(p.missing.len(), EnchConfig::default().entries().len());
        assert_eq!(p.missing, EnchConfig::default().entries().into_iter().map(|(k, _)| k).collect::<Vec<_>>());
    }

    #[test]
    fn some_keys_override_and_the_rest_are_missing() {
        let p = EnchConfig::parse_report("# a comment\n! another\n\ntable.cost.max = 12\nbias.candidates:5\r\ntable.books=TRUE\n").unwrap();
        assert_eq!(p.config.table_cost_max, 12);
        assert_eq!(p.config.bias_candidates, 5);
        assert!(p.config.table_books);
        assert!(!p.missing.contains(&"table.cost.max".to_string()));
        assert!(p.missing.contains(&"table.cost.min".to_string()));
        assert_eq!(p.missing.len(), EnchConfig::default().entries().len() - 3);
        // the last of a repeated key wins
        assert_eq!(EnchConfig::parse("table.cost.max=3\ntable.cost.max=4\n").unwrap().table_cost_max, 4);
    }

    #[test]
    fn unknown_keys_are_reported_and_ignored() {
        let p = EnchConfig::parse_report("table.cost.max=11\nno.such.key=1\nweight.nothing=3\nrepair.m0.stone=1\nbare\n").unwrap();
        assert_eq!(p.config.table_cost_max, 11);
        assert_eq!(
            p.unknown,
            vec![(2, "no.such.key".to_string()), (3, "weight.nothing".to_string()), (4, "repair.m0.stone".to_string()), (5, "bare".to_string())]
        );
    }

    fn first_error(text: &str) -> ConfigError {
        let errs = EnchConfig::parse(text).expect_err(text);
        errs.into_iter().next().unwrap()
    }

    #[test]
    fn invalid_values_name_the_line_and_the_key() {
        let e = first_error("\n\ntable.cost.max=abc\n");
        assert_eq!((e.line, e.key.as_str()), (3, "table.cost.max"));
        assert!(e.message.contains("not an integer"), "{}", e.message);
        assert_eq!(e.to_string(), "line 3: table.cost.max: 'abc' is not an integer");
        assert_eq!(first_error("bias.candidates=0").key, "bias.candidates");
        assert_eq!(first_error("bias.candidates=17").key, "bias.candidates");
        assert_eq!(first_error("table.books=maybe").key, "table.books");
        assert_eq!(first_error("table.vanilla-clients=sometimes").key, "table.vanilla-clients");
        assert_eq!(first_error("bias.beta-max=NaN").key, "bias.beta-max");
        assert_eq!(first_error("bias.beta-max=inf").key, "bias.beta-max");
        assert_eq!(first_error("bias.beta-max=-1").key, "bias.beta-max");
        assert_eq!(first_error("repair.x0=0").key, "repair.x0");
        assert_eq!(first_error("repair.m0.diamond=-4").key, "repair.m0.diamond");
        assert_eq!(first_error("weight.sharpness=-1").key, "weight.sharpness");
        assert_eq!(first_error("repair.material.growth-base=1.0").key, "repair.material.growth-base");
        assert_eq!(first_error("repair.xp.growth-base=0.9").key, "repair.xp.growth-base");
        assert_eq!(first_error("bonus.eligible=sharpness,luck").key, "bonus.eligible");
        assert_eq!(first_error("table.cost.offer-cap=1").key, "table.cost.offer-cap");
        assert_eq!(first_error("table.lapis.2=65").key, "table.lapis.2");
        assert_eq!(first_error("bias.exponent=0").key, "bias.exponent");
        assert_eq!(first_error("power.k=0").key, "power.k");
    }

    #[test]
    fn all_the_invalid_lines_are_collected() {
        let errs = EnchConfig::parse("table.cost.max=x\nbias.candidates=99\nrepair.x0=-1\n").unwrap_err();
        assert_eq!(errs.iter().map(|e| e.line).collect::<Vec<_>>(), vec![1, 2, 3]);
    }

    #[test]
    fn cross_field_rules() {
        assert_eq!(first_error("table.cost.min=11").key, "table.cost.min");
        assert_eq!(first_error("bias.start-level=30").key, "bias.full-level");
        assert_eq!(first_error("bias.full-level=5").key, "bias.full-level");
        let e = first_error("bonus.plus1=9000\nbonus.plus2=1001");
        assert_eq!(e.key, "bonus.plus2");
        assert!(EnchConfig::parse("bonus.plus1=9000\nbonus.plus2=1000").is_ok());
        // a whole item class with weight 0
        let digger = "weight.efficiency=0\nweight.silk_touch=0\nweight.unbreaking=0\nweight.fortune=0\n";
        let e = first_error(digger);
        assert_eq!(e.key, "weight");
        assert!(e.message.contains("digger"), "{}", e.message);
        // three of four is fine; weights shared between classes (protection) keep boots / helmets alive
        assert!(EnchConfig::parse("weight.efficiency=0\nweight.silk_touch=0\nweight.unbreaking=0\n").is_ok());
        assert!(EnchConfig::parse("weight.thorns=0\n").is_ok());
    }

    #[test]
    fn validate_checks_a_struct_built_in_code() {
        assert!(EnchConfig::default().validate().is_empty());
        let c = EnchConfig { bias_full_level: 8, table_cost_min: 20, ..EnchConfig::default() };
        assert_eq!(c.validate().len(), 2);
    }

    #[test]
    fn bonus_eligible_text_is_in_id_order_whatever_the_input_order() {
        let c = EnchConfig::parse("bonus.eligible = punch , protection,protection\n").unwrap();
        assert_eq!(c.to_text().lines().find(|l| l.starts_with("bonus.eligible=")), Some("bonus.eligible=protection,punch"));
        let none = EnchConfig::parse("bonus.eligible=\n").unwrap();
        assert!(none.bonus_eligible.iter().all(|b| !b));
        assert!(none.to_text().contains("\nbonus.eligible=\n"));
    }

    #[test]
    fn default_eligible_are_the_documented_eight() {
        let c = EnchConfig::default();
        let names: Vec<&str> = ENCHANTMENTS.iter().enumerate().filter(|(i, _)| c.bonus_eligible[*i]).map(|(_, (_, n))| *n).collect();
        assert_eq!(names, ["protection", "feather_falling", "sharpness", "knockback", "efficiency", "unbreaking", "power", "punch"]);
    }
}
