//! `CraftingManager.getResult(inventory, world)`: the tool repair of two damaged items of a kind, else the first recipe
//! (in the sorted list of [`crate::recipe_table::RECIPES`]) whose `matches` holds. The specials (`DyeArmorRecipe`,
//! `FireworksRecipe`, `CloneBookRecipe`, `UpscaleMapRecipe`) are ported whole; the last one asks the world for the map's data.

use crate::item::ItemStack;
use crate::recipe_table::{RecipeKind, RECIPES};

/// The world's saved map data, for `UpscaleMapRecipe.matches` (`FilledMapItem.getSavedMapData(stack, world)`).
pub trait MapAccess {
    /// `getSavedMapData(stack, world)` of a map in the grid: the scale of the data of `map_<damage>`. The server makes a map
    /// that has no data (and changes the stack's damage); a world without it (a multiplayer client) has none.
    fn saved_map_scale(&mut self, stack: &mut ItemStack) -> Option<i8>;

    /// The backports of the world (`bp_dye_wool`); a loose grid or a test's stand-in has none.
    fn backports(&self) -> mc_backports::Backports {
        mc_backports::Backports::none()
    }
}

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
pub(crate) fn shaped(g: &Grid, w: usize, h: usize, items: &[Option<(i32, i32)>]) -> bool {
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
pub(crate) fn shapeless(g: &Grid, items: &[(i32, i32)]) -> bool {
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

/// `SheepEntity.DYE_COLORS`.
const DYE_COLORS: [[f32; 3]; 16] = [
    [1.0, 1.0, 1.0],
    [0.85, 0.5, 0.2],
    [0.7, 0.3, 0.85],
    [0.4, 0.6, 0.85],
    [0.9, 0.9, 0.2],
    [0.5, 0.8, 0.1],
    [0.95, 0.5, 0.65],
    [0.3, 0.3, 0.3],
    [0.6, 0.6, 0.6],
    [0.3, 0.5, 0.6],
    [0.5, 0.25, 0.7],
    [0.2, 0.3, 0.7],
    [0.4, 0.3, 0.2],
    [0.4, 0.5, 0.2],
    [0.6, 0.2, 0.2],
    [0.1, 0.1, 0.1],
];

/// `DyeItem.COLORS`.
const DYE_ITEM_COLORS: [i32; 16] = [
    1973019, 11743532, 3887386, 5320730, 2437522, 8073150, 2651799, 11250603, 4408131, 14188952, 4312372, 14602026, 6719955,
    12801229, 15435844, 15790320,
];

const ARMOR_FIRST: i32 = 298;
const ARMOR_LAST: i32 = 317;
const CLOTH_LAST: i32 = 301;
const DYE: i32 = 351;
const FILLED_MAP: i32 = 358;
const EMPTY_MAP: i32 = 395;
const FIREWORKS: i32 = 401;
const CARROT_ON_A_STICK: i32 = 398;
const FIREWORKS_CHARGE: i32 = 402;

/// `DyeArmorRecipe.matches`: one leather armour piece and at least one dye, nothing else.
fn dye_armor(g: &Grid) -> bool {
    let mut armor = false;
    let mut dyes = 0;
    for i in 0..g.size() {
        if let Some(s) = g.slot(i) {
            if (ARMOR_FIRST..=ARMOR_LAST).contains(&s.id) {
                // ArmorItem: only the CLOTH tier dyes; a second piece fails
                if s.id > CLOTH_LAST || armor {
                    return false;
                }
                armor = true;
            } else if s.id == DYE {
                dyes += 1;
            } else {
                return false;
            }
        }
    }
    armor && dyes > 0
}

/// `ArmorItem.hasColor(stack)` of a leather piece.
fn armor_has_color(s: &ItemStack) -> bool {
    s.nbt.as_ref().and_then(|n| n.get_compound("display")).is_some_and(|d| d.contains("color"))
}

/// `ArmorItem.getColor(stack)` of a leather piece.
fn armor_color(s: &ItemStack) -> i32 {
    match s.nbt.as_ref().and_then(|n| n.get_compound("display")) {
        Some(d) if d.contains("color") => d.get_int("color").expect("ClassCastException: a leather colour that is no int"),
        _ => 10511680,
    }
}

/// `ArmorItem.setColor(stack, color)`: the tag and its `display` made when missing.
fn armor_set_color(s: &mut ItemStack, color: i32) {
    use crate::nbt::{Nbt, NbtCompound};
    let tag = s.nbt.get_or_insert_with(NbtCompound::new);
    if !tag.contains("display") {
        tag.put("display", Nbt::Compound(NbtCompound::new()));
    }
    tag.get_compound_mut("display").expect("display").put("color", Nbt::Int(color));
}

/// `DyeArmorRecipe.getResult(inventory)`.
fn dye_armor_result(g: &Grid) -> Option<ItemStack> {
    let mut result: Option<ItemStack> = None;
    let mut sums = [0i32; 3];
    let mut max_sum = 0i32;
    let mut count = 0i32;
    let mut armor = false;
    for i in 0..g.size() {
        let Some(s) = g.slot(i) else { continue };
        if (ARMOR_FIRST..=ARMOR_LAST).contains(&s.id) {
            armor = true;
            if s.id > CLOTH_LAST || result.is_some() {
                return None;
            }
            let mut r = s.copy();
            r.size = 1;
            if armor_has_color(s) {
                let c = armor_color(&r);
                let (rr, gg, bb) = ((c >> 16 & 0xFF) as f32 / 255.0f32, (c >> 8 & 0xFF) as f32 / 255.0f32, (c & 0xFF) as f32 / 255.0f32);
                max_sum = (max_sum as f32 + rr.max(gg.max(bb)) * 255.0f32) as i32;
                sums[0] = (sums[0] as f32 + rr * 255.0f32) as i32;
                sums[1] = (sums[1] as f32 + gg * 255.0f32) as i32;
                sums[2] = (sums[2] as f32 + bb * 255.0f32) as i32;
                count += 1;
            }
            result = Some(r);
        } else {
            if s.id != DYE {
                return None;
            }
            let d = &DYE_COLORS[(!s.metadata & 15) as usize];
            let (r, gg, b) = ((d[0] * 255.0f32) as i32, (d[1] * 255.0f32) as i32, (d[2] * 255.0f32) as i32);
            max_sum += r.max(gg.max(b));
            sums[0] += r;
            sums[1] += gg;
            sums[2] += b;
            count += 1;
        }
    }
    if !armor {
        return None;
    }
    let (mut r, mut gg, mut b) = (sums[0] / count, sums[1] / count, sums[2] / count);
    let avg = max_sum as f32 / count as f32;
    let top = r.max(gg.max(b)) as f32;
    r = (r as f32 * avg / top) as i32;
    gg = (gg as f32 * avg / top) as i32;
    b = (b as f32 * avg / top) as i32;
    let mut c = r;
    c = (c << 8).wrapping_add(gg);
    c = (c << 8).wrapping_add(b);
    let mut out = result?;
    armor_set_color(&mut out, c);
    Some(out)
}

/// `CloneBookRecipe.matches` (map copying): one filled map and at least one empty map.
fn clone_map(g: &Grid) -> bool {
    let mut filled = false;
    let mut empty = 0;
    for i in 0..g.size() {
        if let Some(s) = g.slot(i) {
            if s.id == FILLED_MAP {
                if filled {
                    return false;
                }
                filled = true;
            } else if s.id == EMPTY_MAP {
                empty += 1;
            } else {
                return false;
            }
        }
    }
    filled && empty > 0
}

/// `CloneBookRecipe.getResult(inventory)`: the empty maps and one more, with the original's data id and name.
fn clone_map_result(g: &Grid) -> Option<ItemStack> {
    let mut empty = 0;
    let mut filled: Option<&ItemStack> = None;
    for i in 0..g.size() {
        if let Some(s) = g.slot(i) {
            if s.id == FILLED_MAP {
                if filled.is_some() {
                    return None;
                }
                filled = Some(s);
            } else {
                if s.id != EMPTY_MAP {
                    return None;
                }
                empty += 1;
            }
        }
    }
    let f = filled?;
    if empty < 1 {
        return None;
    }
    let mut r = ItemStack::new(FILLED_MAP, empty + 1, f.metadata);
    if let Some(name) = crate::anvil::custom_hover_name(f) {
        crate::anvil::set_name(&mut r, &name);
    }
    Some(r)
}

/// `DyeItem.COLORS[meta]`: an index past 15 (or below 0) is an `ArrayIndexOutOfBoundsException` in the original, thrown inside
/// `FireworksRecipe.matches` while a client packet sets the crafting grid (a creative client can send any positive damage). The
/// panic is the exception: `ConnectionListener.tick` logs "Failed to handle packet" and kicks the sender ("Internal server error"),
/// a memory (integrated) connection crashes the server (`crash.rs`); oracle_fwdye / oracle_fwdyef compare the kick.
fn firework_color(meta: i32) -> i32 {
    *usize::try_from(meta).ok().and_then(|i| DYE_ITEM_COLORS.get(i)).unwrap_or_else(|| panic!("java.lang.ArrayIndexOutOfBoundsException: {meta}"))
}

/// `FireworksRecipe.matches(inventory, world)`: the result it leaves in `this.result` when it holds.
fn fireworks(g: &Grid) -> Option<ItemStack> {
    use crate::nbt::{Nbt, NbtCompound, NbtList};
    let (mut paper, mut gunpowder, mut dye, mut charge, mut effect, mut shape) = (0, 0, 0, 0, 0, 0);
    for i in 0..g.size() {
        if let Some(s) = g.slot(i) {
            match s.id {
                289 => gunpowder += 1,
                FIREWORKS_CHARGE => charge += 1,
                DYE => dye += 1,
                339 => paper += 1,
                348 | 264 => effect += 1,
                385 | 288 | 371 | 397 => shape += 1,
                _ => return None,
            }
        }
    }
    let others = effect + dye + shape;
    if gunpowder > 3 || paper > 1 {
        return None;
    }
    if gunpowder >= 1 && paper == 1 && others == 0 {
        let mut result = ItemStack::new(FIREWORKS, 1, 0);
        if charge > 0 {
            let mut root = NbtCompound::new();
            let mut fw = NbtCompound::new();
            let mut list = NbtList::new();
            for i in 0..g.size() {
                if let Some(s) = g.slot(i) {
                    if s.id == FIREWORKS_CHARGE {
                        if let Some(e) = s.nbt.as_ref().and_then(|n| n.get_compound("Explosion")) {
                            // (the very compound, named "Explosion" as a child tag is; the model names only the roots)
                            let mut e = e.clone();
                            e.name = mc_jvm::JString::from("Explosion");
                            list.add(Nbt::Compound(e));
                        }
                    }
                }
            }
            fw.put("Explosions", Nbt::List(list));
            fw.put("Flight", Nbt::Byte(gunpowder as i8));
            root.put("Fireworks", Nbt::Compound(fw));
            result.nbt = Some(root);
        }
        return Some(result);
    }
    if gunpowder == 1 && paper == 0 && charge == 0 && dye > 0 && shape <= 1 {
        let mut result = ItemStack::new(FIREWORKS_CHARGE, 1, 0);
        let mut root = NbtCompound::new();
        let mut ex = NbtCompound::new();
        let mut kind = 0i8;
        let mut colors: Vec<i32> = Vec::new();
        for i in 0..g.size() {
            if let Some(s) = g.slot(i) {
                match s.id {
                    DYE => colors.push(firework_color(s.metadata)),
                    348 => ex.put("Flicker", Nbt::Byte(1)),
                    264 => ex.put("Trail", Nbt::Byte(1)),
                    385 => kind = 1,
                    288 => kind = 4,
                    371 => kind = 2,
                    397 => kind = 3,
                    _ => {}
                }
            }
        }
        ex.put("Colors", Nbt::IntArray(colors));
        ex.put("Type", Nbt::Byte(kind));
        root.put("Explosion", Nbt::Compound(ex));
        result.nbt = Some(root);
        return Some(result);
    }
    if gunpowder == 0 && paper == 0 && charge == 1 && dye > 0 && dye == others {
        let mut colors: Vec<i32> = Vec::new();
        let mut result: Option<ItemStack> = None;
        for i in 0..g.size() {
            if let Some(s) = g.slot(i) {
                if s.id == DYE {
                    colors.push(firework_color(s.metadata));
                } else if s.id == FIREWORKS_CHARGE {
                    let mut r = s.copy();
                    r.size = 1;
                    result = Some(r);
                }
            }
        }
        let mut r = result?;
        r.nbt.as_ref()?;
        // getCompound("Explosion") of a tag without one is a fresh compound that is not attached: the colours are lost
        if let Some(e) = r.nbt.as_mut().and_then(|n| n.get_compound_mut("Explosion")) {
            e.put("FadeColors", Nbt::IntArray(colors));
        }
        return Some(r);
    }
    None
}

/// `UpscaleMapRecipe.getResult(inventory)`.
fn upscale_map_result(g: &Grid) -> ItemStack {
    use crate::nbt::{Nbt, NbtCompound};
    let src = (0..g.size()).filter_map(|i| g.slot(i)).find(|s| s.id == FILLED_MAP).expect("the filled map");
    let mut r = src.copy();
    r.size = 1;
    r.nbt.get_or_insert_with(NbtCompound::new).put("map_is_scaling", Nbt::Byte(1));
    r
}

/// `CraftingManager.getResult(inventory, world)` of a loose grid: no world (the sheep's dye mixing and the like).
pub fn result(g: &Grid) -> Option<ItemStack> {
    let mut items = g.items.to_vec();
    result_in_with(g.width, g.height, &mut items, None, None)
}

/// A loose grid under the given world's own backports (`World.backports`), not the process-wide set (the sheep's dye mixing,
/// `animal_make_child`: a single-player or multi-world process has one set per world).
pub fn result_with(g: &Grid, backports: mc_backports::Backports) -> Option<ItemStack> {
    let mut items = g.items.to_vec();
    result_in_with(g.width, g.height, &mut items, None, Some(backports))
}

/// `CraftingManager.getResult(inventory, world)`. `maps` is the world's map data (`None`: a world that has none, so a map
/// is never upscaled); the grid is mutable because `getSavedMapData` changes the damage of a map without data.
pub fn result_in(width: usize, height: usize, items: &mut [Option<ItemStack>], maps: Option<&mut dyn MapAccess>) -> Option<ItemStack> {
    result_in_with(width, height, items, maps, None)
}

/// [`result_in`] with the loose grid's backports given (`None`: the process-wide set, for a grid with no world).
fn result_in_with(width: usize, height: usize, items: &mut [Option<ItemStack>], mut maps: Option<&mut dyn MapAccess>, loose: Option<mc_backports::Backports>) -> Option<ItemStack> {
    let mut first: Option<&ItemStack> = None;
    let mut second: Option<&ItemStack> = None;
    let mut n = 0;
    let g = Grid { width, height, items: &*items };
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
            return Some(ItemStack::new(a.id, 1, damage));
        }
    }
    for r in RECIPES.iter() {
        let g = Grid { width, height, items: &*items };
        let hit = match &r.kind {
            RecipeKind::Shaped { width, height, items } => shaped(&g, *width, *height, items),
            RecipeKind::Shapeless(items) => shapeless(&g, items),
            RecipeKind::UpscaleMap { width: w, height: h, items: it } => {
                if !shaped(&g, *w, *h, it) {
                    false
                } else {
                    // the first filled map of the grid
                    let idx = (0..g.size()).find(|&i| g.slot(i).is_some_and(|s| s.id == FILLED_MAP));
                    let scale = match (idx, maps.as_deref_mut()) {
                        (Some(i), Some(m)) => m.saved_map_scale(items[i].as_mut().expect("the map")),
                        _ => None,
                    };
                    if scale.is_some_and(|s| s < 4) {
                        let g = Grid { width, height, items: &*items };
                        return Some(upscale_map_result(&g));
                    }
                    false
                }
            }
            RecipeKind::DyeArmor => {
                if dye_armor(&g) {
                    return dye_armor_result(&g);
                }
                false
            }
            RecipeKind::Fireworks => {
                if let Some(r) = fireworks(&g) {
                    return Some(r);
                }
                false
            }
            RecipeKind::CloneBook => {
                if clone_map(&g) {
                    return clone_map_result(&g);
                }
                false
            }
        };
        if hit {
            let (id, count, meta) = r.result;
            let mut out = ItemStack::new(id, count, meta);
            // ShapedRecipe.getResult(inventory) of a recipe with `setCopyNbt()` (only the carrot on a stick, CraftingManager:112):
            // the tag of the LAST grid stack that has one (slot order) goes onto the result
            if id == CARROT_ON_A_STICK && matches!(r.kind, RecipeKind::Shaped { .. }) {
                let g = Grid { width, height, items: &*items };
                for i in 0..g.size() {
                    if let Some(tag) = g.slot(i).and_then(|s| s.nbt.as_ref()) {
                        out.nbt = Some(tag.clone());
                    }
                }
            }
            return Some(out);
        }
    }
    // the backports' recipes come after every vanilla one (`bp_dye_wool`): a world's own set, else (the client's menu has no world) the one its server announced
    let backports = match maps.as_deref() {
        Some(m) => m.backports(),
        None => loose.unwrap_or_else(crate::bp_ext::render::current),
    };
    // (the backport blocks' recipes, `bp_ext::blocks::RECIPES`, then the re-dye)
    let g = Grid { width, height, items: &*items };
    if let Some(r) = crate::bp_ext::blocks::craft(backports, &g) {
        return Some(r);
    }
    // (CUSTOM-ART: the Easel, the Disc Lathe and the Blank Disc while `ca_enabled` is on)
    if let Some(r) = crate::custom_art::craft(&g) {
        return Some(r);
    }
    // (SPAWN-SONAR: the Sonar while `sonar` is on)
    if let Some(r) = crate::sonar::craft(&g) {
        return Some(r);
    }
    crate::bp_ext::recipes::dye_wool(backports, items)
}
