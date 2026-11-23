//! ENCH-5: the anvil of the enchanting rework (design 5, table 5; spec 6 and 8): `classify` decides which of the operations of the
//! table the two inputs and the name make, `evaluate` prices and carries it out (the result stack, the levels, the material units,
//! the debt updates, the message). Pure functions: the server's `PlayerMenu` and the Rust client call the same ones on the same slots,
//! so the client's preview IS the server's validation.
//!
//! Vanilla's `AnvilMenu.updateResult` (`crate::anvil::update_result_cap`) stays the arithmetic of renaming, books and the enchantment
//! part of a merge; the one rule removed is the refusal of a result costing 40 levels or more. The repair operations (material and
//! item durability) use the repair economy of `ench_ext::repair` instead of vanilla's per-unit formula.

use super::config::EnchConfig;
use super::notice;
use super::power::{is_exceptional, power_score};
use super::hoes;
use super::repair::{self, Kind, Quote, RepairState};
use crate::anvil::{self, AnvilState, EnchMap};
use crate::item::ItemStack;

const ENCHANTED_BOOK: i32 = 403;
/// The window property that carries the level cost is a `short`: a cost above it is not offered (a technical limit of the
/// protocol, not a gameplay cap: no repair or book operation comes near it).
pub const MAX_LEVELS: i64 = 32_767;

/// What the typed name does to the left item (vanilla's `updateResult` name branch).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameChange {
    /// The name equals the hover name (or both are empty).
    Keep,
    /// A blank name on an item with a custom name.
    Clear,
    Set(String),
}

/// `updateResult`'s name test: blank name = clear a custom name; else a name different from the hover name is set.
pub fn name_change(left: &ItemStack, name: &Option<String>) -> NameChange {
    if anvil::is_blank(name) {
        return if anvil::has_custom_hover_name(left) { NameChange::Clear } else { NameChange::Keep };
    }
    let name = name.clone().expect("a name");
    let equals = match anvil::custom_hover_name(left) {
        Some(n) => n == name,
        None => anvil::default_hover_name(left) == name,
    };
    if equals { NameChange::Keep } else { NameChange::Set(name) }
}

/// Why a valid-looking pair of inputs gets no result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// An enchanted book on an item with an above-vanilla level (table 5, row 5).
    BookOnExceptional,
    /// An enchantment merge with an exceptional input and nothing to repair (row 4).
    MergeExceptional,
}

impl Refusal {
    pub fn text(self) -> &'static str {
        match self {
            Refusal::BookOnExceptional => "Enchanted books cannot be applied to exceptional items",
            Refusal::MergeExceptional => "Exceptional items cannot exchange enchantments",
        }
    }

    pub fn code(self) -> u8 {
        match self {
            Refusal::BookOnExceptional => notice::BOOK,
            Refusal::MergeExceptional => notice::OTHER,
        }
    }
}

/// The operations of design table 5 (row 7, the name combined with another, is [`AnvilOp::rename`] on the other kinds).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpKind {
    /// Row 8: vanilla's "no result" (or a policy switched off).
    None,
    /// A refusal that names a reason (rows 4 and 5).
    Refused(Refusal),
    /// Row 1.
    Rename,
    /// Row 2: the repair material.
    MaterialRepair,
    /// Row 3: a second item of the same kind, durability only. `merge_refused`: R's enchantments would have changed L's set but
    /// an exceptional input forbids the merge (they are lost; the player is told).
    ItemRepair { merge_refused: bool },
    /// Row 4.
    ItemMerge,
    /// Row 5.
    BookToItem,
    /// Row 6.
    BookToBook,
}

/// The classified inputs (everything `evaluate` needs).
#[derive(Clone, Debug)]
pub struct AnvilOp {
    pub kind: OpKind,
    pub left: ItemStack,
    pub right: Option<ItemStack>,
    pub name: Option<String>,
    pub rename: NameChange,
    pub creative: bool,
}

/// A refusal / note for the player: a `MCRS|Ench` notice code and the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub code: u8,
    pub text: String,
}

/// What an operation does: the result and what the take consumes.
#[derive(Clone, Debug)]
pub struct AnvilOutcome {
    pub result: Option<ItemStack>,
    /// The levels the take costs (`AnvilMenu.repairCost`; creative players pay none). 0 without a result.
    pub levels: i32,
    /// Units of the right stack the take consumes (material repair only: the rest of the stack stays); 0 = the right slot is
    /// emptied (vanilla's `minRepairItemCount == 0` path).
    pub material_units: i32,
    /// Durability points restored.
    pub restored: i32,
    /// Micro-bars added to the result's `RepairDebt`.
    pub repair_debt_delta: i64,
    /// An enchantment merge: `MergeDebt` / `MergeCount` were advanced.
    pub merge: bool,
    /// The reason of a refusal, or a note on a result (a merge that was refused but whose durability repair is offered).
    pub message: Option<Message>,
    /// The line for a vanilla client's chat (a repair or a result its client would show as "Too Expensive!").
    pub quote_line: Option<String>,
    /// `player_level >= levels` (or creative).
    pub affordable: bool,
    /// Whether the method "reached its end" (vanilla: `updateListeners()` follows).
    pub end: bool,
}

impl AnvilOutcome {
    fn none(end: bool) -> Self {
        Self { result: None, levels: 0, material_units: 0, restored: 0, repair_debt_delta: 0, merge: false, message: None, quote_line: None, affordable: false, end }
    }

    fn refused(code: u8, text: &str) -> Self {
        Self { message: Some(Message { code, text: text.to_string() }), ..Self::none(true) }
    }
}

/// The repair material of a tool of the rework: vanilla's tiers, and the hoes (`hoes::repair_ingredient`).
fn repair_ingredient(id: i32) -> Option<i32> {
    anvil::repair_ingredient(id).or_else(|| hoes::repair_ingredient(id))
}

/// `MATERIALS` index of a repair ingredient item (`repair.m0.<material>`).
fn material_index(ingredient: i32) -> usize {
    match ingredient {
        264 => 0,
        265 => 1,
        266 => 2,
        334 => 3,
        5 => 4,
        4 => 5,
        _ => unreachable!("not a repair ingredient"),
    }
}

/// The enchantment map the merge loop of `updateResult` leaves for a non-book right item (the loop is the same code path as
/// vanilla's, kept here so `classify` can tell a merge from a durability-only repair without pricing anything).
pub fn merged_enchantments(left: &ItemStack, right: &ItemStack, creative: bool) -> EnchMap {
    let mut m = anvil::get_enchantments(left);
    for (id, level) in anvil::get_enchantments(right) {
        let current = anvil::map_get(&m, id).unwrap_or(0);
        let mut new = if current == level { level + 1 } else { level.max(current) };
        let mut ok = hoes::can_enchant(id, left) || creative || left.id == ENCHANTED_BOOK;
        for &(other, _) in &m {
            if other != id && !crate::enchant::is_compatible(id, other) {
                ok = false;
            }
        }
        if ok {
            new = new.min(crate::enchant::max_level(id).max(current).max(level));
            anvil::map_put(&mut m, id, new);
        }
    }
    m
}

/// Whether merging the right item's enchantments would change the left item's set (LinkedHashMap equality: order does not matter).
fn merge_changes(left: &ItemStack, right: &ItemStack, creative: bool) -> bool {
    let base = anvil::get_enchantments(left);
    let merged = merged_enchantments(left, right, creative);
    !(base.len() == merged.len() && base.iter().all(|&(k, v)| anvil::map_get(&merged, k) == Some(v)))
}

/// Which operation of table 5 the inputs are; first match wins. `name` is the typed name (`AnvilMenu.itemName`).
pub fn classify(cfg: &EnchConfig, left: &ItemStack, right: Option<&ItemStack>, name: &Option<String>, creative: bool) -> AnvilOp {
    let rename = name_change(left, name);
    let make = |kind| AnvilOp { kind, left: left.clone(), right: right.cloned(), name: name.clone(), rename: rename.clone(), creative };
    let Some(r) = right else {
        // row 1 (and vanilla's "nothing to do" when the name is unchanged)
        return make(if rename == NameChange::Keep { OpKind::None } else { OpKind::Rename });
    };
    let book = r.id == ENCHANTED_BOOK && !anvil::stored_enchantments(r).elements.is_empty();
    // row 2
    if anvil::is_damageable(left.id) && repair_ingredient(left.id) == Some(r.id) {
        return make(if cfg.policy_material_repair && left.metadata > 0 { OpKind::MaterialRepair } else { OpKind::None });
    }
    // rows 5 and 6
    if book {
        if left.id == ENCHANTED_BOOK {
            return make(if cfg.policy_book_to_book { OpKind::BookToBook } else { OpKind::None });
        }
        if !cfg.policy_book_to_item {
            return make(OpKind::None);
        }
        return make(if is_exceptional(left) { OpKind::Refused(Refusal::BookOnExceptional) } else { OpKind::BookToItem });
    }
    // rows 3 and 4: a second item of the same kind
    if left.id != r.id || !anvil::is_damageable(left.id) {
        return make(OpKind::None);
    }
    let changes = merge_changes(left, r, creative);
    let exceptional = is_exceptional(left) || is_exceptional(r);
    if changes && !exceptional && cfg.policy_item_enchant_merge {
        return make(OpKind::ItemMerge);
    }
    let merge_refused = changes && exceptional;
    if cfg.policy_item_durability_repair && left.metadata > 0 {
        return make(OpKind::ItemRepair { merge_refused });
    }
    make(if merge_refused { OpKind::Refused(Refusal::MergeExceptional) } else { OpKind::None })
}

/// `updateResult`'s durability part of two items of the same kind: the points restored.
fn item_repair_amount(left: &ItemStack, right: &ItemStack) -> i32 {
    let d = anvil::max_damage(left.id);
    let remaining_left = d - left.metadata;
    let gain = (d - right.metadata) + d * 12 / 100;
    let total = remaining_left + gain;
    let restored_to = (d - total).max(0);
    if restored_to < left.metadata { left.metadata - restored_to } else { 0 }
}

fn apply_name(result: &mut ItemStack, change: &NameChange) {
    match change {
        NameChange::Keep => {}
        NameChange::Clear => anvil::reset_hover_name(result),
        NameChange::Set(n) => anvil::set_name(result, n),
    }
}

/// `restored / max` as a rounded percentage (the quote lines, the client's panel).
pub fn pct(restored: i32, max: i32) -> i64 {
    (i64::from(restored) * 100 + i64::from(max) / 2) / i64::from(max)
}

fn levels_word(n: i32) -> String {
    format!("{n} level{}", if n == 1 { "" } else { "s" })
}

fn too_expensive_note(levels: i32, what: &str) -> String {
    if levels >= 40 { format!(" (your client shows \"Too Expensive!\", {what} still works)") } else { String::new() }
}

/// The quote of a repair on `left` (power of its current enchantments, its stored history).
fn state_of(cfg: &EnchConfig, left: &ItemStack) -> (RepairState, f64) {
    let (_s, p) = power_score(cfg, &anvil::get_enchantments(left));
    (RepairState::read(left), p)
}

/// A result above the window property's `short` is not offered; `affordable` is the take's level check.
fn finish(op: &AnvilOp, mut out: AnvilOutcome, player_level: i32) -> AnvilOutcome {
    if out.result.is_some() && i64::from(out.levels) > MAX_LEVELS {
        let levels = out.levels;
        out = AnvilOutcome::refused(notice::OTHER, &format!("This operation costs {levels} levels: more than the {MAX_LEVELS} the window can show"));
    }
    out.affordable = out.result.is_some() && (op.creative || player_level >= out.levels);
    out
}

/// Prices and carries out the classified operation for a player holding `player_level` levels.
pub fn evaluate(cfg: &EnchConfig, op: &AnvilOp, player_level: i32) -> AnvilOutcome {
    let out = match op.kind {
        OpKind::None => AnvilOutcome::none(false),
        OpKind::Refused(r) => AnvilOutcome::refused(r.code(), r.text()),
        OpKind::Rename => rename_only(cfg, op),
        OpKind::BookToItem | OpKind::BookToBook => {
            let mut out = with_name(cfg, op, vanilla(op));
            if out.result.is_some() && out.levels >= 40 {
                out.quote_line = Some(format!("Anvil: {}{}", levels_word(out.levels), too_expensive_note(out.levels, "the operation")));
            }
            out
        }
        OpKind::MaterialRepair => material_repair(cfg, op),
        OpKind::ItemRepair { merge_refused } => item_repair(cfg, op, merge_refused),
        OpKind::ItemMerge => item_merge(cfg, op),
    };
    finish(op, out, player_level)
}

/// The flat charge of a name change: `anvil.rename-cost` levels, never scaled by the item, its enchantments or its history. 0 when
/// the name stays.
fn rename_charge(cfg: &EnchConfig, op: &AnvilOp) -> i32 {
    if op.rename == NameChange::Keep { 0 } else { cfg.anvil_rename_cost }
}

/// The name as the left item has it now (`getHoverName()`): the custom name, else the item's own one.
fn current_name(left: &ItemStack) -> Option<String> {
    Some(anvil::custom_hover_name(left).unwrap_or_else(|| anvil::default_hover_name(left)))
}

/// Row 1: a rename is the whole operation. The left item is copied with its new name and nothing else changes: vanilla's
/// `RepairCost` +2 (and its -9 naming discount) is not applied, `RustEnch` and the debts stay as they are.
fn rename_only(cfg: &EnchConfig, op: &AnvilOp) -> AnvilOutcome {
    let mut result = op.left.copy();
    apply_name(&mut result, &op.rename);
    AnvilOutcome { result: Some(result), levels: cfg.anvil_rename_cost, ..AnvilOutcome::none(true) }
}

/// Rows 5 and 6 with the name: the name is applied to the result and its flat charge added to the levels. The operation is priced
/// with the name as it was (see [`vanilla`]), so a name never changes the prior work of a combined operation.
fn with_name(cfg: &EnchConfig, op: &AnvilOp, mut out: AnvilOutcome) -> AnvilOutcome {
    if let Some(r) = out.result.as_mut() {
        apply_name(r, &op.rename);
        out.levels = out.levels.saturating_add(rename_charge(cfg, op));
    }
    out
}

/// Vanilla's `updateResult` on the inputs with the left item's name kept (rows 4-6): its enchantment part and prior work, without
/// the name. A name change is not vanilla's: it is charged by `anvil.rename-cost` ([`rename_charge`]), not by vanilla's rename
/// surcharge (7 levels, or 5 per item) and not by its naming discount on the prior work.
fn vanilla(op: &AnvilOp) -> AnvilOutcome {
    vanilla_on(&op.left, &op.right, &current_name(&op.left), op.creative)
}

fn vanilla_on(left: &ItemStack, right: &Option<ItemStack>, name: &Option<String>, creative: bool) -> AnvilOutcome {
    let mut st = AnvilState { item_name: name.clone(), ..Default::default() };
    let (result, end) = anvil::update_result_with(&mut st, &Some(left.clone()), right, creative, false, hoes::can_enchant, true);
    let levels = if result.is_some() { st.repair_cost } else { 0 };
    AnvilOutcome { result, levels, ..AnvilOutcome::none(end) }
}

/// Row 2.
fn material_repair(cfg: &EnchConfig, op: &AnvilOp) -> AnvilOutcome {
    let l = &op.left;
    let r = op.right.as_ref().expect("material");
    let d = anvil::max_damage(l.id);
    let idx = material_index(r.id);
    let (state, p) = state_of(cfg, l);
    let rs = repair::max_restorable(cfg, &state, idx, p, l.metadata, d, i64::from(r.size));
    if rs.restored == 0 {
        // not even one point payable: too little material, or a price beyond the exact range
        let beyond = repair::quote(cfg, &state, Kind::Material, idx, p, 1, d) == Quote::Unaffordable;
        let text = if beyond { "This repair is beyond any price" } else { "Not enough repair material to restore any durability" };
        return AnvilOutcome::refused(notice::OTHER, text);
    }
    let (Quote::Units(units), Quote::Units(xp)) = (rs.material, rs.xp) else {
        return AnvilOutcome::refused(notice::OTHER, "This repair is beyond any price");
    };
    let levels = (xp.min(i64::from(i32::MAX)) as i32).saturating_add(rename_charge(cfg, op));
    let mut result = l.copy();
    result.metadata = l.metadata - rs.restored;
    let mut st = state;
    st.add_repair_debt(rs.debt);
    st.write(&mut result);
    apply_name(&mut result, &op.rename);
    let units = units as i32;
    let name = crate::item_display_names::display_name(r.id, r.metadata);
    let line = format!("Anvil: {units} x {name} -> +{} % durability, {}{}", pct(rs.restored, d), levels_word(levels), too_expensive_note(levels, "the repair"));
    AnvilOutcome { result: Some(result), levels, material_units: units, restored: rs.restored, repair_debt_delta: rs.debt, quote_line: Some(line), ..AnvilOutcome::none(true) }
}

/// Row 3.
fn item_repair(cfg: &EnchConfig, op: &AnvilOp, merge_refused: bool) -> AnvilOutcome {
    let l = &op.left;
    let r = op.right.as_ref().expect("donor");
    let d = anvil::max_damage(l.id);
    let restored = item_repair_amount(l, r);
    if restored <= 0 {
        return AnvilOutcome::none(true);
    }
    let (state, p) = state_of(cfg, l);
    let Quote::Units(xp) = repair::quote(cfg, &state, Kind::Xp, 0, p, restored, d) else {
        return AnvilOutcome::refused(notice::OTHER, "This repair is beyond any price");
    };
    let levels = (xp.min(i64::from(i32::MAX)) as i32).saturating_add(rename_charge(cfg, op));
    let delta = repair::debt_delta(restored, d);
    let mut result = l.copy();
    result.metadata = l.metadata - restored;
    let mut st = state;
    st.add_repair_debt(delta);
    st.write(&mut result);
    apply_name(&mut result, &op.rename);
    let name = crate::item_display_names::display_name(l.id, 0);
    let line = format!("Anvil: {name} -> +{} % durability, {}{}", pct(restored, d), levels_word(levels), too_expensive_note(levels, "the repair"));
    let message = merge_refused.then(|| Message { code: notice::OTHER, text: "Enchantments cannot be merged with exceptional items: durability repair only".to_string() });
    AnvilOutcome { result: Some(result), levels, restored, repair_debt_delta: delta, message, quote_line: Some(line), ..AnvilOutcome::none(true) }
}

/// Row 4: vanilla prices the enchantment part and the prior work (computed on the left item undamaged, so vanilla's durability
/// term is absent); the restored durability is priced by the repair economy.
fn item_merge(cfg: &EnchConfig, op: &AnvilOp) -> AnvilOutcome {
    let l = &op.left;
    let r = op.right.as_ref().expect("donor");
    let d = anvil::max_damage(l.id);
    let mut undamaged = l.copy();
    undamaged.metadata = 0;
    let v = vanilla_on(&undamaged, &op.right, &current_name(l), op.creative);
    let Some(mut result) = v.result else { return AnvilOutcome::none(v.end) };
    let restored = item_repair_amount(l, r);
    let (mut state, p) = state_of(cfg, l);
    // The donor's history counts too (spec 5.5 / 8): the higher of the two items' debts, so a fresh left tool never launders it.
    state = state.max_each(&RepairState::read(r));
    let mut levels = i64::from(v.levels) + i64::from(rename_charge(cfg, op));
    let mut delta = 0;
    if restored > 0 {
        let Quote::Units(xp) = repair::quote(cfg, &state, Kind::Xp, 0, p, restored, d) else {
            return AnvilOutcome::refused(notice::OTHER, "This repair is beyond any price");
        };
        levels += xp;
        delta = repair::debt_delta(restored, d);
        state.add_repair_debt(delta);
    }
    result.metadata = l.metadata - restored;
    state.add_merge(cfg);
    state.write(&mut result);
    apply_name(&mut result, &op.rename);
    let levels = levels.min(i64::from(i32::MAX)) as i32;
    let dur = if restored > 0 { format!(", +{} % durability", pct(restored, d)) } else { String::new() };
    let line = format!("Anvil: enchantment merge{dur}, {}{}; future repairs cost more", levels_word(levels), too_expensive_note(levels, "the merge"));
    AnvilOutcome { result: Some(result), levels, restored, repair_debt_delta: delta, merge: true, quote_line: Some(line), ..AnvilOutcome::none(true) }
}

/// What restoring ALL the damage of `left` with its repair material would take at its state now (the client's preview when only the
/// item is in the anvil, and the "full repair" figure of a partial one): the material item, the units, the levels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FullRepair {
    pub material: i32,
    pub units: i64,
    pub levels: i64,
    /// The durability points that would be restored (the item's damage).
    pub restored: i32,
}

/// [`FullRepair`] of a damaged item with a repair material when `policy.material-repair` is on; `None` otherwise (and for a price beyond
/// the exact range).
pub fn full_repair(cfg: &EnchConfig, left: &ItemStack) -> Option<FullRepair> {
    if !cfg.policy_material_repair || !anvil::is_damageable(left.id) || left.metadata <= 0 {
        return None;
    }
    let material = repair_ingredient(left.id)?;
    let d = anvil::max_damage(left.id);
    let idx = material_index(material);
    let (state, p) = state_of(cfg, left);
    let (Quote::Units(units), Quote::Units(levels)) = (repair::quote(cfg, &state, Kind::Material, idx, p, left.metadata, d), repair::quote(cfg, &state, Kind::Xp, idx, p, left.metadata, d)) else {
        return None;
    };
    Some(FullRepair { material, units, levels, restored: left.metadata })
}

/// The `MenuKind::Anvil` entry point: classify and evaluate the slots exactly as the menu holds them.
pub fn update(cfg: &EnchConfig, in0: &ItemStack, in1: Option<&ItemStack>, name: &Option<String>, creative: bool, player_level: i32) -> (AnvilOp, AnvilOutcome) {
    let op = classify(cfg, in0, in1, name, creative);
    let out = evaluate(cfg, &op, player_level);
    (op, out)
}

#[cfg(test)]
mod tests;
