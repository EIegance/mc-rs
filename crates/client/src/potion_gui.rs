//! The GUI data of a potion stack (`PotionItem`): its name, tooltip, colour, sprites and glint follow from the damage value, and
//! the damage values a brewing stand makes (an awkward, thick or mundane potion, every extended / amplified / splash variant) are
//! not the few the creative tab lists, which is all `item_gui_table.rs` records. The tables record the text as translation markers
//! (see `item_render::resolve`); this builds the same markers for any damage value, and a test holds it identical to every
//! potion the generated table does record.

use crate::item_gui_table::ItemGui;
use mc_core::item::ItemStack;
use mc_core::lang_names::{effect_key, POTION_PREFIXES};
use mc_core::potion::{self, PotionEffect};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

const OPEN: char = '\u{e000}';
const CLOSE: char = '\u{e001}';
const END: char = '\u{e004}';
const ARG_OPEN: char = '\u{e002}';
const ARG_CLOSE: char = '\u{e003}';

/// `I18n.translate(key)` as a marker.
fn marker(key: &str) -> String {
    format!("{OPEN}{key}{CLOSE}{END}")
}

/// `StatusEffect.isHarmful()` of the effects `getStatusEffects` can make.
fn is_harmful(id: i32) -> bool {
    matches!(id, 2 | 7 | 18 | 19)
}

/// The attribute modifier of a status effect: attribute name, base value, operation (`StatusEffect.addModifier`); `0.2F` and
/// `-0.15F` are floats widened to double. Strength and weakness override `getModifier` (`CombatStatusEffect`).
fn modifier_of(e: &PotionEffect) -> Option<(&'static str, f64, i32)> {
    let n = f64::from(e.amplifier + 1);
    Some(match e.id {
        1 => ("generic.movementSpeed", f64::from(0.2f32) * n, 2),
        2 => ("generic.movementSpeed", f64::from(-0.15f32) * n, 2),
        5 => ("generic.attackDamage", 1.3 * n, 2),
        18 => ("generic.attackDamage", f64::from(-0.5f32) * n, 0),
        _ => return None,
    })
}

/// `ItemStack.MODIFIER_FORMAT.format(v)`: `DecimalFormat("#.###")`.
fn modifier_format(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// `PotionItem.getName(stack)` as markers.
fn name_of(meta: i32, effects: &Option<Vec<PotionEffect>>) -> String {
    if meta == 0 {
        return marker("item.emptyPotion.name");
    }
    match effects.as_ref().filter(|e| !e.is_empty()) {
        Some(effects) => {
            let key = effect_key(effects[0].id).unwrap_or("potion.empty");
            let prefix = if potion::is_splash(meta) { format!("{} ", marker("potion.prefix.grenade")) } else { String::new() };
            format!("{prefix}{}", marker(&format!("{key}.postfix")))
        }
        // PotionHelper.getPrefix(metadata) + " " + super.getName(stack) (the splash prefix is not used on this path)
        None => {
            let bit = |f: i32| i32::from(meta & (1 << f) != 0);
            let idx = bit(5) << 4 | bit(4) << 3 | bit(3) << 2 | bit(2) << 1 | bit(1);
            format!("{} {}", marker(POTION_PREFIXES[idx as usize]), marker("item.potion.name"))
        }
    }
}

/// `PotionItem.addHoverText` as markers (the lines after the name).
fn hover_lines(meta: i32, effects: &Option<Vec<PotionEffect>>) -> Vec<String> {
    let mut out = Vec::new();
    if meta == 0 {
        return out;
    }
    let mut modifiers: Vec<(&'static str, f64, i32)> = Vec::new();
    match effects.as_ref().filter(|e| !e.is_empty()) {
        Some(effects) => {
            for e in effects {
                let Some(key) = effect_key(e.id) else { continue };
                if let Some(m) = modifier_of(e) {
                    modifiers.push(m);
                }
                let mut line = marker(key);
                if e.amplifier > 0 {
                    line.push(' ');
                    line.push_str(&marker(&format!("potion.potency.{}", e.amplifier)));
                }
                if e.duration > 20 {
                    line.push_str(&format!(" ({})", crate::inventory_screen::duration_string(e.duration)));
                }
                out.push(format!("{}{line}", if is_harmful(e.id) { "\u{a7}c" } else { "\u{a7}7" }));
            }
        }
        None => out.push(format!("\u{a7}7{}", marker("potion.empty"))),
    }
    if !modifiers.is_empty() {
        // a HashMultimap keyed by the attribute name: the original iterates several entries in hash order (not ported: the first is
        // shown; the potions `getStatusEffects` makes never have more than one)
        out.push(String::new());
        out.push(format!("\u{a7}5{}", marker("potion.effects.whenDrank")));
        let (attr, value, op) = modifiers[0];
        let mut shown = if op == 1 || op == 2 { value * 100.0 } else { value };
        let name = marker(&format!("attribute.name.{attr}"));
        if value > 0.0 {
            out.push(format!("\u{a7}9{OPEN}attribute.modifier.plus.{op}{CLOSE}{ARG_OPEN}{}{ARG_CLOSE}{ARG_OPEN}{name}{ARG_CLOSE}{END}", modifier_format(shown)));
        } else if value < 0.0 {
            shown *= -1.0;
            out.push(format!("\u{a7}c{OPEN}attribute.modifier.take.{op}{CLOSE}{ARG_OPEN}{}{ARG_CLOSE}{ARG_OPEN}{name}{ARG_CLOSE}{END}", modifier_format(shown)));
        }
    }
    out
}

/// What the original computes for a potion of this damage value, in the shape of a generated table entry.
pub fn build(meta: i32) -> ItemGui {
    build_with(meta, potion::status_effects(meta))
}

/// The entries of a stack's `CustomPotionEffects` (`PotionItem.getPotionEffects` reads `Id` / `Amplifier` bytes and a `Duration` int;
/// a missing or wrongly typed field reads as 0). Entries that are no compound, or whose effect id is unknown, are left out (the
/// original throws on those; the client must not). None when the stack has no such tag or no usable entry.
fn custom_effects(stack: &ItemStack) -> Option<Vec<PotionEffect>> {
    use mc_core::nbt::Nbt;
    let Some(Nbt::List(list)) = stack.nbt.as_ref()?.get("CustomPotionEffects") else { return None };
    let out: Vec<PotionEffect> = list
        .elements
        .iter()
        .filter_map(|e| {
            let Nbt::Compound(c) = e else { return None };
            let byte = |k: &str| if let Some(Nbt::Byte(b)) = c.get(k) { i32::from(*b) } else { 0 };
            let duration = if let Some(Nbt::Int(d)) = c.get("Duration") { *d } else { 0 };
            let id = byte("Id");
            effect_key(id)?;
            Some(PotionEffect { id, duration, amplifier: byte("Amplifier"), splash: false })
        })
        .collect();
    if out.is_empty() { None } else { Some(out) }
}

/// `build` with the effects given (the stack's own custom ones, or those of its damage value).
fn build_with(meta: i32, effects: Option<Vec<PotionEffect>>) -> ItemGui {
    let mut tooltip = vec![name_of(meta, &effects)];
    tooltip.extend(hover_lines(meta, &effects));
    let tooltip: Vec<&'static str> = tooltip.into_iter().map(|s| &*Box::leak(s.into_boxed_str())).collect();
    ItemGui {
        id: 373,
        meta,
        ench: None,
        rarity: 15,
        // PotionItem.hasEnchantmentGlint: the potion has effects
        glint: effects.as_ref().is_some_and(|e| !e.is_empty()),
        atlas: 1,
        is_3d: false,
        layered: true,
        // getSprite(meta, 0) is the overlay, getSprite(meta, 1) the bottle (splash or drinkable)
        sprite: [Some("potion_overlay"), Some(if potion::is_splash(meta) { "potion_bottle_splash" } else { "potion_bottle_drinkable" })],
        // getColorTint: PotionHelper.getColor(metadata) on the overlay, white on the bottle
        tint: [potion::color(meta), 0xffffff],
        max_size: 1,
        max_damage: 0,
        tooltip: Box::leak(tooltip.into_boxed_slice()),
    }
}

/// The GUI data of a potion stack, built once per damage value (and once per distinct list of custom effects, which only change
/// the name, the tooltip and the glint; the sprites and the colour follow the damage value, as in the original).
pub fn of(stack: &ItemStack) -> &'static ItemGui {
    type Key = (i32, Vec<(i32, i32, i32)>);
    static CACHE: OnceLock<Mutex<HashMap<Key, &'static ItemGui>>> = OnceLock::new();
    let custom = custom_effects(stack);
    let key: Key = (stack.metadata, custom.as_ref().map_or_else(Vec::new, |c| c.iter().map(|e| (e.id, e.amplifier, e.duration)).collect()));
    let mut cache = CACHE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    cache.entry(key).or_insert_with(|| {
        Box::leak(Box::new(match custom {
            Some(c) => build_with(stack.metadata, Some(c)),
            None => build(stack.metadata),
        }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item_gui_table::ITEMS;
    use crate::item_render::{hover_name, tooltip};
    use crate::lang::Lang;

    const LANG: &[u8] = b"item.emptyPotion.name=Water Bottle\nitem.potion.name=Potion\n\
potion.prefix.grenade=Splash\npotion.prefix.mundane=Mundane\npotion.prefix.awkward=Awkward\npotion.prefix.thick=Thick\n\
potion.prefix.clear=Clear\npotion.prefix.thin=Thin\npotion.prefix.bland=Bland\npotion.prefix.uninteresting=Uninteresting\n\
potion.regeneration.postfix=Potion of Regeneration\npotion.regeneration=Regeneration\npotion.empty=No Effects\n\
potion.moveSpeed=Speed\npotion.moveSpeed.postfix=Potion of Swiftness\npotion.potency.1=II\n\
potion.effects.whenDrank=When Drank:\nattribute.modifier.plus.2=+%d%% %s\nattribute.name.generic.movementSpeed=Speed\n\
potion.poison=Poison\npotion.poison.postfix=Potion of Poison\n";

    fn stack(meta: i32) -> ItemStack {
        ItemStack::new(373, 1, meta)
    }

    /// Crash audit 1115 #2: a potion whose tag has `CustomPotionEffects` (a `/summon item` or an imported chest) asserted "not ported" every
    /// frame its icon was drawn. It now draws, named after the first custom effect; a malformed list is the damage value's potion.
    #[test]
    fn a_potion_with_custom_effects_has_gui_data() {
        use mc_core::nbt::{Nbt, NbtCompound, NbtList};
        let effect = |id: i8| {
            let mut c = NbtCompound::default();
            c.put("Id", Nbt::Byte(id));
            c.put("Amplifier", Nbt::Byte(0));
            c.put("Duration", Nbt::Int(600));
            Nbt::Compound(c)
        };
        let with = |elements: Vec<Nbt>| {
            let mut s = stack(16);
            let mut list = NbtList::default();
            list.elements = elements;
            let mut tag = NbtCompound::default();
            tag.put("CustomPotionEffects", Nbt::List(list));
            s.nbt = Some(tag);
            s
        };
        let lang = Lang::load(LANG);
        let s = with(vec![effect(1)]);
        let g = of(&s);
        assert!(g.glint);
        assert_eq!(hover_name(&s, &lang), "Potion of Swiftness");
        assert!(!tooltip(&s, false, &lang).is_empty());
        // an unknown effect id, a non-compound entry, an empty list: the damage value's potion, no panic
        for bad in [with(vec![effect(99)]), with(vec![Nbt::Int(3)]), with(vec![])] {
            assert_eq!(hover_name(&bad, &lang), "Awkward Potion");
            assert!(!of(&bad).glint);
        }
        // a tag that is no list
        let mut s = stack(16);
        let mut tag = NbtCompound::default();
        tag.put("CustomPotionEffects", Nbt::Int(1));
        s.nbt = Some(tag);
        assert_eq!(hover_name(&s, &lang), "Awkward Potion");
    }

    /// Every potion the generated table records is rebuilt identically from its damage value.
    #[test]
    fn the_built_entry_is_the_recorded_one_for_every_table_potion() {
        let mut n = 0;
        for g in ITEMS.iter().filter(|g| g.id == 373) {
            let b = build(g.meta);
            assert_eq!(b.tooltip, g.tooltip, "tooltip of {}", g.meta);
            assert_eq!(b.tint, g.tint, "tint of {}", g.meta);
            assert_eq!(b.sprite, g.sprite, "sprite of {}", g.meta);
            assert_eq!((b.glint, b.rarity, b.atlas, b.layered, b.is_3d), (g.glint, g.rarity, g.atlas, g.layered, g.is_3d), "flags of {}", g.meta);
            assert_eq!((b.max_size, b.max_damage), (g.max_size, g.max_damage), "stack limits of {}", g.meta);
            n += 1;
        }
        assert!(n >= 40, "{n} potions in the table");
    }

    /// Every damage value builds (no missing colour, effect name or second attribute modifier).
    #[test]
    fn every_damage_value_builds() {
        for meta in 0..=32767 {
            let g = build(meta);
            assert!(!g.tooltip.is_empty());
            assert_eq!(g.glint, potion::status_effects(meta).is_some_and(|e| !e.is_empty()));
        }
    }

    /// The names the brewing stand's results get: a water bottle only for damage 0.
    #[test]
    fn brewed_potions_are_named_by_their_prefix_or_effect() {
        let lang = Lang::load(LANG);
        assert_eq!(hover_name(&stack(0), &lang), "Water Bottle");
        assert_eq!(hover_name(&stack(16), &lang), "Awkward Potion");
        assert_eq!(hover_name(&stack(32), &lang), "Thick Potion");
        assert_eq!(hover_name(&stack(64), &lang), "Mundane Potion");
        assert_eq!(hover_name(&stack(8192), &lang), "Mundane Potion");
        assert_eq!(hover_name(&stack(8193), &lang), "Potion of Regeneration");
        assert_eq!(hover_name(&stack(16385), &lang), "Splash Potion of Regeneration");
        // the splash prefix is lost where a potion has no effect (`PotionItem.getName`)
        assert_eq!(hover_name(&stack(16384), &lang), "Mundane Potion");
        assert_eq!(hover_name(&stack(16384 + 16), &lang), "Awkward Potion");
    }

    /// 16 = awkward and 32 = thick in the vanilla table by `PotionHelper.getPrefix`: bit 4 is index 8 ("awkward"), bit 5 is 16 ("thick").
    #[test]
    fn awkward_thick_and_mundane_are_the_prefix_table_entries() {
        assert_eq!(POTION_PREFIXES[8], "potion.prefix.awkward");
        assert_eq!(POTION_PREFIXES[16], "potion.prefix.thick");
        let lang = Lang::load(LANG);
        assert_eq!(hover_name(&stack(16), &lang), "Awkward Potion");
    }

    #[test]
    fn a_potion_without_effects_says_no_effects_in_grey() {
        let lang = Lang::load(LANG);
        assert_eq!(tooltip(&stack(16), false, &lang), vec!["Awkward Potion", "\u{a7}7No Effects"]);
        assert_eq!(tooltip(&stack(8192), false, &lang), vec!["Mundane Potion", "\u{a7}7No Effects"]);
        assert_eq!(tooltip(&stack(0), false, &lang), vec!["Water Bottle"]);
    }

    #[test]
    fn effect_lines_carry_the_amplifier_and_the_duration() {
        let lang = Lang::load(LANG);
        assert_eq!(tooltip(&stack(8193), false, &lang), vec!["Potion of Regeneration", "\u{a7}7Regeneration (0:45)"]);
        assert_eq!(tooltip(&stack(8225), false, &lang), vec!["Potion of Regeneration", "\u{a7}7Regeneration II (0:22)"]);
        assert_eq!(tooltip(&stack(8196), false, &lang)[1], "\u{a7}cPoison (0:45)");
        assert_eq!(
            tooltip(&stack(8194), false, &lang),
            vec!["Potion of Swiftness", "\u{a7}7Speed (3:00)", "", "\u{a7}5When Drank:", "\u{a7}9+20% Speed"]
        );
    }

    /// The colour and the bottle of the sprite follow the damage value: water blue without effects, the splash bottle from bit 14.
    #[test]
    fn the_liquid_colour_and_bottle_follow_the_damage() {
        assert_eq!(build(0).tint, [0x385dc6, 0xffffff]);
        assert_eq!(build(16).tint[0], 0x385dc6);
        assert_eq!(build(8193).tint[0], 0xcd5cab);
        assert_eq!(build(16).sprite, [Some("potion_overlay"), Some("potion_bottle_drinkable")]);
        assert_eq!(build(16 | 16384).sprite[1], Some("potion_bottle_splash"));
        assert!(!build(16).glint);
        assert!(build(8193).glint);
    }

    /// A slot packet of the open brewing stand (`Event::Slot` stores through `slot_of_mut`) replaces the stack, damage value included: the
    /// bottle named and drawn afterwards is the brewed one, not the water bottle that was there.
    #[test]
    fn a_slot_update_of_the_brewing_stand_changes_the_potion_shown() {
        use mc_core::menu::{slot_of_mut, MenuKind};
        let mut inv = mc_core::inventory::PlayerInventory::default();
        let mut open = crate::player::OpenContainer::new(MenuKind::Brewing(0, 0, 0), "container.brewing");
        let lang = Lang::load(LANG);
        *slot_of_mut(&mut inv, &mut open.menu, 0).expect("the first potion slot") = Some(stack(0));
        let shown = |inv: &mut mc_core::inventory::PlayerInventory, open: &mut crate::player::OpenContainer| {
            let s = slot_of_mut(inv, &mut open.menu, 0).and_then(|s| s.clone()).expect("a potion");
            (hover_name(&s, &lang), crate::item_render::gui(&s).map(|g| g.tint[0]))
        };
        assert_eq!(shown(&mut inv, &mut open), ("Water Bottle".to_string(), Some(0x385dc6)));
        // the brew finishes: the server sends the slot again with the awkward damage value, and a regeneration potion later
        *slot_of_mut(&mut inv, &mut open.menu, 0).unwrap() = Some(stack(16));
        assert_eq!(shown(&mut inv, &mut open).0, "Awkward Potion");
        *slot_of_mut(&mut inv, &mut open.menu, 0).unwrap() = Some(stack(8193));
        assert_eq!(shown(&mut inv, &mut open), ("Potion of Regeneration".to_string(), Some(0xcd5cab)));
    }

    /// The GUI data is looked up by the damage value, not once per item (the table fell back to damage 0 for a value it had not recorded).
    #[test]
    fn the_item_gui_is_looked_up_by_the_damage_value_not_cached_per_item() {
        let (a, b) = (crate::item_render::gui(&stack(16)).unwrap(), crate::item_render::gui(&stack(0)).unwrap());
        assert_ne!(a.tooltip, b.tooltip);
        assert!(std::ptr::eq(a, crate::item_render::gui(&stack(16)).unwrap()));
    }

    /// A potion without effects is named by the prefix `PotionHelper.getPrefix` picks: flags 5..1 of the damage value as a five-bit index,
    /// which is `(damage >> 1) & 31`.
    #[test]
    fn the_prefix_of_every_potion_without_effects_is_the_five_bits_from_bit_one() {
        let mut n = 0;
        for meta in 1..=32767 {
            if potion::status_effects(meta).is_some_and(|e| !e.is_empty()) {
                continue;
            }
            let want = format!("{} {}", marker(POTION_PREFIXES[((meta >> 1) & 31) as usize]), marker("item.potion.name"));
            assert_eq!(build(meta).tooltip[0], want, "damage {meta}");
            n += 1;
        }
        assert!(n > 1000, "{n} potions without effects");
    }

    #[test]
    fn modifier_numbers_use_the_hash_dot_hash_format() {
        assert_eq!(modifier_format(20.000000298023224), "20");
        assert_eq!(modifier_format(0.5), "0.5");
        assert_eq!(modifier_format(130.0), "130");
        assert_eq!(modifier_format(0.0004), "0");
    }
}
