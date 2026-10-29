//! `bp_dye_wool`: any coloured wool or carpet and a dye in the crafting grid gives that colour (crafting only; placed wool is not dyed).
//!
//! 1.6.4's recipes dye only white wool (`dye + wool:0`, shapeless). The vanilla list is tried first, so this never shadows a vanilla recipe: it is
//! asked only when none matched. Wool and carpet share the colour numbering (metadata 0 white .. 15 black), the dye its own (351:0 ink sac .. 351:15
//! bone meal), so the colour of a dye is `15 - damage` (ink sac gives black, bone meal white), as `DyeItem.COLORS` and the sheep use it.

use crate::item::ItemStack;
use mc_backports::{Backports, Feature};

const WOOL: i32 = 35;
const CARPET: i32 = 171;
const DYE: i32 = 351;

/// The result of the grid: exactly one wool or carpet and one dye (nothing else, any slots), of another colour than the cloth already has.
pub fn dye_wool(b: Backports, grid: &[Option<ItemStack>]) -> Option<ItemStack> {
    if !b.is(Feature::DyeWool) {
        return None;
    }
    let mut cloth: Option<&ItemStack> = None;
    let mut dye: Option<&ItemStack> = None;
    for s in grid.iter().flatten() {
        match s.id {
            WOOL | CARPET if cloth.is_none() => cloth = Some(s),
            DYE if dye.is_none() => dye = Some(s),
            _ => return None,
        }
    }
    let (cloth, dye) = (cloth?, dye?);
    if !(0..=15).contains(&dye.metadata) {
        return None;
    }
    let colour = 15 - dye.metadata;
    // (a cloth of that colour already: a craft that only wastes the dye gives nothing)
    if cloth.metadata & 15 == colour {
        return None;
    }
    Some(ItemStack::new(cloth.id, 1, colour))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(id: i32, meta: i32) -> Option<ItemStack> {
        Some(ItemStack::new(id, 1, meta))
    }

    /// `dye_wool` as (id, size, damage).
    fn dw(b: Backports, grid: &[Option<ItemStack>]) -> Option<(i32, i32, i32)> {
        dye_wool(b, grid).map(|s| (s.id, s.size, s.metadata))
    }

    #[test]
    fn a_dye_recolours_any_wool_or_carpet() {
        let on = Backports::all();
        // red wool (14) + lime dye (351:10, colour 5) = lime wool
        assert_eq!(dw(on, &[st(35, 14), st(351, 10)]), Some((35, 1, 5)));
        // ink sac gives black, bone meal white; slot order and empty slots do not matter
        assert_eq!(dw(on, &[None, st(351, 0), None, st(35, 3)]), Some((35, 1, 15)));
        assert_eq!(dw(on, &[st(351, 15), st(35, 3)]), Some((35, 1, 0)));
        // a carpet keeps being a carpet
        assert_eq!(dw(on, &[st(171, 4), st(351, 1)]), Some((171, 1, 14)));
    }

    #[test]
    fn nothing_else_gives_a_result() {
        let on = Backports::all();
        assert_eq!(dw(on, &[st(35, 14)]), None, "no dye");
        assert_eq!(dw(on, &[st(351, 1)]), None, "no cloth");
        assert_eq!(dw(on, &[st(35, 14), st(351, 10), st(351, 4)]), None, "two dyes");
        assert_eq!(dw(on, &[st(35, 14), st(35, 1), st(351, 4)]), None, "two cloths");
        assert_eq!(dw(on, &[st(35, 14), st(351, 10), st(1, 0)]), None, "something else");
        assert_eq!(dw(on, &[st(35, 14), st(351, 1)]), None, "already that colour (red dye is 351:1, colour 14)");
        assert_eq!(dw(Backports::none(), &[st(35, 14), st(351, 10)]), None, "the switch is off");
        assert_eq!(dw(Backports::none().with(Feature::Sponge, true), &[st(35, 14), st(351, 10)]), None, "another switch");
    }
}
