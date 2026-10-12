//! `CraftingManager.getResult(inventory, world)`: the tool repair of two damaged items of a kind, else the first recipe
//! (in the sorted list of [`crate::recipe_table::RECIPES`]) whose `matches` holds. Recipes whose result needs data the
//! port does not have (fireworks, dyed leather armour, map copies and upscaling) report [`NotPorted`].

use crate::item::ItemStack;
use crate::recipe_table::{RecipeKind, RECIPES};

/// A grid whose result the port cannot compute yet.
#[derive(Debug, PartialEq)]
pub struct NotPorted(pub &'static str);

/// A crafting grid (`CraftingInventory`): `width` x `height` slots, row by row.
pub struct Grid<'a> {
    pub width: usize,
    pub height: usize,
    pub items: &'a [Option<ItemStack>],
}

impl Grid<'_> {
    /// `getItem(slot)`: null past the end.
    fn slot(&self, i: usize) -> Option<&ItemStack> {
        self.items.get(i).and_then(|s| s.as_ref())
    }

    /// `getItem(x, y)`: null outside the width (a row past the height reads past the end: null too).
    fn at(&self, x: usize, y: usize) -> Option<&ItemStack> {
        if x < self.width {
            self.slot(x + y * self.width)
        } else {
            None
        }
    }

    fn size(&self) -> usize {
        self.width * self.height
    }
}

/// `Item.isDamageable()`: a max damage and no subtypes.
fn damageable(id: i32) -> bool {
    crate::item::by_id(id).is_some_and(|p| p.max_damage > 0 && !p.has_custom_data)
}

/// `ShapedRecipe.matches(inventory, x, y, mirrored)`.
fn shaped_at(g: &Grid, w: usize, h: usize, items: &[Option<(i32, i32)>], ox: usize, oy: usize, mirrored: bool) -> bool {
    for x in 0..3usize {
        for y in 0..3usize {
            let (rx, ry) = (x as isize - ox as isize, y as isize - oy as isize);
            let want = if rx >= 0 && ry >= 0 && (rx as usize) < w && (ry as usize) < h {
                let (rx, ry) = (rx as usize, ry as usize);
                if mirrored {
                    items[w - rx - 1 + ry * w]
                } else {
                    items[rx + ry * w]
                }
            } else {
                None
            };
            let have = g.at(x, y);
            match (want, have) {
                (None, None) => {}
                (Some((id, meta)), Some(s)) => {
                    if id != s.id || meta != 32767 && meta != s.metadata {
                        return false;
                    }
                }
                _ => return false,
            }
        }
    }
    true
}

/// `ShapedRecipe.matches(inventory, world)`: every offset, mirrored first.
fn shaped(g: &Grid, w: usize, h: usize, items: &[Option<(i32, i32)>]) -> bool {
    for ox in 0..=(3 - w) {
        for oy in 0..=(3 - h) {
            if shaped_at(g, w, h, items, ox, oy, true) || shaped_at(g, w, h, items, ox, oy, false) {
                return true;
            }
        }
    }
    false
}

/// `ShapelessRecipe.matches`: each item (row by row) takes the first remaining ingredient it fits.
fn shapeless(g: &Grid, items: &[(i32, i32)]) -> bool {
    let mut left: Vec<(i32, i32)> = items.to_vec();
    for y in 0..3 {
        for x in 0..3 {
            if let Some(s) = g.at(x, y) {
                match left.iter().position(|&(id, meta)| s.id == id && (meta == 32767 || s.metadata == meta)) {
                    Some(i) => {
                        left.remove(i);
                    }
                    None => return false,
                }
            }
        }
    }
    left.is_empty()
}

/// `DyeArmorRecipe.matches`: one leather armour piece and at least one dye, nothing else.
fn dye_armor(g: &Grid) -> bool {
    let mut armor = false;
    let mut dyes = 0;
    for i in 0..g.size() {
        if let Some(s) = g.slot(i) {
            if (298..=317).contains(&s.id) {
                // ArmorItem: only the CLOTH tier (298-301) dyes; a second piece fails
                if !(298..=301).contains(&s.id) || armor {
                    return false;
                }
                armor = true;
            } else if s.id == 351 {
                dyes += 1;
            } else {
                return false;
            }
        }
    }
    armor && dyes > 0
}

/// `CloneBookRecipe.matches` (map copying): one filled map and at least one empty map.
fn clone_map(g: &Grid) -> bool {
    let mut filled = false;
    let mut empty = 0;
    for i in 0..g.size() {
        if let Some(s) = g.slot(i) {
            if s.id == 358 {
                if filled {
                    return false;
                }
                filled = true;
            } else if s.id == 395 {
                empty += 1;
            } else {
                return false;
            }
        }
    }
    filled && empty > 0
}

/// `FireworksRecipe.matches` as far as deciding (the results carry explosion tags: not ported).
fn fireworks(g: &Grid) -> bool {
    let (mut paper, mut gunpowder, mut dye, mut charge, mut effect, mut shape) = (0, 0, 0, 0, 0, 0);
    for i in 0..g.size() {
        if let Some(s) = g.slot(i) {
            match s.id {
                289 => gunpowder += 1,
                402 => charge += 1,
                351 => dye += 1,
                339 => paper += 1,
                348 | 264 => effect += 1,
                385 | 288 | 371 | 397 => shape += 1,
                _ => return false,
            }
        }
    }
    let others = effect + dye + shape;
    if gunpowder > 3 || paper > 1 {
        return false;
    }
    if gunpowder >= 1 && paper == 1 && others == 0 {
        return true;
    }
    if gunpowder == 1 && paper == 0 && charge == 0 && dye > 0 && shape <= 1 {
        return true;
    }
    // fading a charge: needs the charge's Explosion tag
    if gunpowder == 0 && paper == 0 && charge == 1 && dye > 0 && dye == others {
        for i in 0..g.size() {
            if let Some(s) = g.slot(i) {
                if s.id == 402 && s.nbt.is_some() {
                    return true;
                }
            }
        }
    }
    false
}

/// `CraftingManager.getResult(inventory, world)`.
pub fn result(g: &Grid) -> Result<Option<ItemStack>, NotPorted> {
    let mut first: Option<&ItemStack> = None;
    let mut second: Option<&ItemStack> = None;
    let mut n = 0;
    for i in 0..g.size() {
        if let Some(s) = g.slot(i) {
            if n == 0 {
                first = Some(s);
            }
            if n == 1 {
                second = Some(s);
            }
            n += 1;
        }
    }
    if n == 2 {
        let (a, b) = (first.unwrap(), second.unwrap());
        if a.id == b.id && a.size == 1 && b.size == 1 && damageable(a.id) {
            let max = crate::item::by_id(a.id).unwrap().max_damage;
            let left = max - a.metadata + (max - b.metadata) + max * 5 / 100;
            let damage = (max - left).max(0);
            return Ok(Some(ItemStack::new(a.id, 1, damage)));
        }
    }
    for r in RECIPES.iter() {
        let hit = match &r.kind {
            RecipeKind::Shaped { width, height, items } => shaped(g, *width, *height, items),
            RecipeKind::Shapeless(items) => shapeless(g, items),
            RecipeKind::UpscaleMap { width, height, items } => {
                if shaped(g, *width, *height, items) {
                    return Err(NotPorted("upscaling a map (saved map data)"));
                }
                false
            }
            RecipeKind::DyeArmor => {
                if dye_armor(g) {
                    return Err(NotPorted("dyeing leather armour"));
                }
                false
            }
            RecipeKind::Fireworks => {
                if fireworks(g) {
                    return Err(NotPorted("fireworks"));
                }
                false
            }
            RecipeKind::CloneBook => {
                if clone_map(g) {
                    return Err(NotPorted("copying a map"));
                }
                false
            }
        };
        if hit {
            let (id, count, meta) = r.result;
            return Ok(Some(ItemStack::new(id, count, meta)));
        }
    }
    Ok(None)
}
