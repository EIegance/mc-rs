//! The Deposit bind (EXT-SORT-9; design `docs/extensions/inventory-sorting-design.md`, decision `ext-sort-9`): which of the player's items
//! go into the open container, and the arrangement of the container and of the inventory that results. The result is a **target state** for
//! the click planner ([`super::plan`]), which finds the clicks; nothing here sends or simulates a click.
//!
//! * **Smart** (the key alone): a stack of the inventory that is not in a kept slot moves into the container when the container already holds
//!   the exact item (an item of the same id and, unless it is damageable, metadata) or an item of the same group of the groups table. Matching
//!   stacks are topped up first; the rest takes new cells: the cell its group has in the container's current preset layout when that cell is
//!   free, else the first free cell. The stacks that are already in the container stay where they are.
//! * **All** (Ctrl + the key): every stack not in a kept slot moves into the container, which is laid out afresh with the container's preset.
//! * A full container: topping up costs no cell; new stacks go in order (the exact items first, then the group matches; each by the sort key)
//!   while a cell is free; what does not fit stays in the inventory.
//! * A stack on the cursor is treated as one more stack of the inventory (not in a kept slot); what is not deposited is put down in an inventory
//!   slot of its kind or in an empty slot that is not kept.
//!
//! The merged contents are the planner's own ([`super::kind::merged_multiset`]): per kind one remainder at most in the whole section, which is
//! the invariant the planner needs of its target.

use std::collections::{BTreeMap, BTreeSet};

use super::key::{lookup, sort_key};
use super::kind::{max_stack, Kind};
use super::layout::{Grid, Order};
use super::remember::layout_container;
use super::rules::Rule;
use crate::item::ItemStack;

/// Which items a deposit moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepositMode {
    /// The key alone: what the container already holds an item of (or of the group of).
    Smart,
    /// Ctrl + the key: everything that is not kept.
    All,
}

/// The target of a deposit.
#[derive(Clone, Debug)]
pub struct Deposit {
    /// The container slots as they should end up (same length as the container).
    pub chest: Vec<Option<ItemStack>>,
    /// The entries of the `player` argument that take part, ascending.
    pub player_idx: Vec<usize>,
    /// Their target contents.
    pub player: Vec<Option<ItemStack>>,
    /// The number of items that go into the container.
    pub moved: i32,
}

#[derive(Default)]
struct Info {
    proto: Option<ItemStack>,
    max: i32,
    /// The container slots holding the kind: `(slot, count)`.
    chest: Vec<(usize, i32)>,
    chest_total: i64,
    /// The inventory slots holding the kind that are not kept: `(index, count)`.
    movable: Vec<(usize, i32)>,
    cursor: i32,
    /// 0: the container holds the exact item, 1: only its group, 2: neither.
    tier: u8,
}

impl Info {
    fn total(&self) -> i64 {
        self.movable.iter().map(|m| i64::from(m.1)).sum::<i64>() + i64::from(self.cursor)
    }
}

fn with_size(proto: &ItemStack, size: i64) -> ItemStack {
    let mut s = proto.copy();
    s.size = size as i32;
    s
}

/// `[max, max, .., remainder]` for `total` items (empty for 0).
fn split(total: i64, max: i32) -> Vec<i32> {
    let max = i64::from(max.max(1));
    let mut left = total;
    let mut out = Vec::new();
    while left > 0 {
        out.push(left.min(max) as i32);
        left -= max;
    }
    out
}

fn entry<'a>(kinds: &'a mut BTreeMap<Kind, Info>, s: &ItemStack) -> &'a mut Info {
    let e = kinds.entry(Kind::of(s)).or_default();
    if e.proto.is_none() {
        e.proto = Some(s.copy());
        e.max = max_stack(s.id).max(1);
    }
    e
}

fn usable(grid: &Grid, i: usize) -> bool {
    grid.mask.as_ref().is_none_or(|m| m[i])
}

/// The deposit target for `player` (the inventory stacks in any order) with `kept[i]` true for the slots that never move, a `cursor` stack, the
/// container's stacks `chest` laid out on `grid` with `order`. `None`: nothing would move (no match, a full container, nothing to deposit) or
/// the leftovers have no slot to go to.
pub fn deposit(
    chest: &[Option<ItemStack>],
    grid: &Grid,
    player: &[Option<ItemStack>],
    kept: &[bool],
    cursor: Option<&ItemStack>,
    mode: DepositMode,
    order: Order,
) -> Option<Deposit> {
    deposit_with(chest, grid, player, kept, cursor, mode, order, None)
}

/// [`deposit`] for a container that is remembered (EXT-SORT-7, design 6.3): its preset layout is the remembered one (`remembered[i]` the
/// `(id, meta)` slot `i` should hold) with the chest order for the rest.
#[allow(clippy::too_many_arguments)]
pub fn deposit_with(
    chest: &[Option<ItemStack>],
    grid: &Grid,
    player: &[Option<ItemStack>],
    kept: &[bool],
    cursor: Option<&ItemStack>,
    mode: DepositMode,
    order: Order,
    remembered: Option<&[Option<(i32, i32)>]>,
) -> Option<Deposit> {
    let n = grid.len();
    if chest.len() != n {
        return None;
    }
    let is_kept = |i: usize| kept.get(i).copied().unwrap_or(false);
    let mut kinds: BTreeMap<Kind, Info> = BTreeMap::new();
    for (slot, s) in chest.iter().enumerate() {
        if let Some(s) = s.as_ref().filter(|s| s.size > 0) {
            let e = entry(&mut kinds, s);
            e.chest.push((slot, s.size));
            e.chest_total += i64::from(s.size);
        }
    }
    for (i, s) in player.iter().enumerate() {
        if let Some(s) = s.as_ref().filter(|s| s.size > 0 && !is_kept(i)) {
            entry(&mut kinds, s).movable.push((i, s.size));
        }
    }
    if let Some(c) = cursor.filter(|c| c.size > 0) {
        entry(&mut kinds, c).cursor += c.size;
    }

    // what matches: the exact items and the groups of the container's stacks
    let held: Vec<&ItemStack> = chest.iter().flatten().filter(|s| s.size > 0).collect();
    let groups: BTreeSet<u8> = held.iter().filter_map(|s| lookup(s.id, s.metadata)).map(|e| e.group).collect();
    for info in kinds.values_mut() {
        let p = info.proto.as_ref().expect("a proto").copy();
        let exact = held.iter().any(|h| Rule::Item { id: h.id, meta: h.metadata }.matches(&p));
        let group = lookup(p.id, p.metadata).is_some_and(|e| groups.contains(&e.group));
        info.tier = if exact { 0 } else if group { 1 } else { 2 };
    }
    let eligible = |info: &Info| match mode {
        DepositMode::All => true,
        DepositMode::Smart => info.tier < 2,
    };

    // the cells: the container merged, then the free ones
    let used: usize = kinds.values().map(|i| split(i.chest_total, i.max).len()).sum();
    let mut free = grid.cells().saturating_sub(used);

    // 1. top up the partial stacks of the container
    let mut put: BTreeMap<Kind, i64> = BTreeMap::new();
    for (k, info) in &kinds {
        if eligible(info) && info.chest_total > 0 && info.chest_total % i64::from(info.max) != 0 {
            let room = i64::from(info.max) - info.chest_total % i64::from(info.max);
            put.insert(k.clone(), info.total().min(room));
        }
    }
    // 2. new stacks in cells that are free: exact items first, then the group matches, each by the sort key
    let mut fresh: Vec<(u8, super::SortKey, Kind, i64)> = Vec::new();
    for (k, info) in &kinds {
        if !eligible(info) {
            continue;
        }
        let rest = info.total() - put.get(k).copied().unwrap_or(0);
        let proto = info.proto.as_ref().expect("a proto");
        for c in split(rest, info.max) {
            fresh.push((info.tier, sort_key(&with_size(proto, i64::from(c)), 0), k.clone(), i64::from(c)));
        }
    }
    fresh.sort();
    for (_, _, k, c) in fresh {
        if free == 0 {
            break;
        }
        free -= 1;
        *put.entry(k).or_insert(0) += c;
    }
    let moved: i64 = put.values().sum();
    if moved == 0 {
        return None;
    }

    // the container: its final stacks per kind
    let mut finals: Vec<(Kind, Vec<i32>)> = Vec::new();
    for (k, info) in &kinds {
        let total = info.chest_total + put.get(k).copied().unwrap_or(0);
        if total > 0 {
            finals.push((k.clone(), split(total, info.max)));
        }
    }
    let all_stacks: Vec<Option<ItemStack>> = finals
        .iter()
        .flat_map(|(k, v)| v.iter().map(|&c| Some(with_size(kinds[k].proto.as_ref().expect("a proto"), i64::from(c)))))
        .collect();
    if all_stacks.len() > grid.cells() {
        return None;
    }
    let preset = layout_container(&all_stacks, grid, order, remembered);
    let chest_target = match mode {
        DepositMode::All => preset,
        DepositMode::Smart => {
            let mut target: Vec<Option<ItemStack>> = vec![None; n];
            // (the stacks that are in the container stay in their cells: the biggest target in the biggest stack)
            let mut fresh: Vec<(u8, super::SortKey, Kind, i32)> = Vec::new();
            for (k, stacks) in &finals {
                let info = &kinds[k];
                let proto = info.proto.as_ref().expect("a proto");
                let mut slots = info.chest.clone();
                slots.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
                for (i, &c) in stacks.iter().enumerate() {
                    match slots.get(i) {
                        Some(&(slot, _)) => target[slot] = Some(with_size(proto, i64::from(c))),
                        None => fresh.push((info.tier, sort_key(&with_size(proto, i64::from(c)), 0), k.clone(), c)),
                    }
                }
            }
            fresh.sort();
            let mut claimed = vec![false; n];
            for (_, _, k, c) in fresh {
                let proto = kinds[&k].proto.as_ref().expect("a proto");
                let free_cell = |i: usize| target[i].is_none() && usable(grid, i);
                let same_kind = |i: usize| preset[i].as_ref().is_some_and(|s| Kind::of(s) == k) && !claimed[i];
                let cell = (0..n)
                    .find(|&i| free_cell(i) && same_kind(i) && preset[i].as_ref().is_some_and(|s| s.size == c))
                    .or_else(|| (0..n).find(|&i| free_cell(i) && same_kind(i)))
                    .or_else(|| (0..n).find(|&i| free_cell(i)))?;
                claimed[cell] = true;
                target[cell] = Some(with_size(proto, i64::from(c)));
            }
            target
        }
    };

    // the inventory: what is left of each kind that took part goes back into the slots of the kind; the stacks that have no slot of their kind
    // (a cursor stack) take an empty slot that is not kept, or one that the deposit emptied
    let mut free_slots: Vec<usize> = (0..player.len()).filter(|&i| !is_kept(i) && player[i].as_ref().is_none_or(|s| s.size <= 0)).collect();
    let mut slots: BTreeMap<usize, Option<ItemStack>> = BTreeMap::new();
    let mut overflow: Vec<ItemStack> = Vec::new();
    for (k, info) in &kinds {
        let deposited = put.get(k).copied().unwrap_or(0);
        if deposited == 0 && info.cursor == 0 {
            continue;
        }
        let proto = info.proto.as_ref().expect("a proto");
        let left = split(info.total() - deposited, info.max);
        let mut mine = info.movable.clone();
        mine.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        for (i, m) in mine.iter().enumerate() {
            slots.insert(m.0, left.get(i).map(|&c| with_size(proto, i64::from(c))));
            if i >= left.len() {
                free_slots.push(m.0);
            }
        }
        overflow.extend(left.iter().skip(mine.len()).map(|&c| with_size(proto, i64::from(c))));
    }
    free_slots.sort_unstable();
    free_slots.reverse();
    for s in overflow {
        let at = free_slots.pop()?;
        slots.insert(at, Some(s));
    }
    // the planner puts a cursor stack down first, in an empty slot of its section or in the non-full stacks of its kind there (the container's
    // slots are all in the section): without such room the planner would refuse
    if let Some(c) = cursor.filter(|c| c.size > 0) {
        let k = Kind::of(c);
        let empty = |s: &Option<ItemStack>| s.as_ref().is_none_or(|s| s.size <= 0);
        let room = |s: &Option<ItemStack>| s.as_ref().filter(|s| s.size > 0 && Kind::of(s) == k).map_or(0, |s| i64::from(max_stack(s.id) - s.size));
        let held = chest.iter().chain(slots.keys().map(|&i| &player[i]));
        let (mut any_empty, mut space) = (false, 0);
        for s in held {
            any_empty |= empty(s);
            space += room(s);
        }
        if !any_empty && space < i64::from(c.size) {
            return None;
        }
    }
    let (player_idx, player_target): (Vec<usize>, Vec<Option<ItemStack>>) = slots.into_iter().unzip();
    Some(Deposit { chest: chest_target, player_idx, player: player_target, moved: moved as i32 })
}
