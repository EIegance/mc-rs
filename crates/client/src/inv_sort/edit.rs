//! The model behind the layout editor screens (EXT-SORT-6; design 12): which layout of which player is being edited, the selected slot and rule row,
//! and every change the screens make. No drawing and no file access here (the screens in `inv_sort_screen.rs` draw it, `store.rs` reads and
//! writes the file), so the whole click path of the editor is unit-tested without a window.
//!
//! A slot is selected, then a rule is set on the selected **rule row** (rows 0 to 2: the primary rule and two fallbacks; the row after the last rule
//! is the place to add one). A slot is Rules, Keep Empty or Locked (one of them), and may also be **kept**: the deposit bind never empties it.

use mc_core::inv_sort::rules::{HOTBAR, MAX_RULES, SLOTS};
use mc_core::item::ItemStack;
use mc_core::inv_sort::store::PlayerEntry;
use mc_core::inv_sort::{preset, Layout, Pick, Prefer, Rule, SlotSpec, SlotState, SortingFile, ToolType};

/// The longest layout name (a vanilla text field of this length).
pub const NAME_LENGTH: usize = 20;
/// The layout a player without any starts with.
pub const STANDARD: &str = "Standard";

/// What the editor is editing.
#[derive(Clone, Debug)]
pub struct Editor {
    pub player: String,
    /// The world or server the game is in (`world-<folder>`, `server-<host>_<port>`), `None` in the menus: "Used Here" needs one.
    pub scope: Option<String>,
    file: SortingFile,
    /// The name of the layout being edited, and its slots as edited (the file's copy is replaced by [`Editor::commit`]).
    pub name: String,
    pub layout: Layout,
    /// The selected slot, `0..9` the hotbar (h1..h9), `9..36` the main inventory (m1..m27).
    pub selected: usize,
    /// The selected rule row of the slot, `0..=rules.len()` (the last one is "add").
    pub row: usize,
    /// Something changed since the editor opened or was committed.
    pub dirty: bool,
}

impl Editor {
    /// The editor of `player` over the file as it was read: the layout that applies in `scope` (design 5.4).
    pub fn open(file: SortingFile, player: &str, scope: Option<&str>) -> Editor {
        let (name, layout) = match file.player(player) {
            Some(p) => p.active(scope.unwrap_or("")),
            None => (STANDARD.to_string(), preset(STANDARD).unwrap_or_default()),
        };
        Editor { player: player.to_string(), scope: scope.map(str::to_string), file, name, layout, selected: 0, row: 0, dirty: false }
    }

    /// An editor over nothing stored (a scene, a test): Standard, then optionally a preset.
    pub fn fresh(player: &str) -> Editor {
        Editor::open(SortingFile::default(), player, None)
    }

    // ---- the selection ----

    /// Selects a slot (the first rule row).
    pub fn select(&mut self, slot: usize) {
        if slot < SLOTS {
            self.selected = slot;
            self.row = 0;
        }
    }

    pub fn spec(&self) -> &SlotSpec {
        &self.layout.slots[self.selected]
    }

    pub fn spec_of(&self, slot: usize) -> &SlotSpec {
        &self.layout.slots[slot]
    }

    /// The rules of the selected slot.
    pub fn rules(&self) -> &[Rule] {
        self.spec().rules()
    }

    /// Selects rule row `row` of the selected slot: an existing rule, or the one place after the last (up to three rules).
    pub fn select_row(&mut self, row: usize) -> bool {
        if row < self.rules().len() || (row == self.rules().len() && row < MAX_RULES) {
            self.row = row;
            true
        } else {
            false
        }
    }

    /// The selected rule, if the row holds one.
    pub fn selected_rule(&self) -> Option<Rule> {
        self.rules().get(self.row).copied()
    }

    // ---- the rules ----

    /// Sets the rule of the selected row (a new row appends a fallback; a full slot replaces the row). The slot becomes a Rules slot: Keep Empty and
    /// Locked end. Returns false for a slot that cannot take it.
    pub fn set_rule(&mut self, rule: Rule) -> bool {
        let slot = self.selected;
        let mut rules = self.rules().to_vec();
        if self.row < rules.len() {
            rules[self.row] = rule;
        } else if rules.len() < MAX_RULES {
            rules.push(rule);
            self.row = rules.len() - 1;
        } else {
            rules[MAX_RULES - 1] = rule;
            self.row = MAX_RULES - 1;
        }
        let ok = self.layout.set_rules(slot, rules).is_ok();
        self.dirty |= ok;
        ok
    }

    /// Removes rule `row` of the selected slot (the `x` button, Q for the selected row). The selection stays on the same row, or the new last place.
    pub fn remove_rule(&mut self, row: usize) -> bool {
        let mut rules = self.rules().to_vec();
        if row >= rules.len() {
            return false;
        }
        rules.remove(row);
        let ok = self.layout.set_rules(self.selected, rules).is_ok();
        self.row = self.row.min(self.rules().len());
        self.dirty |= ok;
        ok
    }

    /// Moves a rule one place (up: towards the primary).
    pub fn move_rule(&mut self, row: usize, up: bool) -> bool {
        let mut rules = self.rules().to_vec();
        let other = if up { row.checked_sub(1) } else { Some(row + 1) };
        let Some(other) = other.filter(|&o| o < rules.len() && row < rules.len()) else { return false };
        rules.swap(row, other);
        let ok = self.layout.set_rules(self.selected, rules).is_ok();
        if ok && self.row == row {
            self.row = other;
        }
        self.dirty |= ok;
        ok
    }

    /// Right-click: the slot has nothing set and is not kept.
    pub fn clear_slot(&mut self, slot: usize) {
        if slot < SLOTS && self.layout.slots[slot] != SlotSpec::unruled() {
            self.layout.slots[slot] = SlotSpec::unruled();
            self.dirty = true;
        }
        if slot == self.selected {
            self.row = 0;
        }
    }

    /// Shift-click: slot `to` gets slot `from`'s rules, state and kept mark.
    pub fn copy_slot(&mut self, from: usize, to: usize) {
        if from < SLOTS && to < SLOTS && from != to && self.layout.slots[to] != self.layout.slots[from] {
            self.layout.slots[to] = self.layout.slots[from].clone();
            self.dirty = true;
        }
    }

    /// Keep Empty: the slot receives nothing unless the inventory is full. Turning it on drops the slot's rules; off makes it an unruled slot.
    pub fn toggle_keep_empty(&mut self) {
        let on = matches!(self.spec().state, SlotState::KeepEmpty);
        self.set_state(if on { SlotState::Rules(Vec::new()) } else { SlotState::KeepEmpty });
    }

    /// Locked: the slot is never touched. Same shape as [`Editor::toggle_keep_empty`].
    pub fn toggle_locked(&mut self) {
        let on = matches!(self.spec().state, SlotState::Locked);
        self.set_state(if on { SlotState::Rules(Vec::new()) } else { SlotState::Locked });
    }

    fn set_state(&mut self, state: SlotState) {
        if self.layout.set_state(self.selected, state).is_ok() {
            self.row = 0;
            self.dirty = true;
        }
    }

    /// Kept: the deposit bind never empties the slot (independent of the rules).
    pub fn toggle_kept(&mut self) {
        let kept = !self.spec().kept;
        if self.layout.set_kept(self.selected, kept).is_ok() {
            self.dirty = true;
        }
    }

    pub fn is_kept(&self, slot: usize) -> bool {
        self.layout.slots[slot].kept
    }

    // ---- tool rules ----

    /// The tool rule being edited (the selected row), if it is one.
    pub fn tool(&self) -> Option<(ToolType, Pick, Prefer)> {
        match self.selected_rule()? {
            Rule::Tool { tool, pick, prefer } => Some((tool, pick, prefer)),
            _ => None,
        }
    }

    /// Best <-> Most Worn.
    pub fn cycle_pick(&mut self) -> bool {
        let Some((tool, pick, prefer)) = self.tool() else { return false };
        let pick = match pick {
            Pick::Best => Pick::MostWorn,
            Pick::MostWorn => Pick::Best,
        };
        self.replace_row(Rule::Tool { tool, pick, prefer })
    }

    /// The next preference that applies to the tool type (Any first, back to Any after the last).
    pub fn cycle_prefer(&mut self) -> bool {
        let Some((tool, pick, prefer)) = self.tool() else { return false };
        let list: Vec<Prefer> = Prefer::ALL.into_iter().filter(|p| p.applies_to(tool)).collect();
        let at = list.iter().position(|p| *p == prefer).unwrap_or(0);
        self.replace_row(Rule::Tool { tool, pick, prefer: list[(at + 1) % list.len()] })
    }

    fn replace_row(&mut self, rule: Rule) -> bool {
        let mut rules = self.rules().to_vec();
        let Some(r) = rules.get_mut(self.row) else { return false };
        *r = rule;
        let ok = self.layout.set_rules(self.selected, rules).is_ok();
        self.dirty |= ok;
        ok
    }

    // ---- presets and layouts ----

    /// Replaces the rules of the layout with a built-in preset's. The kept marks stay: they say what a deposit leaves alone, which no preset knows.
    pub fn load_preset(&mut self, name: &str) -> bool {
        let Some(p) = preset(name) else { return false };
        let kept = self.layout.kept();
        self.layout = p;
        for (i, k) in kept.into_iter().enumerate() {
            self.layout.slots[i].kept = k;
        }
        self.row = 0;
        self.dirty = true;
        true
    }

    /// Reset Layout: nothing set and nothing kept.
    pub fn reset(&mut self) {
        self.layout = Layout::empty();
        self.row = 0;
        self.dirty = true;
    }

    /// The names of the player's layouts: the stored ones, then the one being edited if it is new, with Standard first when nothing is stored.
    pub fn names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.file.player(&self.player).map(|p| p.layouts.iter().map(|l| l.name.clone()).collect()).unwrap_or_default();
        if !v.contains(&self.name) {
            v.push(self.name.clone());
        }
        if v.is_empty() {
            v.push(STANDARD.to_string());
        }
        v
    }

    /// Stores the layout being edited under its name in the working copy of the file.
    fn store_current(&mut self) {
        let (name, layout) = (self.name.clone(), self.layout.clone());
        self.file.player_mut(&self.player).set_layout(&name, layout);
    }

    /// Switches to another of the player's layouts (the one being edited is kept in the working copy).
    pub fn switch_to(&mut self, name: &str) -> bool {
        if name == self.name {
            return true;
        }
        if !self.names().iter().any(|n| n == name) {
            return false;
        }
        self.store_current();
        let layout = self.file.player(&self.player).and_then(|p| p.layout(name).cloned()).unwrap_or_default();
        self.name = name.to_string();
        self.layout = layout;
        self.row = 0;
        true
    }

    /// The Layout button: the next layout in the list.
    pub fn cycle_layout(&mut self) {
        let names = self.names();
        let at = names.iter().position(|n| *n == self.name).unwrap_or(0);
        let next = names[(at + 1) % names.len()].clone();
        self.switch_to(&next);
    }

    /// A valid layout name: trimmed, at most [`NAME_LENGTH`] characters, no quote or control character; `None` when nothing is left.
    pub fn clean_name(text: &str) -> Option<String> {
        let s: String = text.trim().chars().filter(|c| *c != '"' && !c.is_control()).take(NAME_LENGTH).collect();
        let s = s.trim().to_string();
        (!s.is_empty()).then_some(s)
    }

    /// New: an empty layout under a new name, which becomes the one edited.
    pub fn new_layout(&mut self, name: &str) -> Result<(), &'static str> {
        let name = Self::clean_name(name).ok_or("Type a name.")?;
        if self.names().contains(&name) {
            return Err("That name is taken.");
        }
        self.store_current();
        self.name = name;
        self.layout = Layout::empty();
        self.row = 0;
        self.dirty = true;
        Ok(())
    }

    /// Copy: the layout being edited under a new name, which becomes the one edited.
    pub fn copy_layout(&mut self, name: &str) -> Result<(), &'static str> {
        let name = Self::clean_name(name).ok_or("Type a name.")?;
        if self.names().contains(&name) {
            return Err("That name is taken.");
        }
        self.store_current();
        self.name = name;
        self.dirty = true;
        Ok(())
    }

    /// Rename: the layout being edited gets another name (the scopes that used it follow).
    pub fn rename_layout(&mut self, name: &str) -> Result<(), &'static str> {
        let name = Self::clean_name(name).ok_or("Type a name.")?;
        if name == self.name {
            return Ok(());
        }
        if self.names().contains(&name) {
            return Err("That name is taken.");
        }
        let old = std::mem::replace(&mut self.name, name.clone());
        let entry = self.file.player_mut(&self.player);
        entry.layouts.retain(|l| l.name != old);
        for u in entry.uses.iter_mut().filter(|u| u.1 == old) {
            u.1 = name.clone();
        }
        if entry.current.as_deref() == Some(&old) {
            entry.current = Some(name);
        }
        self.dirty = true;
        Ok(())
    }

    /// Delete: the layout being edited goes; the first of the others is edited next. A player always has one layout, so the last one cannot go.
    pub fn delete_layout(&mut self) -> Result<(), &'static str> {
        let names = self.names();
        if names.len() < 2 {
            return Err("A player keeps at least one layout.");
        }
        let gone = self.name.clone();
        let next = names.iter().find(|n| **n != gone).cloned().unwrap_or_else(|| STANDARD.to_string());
        self.file.player_mut(&self.player).remove_layout(&gone);
        let layout = self.file.player(&self.player).and_then(|p| p.layout(&next).cloned()).unwrap_or_default();
        self.name = next;
        self.layout = layout;
        self.row = 0;
        self.dirty = true;
        Ok(())
    }

    /// Whether "Used Here" can work (a world or server is open).
    pub fn can_use_here(&self) -> bool {
        self.scope.is_some()
    }

    /// Whether the layout being edited is the one the current scope uses.
    pub fn used_here(&self) -> bool {
        self.scope.as_deref().is_some_and(|s| self.file.player(&self.player).is_some_and(|p| p.active(s).0 == self.name))
    }

    /// Used Here: the current scope uses this layout, and new scopes start with it.
    pub fn use_here(&mut self) -> bool {
        let Some(scope) = self.scope.clone() else { return false };
        self.store_current();
        let name = self.name.clone();
        self.file.player_mut(&self.player).select(&scope, &name);
        self.dirty = true;
        true
    }

    /// The player's entry with the layout being edited stored: what Done writes.
    pub fn commit(&mut self) -> PlayerEntry {
        self.store_current();
        self.dirty = false;
        self.file.player(&self.player).cloned().unwrap_or_else(|| PlayerEntry::new(&self.player))
    }
}

// ---- what a rule looks like ----

/// The name of a tool type.
pub fn tool_name(t: ToolType) -> &'static str {
    match t {
        ToolType::Sword => "Sword",
        ToolType::Pickaxe => "Pickaxe",
        ToolType::Axe => "Axe",
        ToolType::Shovel => "Shovel",
        ToolType::Hoe => "Hoe",
        ToolType::Bow => "Bow",
        ToolType::FishingRod => "Fishing Rod",
        ToolType::Shears => "Shears",
        ToolType::FlintAndSteel => "Flint and Steel",
        ToolType::CarrotOnAStick => "Carrot on a Stick",
    }
}

/// The name of a "Prefer" choice.
pub fn prefer_name(p: Prefer) -> &'static str {
    match p {
        Prefer::Any => "Any",
        Prefer::SilkTouch => "Silk Touch",
        Prefer::Fortune => "Fortune",
        Prefer::Efficiency => "Efficiency",
        Prefer::NoSilkTouch => "No Silk Touch",
        Prefer::Looting => "Looting",
        Prefer::FireAspect => "Fire Aspect",
        Prefer::Smite => "Smite",
        Prefer::BaneOfArthropods => "Bane of Arthropods",
        Prefer::Knockback => "Knockback",
        Prefer::Infinity => "Infinity",
        Prefer::Flame => "Flame",
        Prefer::Punch => "Punch",
    }
}

/// `text` with its first letter in capitals (the table's group names are lower case).
pub fn cap(text: &str) -> String {
    let mut c = text.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// The item a rule is drawn as on its slot (the ghost icon): the item itself, the group's or subgroup's first item (the table's icon), the
/// diamond tool of a tool type (the only item of the untiered ones), bread for Food and cobblestone for Building Block.
pub fn rule_icon(rule: &Rule) -> ItemStack {
    use mc_core::inv_sort::groups_table::{GROUPS, SUBGROUPS};
    let (id, meta) = match *rule {
        Rule::Item { id, meta } => (id, meta),
        Rule::ItemType { id } => (id, 0),
        Rule::Category { group, subgroup: None } => GROUPS[usize::from(group)].1,
        Rule::Category { subgroup: Some(s), .. } => SUBGROUPS[usize::from(s)].icon,
        Rule::Tool { tool, .. } => (*tool.ids().last().expect("a tool type has an item"), 0),
        Rule::Food => (297, 0),
        Rule::BuildingBlock => (4, 0),
    };
    ItemStack::new(id, 1, meta.max(0))
}

/// The class mark of a rule (an ARGB colour for the corner of its slot): white Item, light blue Item Type, green Category, gold Tool or Special.
pub fn rule_mark(rule: &Rule) -> u32 {
    match rule {
        Rule::Item { .. } => 0xFFFF_FFFF,
        Rule::ItemType { .. } => 0xFF55_FFFF,
        Rule::Category { .. } => 0xFF55_FF55,
        Rule::Tool { .. } | Rule::Food | Rule::BuildingBlock => 0xFFFF_AA00,
    }
}

/// A category by its path in the table: `building: stone` or `building: stone / cobblestone`.
pub fn category_path(group: u8, subgroup: Option<u8>) -> String {
    use mc_core::inv_sort::groups_table::{GROUPS, SUBGROUPS};
    match subgroup {
        Some(s) => format!("{} / {}", GROUPS[usize::from(group)].0, SUBGROUPS[usize::from(s)].name),
        None => GROUPS[usize::from(group)].0.to_string(),
    }
}

/// The words of a rule for its row: `Pickaxe, best, Fortune`, `Torch`, `Wool (any)`, `Food, best`, `Cobblestone` (a subgroup). `item_name` names a stack
/// (the game's item names).
pub fn rule_text(rule: &Rule, item_name: &dyn Fn(&ItemStack) -> String) -> String {
    use mc_core::inv_sort::groups_table::{GROUPS, SUBGROUPS};
    match *rule {
        Rule::Item { .. } => item_name(&rule_icon(rule)),
        Rule::ItemType { .. } => format!("{} (any)", item_name(&rule_icon(rule))),
        Rule::Category { group, subgroup: None } => cap(GROUPS[usize::from(group)].0),
        Rule::Category { subgroup: Some(s), .. } => cap(SUBGROUPS[usize::from(s)].name),
        Rule::Tool { tool, pick, prefer } => {
            let mut t = format!("{}, {}", tool_name(tool), if pick == Pick::Best { "best" } else { "most worn" });
            if prefer != Prefer::Any {
                t.push_str(", ");
                t.push_str(prefer_name(prefer));
            }
            t
        }
        Rule::Food => "Food, best".to_string(),
        Rule::BuildingBlock => "Building Block, most".to_string(),
    }
}

/// The slot's place in the picture and its name for the screens: `Hotbar 2`, `Inventory 14` (the main inventory counted from the top left).
pub fn slot_title(slot: usize) -> String {
    if slot < HOTBAR {
        format!("Hotbar {}", slot + 1)
    } else {
        format!("Inventory {}", slot - HOTBAR + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::inv_sort::rules::parse_slot_name;

    fn slot(n: &str) -> usize {
        parse_slot_name(n).unwrap()
    }

    #[test]
    fn selecting_a_slot_starts_on_its_first_row() {
        let mut e = Editor::fresh("Steve");
        e.select(slot("h3"));
        assert_eq!((e.selected, e.row), (2, 0));
        e.select(slot("m27"));
        assert_eq!(e.selected, 35);
        e.select(36);
        assert_eq!(e.selected, 35, "no such slot");
    }

    #[test]
    fn a_rule_goes_on_the_selected_row_and_a_new_row_adds_a_fallback() {
        let mut e = Editor::fresh("Steve");
        e.select(slot("h1"));
        assert!(e.set_rule(Rule::tool(ToolType::Pickaxe)));
        assert_eq!(e.rules(), &[Rule::tool(ToolType::Pickaxe)]);
        // the row after the last rule is the place to add one
        assert!(e.select_row(1));
        assert!(e.set_rule(Rule::Item { id: 50, meta: 0 }));
        assert!(e.select_row(2));
        assert!(e.set_rule(Rule::Food));
        assert_eq!(e.rules().len(), 3);
        assert!(!e.select_row(3), "three rules at most");
        // a full slot replaces the selected row
        assert!(e.select_row(1));
        assert!(e.set_rule(Rule::BuildingBlock));
        assert_eq!(e.rules(), &[Rule::tool(ToolType::Pickaxe), Rule::BuildingBlock, Rule::Food]);
        assert!(e.dirty);
    }

    #[test]
    fn removing_a_rule_closes_the_gap_and_keeps_the_selection_in_range() {
        let mut e = Editor::fresh("Steve");
        e.select(slot("h1"));
        e.set_rule(Rule::Food);
        e.select_row(1);
        e.set_rule(Rule::BuildingBlock);
        assert!(e.remove_rule(0));
        assert_eq!(e.rules(), &[Rule::BuildingBlock]);
        assert!(e.row <= e.rules().len());
        assert!(!e.remove_rule(5));
        assert!(e.remove_rule(0));
        assert!(e.rules().is_empty() && e.row == 0);
    }

    #[test]
    fn rules_move_up_and_down() {
        let mut e = Editor::fresh("Steve");
        e.select(slot("h1"));
        e.set_rule(Rule::Food);
        e.select_row(1);
        e.set_rule(Rule::BuildingBlock);
        assert!(e.move_rule(1, true));
        assert_eq!(e.rules(), &[Rule::BuildingBlock, Rule::Food]);
        assert_eq!(e.row, 0, "the selection follows the rule");
        assert!(!e.move_rule(0, true) && !e.move_rule(1, false));
    }

    #[test]
    fn keep_empty_and_locked_replace_the_rules_and_each_other() {
        let mut e = Editor::fresh("Steve");
        e.select(slot("m27"));
        e.set_rule(Rule::Food);
        e.toggle_keep_empty();
        assert_eq!(e.spec().state, SlotState::KeepEmpty);
        assert!(e.rules().is_empty());
        e.toggle_locked();
        assert_eq!(e.spec().state, SlotState::Locked);
        e.toggle_locked();
        assert!(e.spec().is_unruled());
        // a rule on a Keep Empty slot ends the state
        e.toggle_keep_empty();
        assert!(e.set_rule(Rule::Food));
        assert_eq!(e.spec().state, SlotState::Rules(vec![Rule::Food]));
    }

    #[test]
    fn kept_is_independent_of_the_rules_and_of_the_state() {
        let mut e = Editor::fresh("Steve");
        e.select(slot("h9"));
        e.set_rule(Rule::Food);
        e.toggle_kept();
        assert!(e.is_kept(8));
        e.toggle_locked();
        assert!(e.is_kept(8) && e.spec().state == SlotState::Locked);
        e.toggle_kept();
        assert!(!e.is_kept(8));
        assert_eq!(e.layout.kept(), vec![false; 36]);
    }

    #[test]
    fn right_click_clears_a_slot_and_shift_click_copies_one() {
        let mut e = Editor::fresh("Steve");
        e.select(slot("h1"));
        e.set_rule(Rule::tool(ToolType::Sword));
        e.toggle_kept();
        e.copy_slot(0, slot("m1"));
        assert_eq!(e.spec_of(9), e.spec_of(0));
        assert!(e.is_kept(9));
        e.clear_slot(0);
        assert!(e.spec_of(0).is_unruled() && !e.is_kept(0));
        assert!(!e.spec_of(9).is_unruled(), "the copy is its own");
    }

    #[test]
    fn a_tool_rule_cycles_pick_and_the_preferences_that_apply() {
        let mut e = Editor::fresh("Steve");
        e.select(slot("h1"));
        assert!(!e.cycle_pick() && !e.cycle_prefer(), "no tool rule yet");
        e.set_rule(Rule::tool(ToolType::Pickaxe));
        assert!(e.cycle_pick());
        assert_eq!(e.tool(), Some((ToolType::Pickaxe, Pick::MostWorn, Prefer::Any)));
        e.cycle_pick();
        assert_eq!(e.tool().unwrap().1, Pick::Best);
        let mut seen = vec![Prefer::Any];
        for _ in 0..8 {
            e.cycle_prefer();
            let p = e.tool().unwrap().2;
            if p == Prefer::Any {
                break;
            }
            assert!(p.applies_to(ToolType::Pickaxe), "{p:?}");
            seen.push(p);
        }
        assert_eq!(seen, vec![Prefer::Any, Prefer::SilkTouch, Prefer::Fortune, Prefer::Efficiency, Prefer::NoSilkTouch]);
        // a sword has its own list
        e.select(slot("h2"));
        e.set_rule(Rule::tool(ToolType::Sword));
        e.cycle_prefer();
        assert_eq!(e.tool().unwrap().2, Prefer::Looting);
        // an item rule has neither
        e.select(slot("h3"));
        e.set_rule(Rule::Item { id: 50, meta: 0 });
        assert!(!e.cycle_pick());
    }

    #[test]
    fn a_preset_replaces_the_rules_and_keeps_the_kept_marks() {
        let mut e = Editor::fresh("Steve");
        e.select(slot("h9"));
        e.toggle_kept();
        e.select(slot("m1"));
        e.set_rule(Rule::Food);
        assert!(e.load_preset("Miner"));
        assert_eq!(e.layout.slots, {
            let mut l = preset("Miner").unwrap();
            l.slots[8].kept = true;
            l.slots
        });
        assert!(!e.load_preset("Nonsense"));
        e.reset();
        assert!(e.layout.is_empty());
    }

    #[test]
    fn the_layouts_of_a_player_are_added_renamed_copied_and_deleted() {
        let mut e = Editor::fresh("Steve");
        assert_eq!((e.name.as_str(), e.names()), (STANDARD, vec![STANDARD.to_string()]));
        assert_eq!(e.delete_layout(), Err("A player keeps at least one layout."));
        e.select(0);
        e.set_rule(Rule::Food);
        assert!(e.new_layout("Miner").is_ok());
        assert_eq!(e.name, "Miner");
        assert!(e.layout.is_empty(), "New starts empty");
        e.load_preset("Miner");
        assert_eq!(e.names(), vec![STANDARD.to_string(), "Miner".to_string()]);
        assert_eq!(e.new_layout("Miner"), Err("That name is taken."));
        assert_eq!(e.new_layout("  "), Err("Type a name."));
        assert!(e.copy_layout("Miner 2").is_ok() && e.name == "Miner 2");
        assert_eq!(e.layout, preset("Miner").unwrap());
        assert!(e.rename_layout("Deep").is_ok());
        assert_eq!(e.names(), vec![STANDARD.to_string(), "Miner".to_string(), "Deep".to_string()]);
        assert_eq!(e.rename_layout("Miner"), Err("That name is taken."));
        // switching keeps the edits of the layout left
        e.switch_to(STANDARD);
        assert_eq!(e.layout.slots[0].rules(), &[Rule::Food]);
        assert!(e.switch_to("Deep") && e.layout == preset("Miner").unwrap());
        assert!(!e.switch_to("Nobody"));
        assert!(e.delete_layout().is_ok());
        assert!(!e.names().contains(&"Deep".to_string()));
        e.cycle_layout();
        assert!(e.names().contains(&e.name));
    }

    #[test]
    fn a_layout_name_is_clean() {
        assert_eq!(Editor::clean_name("  My \"Layout\"  ").as_deref(), Some("My Layout"));
        assert_eq!(Editor::clean_name("abcdefghijklmnopqrstuvwxyz").as_deref(), Some("abcdefghijklmnopqrst"));
        assert_eq!(Editor::clean_name("\"\""), None);
    }

    #[test]
    fn used_here_needs_a_world_and_changes_what_applies_there() {
        let mut e = Editor::fresh("Steve");
        assert!(!e.can_use_here() && !e.use_here());
        let mut e = Editor::open(SortingFile::default(), "Steve", Some("world-a"));
        e.new_layout("Miner").unwrap();
        assert!(!e.used_here());
        assert!(e.use_here() && e.used_here());
        let entry = e.commit();
        assert_eq!(entry.active("world-a").0, "Miner");
        assert_eq!(entry.active("world-b").0, "Miner", "a new scope starts with the last chosen layout");
        // another scope keeps its own
        let mut f = SortingFile::default();
        f.players.push(entry);
        let mut e = Editor::open(f, "Steve", Some("server-x_25565"));
        assert_eq!(e.name, "Miner");
        e.new_layout("Builder").unwrap();
        e.use_here();
        let entry = e.commit();
        assert_eq!((entry.active("world-a").0, entry.active("server-x_25565").0), ("Miner".to_string(), "Builder".to_string()));
    }

    #[test]
    fn what_is_set_survives_save_and_reload_through_the_file_text() {
        let mut e = Editor::open(SortingFile::default(), "Steve", Some("world-a"));
        e.select(slot("h1"));
        e.set_rule(Rule::tool_preferring(ToolType::Pickaxe, Prefer::Fortune));
        e.select_row(1);
        e.set_rule(Rule::Item { id: 50, meta: 0 });
        e.select(slot("h2"));
        e.set_rule(Rule::group("food").unwrap());
        e.toggle_kept();
        e.select(slot("m1"));
        e.toggle_keep_empty();
        e.select(slot("m2"));
        e.toggle_locked();
        e.use_here();
        let entry = e.commit();
        assert!(!e.dirty);
        let mut f = SortingFile::default();
        f.players.push(entry);
        let parsed = SortingFile::parse(&f.to_text());
        assert!(parsed.problems.is_empty(), "{:?}", parsed.problems);
        let back = Editor::open(parsed.file, "Steve", Some("world-a"));
        assert_eq!(back.name, STANDARD);
        assert_eq!(back.layout, e.layout);
        assert_eq!(back.layout.slots[0].rules(), &[Rule::tool_preferring(ToolType::Pickaxe, Prefer::Fortune), Rule::Item { id: 50, meta: 0 }]);
        assert!(back.layout.slots[1].kept && back.layout.slots[9].state == SlotState::KeepEmpty && back.layout.slots[10].state == SlotState::Locked);
    }

    #[test]
    fn every_rule_has_an_icon_of_a_real_item_and_a_class_mark() {
        use mc_core::inv_sort::groups_table::{GROUPS, SUBGROUPS};
        let mut rules = vec![Rule::Food, Rule::BuildingBlock, Rule::Item { id: 50, meta: 0 }, Rule::ItemType { id: 35 }];
        rules.extend(ToolType::ALL.map(Rule::tool));
        rules.extend((0..GROUPS.len() as u8).map(|g| Rule::Category { group: g, subgroup: None }));
        rules.extend(SUBGROUPS.iter().enumerate().map(|(i, s)| Rule::Category { group: s.group, subgroup: Some(i as u8) }));
        for r in &rules {
            let icon = rule_icon(r);
            assert!(icon.id > 0 && icon.metadata >= 0 && icon.size == 1, "{r:?}");
            assert_ne!(rule_mark(r), 0);
        }
        assert_eq!(rule_icon(&Rule::tool(ToolType::Pickaxe)).id, 278, "the diamond pickaxe");
        assert_eq!(rule_icon(&Rule::tool(ToolType::Bow)).id, 261);
        assert_eq!(rule_mark(&Rule::Food), rule_mark(&Rule::tool(ToolType::Axe)));
        assert_ne!(rule_mark(&Rule::Food), rule_mark(&Rule::ItemType { id: 35 }));
    }

    #[test]
    fn rules_read_short() {
        let name = |s: &ItemStack| format!("#{}", s.id);
        assert_eq!(rule_text(&Rule::tool_preferring(ToolType::Pickaxe, Prefer::Fortune), &name), "Pickaxe, best, Fortune");
        assert_eq!(rule_text(&Rule::Tool { tool: ToolType::Hoe, pick: Pick::MostWorn, prefer: Prefer::Any }, &name), "Hoe, most worn");
        assert_eq!(rule_text(&Rule::Item { id: 50, meta: 0 }, &name), "#50");
        assert_eq!(rule_text(&Rule::ItemType { id: 35 }, &name), "#35 (any)");
        assert_eq!(rule_text(&Rule::group("food").unwrap(), &name), "Food");
        assert_eq!(rule_text(&Rule::Food, &name), "Food, best");
        assert_eq!(category_path(1, None), "building: stone");
        assert_eq!(cap("wood"), "Wood");
    }

    #[test]
    fn slots_are_named_for_the_screens() {
        assert_eq!((slot_title(0).as_str(), slot_title(8).as_str(), slot_title(9).as_str(), slot_title(35).as_str()), ("Hotbar 1", "Hotbar 9", "Inventory 1", "Inventory 27"));
    }
}
