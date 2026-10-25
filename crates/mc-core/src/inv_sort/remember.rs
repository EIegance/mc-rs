//! Remembered chest layouts (EXT-SORT-7; design 6.3): Ctrl+R learns what a chest holds slot by slot, and a later sort of that chest puts
//! each kind back into its remembered cells before the rest is laid out with the chest order on the cells that are left.
//!
//! * [`learn`]: the `(id, meta)` of every non-empty slot of the chest as it is now.
//! * [`layout_remembered`]: the target of a sort of a chest that is remembered (a masked grid for the rest, as in design 5.2 step 5).
//! * [`ChestKey`] and the [`PlayerEntry`] methods: the `chest` lines of `rust-sorting.txt` (design 13), kept in the player's `extra` lines so
//!   that a build without this feature keeps them as they are.
//!
//! Nothing here sends a click: the result is a target state for the click planner.

use super::kind::Kind;
use super::layout::{layout, Grid, Order};
use super::rules::Rule;
use super::store::PlayerEntry;
use crate::item::ItemStack;

/// What a chest slot should hold: `Some((id, meta))`, or nothing learnt (`None`).
pub type Remembered = Vec<Option<(i32, i32)>>;

/// The `(id, meta)` of every non-empty slot of `chest`.
pub fn learn(chest: &[Option<ItemStack>]) -> Remembered {
    chest.iter().map(|s| s.as_ref().filter(|s| s.size > 0).map(|s| (s.id, s.metadata))).collect()
}

/// Whether `remembered` learnt anything.
pub fn is_blank(remembered: &[Option<(i32, i32)>]) -> bool {
    remembered.iter().all(Option::is_none)
}

fn usable(grid: &Grid, i: usize) -> bool {
    grid.mask.as_ref().is_none_or(|m| m[i])
}

/// `stacks` (the merged contents of the chest, in any order) laid out on `grid`: every remembered slot first gets the largest stack of its kind
/// that is left (ties: the earlier in `stacks`; a damageable item matches at any damage, as a layout's Item rule does), then the other stacks go
/// to the free cells with `order` on a masked grid. A remembered slot with no stack stays empty unless the rest needs the cell: then the
/// last such slots are given up first. `remembered` shorter than the grid reads as nothing learnt for the rest. All `stacks` must fit
/// (`stacks.len() <= grid.cells()`, which merged contents of the chest always do).
pub fn layout_remembered(stacks: &[Option<ItemStack>], grid: &Grid, remembered: &[Option<(i32, i32)>], order: Order) -> Vec<Option<ItemStack>> {
    let n = grid.len();
    let mut pool: Vec<Option<ItemStack>> = stacks.iter().filter(|s| s.as_ref().is_some_and(|s| s.size > 0)).cloned().collect();
    let mut out: Vec<Option<ItemStack>> = vec![None; n];
    let mut reserved = vec![false; n];
    for i in 0..n.min(remembered.len()) {
        let (Some((id, meta)), true) = (remembered[i], usable(grid, i)) else { continue };
        let rule = Rule::Item { id, meta };
        let best = pool
            .iter()
            .enumerate()
            .filter_map(|(j, s)| s.as_ref().filter(|s| rule.matches(s)).map(|s| (s.size, std::cmp::Reverse(j), j)))
            .max();
        match best {
            Some((_, _, j)) => out[i] = pool[j].take(),
            None => reserved[i] = true,
        }
    }
    let rest: Vec<Option<ItemStack>> = pool.into_iter().filter(Option::is_some).collect();
    if rest.is_empty() {
        return out;
    }
    let mut free = (0..n).filter(|&i| usable(grid, i) && out[i].is_none() && !reserved[i]).count();
    for i in (0..n).rev() {
        if rest.len() <= free {
            break;
        }
        if reserved[i] {
            reserved[i] = false;
            free += 1;
        }
    }
    assert!(rest.len() <= free, "{} stacks do not fit in {} free cells", rest.len(), free);
    let mask: Vec<bool> = (0..n).map(|i| usable(grid, i) && out[i].is_none() && !reserved[i]).collect();
    let laid = layout(&rest, &Grid::masked(grid.w, grid.h, mask), order);
    for (i, s) in laid.into_iter().enumerate() {
        if s.is_some() {
            out[i] = s;
        }
    }
    out
}

/// [`layout_remembered`] or, with nothing remembered, the plain [`layout`].
pub fn layout_container(stacks: &[Option<ItemStack>], grid: &Grid, order: Order, remembered: Option<&[Option<(i32, i32)>]>) -> Vec<Option<ItemStack>> {
    match remembered {
        Some(r) if !is_blank(r) => layout_remembered(stacks, grid, r, order),
        _ => layout(stacks, grid, order),
    }
}

/// Where a remembered chest is: the key of a `chest` line of the file (the scope is the world or the server).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChestKey {
    pub scope: String,
    pub at: ChestAt,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChestAt {
    /// A block in a dimension; a double chest is keyed by the lower `(x, z)` of its two halves. `slots` is the window's container size.
    Block { dim: i32, x: i32, y: i32, z: i32, slots: usize },
    /// The ender chest: the contents are per player, not per block.
    Ender,
}

impl ChestKey {
    /// The number of slots of the remembered layout.
    pub fn slots(&self) -> usize {
        match self.at {
            ChestAt::Block { slots, .. } => slots,
            ChestAt::Ender => 27,
        }
    }

    /// The words of a `chest` line before ` = `.
    fn head(&self) -> String {
        match &self.at {
            ChestAt::Block { dim, x, y, z, slots } => format!("chest {} {dim} {x} {y} {z} {slots}", self.scope),
            ChestAt::Ender => format!("chest {} ender", self.scope),
        }
    }
}

fn body(r: &[Option<(i32, i32)>]) -> String {
    r.iter().enumerate().filter_map(|(i, s)| s.map(|(id, meta)| format!("{i}:{id}:{meta}"))).collect::<Vec<_>>().join(" ")
}

/// Reads the `slot:id:meta` entries of a line body; `None` for an entry that is not one or a slot outside the chest.
fn parse_body(text: &str, slots: usize) -> Option<Remembered> {
    let mut out: Remembered = vec![None; slots];
    for e in text.split_whitespace() {
        let mut it = e.split(':');
        let (slot, id, meta) = (it.next()?.parse::<usize>().ok()?, it.next()?.parse::<i32>().ok()?, it.next()?.parse::<i32>().ok()?);
        if it.next().is_some() || slot >= slots {
            return None;
        }
        out[slot] = Some((id, meta));
    }
    Some(out)
}

impl PlayerEntry {
    fn chest_line(&self, key: &ChestKey) -> Option<usize> {
        let head = key.head();
        self.extra.iter().position(|l| l.strip_prefix(&head).is_some_and(|r| r.trim_start().starts_with('=')))
    }

    /// The layout remembered for a chest, `None` when it is not remembered (or its line cannot be read).
    pub fn chest(&self, key: &ChestKey) -> Option<Remembered> {
        let line = &self.extra[self.chest_line(key)?];
        let rest = line.strip_prefix(&key.head())?.trim_start().strip_prefix('=')?;
        parse_body(rest, key.slots())
    }

    /// Remembers `layout` for a chest (replacing what was remembered). Nothing learnt (an empty chest) remembers nothing and returns false.
    pub fn remember_chest(&mut self, key: &ChestKey, layout: &[Option<(i32, i32)>]) -> bool {
        if is_blank(layout) {
            return false;
        }
        let line = format!("{} = {}", key.head(), body(layout));
        match self.chest_line(key) {
            Some(i) => self.extra[i] = line,
            None => self.extra.push(line),
        }
        true
    }

    /// Forgets a chest; true when it was remembered.
    pub fn forget_chest(&mut self, key: &ChestKey) -> bool {
        match self.chest_line(key) {
            Some(i) => {
                self.extra.remove(i);
                true
            }
            None => false,
        }
    }
}

/// Whether two stacks are of the same kind for the purpose of a Quick Stack or a deposit: an item of the same id and, unless it is damageable,
/// the same metadata (a layout's Item rule). The tag is not looked at.
pub fn same_item(a: &ItemStack, b: &ItemStack) -> bool {
    Rule::Item { id: a.id, meta: a.metadata }.matches(b)
}

/// The exact kind (id, meta and tag), as the planner merges.
pub fn same_kind(a: &ItemStack, b: &ItemStack) -> bool {
    Kind::of(a) == Kind::of(b)
}
