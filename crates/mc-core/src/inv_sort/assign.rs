//! Resolving a whole player layout to a target arrangement (design 5.2).
//!
//! `resolve` takes the 36 inventory stacks and returns the arrangement each slot should hold; EXT-SORT-2's planner
//! turns the difference into clicks. The pool is the merged multiset (design 7.2 phase A) of the stacks of all slots
//! that are not Locked, so the result holds exactly those stacks, merged, plus the locked ones where they are.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use super::key::sort_key;
use super::kind::{merged_multiset, Kind};
use super::layout::{layout, Grid, Order};
use super::rank::{best_key, food_key, RankOptions};
use super::rules::{Layout, Rule, RuleClass, SlotState, HOTBAR, MAX_RULES, SLOTS};
use crate::item::ItemStack;

/// `Free Hotbar Slots` (setting).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FreeHotbar {
    /// An unruled hotbar slot keeps its stack (the default).
    #[default]
    Keep,
    /// Unruled hotbar slots join the general fill after the main inventory.
    Fill,
}

/// The settings the assignment reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub free_hotbar: FreeHotbar,
    /// The "Inventory" order of the main inventory (design 6.2).
    pub inventory_order: Order,
    pub rank: RankOptions,
}

impl Default for Options {
    fn default() -> Self {
        Options { free_hotbar: FreeHotbar::Keep, inventory_order: Order::Rows, rank: RankOptions::default() }
    }
}

/// The target arrangement.
#[derive(Clone, Debug)]
pub struct Resolved {
    /// The stack every inventory slot should hold (36 entries).
    pub target: Vec<Option<ItemStack>>,
    /// For a slot filled by one of its rules: the pass (0 primary, 1 first fallback, 2 second fallback) that did it.
    pub rule_pass: Vec<Option<usize>>,
    /// How many stacks did not fit their cell and were placed by the overflow rule (design 5.2 step 6).
    pub overflow: usize,
}

struct Pooled {
    stack: ItemStack,
    /// The lowest slot that held a stack of this kind (the slot the planner takes it from).
    origin: usize,
    kind: Kind,
    taken: bool,
    taken_by: Option<usize>,
}

/// The merged pool with origins. The k-th merged stack of a kind comes from the k-th slot that held that kind (merging
/// never increases the number of stacks of a kind).
fn build_pool(inv: &[Option<ItemStack>], locked: &[bool]) -> Vec<Pooled> {
    let stacks: Vec<ItemStack> = (0..SLOTS)
        .filter(|&i| !locked[i])
        .filter_map(|i| inv[i].as_ref().filter(|s| s.size > 0).map(ItemStack::copy))
        .collect();
    let slots_of_kind = {
        let mut m: HashMap<Kind, Vec<usize>> = HashMap::new();
        for i in (0..SLOTS).filter(|&i| !locked[i]) {
            if let Some(s) = inv[i].as_ref().filter(|s| s.size > 0) {
                m.entry(Kind::of(s)).or_default().push(i);
            }
        }
        m
    };
    let mut used: HashMap<Kind, usize> = HashMap::new();
    merged_multiset(&stacks)
        .into_iter()
        .map(|stack| {
            let kind = Kind::of(&stack);
            let n = used.entry(kind.clone()).or_insert(0);
            let slots = &slots_of_kind[&kind];
            // an oversize stack (64 ender pearls) splits into more stacks than slots held it: the last slot lends its origin
            let origin = slots[(*n).min(slots.len() - 1)];
            *n += 1;
            Pooled { stack, origin, kind, taken: false, taken_by: None }
        })
        .collect()
}

type Score = (Vec<i64>, bool, Reverse<usize>);

/// The best untaken stack of the pool for `rule` in `slot`. Ties after the rule's key: the stack already in the target
/// slot, then the lowest current slot.
fn pick(pool: &[Pooled], rule: &Rule, slot: usize, o: &Options, totals: &HashMap<Kind, i64>, skip: &HashSet<Kind>) -> Option<usize> {
    let mut best: Option<(Score, usize)> = None;
    for (i, p) in pool.iter().enumerate() {
        if p.taken || !rule.matches(&p.stack) || (rule.wants_distinct_kinds() && skip.contains(&p.kind)) {
            continue;
        }
        let key = match rule {
            Rule::Tool { tool, pick, prefer } => best_key(*tool, &p.stack, *pick, *prefer, &o.rank),
            Rule::Food => food_key(&p.stack),
            Rule::BuildingBlock => vec![totals[&p.kind], i64::from(p.stack.size)],
            _ => vec![i64::from(p.stack.size)],
        };
        let score = (key, p.origin == slot, Reverse(p.origin));
        if best.as_ref().is_none_or(|b| score > b.0) {
            best = Some((score, i));
        }
    }
    best.map(|b| b.1)
}

/// Design 5.2. `inv` is the 36 inventory slots (hotbar first).
pub fn resolve(inv: &[Option<ItemStack>], lay: &Layout, o: &Options) -> Resolved {
    assert_eq!(inv.len(), SLOTS, "a player inventory has {SLOTS} slots");
    assert_eq!(lay.slots.len(), SLOTS, "a layout has {SLOTS} slots");
    let locked: Vec<bool> = lay.slots.iter().map(|s| s.state == SlotState::Locked).collect();
    let mut pool = build_pool(inv, &locked);
    let mut target: Vec<Option<ItemStack>> = vec![None; SLOTS];
    for i in (0..SLOTS).filter(|&i| locked[i]) {
        target[i] = inv[i].as_ref().map(ItemStack::copy);
    }

    let mut totals: HashMap<Kind, i64> = HashMap::new();
    for p in &pool {
        *totals.entry(p.kind.clone()).or_insert(0) += i64::from(p.stack.size);
    }

    // step 2: the rule passes
    let mut assigned = [false; SLOTS];
    let mut rule_pass: Vec<Option<usize>> = vec![None; SLOTS];
    let mut taken_kinds: HashMap<Rule, HashSet<Kind>> = HashMap::new();
    for pass in 0..MAX_RULES {
        for class in RuleClass::ORDER {
            for slot in 0..SLOTS {
                if assigned[slot] {
                    continue;
                }
                let Some(rule) = lay.slots[slot].rules().get(pass).filter(|r| r.class() == class) else {
                    continue;
                };
                let none = HashSet::new();
                let skip = taken_kinds.get(rule).unwrap_or(&none);
                if let Some(i) = pick(&pool, rule, slot, o, &totals, skip) {
                    pool[i].taken = true;
                    pool[i].taken_by = Some(slot);
                    assigned[slot] = true;
                    rule_pass[slot] = Some(pass);
                    target[slot] = Some(pool[i].stack.copy());
                    if rule.wants_distinct_kinds() {
                        taken_kinds.entry(*rule).or_default().insert(pool[i].kind.clone());
                    }
                }
            }
        }
    }

    // step 4: unruled hotbar slots with Keep
    if o.free_hotbar == FreeHotbar::Keep {
        for slot in (0..HOTBAR).filter(|&s| lay.slots[s].is_unruled()) {
            let own = pool.iter().position(|p| !p.taken && p.origin == slot);
            let swapped = || {
                let by = pool.iter().find(|p| p.origin == slot)?.taken_by?;
                pool.iter().position(|p| !p.taken && p.origin == by)
            };
            if let Some(i) = own.or_else(swapped) {
                pool[i].taken = true;
                target[slot] = Some(pool[i].stack.copy());
            }
        }
    }

    // step 5: the rest of the pool in sort-key order fills the free main-inventory cells
    let mask: Vec<bool> = (HOTBAR..SLOTS).map(|s| lay.slots[s].is_unruled()).collect();
    let grid = Grid::masked(9, 3, mask);
    let mut rest: Vec<(super::SortKey, usize)> = pool
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.taken)
        .map(|(i, p)| (sort_key(&p.stack, p.origin), i))
        .collect();
    rest.sort();
    let cells = grid.cells();
    let (fit, over) = rest.split_at(rest.len().min(cells));
    if !fit.is_empty() {
        let mut by_origin: Vec<usize> = fit.iter().map(|f| f.1).collect();
        by_origin.sort_by_key(|&i| pool[i].origin);
        let stacks: Vec<Option<ItemStack>> = by_origin.iter().map(|&i| Some(pool[i].stack.copy())).collect();
        for (cell, s) in layout(&stacks, &grid, o.inventory_order).into_iter().enumerate() {
            if s.is_some() {
                target[HOTBAR + cell] = s;
            }
        }
    }

    // step 6: overflow. Empty unruled hotbar slots, then empty ruled slots (m27 back to h1), then Keep Empty slots.
    let mut places: Vec<usize> = (0..HOTBAR).filter(|&s| lay.slots[s].is_unruled()).collect();
    places.extend((0..SLOTS).rev().filter(|&s| !lay.slots[s].rules().is_empty()));
    places.extend((0..SLOTS).filter(|&s| lay.slots[s].state == SlotState::KeepEmpty));
    let mut places = places.into_iter().filter(|&s| target[s].is_none()).collect::<Vec<_>>().into_iter();
    let mut placed = 0;
    for &(_, i) in over {
        let slot = places.next().expect("the stacks always fit: merging never adds a stack and the section keeps its slots");
        target[slot] = Some(pool[i].stack.copy());
        placed += 1;
    }
    Resolved { target, rule_pass, overflow: placed }
}

/// The best of `stacks` for `rule` (the same ranking a slot of a layout uses to pick from the pool, design 5.2): the index in `stacks`, or `None`
/// when no stack matches. `skip` holds the kinds a slot with an equal Category or Building Block rule already took. Ties: the lowest index.
/// Used by Restock (EXT-SORT-7), which picks from a container.
pub fn best_match(stacks: &[ItemStack], rule: &Rule, o: &Options, skip: &HashSet<Kind>) -> Option<usize> {
    let pool: Vec<Pooled> = stacks
        .iter()
        .enumerate()
        .map(|(i, s)| Pooled { stack: s.copy(), origin: i, kind: Kind::of(s), taken: false, taken_by: None })
        .collect();
    let mut totals: HashMap<Kind, i64> = HashMap::new();
    for p in &pool {
        *totals.entry(p.kind.clone()).or_insert(0) += i64::from(p.stack.size);
    }
    pick(&pool, rule, usize::MAX, o, &totals, skip)
}
