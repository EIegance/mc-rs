//! Items in the GUI: `ItemRenderer.renderGuiItem` / `renderGuiItemWithEnchantmentGlint` / `renderGuiItemDecoration`,
//! `BlockRenderer.renderAsItem` (the 3D blocks: the six `tesselate*Face` functions with their UV rotations, stairs,
//! fences, walls, gates, cactus, the dragon egg, the anvil, the beacon), the chest model
//! (`ChestModel` / `ModelPart` / `Box` / `Polygon`, as `BlockEntityItemRenderer` draws it) and `Lighting`.
//!
//! What the original computes from its registries (sprite names, tints, tooltips, item-render bounds) comes from
//! `item_gui_table.rs`, generated from the original client.jar. Sprites are bound one texture each (the original
//! stitches an atlas; with nearest filtering the sampled texels are the same), animated sprites show their first
//! frame (the original animates water, lava, fire, portals and the compass / clock needles).

use crate::entity_sink::mx;
use crate::item_gui_table::{BlockGui, ItemGui, BEACON_SPRITES, BLOCKS, ITEMS};
use crate::lang::Lang;
use crate::Ctx;
use mc_core::item::ItemStack;
use mc_core::nbt::Nbt;
use render_gl::gl;
use std::collections::HashMap;
use std::sync::OnceLock;

type Key = (i32, i32, Option<(i32, i32)>);

fn item_index() -> &'static HashMap<Key, usize> {
    static INDEX: OnceLock<HashMap<Key, usize>> = OnceLock::new();
    INDEX.get_or_init(|| ITEMS.iter().enumerate().map(|(i, g)| ((g.id, g.meta, g.ench), i)).collect())
}

fn block_index() -> &'static HashMap<(i32, i32), usize> {
    static INDEX: OnceLock<HashMap<(i32, i32), usize>> = OnceLock::new();
    INDEX.get_or_init(|| BLOCKS.iter().enumerate().map(|(i, b)| ((b.id, b.meta), i)).collect())
}

/// The one stored enchantment of an enchanted book (`StoredEnchantments`), as the table keys books.
pub fn book_enchantment(stack: &ItemStack) -> Option<(i32, i32)> {
    if stack.id != mc_core::item::ENCHANTED_BOOK {
        return None;
    }
    let list = stack.nbt.as_ref()?.get_list("StoredEnchantments")?;
    if list.elements.len() != 1 {
        return None;
    }
    let Nbt::Compound(c) = &list.elements[0] else { return None };
    let short = |k: &str| match c.get(k) {
        Some(Nbt::Short(v)) => Some(*v as i32),
        _ => None,
    };
    Some((short("id")?, short("lvl")?))
}

/// An enchanted book with one stored enchantment (`EnchantedBookItem.addEnchantment` on a new book).
pub fn enchanted_book(id: i32, level: i32) -> ItemStack {
    let mut e = mc_core::nbt::NbtCompound::new();
    e.put("id", Nbt::Short(id as i16));
    e.put("lvl", Nbt::Short(level as i16));
    let mut list = mc_core::nbt::NbtList::new();
    list.add(Nbt::Compound(e));
    let mut tag = mc_core::nbt::NbtCompound::new();
    tag.put("StoredEnchantments", Nbt::List(list));
    let mut s = ItemStack::new(mc_core::item::ENCHANTED_BOOK, 1, 0);
    s.nbt = Some(tag);
    s
}

/// A table entry as a stack of one (`new ItemStack(id, 1, meta)`).
pub fn stack_of(e: &crate::item_gui_table::Entry) -> ItemStack {
    match e.2 {
        Some((id, lvl)) => enchanted_book(id, lvl),
        None => ItemStack::new(e.0, 1, e.1),
    }
}

/// `ItemStack.hasEnchantmentGlint()` = `Item.hasEnchantmentGlint(stack)`: the default is `stack.hasEnchantments()` (an
/// `ench` tag); an enchanted book, an experience bottle, a golden apple (metadata > 0), a nether star, a potion (with
/// effects) and a written book override it (the table's `glint` holds those, by metadata).
pub fn has_enchantment_glint(stack: &ItemStack) -> bool {
    match stack.id {
        // EnchantedBookItem, ExperienceBottleItem, GoldenAppleItem, NetherStarItem, PotionItem, WrittenBookItem
        403 | 384 | 322 | 399 | 373 | 387 => gui(stack).is_some_and(|g| g.glint),
        _ => stack.nbt.as_ref().is_some_and(|n| n.contains("ench")),
    }
}

/// The GUI data of a stack: the exact entry, else the item at metadata 0 (stacks the table has never seen).
pub fn gui(stack: &ItemStack) -> Option<&'static ItemGui> {
    // a Custom Disc looks as its tag says (LATHE-COLORS)
    if stack.id == mc_core::custom_art::CUSTOM_DISC {
        return Some(crate::custom_art_blocks::disc_gui(stack));
    }
    // a potion's name, tooltip, colour and glint follow from its damage value, whatever a brewing stand made of it
    if stack.id == 373 {
        return Some(crate::potion_gui::of(stack));
    }
    // (the backports' own items: the wet sponge and the books of Luck of the Sea and Lure)
    if stack.id == 19 || stack.id == 3 || stack.id == mc_core::item::ENCHANTED_BOOK || mc_core::bp_ext::blocks::in_range(stack.id) || mc_core::custom_art::is_reserved(stack.id) || mc_core::sonar::is_block(stack.id) {
        if let Some(g) = crate::backport::extra_gui(stack.id, stack.metadata, book_enchantment(stack)) {
            return Some(g);
        }
    }
    let idx = item_index();
    idx.get(&(stack.id, stack.metadata, book_enchantment(stack)))
        .or_else(|| idx.get(&(stack.id, stack.metadata, None)))
        .or_else(|| idx.get(&(stack.id, 0, None)))
        .map(|&i| &ITEMS[i])
        // (FALLBACKS F4: an item id this build does not register is the unknown item)
        .or_else(|| crate::fallback_look::item_gui(stack.id))
}

/// `Item.getColorTint(stack, pass)`: the table's tint, except the two items that read their NBT: `ArmorItem` (leather, layer 0 = `display.color`,
/// else 10511680; layer 1 white) and `FireworksChargeItem` (layer 1 = the average of `Explosion.Colors`, 9079434 without).
pub fn color_tint(stack: &ItemStack, pass: usize) -> i32 {
    let table = || gui(stack).map_or(0xFFFFFF, |g| g.tint[pass]);
    match stack.id {
        // the four leather pieces (`ArmorItem.Tier.CLOTH`)
        298..=301 => {
            if pass > 0 {
                return 0xFFFFFF;
            }
            let c = stack.nbt.as_ref().and_then(|n| n.get_compound("display")).and_then(|d| if d.contains("color") { d.get_int("color") } else { None }).unwrap_or(10511680);
            if c < 0 { 0xFFFFFF } else { c }
        }
        402 if pass == 1 => match explosion_int_array(stack, "Colors") {
            None => 9079434,
            Some(v) if v.len() == 1 => v[0],
            Some(v) if v.is_empty() => 0, // (the original divides by the length 0: an ArithmeticException; an empty array is not craftable)
            Some(v) => {
                let n = v.len() as i32;
                let (mut r, mut g, mut b) = (0, 0, 0);
                for c in &v {
                    r += (c & 0xFF0000) >> 16;
                    g += (c & 0xFF00) >> 8;
                    b += c & 0xFF;
                }
                (r / n) << 16 | (g / n) << 8 | (b / n)
            }
        },
        _ => table(),
    }
}

/// `FireworksChargeItem.getExplosionNbt(stack, name)` as an int array.
fn explosion_int_array(stack: &ItemStack, name: &str) -> Option<Vec<i32>> {
    match stack.nbt.as_ref()?.get_compound("Explosion")?.get(name) {
        Some(Nbt::IntArray(v)) => Some(v.clone()),
        _ => None,
    }
}

pub fn block_gui(id: i32, meta: i32) -> Option<&'static BlockGui> {
    // (`bp_mushroom_silk`: the cap (14) and stem (15) items of a huge mushroom draw as their placed block, skin on every side)
    if matches!(id, 99 | 100) && matches!(meta, 14 | 15) && mc_core::bp_ext::mushroom::subtypes() {
        return Some(&crate::backport::MUSHROOM_GUI[((id - 99) * 2 + (meta - 14)) as usize]);
    }
    if id == 19 || id == 3 || mc_core::bp_ext::blocks::in_range(id) || mc_core::custom_art::is_reserved(id) || mc_core::sonar::is_block(id) {
        if let Some(g) = crate::backport::extra_block_gui(id, meta) {
            return Some(g);
        }
    }
    let idx = block_index();
    idx.get(&(id, meta)).or_else(|| idx.get(&(id, 0))).map(|&i| &BLOCKS[i]).or_else(|| crate::fallback_look::block_gui(id))
}

/// Resolves the table's translation markers (U+E000 key U+E001, the captured format arguments each between U+E002
/// and U+E003, U+E004; see tools/itemgui/ItemGuiDump.java) with the user's language: `I18n.translate(key)` or
/// `I18n.translate(key, args)` as the original called it.
pub fn resolve(text: &str, lang: &Lang) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    resolve_until(&chars, &mut i, None, lang)
}

fn resolve_until(c: &[char], i: &mut usize, stop: Option<char>, lang: &Lang) -> String {
    let mut out = String::new();
    while *i < c.len() {
        let ch = c[*i];
        if Some(ch) == stop {
            break;
        }
        *i += 1;
        if ch != '\u{e000}' {
            out.push(ch);
            continue;
        }
        let mut key = String::new();
        while *i < c.len() && c[*i] != '\u{e001}' {
            key.push(c[*i]);
            *i += 1;
        }
        *i += 1;
        let mut args = Vec::new();
        while *i < c.len() && c[*i] == '\u{e002}' {
            *i += 1;
            args.push(resolve_until(c, i, Some('\u{e003}'), lang));
            *i += 1;
        }
        *i += 1; // U+E004
        let unformatted = args.iter().enumerate().all(|(n, a)| *a == format!("%{}$s", n + 1));
        if args.is_empty() || unformatted {
            // translate(key) of a value with arguments: the value itself (with %d / %f read as %s)
            out.push_str(&java_format_value(&lang.translate(&key)));
        } else {
            let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
            out.push_str(&lang.translate_format(&key, &refs));
        }
    }
    out
}

/// `Language` loads each value with `%(\d+\$)?[\d\.]*[df]` replaced by `%$1s`.
fn java_format_value(v: &str) -> String {
    let c: Vec<char> = v.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        if c[i] == '%' {
            let ds = i + 1;
            let mut j = ds;
            while j < c.len() && c[j].is_ascii_digit() {
                j += 1;
            }
            let pos: Option<String> = (j < c.len() && c[j] == '$' && j > ds).then(|| c[ds..=j].iter().collect());
            let mut k = if pos.is_some() { j + 1 } else { ds };
            while k < c.len() && (c[k].is_ascii_digit() || c[k] == '.') {
                k += 1;
            }
            if k < c.len() && (c[k] == 'd' || c[k] == 'f') {
                out.push('%');
                out.push_str(pos.as_deref().unwrap_or(""));
                out.push('s');
                i = k + 1;
                continue;
            }
        }
        out.push(c[i]);
        i += 1;
    }
    out
}

/// `SkullItem.getName(stack)` of a player head (damage 3) with an owner: `I18n.translate("item.skull.player.name", owner)`; None for any
/// other stack (the table's name applies).
pub fn skull_owner_name(stack: &ItemStack, lang: &Lang) -> Option<String> {
    if stack.id != 397 || stack.metadata != 3 {
        return None;
    }
    match stack.nbt.as_ref().and_then(|t| t.get("SkullOwner")) {
        None => None,
        Some(Nbt::String(o)) => Some(lang.translate_format("item.skull.player.name", &[&o.to_string()])),
        // (the modern compound form names the player in `Name`; the original throws on anything but a string, the client shows the
        // head unnamed instead)
        Some(Nbt::Compound(c)) => match c.get("Name") {
            Some(Nbt::String(o)) => Some(lang.translate_format("item.skull.player.name", &[&o.to_string()])),
            _ => None,
        },
        Some(_) => None,
    }
}

/// `WrittenBookItem.getName(stack)`: the book's `title` (a string tag); None for any other stack, or a book without a title
/// (the table's name applies).
pub fn written_book_title(stack: &ItemStack) -> Option<String> {
    if stack.id != 387 {
        return None;
    }
    match stack.nbt.as_ref().and_then(|t| t.get("title")) {
        None => None,
        Some(Nbt::String(t)) => Some(t.to_string()),
        // (the original throws on a title that is no string; the table's name applies here)
        Some(_) => None,
    }
}

/// `WrittenBookItem.addHoverText`: "by <author>" in gray (`Formatting.GRAY`) when the book has an `author` string.
pub fn written_book_author_line(stack: &ItemStack, lang: &Lang) -> Option<String> {
    if stack.id != 387 {
        return None;
    }
    match stack.nbt.as_ref().and_then(|t| t.get("author")) {
        None => None,
        Some(Nbt::String(a)) => Some(format!("\u{a7}7{}", lang.translate_format("book.byAuthor", &[&a.to_string()]))),
        Some(_) => None,
    }
}

/// `getHoverName()`.
pub fn hover_name(stack: &ItemStack, lang: &Lang) -> String {
    // a name set on an anvil (`display.Name`)
    if let Some(name) = mc_core::anvil::custom_hover_name(stack) {
        return name;
    }
    if let Some(name) = skull_owner_name(stack, lang) {
        return name;
    }
    if let Some(name) = written_book_title(stack) {
        return name;
    }
    // (DISC-NAME: a Custom Disc is named after its track)
    if let Some(name) = mc_core::custom_art::tag::item_name(stack) {
        return name;
    }
    gui(stack).map_or_else(|| format!("item.{}", stack.id), |g| resolve(g.tooltip[0], lang))
}

/// `ItemStack.getTooltip(player, advanced)`.
pub fn tooltip(stack: &ItemStack, advanced: bool, lang: &Lang) -> Vec<String> {
    let mut lines: Vec<String> = match gui(stack) {
        Some(g) => g.tooltip.iter().map(|s| resolve(s, lang)).collect(),
        None => vec![hover_name(stack, lang)],
    };
    // (the first line is `getHoverName()`: a player head with an owner is "<owner>'s Head")
    if let Some(name) = skull_owner_name(stack, lang) {
        lines[0] = name;
    }
    // (a written book is named after its title; its `addHoverText` line follows the name, before the enchantments)
    if let Some(name) = written_book_title(stack) {
        lines[0] = name;
    }
    // (DISC-NAME)
    if let Some(name) = mc_core::custom_art::tag::item_name(stack) {
        lines[0] = name;
    }
    if let Some(line) = written_book_author_line(stack, lang) {
        lines.insert(1, line);
    }
    // `EnchantedBookItem.addHoverText`: every stored enchantment (the table has the books with exactly one)
    if stack.id == mc_core::item::ENCHANTED_BOOK && book_enchantment(stack).is_none() {
        for (i, l) in enchantment_lines_of(stack, lang, "StoredEnchantments").into_iter().enumerate() {
            lines.insert(1 + i, l);
        }
    }
    // `FireworksItem` / `FireworksChargeItem.addHoverText` (a stack with a tag): right after the name
    for (i, l) in firework_lines(stack, lang).into_iter().enumerate() {
        lines.insert(1 + i, l);
    }
    // the enchantments, the colour line and the Lore (`display.Lore`: dark purple italics): after the item's own hover text (none for an
    // enchantable item), before the attribute modifiers' blank line (`ItemStack.getTooltip` adds the modifiers last)
    let mut tail = enchantment_lines(stack, lang);
    let display = stack.nbt.as_ref().and_then(|t| t.get_compound("display"));
    // `display.color`: "Dyed" in italics (advanced: the hex value)
    if let Some(color) = display.filter(|d| d.contains("color")).map(|d| d.get_int("color").unwrap_or(0)) {
        if advanced {
            tail.push(format!("Color: #{:X}", color));
        } else {
            tail.push(format!("\u{a7}o{}", lang.translate("item.dyed")));
        }
    }
    if let Some(lore) = display.and_then(|d| d.get_list("Lore")) {
        for e in &lore.elements {
            if let mc_core::nbt::Nbt::String(text) = e {
                tail.push(format!("\u{a7}5\u{a7}o{text}"));
            }
        }
    }
    if !tail.is_empty() {
        let at = lines.iter().skip(1).position(|l| l.is_empty()).map_or(lines.len(), |p| p + 1);
        lines.splice(at..at, tail);
    }
    // a custom name is shown in italics (`ITALIC + name + RESET`: the advanced " (#id)" suffix is plain)
    let custom_name = mc_core::anvil::custom_hover_name(stack);
    if let Some(name) = &custom_name {
        lines[0] = format!("\u{a7}o{name}\u{a7}r");
    } else if !advanced && stack.id == mc_core::world::maps::FILLED_MAP {
        // a filled map: "Map #<id>"
        lines[0] = format!("{} #{}", lines[0], stack.metadata);
    }
    // CUSTOM-ART: the title, author and size / length of a Custom Painting or Custom Disc
    lines.extend(mc_core::custom_art::tag::tooltip_lines(stack));
    if advanced {
        let mut name = lines[0].clone();
        let mut close = "";
        if !name.is_empty() {
            name.push_str(" (");
            close = ")";
        }
        let custom = mc_core::item::by_id(stack.id).is_some_and(|p| p.has_custom_data);
        if custom {
            name.push_str(&format!("#{:04}/{}{close}", stack.id, stack.metadata));
        } else {
            name.push_str(&format!("#{:04}{close}", stack.id));
        }
        lines[0] = name;
    }
    // `Durability: left / max` of a damaged item (advanced)
    if advanced {
        let max = mc_core::item::by_id(stack.id).map_or(0, |p| p.max_damage);
        if max > 0 && stack.metadata > 0 {
            lines.push(format!("Durability: {} / {max}", max - stack.metadata));
        }
    }
    lines
}

/// `getByte(key)` (0 when missing or not a byte).
fn nbt_byte(c: &mc_core::nbt::NbtCompound, key: &str) -> i32 {
    match c.get(key) {
        Some(Nbt::Byte(v)) => *v as i32,
        _ => 0,
    }
}

/// `getIntArray(key)` (empty when missing).
fn nbt_int_array(c: &mc_core::nbt::NbtCompound, key: &str) -> Vec<i32> {
    match c.get(key) {
        Some(Nbt::IntArray(v)) => v.clone(),
        _ => Vec::new(),
    }
}

/// `DyeItem.COLORS`, with the keys of `DyeItem.TRANSLATION_KEYS`.
const DYE_COLORS: [(i32, &str); 16] = [
    (1973019, "black"),
    (11743532, "red"),
    (3887386, "green"),
    (5320730, "brown"),
    (2437522, "blue"),
    (8073150, "purple"),
    (2651799, "cyan"),
    (11250603, "silver"),
    (4408131, "gray"),
    (14188952, "pink"),
    (4312372, "lime"),
    (14602026, "yellow"),
    (6719955, "lightBlue"),
    (12801229, "magenta"),
    (15435844, "orange"),
    (15790320, "white"),
];

/// `FireworksChargeItem.addExplosionInfo(nbt, list)`.
fn explosion_info(nbt: &mc_core::nbt::NbtCompound, lang: &Lang, out: &mut Vec<String>) {
    let ty = nbt_byte(nbt, "Type");
    if (0..=4).contains(&ty) {
        out.push(lang.translate(&format!("item.fireworksCharge.type.{ty}")).trim().to_string());
    } else {
        out.push(lang.translate("item.fireworksCharge.type").trim().to_string());
    }
    let names = |colors: &[i32]| -> String {
        let parts: Vec<String> = colors
            .iter()
            .map(|c| match DYE_COLORS.iter().find(|(v, _)| v == c) {
                Some((_, k)) => lang.translate(&format!("item.fireworksCharge.{k}")),
                None => lang.translate("item.fireworksCharge.customColor"),
            })
            .collect();
        parts.join(", ")
    };
    let colors = nbt_int_array(nbt, "Colors");
    if !colors.is_empty() {
        out.push(names(&colors));
    }
    let fade = nbt_int_array(nbt, "FadeColors");
    if !fade.is_empty() {
        out.push(format!("{} {}", lang.translate("item.fireworksCharge.fadeTo"), names(&fade)));
    }
    if nbt_byte(nbt, "Trail") != 0 {
        out.push(lang.translate("item.fireworksCharge.trail"));
    }
    if nbt_byte(nbt, "Flicker") != 0 {
        out.push(lang.translate("item.fireworksCharge.flicker"));
    }
}

/// The hover text of a firework rocket (401: Flight Duration, one block of lines per explosion, indented) or star (402: its explosion).
/// `getCompound` of a missing tag is an empty compound in 1.6.4, so a star with any tag but no `Explosion` still shows "Small Ball".
fn firework_lines(stack: &ItemStack, lang: &Lang) -> Vec<String> {
    let Some(tag) = stack.nbt.as_ref() else { return Vec::new() };
    let empty = mc_core::nbt::NbtCompound::new();
    let mut out = Vec::new();
    match stack.id {
        402 => explosion_info(tag.get_compound("Explosion").unwrap_or(&empty), lang, &mut out),
        401 => {
            let fw = tag.get_compound("Fireworks").unwrap_or(&empty);
            if fw.contains("Flight") {
                out.push(format!("{} {}", lang.translate("item.fireworks.flight"), nbt_byte(fw, "Flight")));
            }
            if let Some(list) = fw.get_list("Explosions") {
                for e in &list.elements {
                    let Nbt::Compound(c) = e else { continue };
                    let mut block = Vec::new();
                    explosion_info(c, lang, &mut block);
                    for (i, l) in block.into_iter().enumerate() {
                        out.push(if i == 0 { l } else { format!("  {l}") });
                    }
                }
            }
        }
        _ => {}
    }
    out
}

/// `getRarity().formatting`: `Item.getRarity` is RARE (aqua, 11) for a stack with an `ench` tag and COMMON (white, 15) otherwise; the items that
/// override it (enchanted books, golden apples, music discs) are in the table.
pub fn rarity(stack: &ItemStack) -> i32 {
    // `EnchantedBookItem.getRarity`: UNCOMMON (yellow) once it stores an enchantment
    if stack.id == mc_core::item::ENCHANTED_BOOK && stack.nbt.as_ref().and_then(|n| n.get_list("StoredEnchantments")).is_some_and(|l| !l.elements.is_empty()) {
        return 14;
    }
    let table = gui(stack).map_or(15, |g| g.rarity);
    if table == 15 && stack.nbt.as_ref().is_some_and(|n| n.contains("ench")) {
        11
    } else {
        table
    }
}

/// The translation key of an enchantment id (`Enchantment.getTranslationKey`), read from the table's enchanted book of that enchantment.
fn enchantment_key(id: i32) -> Option<String> {
    if let Some(k) = crate::backport::enchantment_key(id) {
        return Some(k.to_string());
    }
    let book = ITEMS.iter().find(|g| g.id == mc_core::item::ENCHANTED_BOOK && g.ench.is_some_and(|(e, _)| e == id))?;
    let line = book.tooltip.get(1)?;
    let start = line.find('\u{e000}')? + '\u{e000}'.len_utf8();
    let end = line.find('\u{e001}')?;
    Some(line[start..end].to_string())
}

/// `ItemStack.getTooltip`'s enchantment lines: `Enchantment.getName(level)` of every entry of the `ench` list (`getShort` reads a missing
/// `id` / `lvl` as 0).
fn enchantment_lines(stack: &ItemStack, lang: &Lang) -> Vec<String> {
    enchantment_lines_of(stack, lang, "ench")
}

/// The lines of the enchantments in the list `key` (`ench`, or an enchanted book's `StoredEnchantments`).
fn enchantment_lines_of(stack: &ItemStack, lang: &Lang, key: &str) -> Vec<String> {
    let Some(list) = stack.nbt.as_ref().and_then(|n| n.get_list(key)) else { return Vec::new() };
    let short = |c: &mc_core::nbt::NbtCompound, k: &str| match c.get(k) {
        Some(Nbt::Short(v)) => *v as i32,
        _ => 0,
    };
    list.elements
        .iter()
        .filter_map(|e| {
            let Nbt::Compound(c) = e else { return None };
            let (id, lvl) = (short(c, "id"), short(c, "lvl"));
            let key = enchantment_key(id)?;
            let rework = rework_tooltips();
            let numeral_key = format!("enchantment.level.{lvl}");
            let mut numeral = lang.translate(&numeral_key);
            // (the rework: a level past the language file's X is written in roman numerals; vanilla prints the key)
            if rework && numeral == numeral_key && lvl > 0 {
                numeral = roman(lvl);
            }
            // (the rework: a level above the enchantment's vanilla maximum is light purple)
            let purple = rework && mc_core::ench_ext::power::vanilla_max(id).is_some_and(|max| lvl > max);
            Some(format!("{}{} {}", if purple { "\u{a7}d" } else { "" }, lang.translate(&key), numeral))
        })
        .collect()
}

thread_local! {
    // (per thread: the game draws and handles the server's packets on one thread, and the unit tests run on their own)
    static REWORK_TOOLTIPS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// ENCH-6: the server this game is on runs the enchanting rework (its `MCRS|Ench` Config arrived), so enchantment lines above the vanilla
/// maximum are purple (spec 3.2). Off, as in vanilla, everything stays grey.
pub fn set_rework_tooltips(on: bool) {
    REWORK_TOOLTIPS.with(|c| c.set(on));
}

pub fn rework_tooltips() -> bool {
    REWORK_TOOLTIPS.with(|c| c.get())
}

/// Roman numerals for an enchantment level (1 up to 3999; larger numbers are written in decimal).
pub fn roman(mut n: i32) -> String {
    if !(1..4000).contains(&n) {
        return n.to_string();
    }
    let mut s = String::new();
    for (v, r) in [(1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"), (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")] {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    s
}

/// `Lighting`: the two GUI / item lights.
pub mod lighting {
    use render_gl::gl;

    /// A container screen ended its frame with `Lighting.turnOn()` (`InventoryMenuScreen.render`): vanilla leaves the lights on into the
    /// next frame's sky and clouds. Taken by the frame loop, which turns the lights off after any other frame.
    pub static LEFT_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    /// `Lighting.turnOff()`.
    pub fn turn_off() {
        unsafe {
            gl::Disable(gl::LIGHTING);
            gl::Disable(gl::LIGHT0);
            gl::Disable(gl::LIGHT1);
            gl::Disable(gl::COLOR_MATERIAL);
        }
    }

    /// `Vec3d.of(x, y, z).normalize()` (`MathHelper.sqrt` is a float square root) cast to the float buffer.
    fn light_dir(x: f64, y: f64, z: f64) -> [f32; 4] {
        let len = (x * x + y * y + z * z).sqrt() as f32 as f64;
        if len < 1.0e-4 {
            return [0.0, 0.0, 0.0, 0.0];
        }
        [(x / len) as f32, (y / len) as f32, (z / len) as f32, 0.0]
    }

    /// `Lighting.turnOn()`.
    pub fn turn_on() {
        let l0 = light_dir(0.2f32 as f64, 1.0, -0.7f32 as f64);
        let l1 = light_dir(-0.2f32 as f64, 1.0, 0.7f32 as f64);
        let (amb, dif, spec) = (0.4f32, 0.6f32, 0.0f32);
        unsafe {
            gl::Enable(gl::LIGHTING);
            gl::Enable(gl::LIGHT0);
            gl::Enable(gl::LIGHT1);
            gl::Enable(gl::COLOR_MATERIAL);
            gl::ColorMaterial(gl::FRONT_AND_BACK, gl::AMBIENT_AND_DIFFUSE);
            for (light, dir) in [(gl::LIGHT0, l0), (gl::LIGHT1, l1)] {
                gl::Lightfv(light, gl::POSITION, dir.as_ptr());
                gl::Lightfv(light, gl::DIFFUSE, [dif, dif, dif, 1.0].as_ptr());
                gl::Lightfv(light, gl::AMBIENT, [0.0, 0.0, 0.0, 1.0].as_ptr());
                gl::Lightfv(light, gl::SPECULAR, [spec, spec, spec, 1.0].as_ptr());
            }
            gl::ShadeModel(gl::FLAT);
            gl::LightModelfv(gl::LIGHT_MODEL_AMBIENT, [amb, amb, amb, 1.0].as_ptr());
        }
    }

    /// `Lighting.turnOnGui()`: the lights as seen from the GUI's angle.
    pub fn turn_on_gui() {
        unsafe {
            gl::PushMatrix();
            gl::Rotatef(-30.0, 0.0, 1.0, 0.0);
            gl::Rotatef(165.0, 1.0, 0.0, 0.0);
        }
        turn_on();
        unsafe { gl::PopMatrix() };
    }
}

/// `GL_RESCALE_NORMAL` (32826).
pub const RESCALE_NORMAL: u32 = 32826;

/// A native matrix region (N1b's `mx::region`) around the drawing of an item, when the native item sink draws it (`item_path=native`): the
/// item code's matrix calls (`mx::*`) are the region's and the sink's draws take its matrix. Without the sink the draws are GL draws that
/// read the emulator's modelview, so there is no region and the matrix calls are GL calls.
pub fn region() -> Option<mx::Region> {
    crate::item_sink::sink().map(|_| mx::region())
}

fn color_of(c: i32, brightness: f32) -> [f32; 3] {
    [
        (c >> 16 & 0xFF) as f32 / 255.0 * brightness,
        (c >> 8 & 0xFF) as f32 / 255.0 * brightness,
        (c & 0xFF) as f32 / 255.0 * brightness,
    ]
}

/// The renderer's shape state (`BlockRenderer.minX` .. `maxZ`, the face rotations, `Tesselator.addOffset`).
#[derive(Clone, Copy, Default)]
struct Shape {
    min_x: f64,
    min_y: f64,
    min_z: f64,
    max_x: f64,
    max_y: f64,
    max_z: f64,
    bottom_rot: i32,
    top_rot: i32,
    north_rot: i32,
    south_rot: i32,
    west_rot: i32,
    east_rot: i32,
    offset: (f64, f64, f64),
    /// The `x, y, z` arguments of `tesselate<Face>Face(block, x, y, z, sprite)` (zero for every shape but the hopper's).
    origin: (f64, f64, f64),
    /// `[uMin, uMax, vMin, vMax]` of the sprite the faces are drawn with: its rectangle of the stitched blocks atlas
    /// (`Shape::bind`).
    sprite_uv: [f32; 4],
    /// A face has bound the blocks atlas ([`Shape::bind`]).
    bound: bool,
}

impl Shape {
    /// Binds the blocks atlas and takes the sprite's coordinates in it (`None`: `missingno`).
    fn bind(&mut self, ctx: &mut Ctx, sprite: Option<&str>) {
        // (N3: inside a capture the atlas the first face bound stays bound - nothing in between binds another texture - so the later faces
        // only look up their sprite; the GL calls of the emulated path are the vanilla ones)
        self.sprite_uv = if self.bound && crate::entity_render::capturing() { ctx.atlas_sprite_uv(0, sprite) } else { ctx.bind_atlas_sprite(0, sprite) };
        self.bound = true;
    }

    /// `sprite.getU(d)`.
    fn u(&self, d: f64) -> f64 {
        crate::atlas::interpolated_u(self.sprite_uv[0], self.sprite_uv[1], d) as f64
    }

    /// `sprite.getV(d)`.
    fn v(&self, d: f64) -> f64 {
        crate::atlas::interpolated_v(self.sprite_uv[2], self.sprite_uv[3], d) as f64
    }

    fn prepare(&mut self, b: [f64; 6]) {
        self.min_x = b[0];
        self.min_y = b[1];
        self.min_z = b[2];
        self.max_x = b[3];
        self.max_y = b[4];
        self.max_z = b[5];
    }

    fn quad(&self, normal: [f32; 3], v: [(f64, f64, f64, f64, f64); 4]) {
        crate::entity_render::tb_begin();
        crate::entity_render::tb_normal(normal[0], normal[1], normal[2]);
        for (x, y, z, u, w) in v {
            crate::entity_render::tvd(x + self.origin.0 + self.offset.0, y + self.origin.1 + self.offset.1, z + self.origin.2 + self.offset.2, u as f32, w as f32);
        }
        crate::entity_render::tb_end();
    }

    /// `tesselateBottomFace` (no ambient occlusion: the item path).
    fn bottom(&self) {
        let (mut u10, mut u12, mut v14, mut v16) = (self.u(self.min_x * 16.0), self.u(self.max_x * 16.0), self.v(self.min_z * 16.0), self.v(self.max_z * 16.0));
        if self.min_x < 0.0 || self.max_x > 1.0 {
            u10 = self.sprite_uv[0] as f64;
            u12 = self.sprite_uv[1] as f64;
        }
        if self.min_z < 0.0 || self.max_z > 1.0 {
            v14 = self.sprite_uv[2] as f64;
            v16 = self.sprite_uv[3] as f64;
        }
        let (mut u18, mut u20, mut v22, mut v24) = (u12, u10, v14, v16);
        match self.bottom_rot {
            2 => {
                u10 = self.u(self.min_z * 16.0);
                v14 = self.v(16.0 - self.max_x * 16.0);
                u12 = self.u(self.max_z * 16.0);
                v16 = self.v(16.0 - self.min_x * 16.0);
                v22 = v14;
                v24 = v16;
                u18 = u10;
                u20 = u12;
                v14 = v16;
                v16 = v22;
            }
            1 => {
                u10 = self.u(16.0 - self.max_z * 16.0);
                v14 = self.v(self.min_x * 16.0);
                u12 = self.u(16.0 - self.min_z * 16.0);
                v16 = self.v(self.max_x * 16.0);
                u18 = u12;
                u20 = u10;
                u10 = u18;
                u12 = u20;
                v22 = v16;
                v24 = v14;
            }
            3 => {
                u10 = self.u(16.0 - self.min_x * 16.0);
                u12 = self.u(16.0 - self.max_x * 16.0);
                v14 = self.v(16.0 - self.min_z * 16.0);
                v16 = self.v(16.0 - self.max_z * 16.0);
                u18 = u12;
                u20 = u10;
                v22 = v14;
                v24 = v16;
            }
            _ => {}
        }
        let (x0, x1, y, z0, z1) = (self.min_x, self.max_x, self.min_y, self.min_z, self.max_z);
        self.quad([0.0, -1.0, 0.0], [(x0, y, z1, u20, v24), (x0, y, z0, u10, v14), (x1, y, z0, u18, v22), (x1, y, z1, u12, v16)]);
    }

    /// `tesselateTopFace`.
    fn top(&self) {
        let (mut u10, mut u12, mut v14, mut v16) = (self.u(self.min_x * 16.0), self.u(self.max_x * 16.0), self.v(self.min_z * 16.0), self.v(self.max_z * 16.0));
        if self.min_x < 0.0 || self.max_x > 1.0 {
            u10 = self.sprite_uv[0] as f64;
            u12 = self.sprite_uv[1] as f64;
        }
        if self.min_z < 0.0 || self.max_z > 1.0 {
            v14 = self.sprite_uv[2] as f64;
            v16 = self.sprite_uv[3] as f64;
        }
        let (mut u18, mut u20, mut v22, mut v24) = (u12, u10, v14, v16);
        match self.top_rot {
            1 => {
                u10 = self.u(self.min_z * 16.0);
                v14 = self.v(16.0 - self.max_x * 16.0);
                u12 = self.u(self.max_z * 16.0);
                v16 = self.v(16.0 - self.min_x * 16.0);
                v22 = v14;
                v24 = v16;
                u18 = u10;
                u20 = u12;
                v14 = v16;
                v16 = v22;
            }
            2 => {
                u10 = self.u(16.0 - self.max_z * 16.0);
                v14 = self.v(self.min_x * 16.0);
                u12 = self.u(16.0 - self.min_z * 16.0);
                v16 = self.v(self.max_x * 16.0);
                u18 = u12;
                u20 = u10;
                u10 = u18;
                u12 = u20;
                v22 = v16;
                v24 = v14;
            }
            3 => {
                u10 = self.u(16.0 - self.min_x * 16.0);
                u12 = self.u(16.0 - self.max_x * 16.0);
                v14 = self.v(16.0 - self.min_z * 16.0);
                v16 = self.v(16.0 - self.max_z * 16.0);
                u18 = u12;
                u20 = u10;
                v22 = v14;
                v24 = v16;
            }
            _ => {}
        }
        let (x0, x1, y, z0, z1) = (self.min_x, self.max_x, self.max_y, self.min_z, self.max_z);
        self.quad([0.0, 1.0, 0.0], [(x1, y, z1, u12, v16), (x1, y, z0, u18, v22), (x0, y, z0, u10, v14), (x0, y, z1, u20, v24)]);
    }

    /// `tesselateNorthFace` (`renderFlipped` is false for items).
    fn north(&self) {
        let (mut u10, mut u12, mut v14, mut v16) = (self.u(self.min_x * 16.0), self.u(self.max_x * 16.0), self.v(16.0 - self.max_y * 16.0), self.v(16.0 - self.min_y * 16.0));
        if self.min_x < 0.0 || self.max_x > 1.0 {
            u10 = self.sprite_uv[0] as f64;
            u12 = self.sprite_uv[1] as f64;
        }
        if self.min_y < 0.0 || self.max_y > 1.0 {
            v14 = self.sprite_uv[2] as f64;
            v16 = self.sprite_uv[3] as f64;
        }
        let (mut u40, mut u20, mut v22, mut v24) = (u12, u10, v14, v16);
        match self.north_rot {
            2 => {
                u10 = self.u(self.min_y * 16.0);
                v14 = self.v(16.0 - self.min_x * 16.0);
                u12 = self.u(self.max_y * 16.0);
                v16 = self.v(16.0 - self.max_x * 16.0);
                v22 = v14;
                v24 = v16;
                u40 = u10;
                u20 = u12;
                v14 = v16;
                v16 = v22;
            }
            1 => {
                u10 = self.u(16.0 - self.max_y * 16.0);
                v14 = self.v(self.max_x * 16.0);
                u12 = self.u(16.0 - self.min_y * 16.0);
                v16 = self.v(self.min_x * 16.0);
                u40 = u12;
                u20 = u10;
                u10 = u40;
                u12 = u20;
                v22 = v16;
                v24 = v14;
            }
            3 => {
                u10 = self.u(16.0 - self.min_x * 16.0);
                u12 = self.u(16.0 - self.max_x * 16.0);
                v14 = self.v(self.max_y * 16.0);
                v16 = self.v(self.min_y * 16.0);
                u40 = u12;
                u20 = u10;
                v22 = v14;
                v24 = v16;
            }
            _ => {}
        }
        let (x0, x1, y0, y1, z) = (self.min_x, self.max_x, self.min_y, self.max_y, self.min_z);
        self.quad([0.0, 0.0, -1.0], [(x0, y1, z, u40, v22), (x1, y1, z, u10, v14), (x1, y0, z, u20, v24), (x0, y0, z, u12, v16)]);
    }

    /// `tesselateSouthFace`.
    fn south(&self) {
        let (mut u10, mut u12, mut v14, mut v16) = (self.u(self.min_x * 16.0), self.u(self.max_x * 16.0), self.v(16.0 - self.max_y * 16.0), self.v(16.0 - self.min_y * 16.0));
        if self.min_x < 0.0 || self.max_x > 1.0 {
            u10 = self.sprite_uv[0] as f64;
            u12 = self.sprite_uv[1] as f64;
        }
        if self.min_y < 0.0 || self.max_y > 1.0 {
            v14 = self.sprite_uv[2] as f64;
            v16 = self.sprite_uv[3] as f64;
        }
        let (mut u40, mut u20, mut v22, mut v24) = (u12, u10, v14, v16);
        match self.south_rot {
            1 => {
                u10 = self.u(self.min_y * 16.0);
                v16 = self.v(16.0 - self.min_x * 16.0);
                u12 = self.u(self.max_y * 16.0);
                v14 = self.v(16.0 - self.max_x * 16.0);
                v22 = v14;
                v24 = v16;
                u40 = u10;
                u20 = u12;
                v14 = v16;
                v16 = v22;
            }
            2 => {
                u10 = self.u(16.0 - self.max_y * 16.0);
                v14 = self.v(self.min_x * 16.0);
                u12 = self.u(16.0 - self.min_y * 16.0);
                v16 = self.v(self.max_x * 16.0);
                u40 = u12;
                u20 = u10;
                u10 = u40;
                u12 = u20;
                v22 = v16;
                v24 = v14;
            }
            3 => {
                u10 = self.u(16.0 - self.min_x * 16.0);
                u12 = self.u(16.0 - self.max_x * 16.0);
                v14 = self.v(self.max_y * 16.0);
                v16 = self.v(self.min_y * 16.0);
                u40 = u12;
                u20 = u10;
                v22 = v14;
                v24 = v16;
            }
            _ => {}
        }
        let (x0, x1, y0, y1, z) = (self.min_x, self.max_x, self.min_y, self.max_y, self.max_z);
        self.quad([0.0, 0.0, 1.0], [(x0, y1, z, u10, v14), (x0, y0, z, u20, v24), (x1, y0, z, u12, v16), (x1, y1, z, u40, v22)]);
    }

    /// `tesselateWestFace`.
    fn west(&self) {
        let (mut u10, mut u12, mut v14, mut v16) = (self.u(self.min_z * 16.0), self.u(self.max_z * 16.0), self.v(16.0 - self.max_y * 16.0), self.v(16.0 - self.min_y * 16.0));
        if self.min_z < 0.0 || self.max_z > 1.0 {
            u10 = self.sprite_uv[0] as f64;
            u12 = self.sprite_uv[1] as f64;
        }
        if self.min_y < 0.0 || self.max_y > 1.0 {
            v14 = self.sprite_uv[2] as f64;
            v16 = self.sprite_uv[3] as f64;
        }
        let (mut u40, mut u20, mut v22, mut v24) = (u12, u10, v14, v16);
        match self.west_rot {
            2 => {
                u10 = self.u(self.min_y * 16.0);
                v14 = self.v(16.0 - self.min_z * 16.0);
                u12 = self.u(self.max_y * 16.0);
                v16 = self.v(16.0 - self.max_z * 16.0);
                v22 = v14;
                v24 = v16;
                u40 = u10;
                u20 = u12;
                v14 = v16;
                v16 = v22;
            }
            1 => {
                u10 = self.u(16.0 - self.max_y * 16.0);
                v14 = self.v(self.max_z * 16.0);
                u12 = self.u(16.0 - self.min_y * 16.0);
                v16 = self.v(self.min_z * 16.0);
                u40 = u12;
                u20 = u10;
                u10 = u40;
                u12 = u20;
                v22 = v16;
                v24 = v14;
            }
            3 => {
                u10 = self.u(16.0 - self.min_z * 16.0);
                u12 = self.u(16.0 - self.max_z * 16.0);
                v14 = self.v(self.max_y * 16.0);
                v16 = self.v(self.min_y * 16.0);
                u40 = u12;
                u20 = u10;
                v22 = v14;
                v24 = v16;
            }
            _ => {}
        }
        let (x, y0, y1, z0, z1) = (self.min_x, self.min_y, self.max_y, self.min_z, self.max_z);
        self.quad([-1.0, 0.0, 0.0], [(x, y1, z1, u40, v22), (x, y1, z0, u10, v14), (x, y0, z0, u20, v24), (x, y0, z1, u12, v16)]);
    }

    /// `tesselateEastFace`.
    fn east(&self) {
        let (mut u10, mut u12, mut v14, mut v16) = (self.u(self.min_z * 16.0), self.u(self.max_z * 16.0), self.v(16.0 - self.max_y * 16.0), self.v(16.0 - self.min_y * 16.0));
        if self.min_z < 0.0 || self.max_z > 1.0 {
            u10 = self.sprite_uv[0] as f64;
            u12 = self.sprite_uv[1] as f64;
        }
        if self.min_y < 0.0 || self.max_y > 1.0 {
            v14 = self.sprite_uv[2] as f64;
            v16 = self.sprite_uv[3] as f64;
        }
        let (mut u40, mut u20, mut v22, mut v24) = (u12, u10, v14, v16);
        match self.east_rot {
            1 => {
                u10 = self.u(self.min_y * 16.0);
                v14 = self.v(16.0 - self.max_z * 16.0);
                u12 = self.u(self.max_y * 16.0);
                v16 = self.v(16.0 - self.min_z * 16.0);
                v22 = v14;
                v24 = v16;
                u40 = u10;
                u20 = u12;
                v14 = v16;
                v16 = v22;
            }
            2 => {
                u10 = self.u(16.0 - self.max_y * 16.0);
                v14 = self.v(self.min_z * 16.0);
                u12 = self.u(16.0 - self.min_y * 16.0);
                v16 = self.v(self.max_z * 16.0);
                u40 = u12;
                u20 = u10;
                u10 = u40;
                u12 = u20;
                v22 = v16;
                v24 = v14;
            }
            3 => {
                u10 = self.u(16.0 - self.min_z * 16.0);
                u12 = self.u(16.0 - self.max_z * 16.0);
                v14 = self.v(self.max_y * 16.0);
                v16 = self.v(self.min_y * 16.0);
                u40 = u12;
                u20 = u10;
                v22 = v14;
                v24 = v16;
            }
            _ => {}
        }
        let (x, y0, y1, z0, z1) = (self.max_x, self.min_y, self.max_y, self.min_z, self.max_z);
        self.quad([1.0, 0.0, 0.0], [(x, y0, z1, u20, v24), (x, y0, z0, u12, v16), (x, y1, z0, u40, v22), (x, y1, z1, u10, v14)]);
    }

    /// The six faces in renderAsItem's order (bottom, top, north, south, west, east), each with its sprite.
    fn six(&mut self, ctx: &mut Ctx, sprites: [Option<&str>; 6]) {
        for (face, s) in sprites.iter().enumerate() {
            self.bind(ctx, *s);
            self.face(face);
        }
    }

    fn face(&self, face: usize) {
        match face {
            0 => self.bottom(),
            1 => self.top(),
            2 => self.north(),
            3 => self.south(),
            4 => self.west(),
            _ => self.east(),
        }
    }
}

/// `BlockRenderer.renderAsItem(block, metadata, brightness)` for the entity renderers (dropped blocks, primed TNT, the
/// enderman's block): false when the table has no such block.
pub fn render_block_as_item(ctx: &mut Ctx, id: i32, meta: i32, brightness: f32) -> bool {
    // the cross-shaped mushrooms are not in the table (it only lists blocks drawn as 3D items) but the mooshroom
    // draws the red one with `renderAsItem`
    static MUSHROOMS: [BlockGui; 3] = [
        // (and the iron golem's rose: `PlantBlock` 38, drawn as the same crossed planes)
        BlockGui { id: 38, meta: 0, render_type: 1, color: 0xFFFFFF, bounds: [0.0, 0.0, 0.0, 1.0, 1.0, 1.0], sprites_meta: [Some("flower_rose"); 6], sprites: [Some("flower_rose"); 6] },
        BlockGui { id: 39, meta: 0, render_type: 1, color: 0xFFFFFF, bounds: [0.0, 0.0, 0.0, 1.0, 1.0, 1.0], sprites_meta: [Some("mushroom_brown"); 6], sprites: [Some("mushroom_brown"); 6] },
        BlockGui { id: 40, meta: 0, render_type: 1, color: 0xFFFFFF, bounds: [0.0, 0.0, 0.0, 1.0, 1.0, 1.0], sprites_meta: [Some("mushroom_red"); 6], sprites: [Some("mushroom_red"); 6] },
    ];
    if let Some(m) = MUSHROOMS.iter().find(|m| m.id == id) {
        render_as_item(ctx, m, brightness, true);
        return true;
    }
    // `FurnaceBlock.getSprite(face, metadata)` of the LIT furnace, which a furnace minecart shows with metadata 2 (the item table only
    // has the metadata the inventory uses): top and bottom, the front on the face the metadata names, the side elsewhere
    if id == 62 {
        let sprite = |face: i32| Some(if face < 2 { "furnace_top" } else if face == meta { "furnace_front_on" } else { "furnace_side" });
        let sprites = [sprite(0), sprite(1), sprite(2), sprite(3), sprite(4), sprite(5)];
        let b = BlockGui { id, meta, render_type: 0, color: 0xFFFFFF, bounds: [0.0, 0.0, 0.0, 1.0, 1.0, 1.0], sprites_meta: sprites, sprites };
        render_as_item(ctx, &b, brightness, true);
        return true;
    }
    // the hopper is drawn as an item by `renderHopper(block, 0, 0, 0, 0, true)` (render type 38; the inventory shows its flat sprite)
    if id == 154 {
        let b = BlockGui { id, meta, render_type: 38, color: 0xFFFFFF, bounds: [0.0, 0.0, 0.0, 1.0, 1.0, 1.0], sprites_meta: [None; 6], sprites: [None; 6] };
        render_as_item(ctx, &b, brightness, true);
        return true;
    }
    match block_gui(id, meta) {
        Some(b) => {
            render_as_item(ctx, b, brightness, true);
            true
        }
        None => false,
    }
}

/// `BlockRenderer.renderHopper(block, 0, 0, 0, 0, true)` (the entity path: six faces of the bowl, the four walls and the floor
/// drawn at an offset, then the neck as a box of its own).
fn render_hopper_item(ctx: &mut Ctx, s: &mut Shape) {
    let outside = Some("hopper_outside");
    let inside = Some("hopper_inside");
    let var9 = 0.625f64;
    s.prepare([0.0, var9, 0.0, 1.0, 1.0, 1.0]);
    // (`HopperBlock.getSprite(face, metadata)`: the top sprite on face 1, the outside one elsewhere)
    s.six(ctx, [outside, Some("hopper_top"), outside, outside, outside, outside]);
    let var26 = 0.125f32;
    s.origin = ((-1.0f32 + var26) as f64, 0.0, 0.0);
    s.bind(ctx, outside);
    s.east();
    s.origin = ((1.0f32 - var26) as f64, 0.0, 0.0);
    s.west();
    s.origin = (0.0, 0.0, (-1.0f32 + var26) as f64);
    s.south();
    s.origin = (0.0, 0.0, (1.0f32 - var26) as f64);
    s.north();
    s.origin = (0.0, -1.0 + var9, 0.0);
    s.bind(ctx, inside);
    s.top();
    s.origin = (0.0, 0.0, 0.0);
    // the forced sprite: every face of the neck is the outside one
    let (var27, var28) = (0.25f64, 0.25f64);
    s.prepare([var27, var28, var27, 1.0 - var27, var9 - 0.002, 1.0 - var27]);
    s.bind(ctx, outside);
    s.east();
    s.west();
    s.south();
    s.north();
    s.top();
    s.bottom();
}

/// `BlockRenderer.prepareItemFrame(bounds)` then `renderAsItem(Block.PLANKS, 0, 1.0F)` with a forced sprite: the six faces of a
/// plain box of the item frame (the bounds ignore the block's own; the sprite is every face's).
pub fn render_frame_box(ctx: &mut Ctx, bounds: [f64; 6], sprite: &'static str) {
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    let capture = crate::entity_render::capture_begin();
    render_frame_box_quads(ctx, bounds, sprite);
    if capture {
        crate::entity_render::capture_end();
    }
}

fn render_frame_box_quads(ctx: &mut Ctx, bounds: [f64; 6], sprite: &'static str) {
    let mut s = Shape::default();
    s.prepare(bounds);
    mx::rotate(90.0, 0.0, 1.0, 0.0);
    translate(-0.5, -0.5, -0.5);
    s.bind(ctx, Some(sprite));
    s.bottom();
    s.top();
    for face in 2..6 {
        s.face(face);
    }
    translate(0.5, 0.5, 0.5);
}

fn translate(x: f32, y: f32, z: f32) {
    flush();
    mx::translate(x, y, z);
}

/// Draws the quads the shape code has collected so far (N3, `item_path=native`; nothing otherwise): called before every GL call that changes
/// what the quads are drawn under (the matrix, the colour), and at the end of the shape.
fn flush() {
    crate::entity_render::capture_flush();
}

/// Whether the item `id` is drawn translucent (a backport's stained glass and panes: `backport_blocks::item_render_pass`), and if so blending is on
/// (the usual alpha blend) until [`end_translucent`]. The textures of those blocks carry alpha that 1.6.4's item paths (alpha test only) would drop,
/// leaving opaque coloured blocks.
pub fn begin_translucent(id: i32) -> bool {
    let on = crate::backport_blocks::item_render_pass(id) > 0;
    if on {
        unsafe {
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        }
    }
    on
}

/// Ends what [`begin_translucent`] began (blending off, as after the enchantment glint).
pub fn end_translucent(on: bool) {
    if on {
        unsafe { gl::Disable(gl::BLEND) };
    }
}

/// `BlockRenderer.renderAsItem(block, metadata, brightness)` with `applyColorTint` (the GUI path).
///
/// With the Vulkan renderer's `item_path=native` the shape's quads (the faces of the box, one tesselator batch each) are collected between
/// two state changes and drawn as one mesh, made once per distinct set of vertices (`item_sink::content_mesh`), instead of one batch per face.
fn render_as_item(ctx: &mut Ctx, b: &BlockGui, brightness: f32, tint: bool) {
    let translucent = begin_translucent(b.id);
    let capture = crate::entity_render::capture_begin();
    render_as_item_quads(ctx, b, brightness, tint);
    if capture {
        crate::entity_render::capture_end();
    }
    end_translucent(translucent);
}

fn render_as_item_quads(ctx: &mut Ctx, b: &BlockGui, brightness: f32, tint: bool) {
    let grass = b.id == 2;
    let base = color_of(if grass { 16777215 } else { b.color }, brightness);
    // (`BlockRenderer.applyColorTint` off: the colour the caller set stays)
    if tint {
        unsafe { gl::Color4f(base[0], base[1], base[2], gui_alpha()) };
    }
    let mut s = Shape::default();
    let t = b.render_type;
    // the boxes of the multi-part shapes (prepare(...) before each part)
    let parts = |t: i32| -> Vec<[f64; 6]> {
        match t {
            10 => vec![[0.0, 0.0, 0.0, 1.0, 1.0, 0.5], [0.0, 0.0, 0.5, 1.0, 0.5, 1.0]],
            11 => {
                let a = 0.125f32;
                let c = 0.0625f32;
                vec![
                    [(0.5f32 - a) as f64, 0.0, 0.0, (0.5f32 + a) as f64, 1.0, (a * 2.0) as f64],
                    [(0.5f32 - a) as f64, 0.0, (1.0f32 - a * 2.0) as f64, (0.5f32 + a) as f64, 1.0, 1.0],
                    [(0.5f32 - c) as f64, (1.0f32 - c * 3.0) as f64, (-c * 2.0) as f64, (0.5f32 + c) as f64, (1.0f32 - c) as f64, (1.0f32 + c * 2.0) as f64],
                    [(0.5f32 - c) as f64, (0.5f32 - c * 3.0) as f64, (-c * 2.0) as f64, (0.5f32 + c) as f64, (0.5f32 - c) as f64, (1.0f32 + c * 2.0) as f64],
                ]
            }
            21 => {
                let c = 0.0625f32;
                vec![
                    [(0.5f32 - c) as f64, 0.3f32 as f64, 0.0, (0.5f32 + c) as f64, 1.0, (c * 2.0) as f64],
                    [(0.5f32 - c) as f64, 0.3f32 as f64, (1.0f32 - c * 2.0) as f64, (0.5f32 + c) as f64, 1.0, 1.0],
                    [(0.5f32 - c) as f64, 0.5, 0.0, (0.5f32 + c) as f64, (1.0f32 - c) as f64, 1.0],
                ]
            }
            32 => vec![[0.0, 0.0, 0.3125, 1.0, 0.8125, 0.6875], [0.25, 0.0, 0.25, 0.75, 1.0, 0.75]],
            34 => vec![[0.125, 0.0, 0.125, 0.875, 0.1875, 0.875], [0.1875, 0.1875, 0.1875, 0.8125, 0.875, 0.8125], [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]],
            _ => Vec::new(),
        }
    };
    match t {
        0 | 31 | 39 | 16 | 26 => {
            s.prepare(b.bounds);
            // (the VOX loom's top turns with its facing; the item's front looks south)
            s.top_rot = crate::vox_blocks::top_rotation(b.id, b.meta);
            mx::rotate(90.0, 0.0, 1.0, 0.0);
            translate(-0.5, -0.5, -0.5);
            s.bind(ctx, b.sprites_meta[0]);
            s.bottom();
            if grass && tint {
                let c = color_of(b.color, brightness);
                flush();
                unsafe { gl::Color4f(c[0], c[1], c[2], gui_alpha()) };
            }
            s.bind(ctx, b.sprites_meta[1]);
            s.top();
            if grass && tint {
                flush();
                unsafe { gl::Color4f(brightness, brightness, brightness, gui_alpha()) };
            }
            for face in 2..6 {
                s.bind(ctx, b.sprites_meta[face]);
                s.face(face);
            }
            translate(0.5, 0.5, 0.5);
        }
        13 => {
            s.prepare(b.bounds);
            translate(-0.5, -0.5, -0.5);
            let o = 0.0625f32 as f64;
            let offsets = [(0.0, 0.0, 0.0), (0.0, 0.0, 0.0), (0.0, 0.0, o), (0.0, 0.0, -o), (o, 0.0, 0.0), (-o, 0.0, 0.0)];
            for (face, off) in offsets.iter().enumerate() {
                s.offset = *off;
                s.bind(ctx, b.sprites[face]);
                s.face(face);
            }
            translate(0.5, 0.5, 0.5);
        }
        1 => {
            // `tesselateCross(block, metadata, -0.5, -0.5, -0.5, 1.0F)` under `normal(0, -1, 0)` (the mooshroom's
            // mushrooms): two crossed planes of the block's sprite
            s.bind(ctx, b.sprites_meta[0]);
            let [uu0, uu1, vv0, vv1] = s.sprite_uv;
            let (x, y, z, size) = (-0.5f64, -0.5f64, -0.5f64, 1.0f32);
            let r = 0.45 * size as f64;
            let (x0, x1, z0, z1) = (x + 0.5 - r, x + 0.5 + r, z + 0.5 - r, z + 0.5 + r);
            let (y0, y1) = (y, y + size as f64);
            let v = |px: f64, py: f64, pz: f64, u: f32, w: f32| crate::entity_render::tvd(px, py, pz, u, w);
            crate::entity_render::tb_begin();
            crate::entity_render::tb_normal(0.0, -1.0, 0.0);
            v(x0, y1, z0, uu0, vv0);
            v(x0, y0, z0, uu0, vv1);
            v(x1, y0, z1, uu1, vv1);
            v(x1, y1, z1, uu1, vv0);
            v(x1, y1, z1, uu0, vv0);
            v(x1, y0, z1, uu0, vv1);
            v(x0, y0, z0, uu1, vv1);
            v(x0, y1, z0, uu1, vv0);
            v(x0, y1, z1, uu0, vv0);
            v(x0, y0, z1, uu0, vv1);
            v(x1, y0, z0, uu1, vv1);
            v(x1, y1, z0, uu1, vv0);
            v(x1, y1, z0, uu0, vv0);
            v(x1, y0, z0, uu0, vv1);
            v(x0, y0, z1, uu1, vv1);
            v(x0, y1, z1, uu1, vv0);
            crate::entity_render::tb_end();
        }
        22 => {
            mx::rotate(90.0, 0.0, 1.0, 0.0);
            translate(-0.5, -0.5, -0.5);
            render_chest(ctx, b.id);
            unsafe { gl::Enable(RESCALE_NORMAL) };
        }
        10 | 11 | 21 | 32 => {
            for p in parts(t) {
                s.prepare(p);
                translate(-0.5, -0.5, -0.5);
                s.six(ctx, if t == 32 { b.sprites_meta } else { b.sprites });
                translate(0.5, 0.5, 0.5);
            }
        }
        // the VOX bell (render type 40): the lip and the body of `vox_blocks::BELL_PARTS`, 1.5 times as big as placed, moved up to the middle of the slot
        40 => {
            flush();
            mx::scale(1.5, 1.5, 1.5);
            for (uv, off) in crate::vox_blocks::BELL_PARTS {
                s.prepare(uv);
                s.offset = (off.0, off.1 + 0.2, off.2);
                translate(-0.5, -0.5, -0.5);
                s.six(ctx, b.sprites_meta);
                translate(0.5, 0.5, 0.5);
            }
            flush();
            mx::scale(1.0 / 1.5, 1.0 / 1.5, 1.0 / 1.5);
        }
        27 => {
            translate(-0.5, -0.5, -0.5);
            let mut height = 0i32;
            for i in 0..8 {
                let (w, h) = match i {
                    0 => (2, 1),
                    1 => (3, 1),
                    2 => (4, 1),
                    3 => (5, 2),
                    4 => (6, 3),
                    5 => (7, 5),
                    6 => (6, 2),
                    _ => (3, 1),
                };
                let f11 = w as f32 / 16.0f32;
                let f12 = 1.0f32 - height as f32 / 16.0f32;
                let f13 = 1.0f32 - (height + h) as f32 / 16.0f32;
                height += h;
                s.prepare([(0.5f32 - f11) as f64, f13 as f64, (0.5f32 - f11) as f64, (0.5f32 + f11) as f64, f12 as f64, (0.5f32 + f11) as f64]);
                s.six(ctx, b.sprites);
            }
            translate(0.5, 0.5, 0.5);
        }
        35 => {
            translate(-0.5, -0.5, -0.5);
            // tesselateAnvil(block, 0, 0, 0, metadata << 2, true): the item orientation
            s.west_rot = 2;
            s.east_rot = 1;
            s.top_rot = 3;
            s.bottom_rot = 3;
            let mut height = 0.0f32;
            let top = format!("anvil_top_damaged_{}", b.meta % 3);
            for (part, (sx, sy, sz)) in [(0.75f32, 0.25f32, 0.75f32), (0.5, 0.0625, 0.625), (0.25, 0.3125, 0.5), (0.625, 0.375, 1.0)].into_iter().enumerate() {
                let (sx, sz) = (sx / 2.0, sz / 2.0);
                s.prepare([(0.5f32 - sx) as f64, height as f64, (0.5f32 - sz) as f64, (0.5f32 + sx) as f64, (height + sy) as f64, (0.5f32 + sz) as f64]);
                let mut sprites = b.sprites_meta;
                if part == 3 {
                    sprites[1] = Some(top.as_str());
                }
                s.six(ctx, sprites);
                height += sy;
            }
            translate(0.5, 0.5, 0.5);
        }
        34 => {
            for (i, p) in parts(34).into_iter().enumerate() {
                s.prepare(p);
                translate(-0.5, -0.5, -0.5);
                s.six(ctx, [Some(BEACON_SPRITES[i]); 6]);
                translate(0.5, 0.5, 0.5);
            }
        }
        38 => {
            translate(-0.5, -0.5, -0.5);
            render_hopper_item(ctx, &mut s);
            translate(0.5, 0.5, 0.5);
        }
        24 => {
            // the VOX kiln (`bp_vox_blocks`) as an item: the block as it is placed (`BlockRenderer::tesselate_cauldron`): the cube (the user's flat top), the four inner
            // walls 1/8 in, the floor and the lava 1/16 under the rim; `origin` is the `x, y, z` the in-world calls pass
            s.prepare(b.bounds);
            mx::rotate(90.0, 0.0, 1.0, 0.0);
            translate(-0.5, -0.5, -0.5);
            s.six(ctx, b.sprites_meta);
            let inset = 0.125f32;
            s.bind(ctx, b.sprites_meta[2]);
            s.origin = ((-1.0f32 + inset) as f64, 0.0, 0.0);
            s.east();
            s.origin = ((1.0f32 - inset) as f64, 0.0, 0.0);
            s.west();
            s.origin = (0.0, 0.0, (-1.0f32 + inset) as f64);
            s.south();
            s.origin = (0.0, 0.0, (1.0f32 - inset) as f64);
            s.north();
            s.bind(ctx, Some("cauldron_inner"));
            s.origin = (0.0, (-1.0f32 + 0.25) as f64, 0.0);
            s.top();
            s.origin = (0.0, (1.0f32 - 0.75) as f64, 0.0);
            s.bottom();
            s.bind(ctx, Some("lava_still"));
            s.origin = (0.0, (-1.0f32 + 15.0 / 16.0) as f64, 0.0);
            s.top();
            translate(0.5, 0.5, 0.5);
        }
        _ => panic!("renderAsItem for render type {t} is not ported"),
    }
}

/// `ChestRenderer.isChristmas` (December 24-26 when the renderer is created).
pub(crate) fn is_christmas() -> bool {
    static XMAS: OnceLock<bool> = OnceLock::new();
    *XMAS.get_or_init(|| {
        let local = crate::time::now_ms() + crate::time::local_offset_minutes() * 60_000;
        let (_, month, day, _, _) = crate::time::civil(local);
        month == 12 && (24..=26).contains(&day)
    })
}

/// `BlockEntityItemRenderer.render` -> `ChestRenderer` / `EnderChestRenderer.render(blockEntity, 0, 0, 0, 0)` for a block
/// entity without a world: a closed single chest facing south.
fn render_chest(ctx: &mut Ctx, id: i32) {
    flush();
    // (HUD-FADE: the model's colour carries the HUD alpha, as the other item parts' do; white at 100 %, vanilla)
    let c = gui_rgba([1.0; 3], gui_alpha());
    let tex = match id {
        130 => "textures/entity/chest/ender.png",
        146 => "textures/entity/chest/trapped.png",
        _ if is_christmas() => "textures/entity/chest/christmas.png",
        _ => "textures/entity/chest/normal.png",
    };
    ctx.bind(tex);
    unsafe {
        mx::push();
        gl::Enable(RESCALE_NORMAL);
        gl::Color4f(c[0], c[1], c[2], c[3]);
        mx::translate(0.0, 1.0, 1.0);
        mx::scale(1.0, -1.0, -1.0);
        mx::translate(0.5, 0.5, 0.5);
        mx::rotate(0.0, 0.0, 1.0, 0.0);
        mx::translate(-0.5, -0.5, -0.5);
    }
    // lid.rotationX = -(0 * PI / 2) = -0.0F: no rotation (`!= 0.0F` is false); renderParts: lid, lock, base
    crate::block_entity_render::ChestModel::new(false).render_parts();
    unsafe {
        gl::Disable(RESCALE_NORMAL);
        mx::pop();
        gl::Color4f(c[0], c[1], c[2], c[3]);
    }
}

/// HUD-FADE: the alpha the GUI items are drawn with (1.0 always, but while `render_hud` draws a hotbar that is faded or made translucent).
static GUI_ALPHA: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3F80_0000);

/// Sets the alpha of the GUI items (HUD-FADE); the hotbar sets it before its items and back to 1.0 after.
pub fn set_gui_alpha(a: f32) {
    GUI_ALPHA.store(a.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

fn gui_alpha() -> f32 {
    f32::from_bits(GUI_ALPHA.load(std::sync::atomic::Ordering::Relaxed))
}

/// HUD-FADE: the colour a GUI item part is drawn with: `rgb` and the HUD alpha `a` (every item path takes its alpha from here, so a faded
/// hotbar fades the chest too). At `a` = 1.0 this is the vanilla colour `rgb` with alpha 1.0.
pub(crate) fn gui_rgba(rgb: [f32; 3], a: f32) -> [f32; 4] {
    [rgb[0], rgb[1], rgb[2], a]
}

/// An `ItemRenderer` instance (`zOffset`, `applyColorTint`: off only for the locked achievements).
pub struct ItemRenderer {
    pub z_offset: f32,
    pub apply_color_tint: bool,
}

impl Default for ItemRenderer {
    fn default() -> Self {
        Self { z_offset: 0.0, apply_color_tint: true }
    }
}

/// Whether the stack draws as a 3D block (`render_gui_item`'s first branch).
fn is_block_item(stack: &ItemStack) -> bool {
    gui(stack).filter(|g| g.atlas == 0 && g.is_3d).and_then(|_| block_gui(stack.id, stack.metadata)).is_some()
}

impl ItemRenderer {
    /// `drawTexture(x, y, sprite, w, h)`: the sprite's rectangle of the bound atlas, `uv` = `[uMin, uMax, vMin, vMax]`
    /// (`Ctx::bind_atlas_sprite`).
    fn draw_texture(&self, x: i32, y: i32, w: i32, h: i32, uv: [f32; 4]) {
        let z = self.z_offset;
        let (x0, y0, x1, y1) = (x as f32, y as f32, (x + w) as f32, (y + h) as f32);
        let [u0, u1, v0, v1] = uv;
        crate::gui_sink::sink().quad(&[[x0, y1, z, u0, v1], [x1, y1, z, u1, v1], [x1, y0, z, u1, v0], [x0, y0, z, u0, v0]]);
    }

    /// `renderGuiItem(textRenderer, textureManager, item, x, y)`.
    pub fn render_gui_item(&self, ctx: &mut Ctx, stack: &ItemStack, x: i32, y: i32) {
        // (the 3D block turns blending on itself, in `render_as_item`; the flat pane here)
        let translucent_flat = !is_block_item(stack) && begin_translucent(stack.id);
        self.render_gui_item_inner(ctx, stack, x, y);
        end_translucent(translucent_flat);
    }

    fn render_gui_item_inner(&self, ctx: &mut Ctx, stack: &ItemStack, x: i32, y: i32) {
        let g = gui(stack);
        let tint = |pass: usize| color_tint(stack, pass);
        let block = g.filter(|g| g.atlas == 0 && g.is_3d).and_then(|_| block_gui(stack.id, stack.metadata));
        if let Some(b) = block {
            // the current normal is not changed by the original's vertex-array normals: keep it (EMU-RT: the emulator's worker keeps it
            // when there is one, the read would be a sync point)
            let mut normal = [0f32; 4];
            let queued = crate::vk_backend::push_current_normal();
            if !queued {
                unsafe { gl::GetFloatv(gl::CURRENT_NORMAL, normal.as_mut_ptr()) };
            }
            // (N3: with the native item sink the matrix calls and the draw are one native region)
            let region = region();
            mx::push();
            mx::translate((x - 2) as f32, (y + 3) as f32, -3.0 + self.z_offset);
            mx::scale(10.0, 10.0, 10.0);
            mx::translate(1.0, 0.5, 1.0);
            mx::scale(1.0, 1.0, -1.0);
            mx::rotate(210.0, 1.0, 0.0, 0.0);
            mx::rotate(45.0, 0.0, 1.0, 0.0);
            if self.apply_color_tint {
                let c = color_of(tint(0), 1.0);
                unsafe { gl::Color4f(c[0], c[1], c[2], gui_alpha()) };
            }
            mx::rotate(-90.0, 0.0, 1.0, 0.0);
            render_as_item(ctx, b, 1.0, self.apply_color_tint);
            mx::pop();
            drop(region);
            if queued {
                crate::vk_backend::pop_current_normal();
            } else {
                unsafe { gl::Normal3f(normal[0], normal[1], normal[2]) };
            }
        } else if g.is_some_and(|g| g.layered) {
            let g = g.unwrap();
            unsafe { gl::Disable(gl::LIGHTING) };
            for pass in 0..=1 {
                let uv = ctx.bind_atlas_sprite(1, g.sprite[pass]);
                if self.apply_color_tint {
                    let c = color_of(color_tint(stack, pass), 1.0);
                    unsafe { gl::Color4f(c[0], c[1], c[2], gui_alpha()) };
                }
                self.draw_texture(x, y, 16, 16, uv);
            }
            unsafe { gl::Enable(gl::LIGHTING) };
        } else {
            unsafe { gl::Disable(gl::LIGHTING) };
            let uv = ctx.bind_atlas_sprite(g.map_or(1, |g| g.atlas), g.and_then(|g| g.sprite[0]));
            if self.apply_color_tint {
                let c = color_of(tint(0), 1.0);
                unsafe { gl::Color4f(c[0], c[1], c[2], gui_alpha()) };
            }
            self.draw_texture(x, y, 16, 16, uv);
            unsafe { gl::Enable(gl::LIGHTING) };
        }
        unsafe { gl::Enable(gl::CULL_FACE) };
    }

    /// `renderGuiItemWithEnchantmentGlint`.
    pub fn render_gui_item_with_glint(&mut self, ctx: &mut Ctx, stack: Option<&ItemStack>, x: i32, y: i32) {
        let Some(stack) = stack else { return };
        self.render_gui_item(ctx, stack, x, y);
        if has_enchantment_glint(stack) {
            unsafe {
                gl::DepthFunc(gl::GREATER);
                gl::Disable(gl::LIGHTING);
                gl::DepthMask(gl::FALSE);
            }
            ctx.bind("textures/misc/enchanted_item_glint.png");
            self.z_offset -= 50.0;
            unsafe {
                gl::Enable(gl::BLEND);
                gl::BlendFunc(gl::DST_COLOR, gl::DST_COLOR);
                gl::Color4f(0.5 * gui_alpha(), 0.25 * gui_alpha(), 0.8 * gui_alpha(), 1.0);
            }
            self.render_glint(ctx.time_ms(), x - 2, y - 2, 20, 20);
            unsafe {
                gl::Disable(gl::BLEND);
                gl::DepthMask(gl::TRUE);
            }
            self.z_offset += 50.0;
            unsafe {
                gl::Enable(gl::LIGHTING);
                gl::DepthFunc(gl::LEQUAL);
            }
        }
    }

    /// `renderEnchantmentGlint(seed, x, y, width, height)`.
    fn render_glint(&self, time: i64, x: i32, y: i32, w: i32, h: i32) {
        for i in 0..2i64 {
            unsafe { gl::BlendFunc(gl::SRC_COLOR, gl::ONE) };
            let s = 0.00390625f32;
            let f9 = (time % (3000 + i * 1873)) as f32 / (3000.0f32 + (i * 1873) as f32) * 256.0f32;
            let f10 = 0.0f32;
            let f12 = if i == 1 { -1.0f32 } else { 4.0f32 };
            let (wf, hf) = (w as f32, h as f32);
            let z = self.z_offset;
            crate::gui_sink::sink().quad(&[
                [x as f32, (y + h) as f32, z, (f9 + hf * f12) * s, (f10 + hf) * s],
                [(x + w) as f32, (y + h) as f32, z, (f9 + wf + hf * f12) * s, (f10 + hf) * s],
                [(x + w) as f32, y as f32, z, (f9 + wf) * s, (f10 + 0.0) * s],
                [x as f32, y as f32, z, (f9 + 0.0) * s, (f10 + 0.0) * s],
            ]);
        }
    }

    /// `renderGuiItemDecoration(textRenderer, textureManager, item, x, y, overlayText)`: the count and the damage bar.
    pub fn render_gui_item_decoration(&self, ctx: &mut Ctx, stack: Option<&ItemStack>, x: i32, y: i32, overlay: Option<&str>) {
        let Some(stack) = stack else { return };
        if stack.size > 1 || overlay.is_some() {
            let text = overlay.map_or_else(|| stack.size.to_string(), |s| s.to_string());
            unsafe {
                gl::Disable(gl::LIGHTING);
                gl::Disable(gl::DEPTH_TEST);
            }
            let w = ctx.font.width(&text);
            // (HUD-FADE: a faded hotbar's count carries the alpha; at 1.0 the colour is vanilla's)
            let color = if gui_alpha() < 1.0 { 16777215 | crate::hud_fade::alpha_byte(gui_alpha()) << 24 } else { 16777215 };
            ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, &text, x + 19 - 2 - w, y + 6 + 3, color);
            unsafe {
                gl::Enable(gl::LIGHTING);
                gl::Enable(gl::DEPTH_TEST);
            }
        }
        let max = stack.max_damage();
        if max > 0 && stack.metadata > 0 {
            let damage = stack.metadata as f64;
            // Math.round: floor(x + 0.5)
            let bar = (13.0 - damage * 13.0 / max as f64 + 0.5).floor() as i32;
            let c = (255.0 - damage * 255.0 / max as f64 + 0.5).floor() as i32;
            unsafe {
                gl::Disable(gl::LIGHTING);
                gl::Disable(gl::DEPTH_TEST);
                gl::Disable(gl::TEXTURE_2D);
            }
            let fg = (255 - c) << 16 | c << 8;
            let bg = ((255 - c) / 4) << 16 | 16128;
            fill_rect(ctx, x + 2, y + 13, 13, 2, 0);
            fill_rect(ctx, x + 2, y + 13, 12, 1, bg);
            fill_rect(ctx, x + 2, y + 13, bar, 1, fg);
            unsafe {
                gl::Enable(gl::TEXTURE_2D);
                gl::Enable(gl::LIGHTING);
                gl::Enable(gl::DEPTH_TEST);
                gl::Color4f(1.0, 1.0, 1.0, 1.0);
            }
        }
    }
}

/// `ItemRenderer.fillRect` (`tesselator.color(color)`: opaque).
fn fill_rect(ctx: &mut Ctx, x: i32, y: i32, w: i32, h: i32, color: i32) {
    let t = &mut ctx.tess;
    t.begin();
    t.color_rgb_alpha(color, if gui_alpha() < 1.0 { crate::hud_fade::alpha_byte(gui_alpha()) } else { 255 });
    t.vertex(x as f64, y as f64, 0.0);
    t.vertex(x as f64, (y + h) as f64, 0.0);
    t.vertex((x + w) as f64, (y + h) as f64, 0.0);
    t.vertex((x + w) as f64, y as f64, 0.0);
    t.end();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Crash audit 1115 #6: a head whose `SkullOwner` is not a string (the modern compound form, an int) or a written book whose `title` /
    /// `author` is not a string panicked when its name showed. A compound owner is read through `Name`; a wrong type is absent.
    #[test]
    fn item_tags_of_the_wrong_type_do_not_panic() {
        use mc_core::nbt::{Nbt, NbtCompound};
        let lang = Lang::load(b"item.skull.player.name=%s's Head
book.byAuthor=by %s
");
        let with = |id: i32, meta: i32, key: &str, v: Nbt| {
            let mut s = ItemStack::new(id, 1, meta);
            let mut tag = NbtCompound::new();
            tag.put(key, v);
            s.nbt = Some(tag);
            s
        };
        let mut owner = NbtCompound::new();
        owner.put("Name", Nbt::String("Steve".into()));
        let head = with(397, 3, "SkullOwner", Nbt::Compound(owner));
        assert_eq!(skull_owner_name(&head, &lang).as_deref(), Some("Steve's Head"));
        assert_eq!(skull_owner_name(&with(397, 3, "SkullOwner", Nbt::Compound(NbtCompound::new())), &lang), None);
        assert_eq!(skull_owner_name(&with(397, 3, "SkullOwner", Nbt::Int(5)), &lang), None);
        let book = with(387, 0, "title", Nbt::Int(5));
        assert_eq!(written_book_title(&book), None);
        assert_eq!(written_book_author_line(&with(387, 0, "author", Nbt::Int(5)), &lang), None);
        let _ = hover_name(&head, &lang);
        let _ = tooltip(&book, false, &lang);
    }

    /// HUD-FADE: the chest (the block-entity item path, `render_chest`) takes the hotbar's alpha like the other item parts: at 50 % its white
    /// is drawn with alpha 0.5, at 100 % the vanilla white with alpha 1.0; a tinted part keeps its colour and takes the alpha too.
    #[test]
    fn the_chest_item_takes_the_hud_alpha() {
        set_gui_alpha(0.5);
        assert_eq!(gui_rgba([1.0; 3], gui_alpha()), [1.0, 1.0, 1.0, 0.5]);
        set_gui_alpha(1.0);
        assert_eq!(gui_rgba([1.0; 3], gui_alpha()), [1.0, 1.0, 1.0, 1.0]);
        set_gui_alpha(0.25);
        assert_eq!(gui_rgba([0.5, 0.25, 0.8], gui_alpha()), [0.5, 0.25, 0.8, 0.25]);
        set_gui_alpha(1.0);
    }

    /// The faces of a block drawn as an item take their coordinates from the sprite's rectangle of the stitched blocks atlas
    /// (`sprite.getU(d)` / `getV(d)`), not from a 16 px texture of their own.
    #[test]
    fn faces_interpolate_inside_the_sprites_atlas_rectangle() {
        let mut s = Shape::default();
        // a sprite one texel from the corner of a 512 x 512 atlas, 16 texels wide: (x + 0.01) / w .. (x + 16 - 0.01) / w
        let (w, x, y) = (512.0f32, 16.0f32, 32.0f32);
        s.sprite_uv = [x / w + 0.01 / w, (x + 16.0) / w - 0.01 / w, y / w + 0.01 / w, (y + 16.0) / w - 0.01 / w];
        s.prepare([0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        assert_eq!(s.u(0.0), s.sprite_uv[0] as f64);
        assert_eq!(s.u(16.0), crate::atlas::interpolated_u(s.sprite_uv[0], s.sprite_uv[1], 16.0) as f64);
        assert!((s.u(8.0) - ((x + 8.0) / w) as f64).abs() < 1e-7, "the middle of the sprite is the middle of its cell");
        assert!((s.v(8.0) - ((y + 8.0) / w) as f64).abs() < 1e-7);
        assert!(s.u(8.0) > 0.03 && s.v(8.0) > 0.06, "atlas coordinates, not 0..1 of a texture of its own");
    }

    /// `Item.hasEnchantmentGlint`: an `ench` tag gives it, except on the items that override it (a plain golden apple has none).
    #[test]
    fn glint_follows_the_item() {
        let mut sword = ItemStack::new(276, 1, 0);
        assert!(!has_enchantment_glint(&sword));
        mc_core::enchant::add_enchantment(&mut sword, 16, 2);
        assert!(has_enchantment_glint(&sword));
        let mut apple = ItemStack::new(322, 1, 0);
        mc_core::enchant::add_enchantment(&mut apple, 16, 2);
        assert!(!has_enchantment_glint(&apple));
        assert!(has_enchantment_glint(&ItemStack::new(322, 1, 1)));
        assert!(has_enchantment_glint(&enchanted_book(34, 3)));
    }

    /// `getRarity` (RARE with an `ench` tag) and the enchantment lines of the tooltip, before the attribute block.
    #[test]
    fn enchanted_items_show_their_enchantments() {
        let lang = Lang::load(b"item.swordDiamond.name=Diamond Sword\nenchantment.damage.all=Sharpness\nenchantment.level.2=II\nattribute.modifier.plus.0=+%d %s\nattribute.name.generic.attackDamage=Attack Damage\n");
        let mut sword = ItemStack::new(276, 1, 0);
        assert_eq!(rarity(&sword), 15);
        let plain = tooltip(&sword, false, &lang);
        mc_core::enchant::add_enchantment(&mut sword, 16, 2);
        assert_eq!(rarity(&sword), 11);
        let t = tooltip(&sword, false, &lang);
        assert_eq!(t[0], plain[0]);
        assert_eq!(t[1], "Sharpness II");
        assert_eq!(&t[2..], &plain[1..]);
    }

    /// ENCH-6 (spec 3.2): with the rework's Config a level above the enchantment's vanilla maximum is light purple (and past the language
    /// file's X in roman numerals); a vanilla level stays as it is, and without the rework (vanilla) nothing changes at all.
    #[test]
    fn above_vanilla_levels_are_purple_only_with_the_rework() {
        let lang = Lang::load(b"item.swordDiamond.name=Diamond Sword\nenchantment.damage.all=Sharpness\nenchantment.digging=Efficiency\nenchantment.durability=Unbreaking\nenchantment.level.5=V\nenchantment.level.7=VII\n");
        let mut sword = ItemStack::new(276, 1, 0);
        mc_core::enchant::add_enchantment(&mut sword, 16, 5);
        let mut tool = ItemStack::new(278, 1, 0);
        mc_core::enchant::add_enchantment(&mut tool, 32, 7);
        mc_core::enchant::add_enchantment(&mut tool, 34, 12);
        // (vanilla: grey, the raw key for a level the file lacks)
        assert!(!rework_tooltips());
        assert_eq!(tooltip(&tool, false, &lang)[1..3], ["Efficiency VII", "Unbreaking enchantment.level.12"]);
        set_rework_tooltips(true);
        let t = tooltip(&tool, false, &lang);
        assert_eq!(t[1..3], ["\u{a7}dEfficiency VII", "\u{a7}dUnbreaking XII"]);
        // Sharpness V is the vanilla maximum: not purple
        assert_eq!(tooltip(&sword, false, &lang)[1], "Sharpness V");
        set_rework_tooltips(false);
        assert_eq!(roman(4), "IV");
        assert_eq!(roman(1994), "MCMXCIV");
        assert_eq!(roman(0), "0");
    }

    #[test]
    fn tooltips_resolve_with_the_language_file() {
        let lang = Lang::load(
            b"item.hatchetIron.name=Iron Axe\nattribute.modifier.plus.0=+%d %s\nattribute.name.generic.attackDamage=Attack Damage\n\
              item.enchantedBook.name=Enchanted Book\nenchantment.durability=Unbreaking\nenchantment.level.3=III\n",
        );
        let axe = ItemStack::new(258, 1, 0);
        assert_eq!(tooltip(&axe, false, &lang), vec!["Iron Axe", "", "\u{a7}9+5 Attack Damage"]);
        assert_eq!(tooltip(&axe, true, &lang)[0], "Iron Axe (#0258)");
        let book = enchanted_book(34, 3);
        assert_eq!(tooltip(&book, false, &lang), vec!["Enchanted Book", "Unbreaking III"]);
        assert_eq!(java_format_value("%d of %2$.1f"), "%s of %2$s");
    }

    #[test]
    fn a_skull_item_is_named_after_its_type_and_a_player_head_after_its_owner() {
        let lang = Lang::load(
            b"item.skull.skeleton.name=Skeleton Skull\nitem.skull.wither.name=Wither Skeleton Skull\nitem.skull.zombie.name=Zombie Head\n\
              item.skull.char.name=Head\nitem.skull.creeper.name=Creeper Head\nitem.skull.player.name=%s's Head\n",
        );
        let names = ["Skeleton Skull", "Wither Skeleton Skull", "Zombie Head", "Head", "Creeper Head", "Skeleton Skull", "Skeleton Skull"];
        for (damage, want) in names.iter().enumerate() {
            let s = ItemStack::new(397, 1, damage as i32);
            assert_eq!(hover_name(&s, &lang), *want, "damage {damage}");
            assert_eq!(tooltip(&s, false, &lang)[0], *want, "damage {damage}");
        }
        let owned = |meta: i32| {
            let mut s = ItemStack::new(397, 1, meta);
            let mut tag = mc_core::nbt::NbtCompound::new();
            tag.put("SkullOwner", Nbt::String(mc_jvm::JString::from("Notch")));
            s.nbt = Some(tag);
            s
        };
        // only a head (damage 3) has an owner's name
        assert_eq!(hover_name(&owned(3), &lang), "Notch's Head");
        assert_eq!(tooltip(&owned(3), false, &lang)[0], "Notch's Head");
        assert_eq!(hover_name(&owned(2), &lang), "Zombie Head");
        // a name set on an anvil wins
        let mut named = owned(3);
        mc_core::anvil::set_name(&mut named, "Mine");
        assert_eq!(hover_name(&named, &lang), "Mine");
    }

    /// DISC-NAME: a Custom Disc is named after its track; the tooltip keeps the author and the length; an anvil name still wins; an untitled disc keeps its name.
    #[test]
    fn a_custom_disc_is_named_after_its_track() {
        use mc_core::custom_art::tag::DiscTag;
        let lang = Lang::load(b"item.ca.customDisc.name=Custom Disc\n");
        let disc = |title: &str| DiscTag { hash: "0".repeat(64), title: title.into(), author: "Alex".into(), seconds: 215, signal: 3, look: Default::default() }.to_stack();
        let s = disc("Night Drive");
        assert_eq!(hover_name(&s, &lang), "Night Drive");
        assert_eq!(tooltip(&s, false, &lang), vec!["Night Drive".to_string(), "by Alex".to_string(), "3:35".to_string()]);
        assert_eq!(tooltip(&s, true, &lang)[0], format!("Night Drive (#{:04})", mc_core::custom_art::CUSTOM_DISC));
        let mut named = disc("Night Drive");
        mc_core::anvil::set_name(&mut named, "Mine");
        assert_eq!(hover_name(&named, &lang), "Mine");
        let plain = disc("");
        assert_eq!(hover_name(&plain, &lang), "Custom Disc");
        assert_eq!(tooltip(&plain, false, &lang), vec!["Custom Disc".to_string(), "by Alex".to_string(), "3:35".to_string()]);
        // a disc without a tag, and a Blank Disc, keep the item's name
        assert_eq!(hover_name(&ItemStack::new(mc_core::custom_art::CUSTOM_DISC, 1, 0), &lang), "Custom Disc");
    }

    #[test]
    fn a_written_book_is_named_after_its_title_and_tagged_with_its_author() {
        let lang = Lang::load(b"item.writtenBook.name=Written Book\nbook.byAuthor=by %1$s\n");
        let book = |tag: Option<(&str, &str)>| {
            let mut s = ItemStack::new(387, 1, 0);
            if let Some((k, v)) = tag {
                let mut c = mc_core::nbt::NbtCompound::new();
                c.put(k, Nbt::String(mc_jvm::JString::from(v)));
                s.nbt = Some(c);
            }
            s
        };
        // no NBT: the table's name, no author line
        assert_eq!(hover_name(&book(None), &lang), "Written Book");
        assert_eq!(tooltip(&book(None), false, &lang), vec!["Written Book".to_string()]);
        // the title is the name; the gray author line follows it
        let mut s = book(Some(("title", "My Book")));
        let mut c = s.nbt.take().unwrap();
        c.put("author", Nbt::String(mc_jvm::JString::from("Steve")));
        s.nbt = Some(c);
        assert_eq!(hover_name(&s, &lang), "My Book");
        assert_eq!(tooltip(&s, false, &lang), vec!["My Book".to_string(), "\u{a7}7by Steve".to_string()]);
        // a title alone: no author line
        assert_eq!(tooltip(&book(Some(("title", "Alone"))), false, &lang), vec!["Alone".to_string()]);
        // an anvil name still wins over the title
        let mut named = book(Some(("title", "My Book")));
        mc_core::anvil::set_name(&mut named, "Mine");
        assert_eq!(hover_name(&named, &lang), "Mine");
        // the advanced tooltip appends the id to the title
        assert_eq!(tooltip(&book(Some(("title", "My Book"))), true, &lang)[0], "My Book (#0387)");
    }

    fn tag(pairs: Vec<(&str, Nbt)>) -> mc_core::nbt::NbtCompound {
        let mut c = mc_core::nbt::NbtCompound::new();
        for (k, v) in pairs {
            c.put(k, v);
        }
        c
    }

    fn with_tag(id: i32, meta: i32, t: mc_core::nbt::NbtCompound) -> ItemStack {
        let mut s = ItemStack::new(id, 1, meta);
        s.nbt = Some(t);
        s
    }

    fn dyed(id: i32, color: i32) -> ItemStack {
        with_tag(id, 0, tag(vec![("display", Nbt::Compound(tag(vec![("color", Nbt::Int(color))])))]))
    }

    /// PARITY-CLIENT 1: `ArmorItem.getColorTint` / `ItemStack.getTooltip` read `display.color` of a leather piece.
    #[test]
    fn dyed_leather_armour_takes_its_nbt_colour() {
        let lang = Lang::load(b"item.helmetCloth.name=Leather Cap\nitem.dyed=Dyed\n");
        for id in 298..=301 {
            assert_eq!(color_tint(&dyed(id, 0x3366CC), 0), 0x3366CC);
            assert_eq!(color_tint(&dyed(id, 0x3366CC), 1), 0xFFFFFF, "the overlay layer stays white");
            assert_eq!(color_tint(&ItemStack::new(id, 1, 0), 0), 10511680, "undyed: the brown default");
        }
        // a negative colour is white (`getColorTint`), iron armour is not tinted
        assert_eq!(color_tint(&dyed(298, -1), 0), 0xFFFFFF);
        assert_eq!(color_tint(&dyed(306, 0x3366CC), 0), 0xFFFFFF);
        assert_eq!(color_tint(&ItemStack::new(1, 1, 0), 0), 0xFFFFFF);
        assert_eq!(tooltip(&dyed(298, 0x3366CC), false, &lang), vec!["Leather Cap", "\u{a7}oDyed"]);
        assert_eq!(tooltip(&dyed(298, 0x3366CC), true, &lang)[1], "Color: #3366CC");
        assert_eq!(tooltip(&ItemStack::new(298, 1, 0), false, &lang), vec!["Leather Cap"]);
    }

    fn explosion(ty: i8, colors: &[i32], fade: &[i32], trail: bool, flicker: bool) -> Nbt {
        let mut c = tag(vec![("Type", Nbt::Byte(ty)), ("Colors", Nbt::IntArray(colors.to_vec()))]);
        if !fade.is_empty() {
            c.put("FadeColors", Nbt::IntArray(fade.to_vec()));
        }
        if trail {
            c.put("Trail", Nbt::Byte(1));
        }
        if flicker {
            c.put("Flicker", Nbt::Byte(1));
        }
        Nbt::Compound(c)
    }

    const FW_LANG: &[u8] = b"item.fireworksCharge.name=Firework Star\nitem.fireworks.name=Firework Rocket\nitem.fireworks.flight=Flight Duration:\n\
        item.fireworksCharge.type.0=Small Ball\nitem.fireworksCharge.type.1=Large Ball\nitem.fireworksCharge.type=Unknown Shape\n\
        item.fireworksCharge.red=Red\nitem.fireworksCharge.white=White\nitem.fireworksCharge.customColor=Custom\nitem.fireworksCharge.fadeTo=Fade to\n\
        item.fireworksCharge.trail=Trail\nitem.fireworksCharge.flicker=Twinkle\n";

    /// PARITY-CLIENT 2: the firework star's overlay colour and the star / rocket hover text.
    #[test]
    fn firework_star_and_rocket_show_their_nbt() {
        let lang = Lang::load(FW_LANG);
        let star = |e: Nbt| with_tag(402, 0, tag(vec![("Explosion", e)]));
        assert_eq!(color_tint(&ItemStack::new(402, 1, 0), 1), 9079434);
        assert_eq!(color_tint(&ItemStack::new(402, 1, 0), 0), 0xFFFFFF);
        assert_eq!(color_tint(&star(explosion(1, &[0xFF0000], &[], false, false)), 1), 0xFF0000);
        // the integer average per channel
        assert_eq!(color_tint(&star(explosion(1, &[0xFF0000, 0x0000FF], &[], false, false)), 1), 0x7F007F);
        let two = star(explosion(1, &[11743532, 12345], &[15790320], true, true));
        assert_eq!(tooltip(&two, false, &lang), vec!["Firework Star", "Large Ball", "Red, Custom", "Fade to White", "Trail", "Twinkle"]);
        // a star with a tag but no Explosion: `getCompound` is an empty compound, type 0
        let bare = with_tag(402, 0, tag(vec![]));
        assert_eq!(tooltip(&bare, false, &lang), vec!["Firework Star", "Small Ball"]);
        assert_eq!(tooltip(&ItemStack::new(402, 1, 0), false, &lang), vec!["Firework Star"]);
        // an unknown shape
        assert_eq!(tooltip(&star(explosion(9, &[], &[], false, false)), false, &lang), vec!["Firework Star", "Unknown Shape"]);
        // a rocket: flight, then each explosion with its detail lines indented
        let mut list = mc_core::nbt::NbtList::new();
        list.add(explosion(0, &[11743532], &[], false, false));
        let rocket = with_tag(401, 0, tag(vec![("Fireworks", Nbt::Compound(tag(vec![("Flight", Nbt::Byte(2)), ("Explosions", Nbt::List(list))])))]));
        assert_eq!(tooltip(&rocket, false, &lang), vec!["Firework Rocket", "Flight Duration: 2", "Small Ball", "  Red"]);
        assert_eq!(tooltip(&ItemStack::new(401, 1, 0), false, &lang), vec!["Firework Rocket"]);
    }

    /// PARITY-CLIENT 3: an anvil-combined enchanted book lists every stored enchantment and is UNCOMMON (yellow).
    #[test]
    fn a_multi_enchantment_book_lists_all_stored_enchantments() {
        let lang = Lang::load(b"item.enchantedBook.name=Enchanted Book\nenchantment.damage.all=Sharpness\nenchantment.durability=Unbreaking\nenchantment.level.2=II\nenchantment.level.3=III\n");
        let mut book = enchanted_book(16, 3);
        if let Some(Nbt::List(l)) = book.nbt.as_mut().and_then(|t| t.get_mut("StoredEnchantments")) {
            l.add(Nbt::Compound(tag(vec![("id", Nbt::Short(34)), ("lvl", Nbt::Short(2))])));
        }
        assert_eq!(tooltip(&book, false, &lang), vec!["Enchanted Book", "Sharpness III", "Unbreaking II"]);
        assert_eq!(rarity(&book), 14);
        assert!(has_enchantment_glint(&book));
        // an empty one: the bare name, white
        let empty = with_tag(403, 0, tag(vec![("StoredEnchantments", Nbt::List(mc_core::nbt::NbtList::new()))]));
        assert_eq!(tooltip(&empty, false, &lang), vec!["Enchanted Book"]);
        assert_eq!(rarity(&empty), 15);
        assert_eq!(tooltip(&ItemStack::new(403, 1, 0), false, &lang), vec!["Enchanted Book"]);
    }

    /// PARITY-CLIENT 9-11: Lore before the attribute modifiers, "Map #n", the custom name's RESET, the advanced durability line.
    #[test]
    fn tooltip_order_map_number_and_durability() {
        let lang = Lang::load(b"item.swordDiamond.name=Diamond Sword\nitem.map.name=Map\nattribute.modifier.plus.0=+%d %s\nattribute.name.generic.attackDamage=Attack Damage\n");
        let mut lore = mc_core::nbt::NbtList::new();
        lore.add(Nbt::String(mc_jvm::JString::from("Sharp")));
        let sword = with_tag(276, 0, tag(vec![("display", Nbt::Compound(tag(vec![("Lore", Nbt::List(lore))])))]));
        let t = tooltip(&sword, false, &lang);
        assert_eq!(t[..3], ["Diamond Sword", "\u{a7}5\u{a7}oSharp", ""], "{t:?}");
        assert!(t[3].starts_with("\u{a7}9"), "{t:?}");
        assert_eq!(tooltip(&ItemStack::new(358, 1, 3), false, &lang), vec!["Map #3"]);
        assert_eq!(tooltip(&ItemStack::new(358, 1, 3), true, &lang)[0], "Map (#0358/3)");
        let mut named = ItemStack::new(276, 1, 5);
        mc_core::anvil::set_name(&mut named, "Mine");
        assert_eq!(tooltip(&named, true, &lang)[0], "\u{a7}oMine\u{a7}r (#0276)");
        assert_eq!(tooltip(&named, true, &lang).last().unwrap(), "Durability: 1556 / 1561");
        assert!(!tooltip(&named, false, &lang).iter().any(|l| l.starts_with("Durability")));
        assert!(!tooltip(&ItemStack::new(276, 1, 0), true, &lang).iter().any(|l| l.starts_with("Durability")));
    }
}
