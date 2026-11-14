//! The strip routine (plan section 3): what a world that leaves the feature (the switch off for good, or an export for vanilla) turns its art content into.
//!
//! | Content | Becomes |
//! |---|---|
//! | Easel block / item | crafting table |
//! | Disc Lathe block / item | jukebox (a caller that rewrites blocks must give it a record-player block entity) |
//! | Custom Disc item | record 13 |
//! | Custom Painting item | the vanilla Painting item |
//! | Blank Disc item | removed |
//! | Custom painting entity | removed, a vanilla Painting item dropped in its place (the entity is A3; [`painting_drop`] is the item) |
//!
//! The functions are pure and total: any id, any stack, empty slots; nothing here touches a world. Wiring them into an export is the exporter's job.

use super::{BLANK_DISC, CUSTOM_DISC, CUSTOM_PAINTING, DISC_LATHE, EASEL, PAINTING_ITEM};
use crate::item::ItemStack;

/// The vanilla block an art block id becomes, or `None` for any other id. The metadata (a facing) is dropped by the caller: 0 in both targets.
pub fn strip_block(id: i32) -> Option<i32> {
    // (the stand-ins are the fallback table's rows: one list for the strip routine and for a client that lacks the art blocks)
    matches!(id, EASEL | DISC_LATHE).then(|| crate::fallback::stand_in_block(id)).flatten()
}

/// What happens to one stack.
#[derive(Clone, Debug)]
pub enum Stripped {
    /// Not art content: unchanged.
    Keep,
    /// Replaced by this stack (same count).
    Replace(ItemStack),
    /// Removed.
    Remove,
}

/// The fate of a stack: art blocks and items become their vanilla stand-ins (the tag is dropped, the count kept), the Blank Disc goes.
pub fn strip_stack(s: &ItemStack) -> Stripped {
    let to = |id: i32| Stripped::Replace(ItemStack::new(id, s.size, 0));
    match s.id {
        EASEL | DISC_LATHE => to(strip_block(s.id).expect("an art block")),
        CUSTOM_PAINTING | CUSTOM_DISC => to(crate::fallback::stand_in_item(s.id).expect("an art item has a fallback row")),
        BLANK_DISC => Stripped::Remove,
        _ => Stripped::Keep,
    }
}

/// Strips every stack of a slot list in place (empty slots stay empty); returns how many slots changed.
pub fn strip_slots(slots: &mut [Option<ItemStack>]) -> usize {
    let mut changed = 0;
    for slot in slots.iter_mut() {
        let Some(s) = slot.as_ref() else { continue };
        match strip_stack(s) {
            Stripped::Keep => {}
            Stripped::Replace(n) => {
                *slot = Some(n);
                changed += 1;
            }
            Stripped::Remove => {
                *slot = None;
                changed += 1;
            }
        }
    }
    changed
}

/// The item a removed custom painting entity drops.
pub fn painting_drop() -> ItemStack {
    ItemStack::new(PAINTING_ITEM, 1, 0)
}
