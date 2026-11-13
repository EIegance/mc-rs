//! `PlayerInventory`: the 36 main slots (0-8 the hotbar) and the 4 armor slots, and `addItem` as the original stacks
//! picked-up items.

use crate::item::ItemStack;

/// The 36 main slots. An index of 36 or more reads an empty slot and writes a scratch one that is empty again at the next
/// write: `PlayerInventory.getSelectedItem` is null for a `selectedSlot` outside the hotbar (a hand-edited player file),
/// where a plain array index would panic.
#[derive(Clone, Debug)]
pub struct MainSlots {
    slots: [Option<ItemStack>; 36],
    scratch: Option<ItemStack>,
}

impl Default for MainSlots {
    fn default() -> Self {
        Self { slots: std::array::from_fn(|_| None), scratch: None }
    }
}

impl std::ops::Deref for MainSlots {
    type Target = [Option<ItemStack>];
    fn deref(&self) -> &Self::Target {
        &self.slots
    }
}

impl std::ops::DerefMut for MainSlots {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.slots
    }
}

impl std::ops::Index<usize> for MainSlots {
    type Output = Option<ItemStack>;
    fn index(&self, i: usize) -> &Option<ItemStack> {
        self.slots.get(i).unwrap_or(&None)
    }
}

macro_rules! slot_ranges {
    ($($r:ty),*) => {$(
        impl std::ops::Index<$r> for MainSlots {
            type Output = [Option<ItemStack>];
            fn index(&self, r: $r) -> &[Option<ItemStack>] {
                &self.slots[r]
            }
        }
        impl std::ops::IndexMut<$r> for MainSlots {
            fn index_mut(&mut self, r: $r) -> &mut [Option<ItemStack>] {
                &mut self.slots[r]
            }
        }
    )*};
}
slot_ranges!(std::ops::Range<usize>, std::ops::RangeTo<usize>, std::ops::RangeFrom<usize>, std::ops::RangeFull, std::ops::RangeInclusive<usize>, std::ops::RangeToInclusive<usize>);

impl std::ops::IndexMut<usize> for MainSlots {
    fn index_mut(&mut self, i: usize) -> &mut Option<ItemStack> {
        if i < 36 {
            &mut self.slots[i]
        } else {
            self.scratch = None;
            &mut self.scratch
        }
    }
}

/// `PlayerInventory`.
#[derive(Clone, Debug)]
pub struct PlayerInventory {
    pub items: MainSlots,
    pub armor: [Option<ItemStack>; 4],
    /// `ItemStack.popAnimationTime` of each main slot (client animation; kept for the stacks' state).
    pub pop: [i32; 36],
    /// `cursorItem`: the stack held by the mouse in a menu.
    pub cursor: Option<ItemStack>,
}

impl Default for PlayerInventory {
    fn default() -> Self {
        Self { items: MainSlots::default(), armor: std::array::from_fn(|_| None), pop: [0; 36], cursor: None }
    }
}

/// `PlayerInventory.getMaxStackSize()`.
const MAX_STACK: i32 = 64;

/// `ItemStack.matchesNbt(a, b)` for two stacks.
fn matches_nbt(a: &ItemStack, b: &ItemStack) -> bool {
    crate::world::World::item_nbt_matches(a.nbt.as_ref(), b.nbt.as_ref())
}

fn is_damageable(s: &ItemStack) -> bool {
    s.max_damage() > 0
}

/// `ItemStack.isDamaged()`.
fn is_damaged(s: &ItemStack) -> bool {
    is_damageable(s) && s.metadata > 0
}

/// `ItemStack.isStackable()`.
fn is_stackable(s: &ItemStack) -> bool {
    s.max_size() > 1 && (!is_damageable(s) || !is_damaged(s))
}

fn has_custom_data(s: &ItemStack) -> bool {
    crate::item::by_id(s.id).expect("a registered item").has_custom_data
}

impl PlayerInventory {
    /// `getEmptySlot()`.
    pub fn empty_slot(&self) -> i32 {
        self.items.iter().position(|s| s.is_none()).map_or(-1, |i| i as i32)
    }

    /// `getSlotWithSpace(item)`.
    fn slot_with_space(&self, item: &ItemStack) -> i32 {
        for (i, s) in self.items.iter().enumerate() {
            if let Some(s) = s {
                if s.id == item.id
                    && is_stackable(s)
                    && s.size < s.max_size()
                    && s.size < MAX_STACK
                    && (!has_custom_data(s) || s.metadata == item.metadata)
                    && matches_nbt(s, item)
                {
                    return i as i32;
                }
            }
        }
        -1
    }

    /// `addItemStack(item)`: what is left of the stack's size.
    fn add_item_stack(&mut self, item: &ItemStack) -> i32 {
        let mut left = item.size;
        if item.max_size() == 1 {
            let slot = self.empty_slot();
            if slot < 0 {
                return left;
            }
            if self.items[slot as usize].is_none() {
                self.items[slot as usize] = Some(item.copy());
            }
            return 0;
        }
        let mut slot = self.slot_with_space(item);
        if slot < 0 {
            slot = self.empty_slot();
        }
        if slot < 0 {
            return left;
        }
        let i = slot as usize;
        if self.items[i].is_none() {
            let mut s = ItemStack::new(item.id, 0, item.metadata);
            s.nbt = item.nbt.as_ref().map(|n| n.copy());
            self.items[i] = Some(s);
        }
        let s = self.items[i].as_mut().unwrap();
        let mut n = left;
        if n > s.max_size() - s.size {
            n = s.max_size() - s.size;
        }
        if n > MAX_STACK - s.size {
            n = MAX_STACK - s.size;
        }
        if n == 0 {
            return left;
        }
        left -= n;
        s.size += n;
        self.pop[i] = 5;
        left
    }

    /// `addItem(item)`: the stack's size goes down by what was taken; true if anything was.
    pub fn add_item(&mut self, item: &mut ItemStack, creative: bool) -> bool {
        if item.size == 0 {
            return false;
        }
        if is_damaged(item) {
            let slot = self.empty_slot();
            if slot >= 0 {
                self.items[slot as usize] = Some(item.copy());
                self.pop[slot as usize] = 5;
                item.size = 0;
                true
            } else if creative {
                item.size = 0;
                true
            } else {
                false
            }
        } else {
            let mut before;
            loop {
                before = item.size;
                item.size = self.add_item_stack(item);
                if !(item.size > 0 && item.size < before) {
                    break;
                }
            }
            if item.size == before && creative {
                item.size = 0;
                true
            } else {
                item.size < before
            }
        }
    }

    /// The stack in `PlayerMenu` slot `slot` (0 the crafting result, 1-4 the crafting grid, 5-8 the armor from the
    /// helmet down, 9-35 the main slots 9-35, 36-44 the hotbar).
    pub fn menu_slot(&self, slot: usize) -> Option<&ItemStack> {
        match slot {
            0..=4 => None,
            5..=8 => self.armor[3 - (slot - 5)].as_ref(),
            9..=35 => self.items[slot].as_ref(),
            36..=44 => self.items[slot - 36].as_ref(),
            _ => None,
        }
    }
}
