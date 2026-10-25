//! The groups table lookup and the total sort key of a stack (design 3.2, 3.3).

use std::cmp::Reverse;

use super::groups_table::{ALIASES, GROUPS, ROWS, WILDCARD};
use super::kind::canonical_bytes;
use crate::item::ItemStack;
use crate::nbt::Nbt;

/// What the table says about an item kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Index into [`GROUPS`].
    pub group: u8,
    /// Index into `SUBGROUPS`.
    pub subgroup: u8,
    pub order: u16,
    /// False for a metadata the table does not list (it sorts after the listed rows of its id, by metadata).
    pub listed: bool,
}

/// `(id, meta) -> (group, subgroup, order_in_group)`. An explicit meta row wins over a `*` row. A pair that is not listed
/// takes the group of the last row of its id and is flagged `listed: false`. `None`: the id has no row at all (cannot
/// happen for a registered item; `every_registered_item_has_a_row` checks it).
pub fn lookup(id: i32, meta: i32) -> Option<Entry> {
    let (id, meta) = ALIASES.iter().find(|a| a.0 == (id, meta)).map_or((id, meta), |a| a.1);
    let lo = ROWS.partition_point(|r| r.id < id);
    let hi = ROWS.partition_point(|r| r.id <= id);
    let rows = &ROWS[lo..hi];
    let entry = |r: &super::groups_table::Row, listed| Entry { group: r.group, subgroup: r.subgroup, order: r.order, listed };
    if let Some(r) = rows.iter().find(|r| r.meta == meta) {
        return Some(entry(r, true));
    }
    if let Some(r) = rows.iter().find(|r| r.meta == WILDCARD) {
        return Some(entry(r, true));
    }
    rows.iter().max_by_key(|r| r.order).map(|r| entry(r, false))
}

/// The total order of stacks (design 3.3), field by field:
/// group, `order_in_group`, listed before unlisted metas, metadata (the damage of a tool), the quality rank
/// (`rank::quality_rank`: a more enchanted tool first), enchantments (none first), the display name, the canonical tag bytes
/// (no tag first), the larger stack
/// first, and finally the current slot (equal stacks keep their relative order). `subgroup` is not part of it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SortKey {
    /// Index into [`GROUPS`]; an id outside the table sorts after every group (by id).
    pub group: u16,
    pub order: u32,
    pub unlisted: bool,
    pub meta: i32,
    pub quality: u32,
    /// `(id, level)` of the `ench` and `StoredEnchantments` entries, sorted.
    pub ench: Vec<(i32, i32)>,
    /// `display.Name` as UTF-16 units.
    pub name: Vec<u16>,
    pub tag: Vec<u8>,
    pub count: Reverse<i32>,
    pub slot: usize,
}

/// The sort key of `stack` found in slot `slot`.
pub fn sort_key(stack: &ItemStack, slot: usize) -> SortKey {
    let (group, order, unlisted) = match lookup(stack.id, stack.metadata) {
        Some(e) => (u16::from(e.group), u32::from(e.order), !e.listed),
        None => (GROUPS.len() as u16, stack.id as u32, false),
    };
    let mut ench = Vec::new();
    let mut name = Vec::new();
    let mut tag = Vec::new();
    if let Some(t) = &stack.nbt {
        for key in ["ench", "StoredEnchantments"] {
            if let Some(Nbt::List(l)) = t.get(key) {
                for e in &l.elements {
                    if let Nbt::Compound(c) = e {
                        let short = |k: &str| match c.get(k) {
                            Some(Nbt::Short(v)) => i32::from(*v),
                            _ => 0,
                        };
                        ench.push((short("id"), short("lvl")));
                    }
                }
            }
        }
        ench.sort_unstable();
        if let Some(d) = t.get_compound("display") {
            if let Some(n) = d.get_string("Name") {
                name = n.0.clone();
            }
        }
        tag = canonical_bytes(t);
    }
    SortKey { group, order, unlisted, meta: stack.metadata, quality: super::rank::quality_rank(stack), ench, name, tag, count: Reverse(stack.size), slot }
}
