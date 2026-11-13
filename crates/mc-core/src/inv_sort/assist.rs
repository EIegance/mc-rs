//! The `MCRS|Sort` one-step path (EXT-SORT-8; design 9): what the Rust server checks and does with an Apply, and what the client sends.
//!
//! An Apply names the window slots of a section, the section's state the client saw (a hash) and, per slot, which of the section's stacks
//! it should hold (a copy, with a new count) or nothing. The server accepts it only when nothing is created or lost: for every kind the sum
//! of the counts is the same before and after, and every count is within the item's stack size. Pure logic only: the server's world access
//! and the packets live in `mc-server` / `mc-net` / the client.

use std::collections::HashMap;

use super::kind::{max_stack, Kind};
use super::layout::Grid;
use crate::item::ItemStack;
use crate::menu::{MenuKind, PlayerMenu};

/// `src` of an entry that leaves the slot empty.
pub const EMPTY: u8 = 255;
/// The most slots an Apply names (`src` 255 is the empty mark, so 254 would do; the wire carries `n` as a byte).
pub const MAX_SLOTS: usize = 254;

/// Why a server refuses an Apply (the byte of `Refused`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// The window is not the open one, or the section's `before` hash differs from the server's state.
    Stale = 1,
    /// A slot outside the allowed regions (design 6.1 and the player's main inventory and hotbar), or one named twice.
    NotAllowed = 2,
    /// Not conserved: a kind's sum changed, a count is out of range, a source is empty or unknown.
    NotConserved = 3,
    /// More than one Apply in two ticks.
    Busy = 4,
    /// The window is not synced, or the cursor holds a stack.
    Unsynced = 5,
}

impl Reason {
    pub fn from_byte(b: u8) -> Option<Reason> {
        Some(match b {
            1 => Reason::Stale,
            2 => Reason::NotAllowed,
            3 => Reason::NotConserved,
            4 => Reason::Busy,
            5 => Reason::Unsynced,
            _ => return None,
        })
    }
}

/// One slot of the result: the index of the section's stack it copies (or [`EMPTY`]) and the count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub src: u8,
    pub count: u8,
}

/// The container part of an open window that may be sorted (design 6.1: chests, ender chest, minecart chest, dispenser and dropper, hopper
/// and hopper minecart, a donkey's or mule's chest; never a furnace, brewing stand, anvil, beacon, table, trade or crafting table): the window
/// slot ids and the grid of the layouts.
pub fn container_section(menu: &PlayerMenu) -> Option<(Vec<usize>, Grid)> {
    match &menu.kind {
        MenuKind::Chest(_) | MenuKind::EnderChest(..) | MenuKind::Dispenser(..) | MenuKind::Hopper(..) | MenuKind::Cart(..) => {
            let n = menu.grid.len();
            Grid::for_slots(n).map(|g| ((0..n).collect(), g))
        }
        // (slots 0 and 1 are the saddle and the armour: never moved)
        MenuKind::Horse(c) if c.chest && menu.grid.len() == 17 => Some(((2..17).collect(), Grid::new(5, 3))),
        _ => None,
    }
}

/// The window slots an Apply may name: the container's sortable slots and the player's 36 (main inventory, then hotbar).
pub fn allowed_slots(menu: &PlayerMenu) -> Vec<usize> {
    let mut v = container_section(menu).map(|(s, _)| s).unwrap_or_default();
    let m = menu.main_start();
    v.extend(m..m + 36);
    v
}

/// FNV-1a 64 over the section as the client and the server both see it: per slot its id, then 0 for an empty slot or 1, the item id, the
/// count, the damage and the canonical bytes of the tag (length first).
pub fn section_hash(slots: &[u8], stacks: &[Option<ItemStack>]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut put = |bytes: &[u8]| {
        for b in bytes {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for (slot, stack) in slots.iter().zip(stacks) {
        put(&[*slot]);
        match stack.as_ref().filter(|s| s.size > 0) {
            None => put(&[0]),
            Some(s) => {
                put(&[1]);
                put(&s.id.to_be_bytes());
                put(&s.size.to_be_bytes());
                put(&s.metadata.to_be_bytes());
                match s.nbt.as_ref().map(super::kind::canonical_bytes) {
                    None => put(&[0]),
                    Some(tag) => {
                        put(&[1]);
                        put(&(tag.len() as u32).to_be_bytes());
                        put(&tag);
                    }
                }
            }
        }
    }
    h
}

/// The server's check of an Apply against the section's current stacks: the stacks the slots should hold, or why not. Nothing is
/// created or lost, every count is in `1..=max stack`, every source is a stack of the section.
pub fn result_of(before: &[Option<ItemStack>], entries: &[Entry]) -> Result<Vec<Option<ItemStack>>, Reason> {
    if before.len() != entries.len() {
        return Err(Reason::NotConserved);
    }
    let mut out = Vec::with_capacity(entries.len());
    let mut sums: HashMap<Kind, i64> = HashMap::new();
    for s in before.iter().flatten().filter(|s| s.size > 0) {
        *sums.entry(Kind::of(s)).or_default() += i64::from(s.size);
    }
    for e in entries {
        if e.src == EMPTY {
            out.push(None);
            continue;
        }
        let Some(src) = before.get(e.src as usize).and_then(|s| s.as_ref()).filter(|s| s.size > 0) else { return Err(Reason::NotConserved) };
        if e.count == 0 || i32::from(e.count) > max_stack(src.id) {
            return Err(Reason::NotConserved);
        }
        *sums.entry(Kind::of(src)).or_default() -= i64::from(e.count);
        let mut st = src.copy();
        st.size = i32::from(e.count);
        out.push(Some(st));
    }
    if sums.values().any(|&v| v != 0) {
        return Err(Reason::NotConserved);
    }
    Ok(out)
}

/// The client's side: the entries that turn the section `before` into `target` (`target[i]` for slot `i`), each slot copying the first stack of
/// its kind. `None` when the target is not a conserving rearrangement (the click path then plans it, or finds nothing to do).
pub fn entries_for(before: &[Option<ItemStack>], target: &[Option<ItemStack>]) -> Option<Vec<Entry>> {
    if before.len() != target.len() || before.len() > MAX_SLOTS {
        return None;
    }
    let kinds: Vec<Option<Kind>> = before.iter().map(|s| s.as_ref().filter(|s| s.size > 0).map(Kind::of)).collect();
    let mut entries = Vec::with_capacity(target.len());
    for t in target {
        match t.as_ref().filter(|t| t.size > 0) {
            None => entries.push(Entry { src: EMPTY, count: 0 }),
            Some(t) => {
                let k = Kind::of(t);
                let src = kinds.iter().position(|b| b.as_ref() == Some(&k))?;
                entries.push(Entry { src: src as u8, count: u8::try_from(t.size).ok()? });
            }
        }
    }
    result_of(before, &entries).ok().map(|_| entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(id: i32, size: i32, meta: i32) -> Option<ItemStack> {
        Some(ItemStack::new(id, size, meta))
    }

    fn sizes(v: &[Option<ItemStack>]) -> Vec<(i32, i32)> {
        v.iter().map(|s| s.as_ref().map_or((0, 0), |s| (s.id, s.size))).collect()
    }

    #[test]
    fn a_rearrangement_round_trips_through_entries() {
        // 4 cobblestone + 60 cobblestone (a merge), a sword, a gap, 5 dirt
        let before = vec![st(4, 4, 0), None, st(267, 1, 7), st(4, 60, 0), st(3, 5, 0)];
        let target = vec![st(3, 5, 0), st(4, 64, 0), None, None, st(267, 1, 7)];
        let e = entries_for(&before, &target).expect("conserving");
        let out = result_of(&before, &e).unwrap();
        assert_eq!(sizes(&out), sizes(&target));
        assert_eq!(out[4].as_ref().unwrap().metadata, 7, "the damage is the source's");
    }

    #[test]
    fn created_or_lost_items_are_refused() {
        let before = vec![st(4, 10, 0), st(3, 5, 0)];
        assert!(entries_for(&before, &[st(4, 11, 0), st(3, 5, 0)]).is_none(), "one too many");
        assert!(entries_for(&before, &[st(4, 10, 0), None]).is_none(), "dirt lost");
        assert!(entries_for(&before, &[st(4, 10, 0), st(3, 5, 1)]).is_none(), "another meta is another kind");
        let dup = [Entry { src: 0, count: 10 }, Entry { src: 0, count: 5 }];
        assert_eq!(result_of(&before, &dup).err(), Some(Reason::NotConserved), "a duplicated source");
        let over = [Entry { src: 0, count: 65 }, Entry { src: 1, count: 5 }];
        assert_eq!(result_of(&before, &over).err(), Some(Reason::NotConserved), "over the stack size");
        let zero = [Entry { src: 0, count: 0 }, Entry { src: 1, count: 5 }];
        assert_eq!(result_of(&before, &zero).err(), Some(Reason::NotConserved), "a zero count");
        let from_empty = [Entry { src: 9, count: 1 }, Entry { src: 1, count: 5 }];
        assert_eq!(result_of(&before, &from_empty).err(), Some(Reason::NotConserved), "an unknown source");
        assert_eq!(result_of(&before, &[Entry { src: 0, count: 10 }]).err(), Some(Reason::NotConserved), "a short list");
    }

    #[test]
    fn an_unstackable_item_cannot_grow_and_the_empty_section_is_fine() {
        let before = vec![st(267, 1, 0), st(267, 1, 0)];
        assert!(entries_for(&before, &[st(267, 2, 0), None]).is_none(), "swords stack to 1");
        assert!(entries_for(&before, &[None, st(267, 1, 0)]).is_none(), "one sword lost");
        assert!(entries_for(&before, &[st(267, 1, 0), st(267, 1, 0)]).is_some());
        assert_eq!(entries_for(&[None, None], &[None, None]), Some(vec![Entry { src: EMPTY, count: 0 }; 2]));
    }

    #[test]
    fn the_hash_sees_every_field() {
        let slots = [0u8, 1, 2];
        let base = vec![st(4, 4, 0), None, st(267, 1, 7)];
        let h = section_hash(&slots, &base);
        assert_eq!(h, section_hash(&slots, &base.clone()));
        assert_ne!(h, section_hash(&slots, &[st(4, 5, 0), None, st(267, 1, 7)]), "count");
        assert_ne!(h, section_hash(&slots, &[st(4, 4, 1), None, st(267, 1, 7)]), "meta");
        assert_ne!(h, section_hash(&slots, &[st(5, 4, 0), None, st(267, 1, 7)]), "id");
        assert_ne!(h, section_hash(&slots, &[None, st(4, 4, 0), st(267, 1, 7)]), "place");
        assert_ne!(h, section_hash(&[0, 1, 3], &base), "slot id");
        let mut tagged = base.clone();
        let mut c = crate::nbt::NbtCompound::default();
        c.put("x", crate::nbt::Nbt::Byte(1));
        tagged[0].as_mut().unwrap().nbt = Some(c);
        assert_ne!(h, section_hash(&slots, &tagged), "tag");
        // a stack of size 0 is an empty slot, as everywhere else
        assert_eq!(section_hash(&[0], &[st(4, 0, 0)]), section_hash(&[0], &[None]));
    }

    #[test]
    fn allowed_slots_are_the_container_plus_the_player_part() {
        let dropper = PlayerMenu::new(MenuKind::Dispenser(0, 0, 0));
        assert_eq!(allowed_slots(&dropper), (0..9).chain(9..45).collect::<Vec<_>>());
        let furnace = PlayerMenu::new(MenuKind::Furnace(0, 0, 0));
        assert_eq!(allowed_slots(&furnace), (3..39).collect::<Vec<_>>(), "a furnace's own slots are never named");
        let player = PlayerMenu::new(MenuKind::Player);
        let a = allowed_slots(&player);
        assert_eq!(a, (9..45).collect::<Vec<_>>(), "window 0: main inventory and hotbar, never the crafting grid or the armour");
    }
}
