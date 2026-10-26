//! Quick Stack and Restock (EXT-SORT-7; design 6.1/10, Shift + the sort key). Both compute a **target state** for the click planner
//! ([`super::plan`]), which finds the clicks; nothing here sends or simulates a click.
//!
//! * **Quick Stack** (Shift + sort key, mouse over the container): every main-inventory stack that is not in a kept or locked slot and whose
//!   item the container already holds moves into the container (topping up its partial stacks first), and the container is then laid out
//!   afresh with its order (or its remembered layout). It is [`deposit_with`] in All mode over the matching stacks only: the hotbar and
//!   every stack the container holds no item of count as kept.
//! * **Restock** (Shift + sort key, mouse over the player's part): every hotbar slot that has a rule and is empty or not full takes stacks
//!   from the container. An occupied slot is topped up with its own kind; an empty one takes the best stack the first matching rule picks
//!   (the ranking of a layout slot) and is topped up from the container's other stacks of that kind. Slots are served in order h1..h9; the
//!   container's other cells are not moved.
//!
//! The planner's contract is a target that is the merged contents of its section, so a section holds **every** container slot of a kind it
//! changes (their leftovers are merged into one remainder), and only the hotbar slots that took something.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::assign::{best_match, FreeHotbar, Options};
use super::deposit::{deposit_with, Deposit, DepositMode};
use super::kind::{max_stack, Kind};
use super::layout::{Grid, Order};
use super::rank::RankOptions;
use super::remember::same_item;
use super::rules::{Layout, Rule, HOTBAR, SLOTS};
use crate::item::ItemStack;

/// The Quick Stack target (`None`: no stack of the inventory matches an item of the container, or the container has no room for one).
/// `player` is the 36 inventory stacks (hotbar first), `kept[i]` marks a slot that never moves. The hotbar never moves.
pub fn quick_stack(
    chest: &[Option<ItemStack>],
    grid: &Grid,
    player: &[Option<ItemStack>],
    kept: &[bool],
    order: Order,
    remembered: Option<&[Option<(i32, i32)>]>,
) -> Option<Deposit> {
    let held: Vec<&ItemStack> = chest.iter().flatten().filter(|s| s.size > 0).collect();
    let fixed: Vec<bool> = player
        .iter()
        .enumerate()
        .map(|(i, s)| kept.get(i).copied().unwrap_or(false) || i < HOTBAR || s.as_ref().is_some_and(|s| s.size > 0 && !held.iter().any(|h| same_item(h, s))))
        .collect();
    deposit_with(chest, grid, player, &fixed, None, DepositMode::All, order, remembered)
}

/// The Restock target.
#[derive(Clone, Debug)]
pub struct Restock {
    /// The container slots that take part, ascending (every slot holding a kind that gave).
    pub chest_idx: Vec<usize>,
    /// Their target contents.
    pub chest: Vec<Option<ItemStack>>,
    /// The hotbar slots (inventory indices 0..9) that took something, ascending.
    pub player_idx: Vec<usize>,
    /// Their target contents.
    pub player: Vec<Option<ItemStack>>,
    /// The number of items that moved to the hotbar.
    pub moved: i32,
}

struct Info {
    proto: ItemStack,
    max: i32,
    /// The container slots that held the kind, the biggest stack first.
    slots: Vec<usize>,
    total: i64,
}

fn with_size(proto: &ItemStack, size: i64) -> ItemStack {
    let mut s = proto.copy();
    s.size = size as i32;
    s
}

/// The container's cells of one kind after `info.total` items are left: full stacks and a remainder in the cells that held the kind.
fn spread(c: &mut [Option<ItemStack>], info: &Info) {
    let mut left = info.total;
    for &slot in &info.slots {
        let n = left.min(i64::from(info.max.max(1)));
        c[slot] = (n > 0).then(|| with_size(&info.proto, n));
        left -= n;
    }
}

/// The Restock target for the hotbar of `player` (36 stacks, hotbar first) from the container stacks `chest`, by the rules of `lay`. `None`: no
/// hotbar slot with a rule takes anything.
pub fn restock(chest: &[Option<ItemStack>], player: &[Option<ItemStack>], lay: &Layout, rank: &RankOptions) -> Option<Restock> {
    if player.len() != SLOTS || lay.slots.len() != SLOTS {
        return None;
    }
    let o = Options { free_hotbar: FreeHotbar::Keep, inventory_order: Order::Rows, rank: *rank };
    let mut c: Vec<Option<ItemStack>> = chest.iter().map(|s| s.clone().filter(|s| s.size > 0)).collect();
    let mut kinds: BTreeMap<Kind, Info> = BTreeMap::new();
    for (slot, s) in c.iter().enumerate() {
        if let Some(s) = s {
            let e = kinds.entry(Kind::of(s)).or_insert_with(|| Info { proto: s.copy(), max: max_stack(s.id).max(1), slots: Vec::new(), total: 0 });
            e.slots.push(slot);
            e.total += i64::from(s.size);
        }
    }
    for info in kinds.values_mut() {
        let c = &c;
        info.slots.sort_by(|a, b| c[*b].as_ref().map_or(0, |s| s.size).cmp(&c[*a].as_ref().map_or(0, |s| s.size)).then(a.cmp(b)));
    }
    let mut p: Vec<Option<ItemStack>> = player.iter().map(|s| s.clone().filter(|s| s.size > 0)).collect();
    let mut touched_h: BTreeSet<usize> = BTreeSet::new();
    let mut touched_k: BTreeSet<Kind> = BTreeSet::new();
    let mut taken_kinds: HashMap<Rule, HashSet<Kind>> = HashMap::new();
    let mut moved = 0i64;
    // (the slot number is also the layout's and the result's index: an index loop is the clear form)
    #[allow(clippy::needless_range_loop)]
    for h in 0..HOTBAR {
        let rules = lay.slots[h].rules();
        if rules.is_empty() {
            continue;
        }
        let (kind, base, have, rule) = match p[h].clone() {
            Some(cur) => {
                let kind = Kind::of(&cur);
                if !kinds.contains_key(&kind) || cur.size >= max_stack(cur.id) {
                    continue;
                }
                let n = cur.size;
                (kind, cur, n, None)
            }
            None => {
                let stacks: Vec<ItemStack> = c.iter().flatten().map(ItemStack::copy).collect();
                let none = HashSet::new();
                let found = rules.iter().find_map(|r| {
                    let skip = taken_kinds.get(r).unwrap_or(&none);
                    best_match(&stacks, r, &o, skip).map(|j| (Kind::of(&stacks[j]), stacks[j].copy(), *r))
                });
                let Some((kind, proto, r)) = found else { continue };
                (kind, proto, 0, Some(r))
            }
        };
        let info = kinds.get_mut(&kind).expect("the kind is in the container");
        let take = (i64::from(info.max) - i64::from(have)).min(info.total);
        if take <= 0 {
            continue;
        }
        info.total -= take;
        spread(&mut c, info);
        p[h] = Some(with_size(&base, i64::from(have) + take));
        touched_h.insert(h);
        touched_k.insert(kind.clone());
        moved += take;
        if let Some(r) = rule.filter(Rule::wants_distinct_kinds) {
            taken_kinds.entry(r).or_default().insert(kind);
        }
    }
    if moved == 0 {
        return None;
    }
    let mut chest_idx: Vec<usize> = touched_k.iter().flat_map(|k| kinds[k].slots.iter().copied()).collect();
    chest_idx.sort_unstable();
    let chest_target = chest_idx.iter().map(|&i| c[i].clone()).collect();
    let player_idx: Vec<usize> = touched_h.into_iter().collect();
    let player_target = player_idx.iter().map(|&i| p[i].clone()).collect();
    Some(Restock { chest_idx, chest: chest_target, player_idx, player: player_target, moved: moved as i32 })
}
