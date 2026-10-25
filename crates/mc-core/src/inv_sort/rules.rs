//! The slot rule model of the player layouts (design 5.1) and the matching of a stack against a rule.
//!
//! A player layout has 36 slots in inventory order: `0..9` the hotbar (h1..h9), `9..36` the main inventory (m1..m27,
//! top-left to bottom-right). Armour and the crafting grid are never touched. Each slot is `Rules` (up to three
//! rules: primary and two fallbacks; none = unruled), `KeepEmpty` or `Locked`, and may carry the `kept` flag of the
//! deposit bind (EXT-SORT-9): a kept slot is never emptied by a deposit. `kept` is independent of the rules.

use super::groups_table::{GROUPS, SUBGROUPS};
use super::key::lookup;
use super::rank::{food_of, is_building_block, tool_of, Pick, Prefer, ToolType};
use crate::item::{by_id, ItemStack};

/// The slots of a player layout.
pub const SLOTS: usize = 36;
/// Hotbar slots come first.
pub const HOTBAR: usize = 9;
/// Rules per slot: primary and two fallbacks.
pub const MAX_RULES: usize = 3;

/// `h1..h9`, `m1..m27` for an inventory index.
pub fn slot_name(i: usize) -> String {
    if i < HOTBAR {
        format!("h{}", i + 1)
    } else {
        format!("m{}", i - HOTBAR + 1)
    }
}

/// The inventory index of `h1..h9` / `m1..m27`.
pub fn parse_slot_name(s: &str) -> Option<usize> {
    let (head, n) = (s.get(..1)?, s.get(1..)?);
    if n.starts_with('0') || n.starts_with('+') {
        return None;
    }
    let n: usize = n.parse().ok()?;
    match head {
        "h" if (1..=9).contains(&n) => Some(n - 1),
        "m" if (1..=27).contains(&n) => Some(HOTBAR + n - 1),
        _ => None,
    }
}

/// One rule (design 5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rule {
    /// An exact kind. For a damageable item the metadata is its damage, not part of its identity: any damage matches.
    Item { id: i32, meta: i32 },
    /// An id with any metadata.
    ItemType { id: i32 },
    /// A group of the table, or one of its subgroups (indices into `GROUPS` / `SUBGROUPS`).
    Category { group: u8, subgroup: Option<u8> },
    Tool { tool: ToolType, pick: Pick, prefer: Prefer },
    /// `Food (best)`.
    Food,
    /// `Building Block (most)`.
    BuildingBlock,
}

/// The classes of the assignment order (design 5.2 step 2): Item, Item Type, Tool, Food, Category (subgroup),
/// Category (group), Building Block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RuleClass {
    Item,
    ItemType,
    Tool,
    Food,
    CategorySubgroup,
    CategoryGroup,
    BuildingBlock,
}

impl RuleClass {
    pub const ORDER: [RuleClass; 7] = [
        RuleClass::Item,
        RuleClass::ItemType,
        RuleClass::Tool,
        RuleClass::Food,
        RuleClass::CategorySubgroup,
        RuleClass::CategoryGroup,
        RuleClass::BuildingBlock,
    ];
}

impl Rule {
    pub fn tool(tool: ToolType) -> Rule {
        Rule::Tool { tool, pick: Pick::Best, prefer: Prefer::Any }
    }

    pub fn tool_preferring(tool: ToolType, prefer: Prefer) -> Rule {
        Rule::Tool { tool, pick: Pick::Best, prefer }
    }

    /// A group by its table name.
    pub fn group(name: &str) -> Option<Rule> {
        group_index(name).map(|g| Rule::Category { group: g, subgroup: None })
    }

    pub fn class(&self) -> RuleClass {
        match self {
            Rule::Item { .. } => RuleClass::Item,
            Rule::ItemType { .. } => RuleClass::ItemType,
            Rule::Tool { .. } => RuleClass::Tool,
            Rule::Food => RuleClass::Food,
            Rule::Category { subgroup: Some(_), .. } => RuleClass::CategorySubgroup,
            Rule::Category { subgroup: None, .. } => RuleClass::CategoryGroup,
            Rule::BuildingBlock => RuleClass::BuildingBlock,
        }
    }

    /// Whether `stack` is a candidate for the rule.
    pub fn matches(&self, stack: &ItemStack) -> bool {
        match *self {
            Rule::Item { id, meta } => stack.id == id && (stack.metadata == meta || is_damageable(id)),
            Rule::ItemType { id } => stack.id == id,
            Rule::Category { group, subgroup } => lookup(stack.id, stack.metadata)
                .is_some_and(|e| e.group == group && subgroup.is_none_or(|s| e.subgroup == s)),
            Rule::Tool { tool, .. } => tool_of(stack.id).is_some_and(|t| t.0 == tool),
            Rule::Food => food_of(stack.id).is_some(),
            Rule::BuildingBlock => is_building_block(stack.id, stack.metadata),
        }
    }

    /// Distinct kinds (design 5.2): the rules whose equal-rule slots take different kinds.
    pub fn wants_distinct_kinds(&self) -> bool {
        matches!(self, Rule::Category { .. } | Rule::BuildingBlock)
    }
}

fn is_damageable(id: i32) -> bool {
    by_id(id).is_some_and(|p| p.max_damage > 0)
}

/// The index of a group by its name in the table.
pub fn group_index(name: &str) -> Option<u8> {
    GROUPS.iter().position(|g| g.0 == name).map(|i| i as u8)
}

/// The index of a subgroup of `group` by its name.
pub fn subgroup_index(group: u8, name: &str) -> Option<u8> {
    SUBGROUPS.iter().position(|s| s.group == group && s.name == name).map(|i| i as u8)
}

/// What a slot does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlotState {
    /// 0 rules: unruled; 1..=3: primary then fallbacks.
    Rules(Vec<Rule>),
    /// Receives nothing unless the inventory is full.
    KeepEmpty,
    /// Never touched: its stack neither moves nor is used by other rules.
    Locked,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotSpec {
    pub state: SlotState,
    /// The deposit bind never moves this slot's stack (EXT-SORT-9).
    pub kept: bool,
}

impl SlotSpec {
    pub fn unruled() -> SlotSpec {
        SlotSpec { state: SlotState::Rules(Vec::new()), kept: false }
    }

    pub fn is_unruled(&self) -> bool {
        matches!(&self.state, SlotState::Rules(r) if r.is_empty())
    }

    pub fn rules(&self) -> &[Rule] {
        match &self.state {
            SlotState::Rules(r) => r,
            _ => &[],
        }
    }
}

/// A player layout: 36 slot specs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub slots: Vec<SlotSpec>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutError {
    TooManyRules,
    NoSuchSlot,
}

impl Default for Layout {
    fn default() -> Self {
        Layout::empty()
    }
}

impl Layout {
    /// The Standard layout: no rules.
    pub fn empty() -> Layout {
        Layout { slots: vec![SlotSpec::unruled(); SLOTS] }
    }

    /// Sets the rules of a slot (up to three).
    pub fn set_rules(&mut self, slot: usize, rules: Vec<Rule>) -> Result<(), LayoutError> {
        if rules.len() > MAX_RULES {
            return Err(LayoutError::TooManyRules);
        }
        self.slots.get_mut(slot).ok_or(LayoutError::NoSuchSlot)?.state = SlotState::Rules(rules);
        Ok(())
    }

    pub fn set_state(&mut self, slot: usize, state: SlotState) -> Result<(), LayoutError> {
        if let SlotState::Rules(r) = &state {
            if r.len() > MAX_RULES {
                return Err(LayoutError::TooManyRules);
            }
        }
        self.slots.get_mut(slot).ok_or(LayoutError::NoSuchSlot)?.state = state;
        Ok(())
    }

    pub fn set_kept(&mut self, slot: usize, kept: bool) -> Result<(), LayoutError> {
        self.slots.get_mut(slot).ok_or(LayoutError::NoSuchSlot)?.kept = kept;
        Ok(())
    }

    /// `kept[i]` for the deposit bind.
    pub fn kept(&self) -> Vec<bool> {
        self.slots.iter().map(|s| s.kept).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(|s| s.is_unruled() && !s.kept)
    }
}
