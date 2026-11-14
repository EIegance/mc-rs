//! CUSTOM-ART A1: ids, tables, recipes, NBT, comparator signal, strip (the world-level cases are `world/ca_tests.rs`).

use super::strip::{painting_drop, strip_block, strip_slots, strip_stack, Stripped};
use super::tag::{item_name, clean_text, DiscLook, tooltip_lines, valid_hash, DiscTag, PaintingTag, TEXT_MAX};
use super::*;
use crate::nbt::{Nbt, NbtCompound};

const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn painting() -> PaintingTag {
    PaintingTag { hash: HASH.into(), w: 3, h: 2, title: "Sunset".into(), author: "Steve".into(), clear: false }
}

fn disc() -> DiscTag {
    DiscTag { hash: HASH.into(), title: "Song".into(), author: "Alex".into(), seconds: 215, signal: 7, look: DiscLook { pattern: 3, color_a: 1, color_b: 14 } }
}

fn grid(cells: &[Option<(i32, i32)>; 9]) -> Vec<Option<ItemStack>> {
    cells.iter().map(|c| c.map(|(id, meta)| ItemStack::new(id, 1, if meta == ANY { 3 } else { meta }))).collect()
}

fn craft_grid(items: &[Option<ItemStack>]) -> Option<ItemStack> {
    craft(&Grid { width: 3, height: 3, items })
}

#[test]
fn the_ids_are_frozen_and_clear_of_the_other_ranges() {
    // worlds store these numbers; changing one is a world format change
    assert_eq!((EASEL, DISC_LATHE, CUSTOM_PAINTING, BLANK_DISC, CUSTOM_DISC), (232, 233, 2400, 2401, 2402));
    assert_eq!((WINDOW_EASEL, WINDOW_DISC_LATHE), (13, 14));
    assert_eq!((BLOCK_FIRST, BLOCK_LAST, ITEM_FIRST, ITEM_LAST), (232, 239, 2400, 2419));
    // beside the backports' 200..=231 / 2300..=2399, 1.6.4's last block (173) and last record (2267), below 256 (no extra nibble), above the window 12
    assert!(BLOCK_FIRST > *mc_backports::ids::BLOCK_RANGE.end() as i32 && BLOCK_LAST < 256);
    assert!(ITEM_FIRST > *mc_backports::ids::ITEM_RANGE.end() as i32);
    const { assert!(WINDOW_EASEL > mc_backports::ids::WINDOW_STONECUTTER) };
    for id in [EASEL, DISC_LATHE] {
        assert!(block_props(id).is_some() && is_reserved(id) && is_block(id), "{id}");
    }
    for id in [CUSTOM_PAINTING, BLANK_DISC, CUSTOM_DISC] {
        assert!(item_props(id).is_some() && is_reserved(id) && !is_block(id), "{id}");
    }
    // the reserved-but-unused ids and everything else are nobody's
    for id in [231, 234, 239, 240, 2399, 2403, 2419, 2420, 0, 1, 58, 84, 173, 2256, 2267] {
        assert!(block_props(id).is_none() && item_props(id).is_none(), "{id}");
    }
    assert!(is_reserved(239) && is_reserved(2419) && !is_reserved(231) && !is_reserved(240) && !is_reserved(2399) && !is_reserved(2420));
}

#[test]
fn the_registries_answer_for_the_new_ids_and_not_for_their_neighbours() {
    for (id, key, class) in [(EASEL, "ca.easel", "EaselBlock"), (DISC_LATHE, "ca.discLathe", "DiscLatheBlock")] {
        let b = crate::block::by_id(id).expect("registered");
        assert_eq!((b.key, b.class, b.id), (Some(key), class, id));
        assert!(b.solid_render && b.is_cube && b.opacity == 255 && !b.has_block_entity && b.light == 0);
        assert_eq!(crate::block::opacity(id), 255, "the compact opacity table has the row");
        let item = crate::item::by_id(id).expect("the block item");
        assert_eq!((item.max_stack_size, item.max_damage, item.has_custom_data), (64, 0, false));
    }
    assert_eq!(crate::item::by_id(CUSTOM_PAINTING).unwrap().max_stack_size, 64);
    assert_eq!(crate::item::by_id(BLANK_DISC).unwrap().max_stack_size, 64);
    assert_eq!(crate::item::by_id(CUSTOM_DISC).unwrap().max_stack_size, 1, "a disc stacks to 1 like every record");
    // neighbours stay unregistered (the loader erases them as before)
    for id in [231, 234, 255] {
        assert!(crate::block::registered(id).is_none(), "block {id}");
    }
    for id in [2403, 2419, 2420] {
        assert!(crate::item::registered(id).is_none(), "item {id}");
    }
    // the vanilla tables are untouched
    assert_eq!(crate::block::by_id(58).unwrap().class, "CraftingTableBlock");
    assert!(crate::item::by_id(321).is_some() && crate::item::by_id(2256).is_some());
}

#[test]
fn the_names_are_english_and_the_display_name_lookup_finds_them() {
    for (id, name) in [(EASEL, "Easel"), (DISC_LATHE, "Disc Lathe"), (CUSTOM_PAINTING, "Custom Painting"), (BLANK_DISC, "Blank Disc"), (CUSTOM_DISC, "Custom Disc")] {
        assert_eq!(display_name(id), Some(name));
        assert_eq!(crate::item_display_names::display_name(id, 0), name);
    }
    assert_eq!(display_name(2403), None);
    assert_eq!(crate::item_display_names::display_name(2403, 0), "item.2403.name");
}

#[test]
fn the_painting_sizes_are_all_of_vanillas_plus_three_by_two_and_the_odd_ones() {
    let mut vanilla: Vec<(i32, i32)> = crate::entity::MOTIVES.iter().map(|m| (m.1 / 16, m.2 / 16)).collect();
    vanilla.sort();
    vanilla.dedup();
    assert_eq!(vanilla, [(1, 1), (1, 2), (2, 1), (2, 2), (4, 2), (4, 3), (4, 4)], "1.6.4's sizes in blocks");
    let mut want = vanilla.clone();
    want.extend([(3, 2), (3, 1), (1, 3), (3, 3)]);
    want.sort();
    let mut got = SIZES.to_vec();
    got.sort();
    assert_eq!(got, want);
    assert!(SIZES.windows(2).all(|w| w[0].0 * w[0].1 <= w[1].0 * w[1].1), "by area");
    assert!(size_allowed(3, 2) && !size_allowed(2, 3) && size_allowed(3, 3) && size_allowed(3, 1) && size_allowed(1, 3) && !size_allowed(4, 1) && !size_allowed(1, 4) && !size_allowed(5, 5) && !size_allowed(0, 0) && !size_allowed(-1, 1));
    // 1 or 2 dye of any kind
    assert!(SIZES.iter().all(|&(w, h)| (1..=2).contains(&dye_cost(w, h))));
    assert_eq!((dye_cost(1, 1), dye_cost(2, 2), dye_cost(3, 1), dye_cost(1, 3), dye_cost(3, 2), dye_cost(3, 3), dye_cost(4, 4)), (1, 1, 1, 1, 2, 2, 2));
}

#[test]
fn the_switch_is_per_thread_scoped_and_off_by_default() {
    assert!(!active(), "a process that never sets it is vanilla");
    scoped(true, || {
        assert!(active());
        scoped(false, || assert!(!active()));
        assert!(active());
    });
    assert!(!active());
}

#[test]
fn the_recipes_give_the_blocks_and_the_blank_disc_only_while_the_switch_is_on() {
    let want = [(&EASEL_GRID, EASEL), (&LATHE_GRID, DISC_LATHE), (&BLANK_GRID, BLANK_DISC)];
    for (cells, id) in want {
        let items = grid(cells);
        assert!(craft_grid(&items).is_none(), "off: no recipe for {id}");
        assert!(!crafts(id));
        scoped(true, || {
            let r = craft_grid(&items).expect("recipe");
            assert_eq!((r.id, r.size, r.metadata), (id, 1, 0));
            assert!(crafts(id));
            // the whole crafting manager finds it too (no world needed)
            let r = crate::crafting::result(&Grid { width: 3, height: 3, items: &items }).expect("through the manager");
            assert_eq!(r.id, id);
        });
    }
    scoped(true, || {
        assert!(!crafts(CUSTOM_PAINTING) && !crafts(CUSTOM_DISC), "the Easel and the Disc Lathe make those");
        // any wool, any planks, charcoal for coal
        let mut easel = grid(&EASEL_GRID);
        easel[4] = Some(ItemStack::new(35, 1, 14));
        assert_eq!(craft_grid(&easel).map(|r| r.id), Some(EASEL));
        let mut writer = grid(&LATHE_GRID);
        writer[7] = Some(ItemStack::new(5, 1, 2));
        assert_eq!(craft_grid(&writer).map(|r| r.id), Some(DISC_LATHE));
        let mut blank = grid(&BLANK_GRID);
        blank[1] = Some(ItemStack::new(263, 1, 1));
        assert_eq!(craft_grid(&blank).map(|r| r.id), Some(BLANK_DISC));
        // a wrong ingredient, a missing one, an empty grid
        let mut bad = grid(&EASEL_GRID);
        bad[4] = Some(ItemStack::new(1, 1, 0));
        assert!(craft_grid(&bad).is_none());
        bad[4] = None;
        assert!(craft_grid(&bad).is_none());
        assert!(craft_grid(&vec![None; 9]).is_none());
        // a small grid (the 2x2 inventory) never matches a 3x3 recipe
        let small: Vec<Option<ItemStack>> = vec![Some(ItemStack::new(280, 1, 0)); 4];
        assert!(craft(&Grid { width: 2, height: 2, items: &small }).is_none());
        // the recipes do not shadow a vanilla one: a crafting table (4 planks) is still a crafting table
        let table: Vec<Option<ItemStack>> = vec![Some(ItemStack::new(5, 1, 0)), Some(ItemStack::new(5, 1, 0)), None, Some(ItemStack::new(5, 1, 0)), Some(ItemStack::new(5, 1, 0)), None, None, None, None];
        assert_eq!(crate::crafting::result(&Grid { width: 3, height: 3, items: &table }).map(|r| r.id), Some(58));
    });
}

#[test]
fn the_creative_inventory_offers_the_blocks_and_the_blank_disc_while_on() {
    for id in [EASEL, DISC_LATHE, BLANK_DISC, CUSTOM_PAINTING, CUSTOM_DISC, 58] {
        assert!(!in_creative(id), "off: {id}");
    }
    scoped(true, || {
        assert!(in_creative(EASEL) && in_creative(DISC_LATHE) && in_creative(BLANK_DISC));
        assert!(!in_creative(CUSTOM_PAINTING) && !in_creative(CUSTOM_DISC) && !in_creative(58));
    });
}

// ---------------------------------------------------------------------------------------------------------------- NBT

#[test]
fn hash_and_text_checks() {
    assert!(valid_hash(HASH));
    for bad in ["", "abc", &HASH[..63], &format!("{HASH}0"), &HASH.to_uppercase(), "../../../etc/passwd", &"g".repeat(64), &format!("{}/", &HASH[..63]), &format!("{}\0", &HASH[..63])] {
        assert!(!valid_hash(bad), "{bad:?}");
    }
    assert_eq!(clean_text("  Hello \u{a7}cWorld\u{7}\n "), "Hello cWorld");
    assert_eq!(clean_text("\u{a7}\u{a7}"), "");
    assert_eq!(clean_text(&"x".repeat(100)).len(), TEXT_MAX);
    // characters, not bytes: 32 two-byte characters survive whole
    assert_eq!(clean_text(&"\u{e9}".repeat(40)).chars().count(), TEXT_MAX);
    assert_eq!(clean_text("end   \u{a7}\u{a7}"), "end");
}

#[test]
fn a_painting_stack_round_trips_through_its_tag_and_through_the_save_format() {
    let s = painting().to_stack();
    assert_eq!((s.id, s.size, s.metadata), (CUSTOM_PAINTING, 1, 0));
    assert_eq!(PaintingTag::from_stack(&s), Some(painting()));
    // a stack saved in a chest keeps its tag and its id (the id must be registered or the loader drops the stack)
    let mut saved = NbtCompound::new();
    s.write_nbt(&mut saved);
    let bytes = crate::nbt::write_ref(&mc_jvm::JString::from(""), &saved).expect("writes");
    let back = crate::nbt::read(&bytes).expect("reads").compound;
    let loaded = crate::chunk::read_item_stack_pub(&back).expect("reads").expect("a registered item");
    assert_eq!(PaintingTag::from_stack(&loaded), Some(painting()));
    assert!(loaded.copy().nbt.is_some(), "copy keeps the tag");
}

#[test]
fn a_disc_stack_round_trips_and_clamps_its_signal() {
    let s = disc().to_stack();
    assert_eq!((s.id, s.size), (CUSTOM_DISC, 1));
    assert_eq!(DiscTag::from_stack(&s), Some(disc()));
    let mut saved = NbtCompound::new();
    s.write_nbt(&mut saved);
    let loaded = crate::chunk::read_item_stack_pub(&saved).unwrap().unwrap();
    assert_eq!(DiscTag::from_stack(&loaded), Some(disc()));
    // an out-of-range signal is clamped on the way in and on the way out
    for (given, kept) in [(0, 1), (-5, 1), (1, 1), (15, 15), (16, 15), (i32::MAX, 15)] {
        assert_eq!(DiscTag { signal: given, ..disc() }.to_stack().nbt.as_ref().and_then(|t| t.get_compound("CustomArt")).and_then(|c| c.get_int("Signal")), Some(kept));
    }
    let mut raw = disc().to_nbt();
    raw.put("Signal", Nbt::Int(99));
    assert_eq!(DiscTag::from_nbt(&raw).map(|t| t.signal), Some(15));
    raw.remove("Signal");
    assert_eq!(DiscTag::from_nbt(&raw).map(|t| t.signal), Some(1), "a missing signal is the default");
}

#[test]
fn text_from_a_player_is_cleaned_on_the_way_in_and_on_the_way_out() {
    let dirty = PaintingTag { title: "\u{a7}4Red\u{1}".into(), author: " ".repeat(5) + &"A".repeat(60), ..painting() };
    let s = dirty.to_stack();
    let got = PaintingTag::from_stack(&s).unwrap();
    assert_eq!(got.title, "4Red");
    assert_eq!(got.author.len(), TEXT_MAX);
    // a tag written by something else (a hand-made stack) is cleaned when read
    let mut raw = painting().to_nbt();
    raw.put("Title", Nbt::String(mc_jvm::JString::from("\u{a7}kEvil\u{0}")));
    assert_eq!(PaintingTag::from_nbt(&raw).unwrap().title, "kEvil");
}

#[test]
fn hostile_or_broken_tags_read_as_none_and_never_panic() {
    // painting: bad hash, bad sizes, wrong types, missing fields
    for edit in [
        |c: &mut NbtCompound| c.put("Hash", Nbt::String(mc_jvm::JString::from("../../x"))),
        |c: &mut NbtCompound| c.put("Hash", Nbt::Int(1)),
        |c: &mut NbtCompound| c.put("W", Nbt::Int(5)),
        |c: &mut NbtCompound| c.put("W", Nbt::Int(0)),
        |c: &mut NbtCompound| c.put("H", Nbt::Int(-1)),
        |c: &mut NbtCompound| c.put("H", Nbt::Int(i32::MAX)),
        |c: &mut NbtCompound| c.put("W", Nbt::Short(3)),
        |c: &mut NbtCompound| c.put("W", Nbt::String(mc_jvm::JString::from("3"))),
        |c: &mut NbtCompound| c.remove("Hash"),
        |c: &mut NbtCompound| c.remove("W"),
        |c: &mut NbtCompound| c.remove("H"),
    ] {
        let mut c = painting().to_nbt();
        edit(&mut c);
        assert!(PaintingTag::from_nbt(&c).is_none());
    }
    // a missing title / author is only empty
    let mut c = painting().to_nbt();
    c.remove("Title");
    c.remove("Author");
    assert_eq!(PaintingTag::from_nbt(&c).map(|t| (t.title, t.author)), Some((String::new(), String::new())));
    // disc: bad hash, lengths out of range, wrong types
    for edit in [
        |c: &mut NbtCompound| c.put("Hash", Nbt::String(mc_jvm::JString::from("short"))),
        |c: &mut NbtCompound| c.put("Seconds", Nbt::Int(0)),
        |c: &mut NbtCompound| c.put("Seconds", Nbt::Int(-3)),
        |c: &mut NbtCompound| c.put("Seconds", Nbt::Int(DISC_SECONDS_MAX + 1)),
        |c: &mut NbtCompound| c.put("Seconds", Nbt::Long(60)),
        |c: &mut NbtCompound| c.remove("Seconds"),
        |c: &mut NbtCompound| c.remove("Hash"),
    ] {
        let mut c = disc().to_nbt();
        edit(&mut c);
        assert!(DiscTag::from_nbt(&c).is_none());
    }
    assert!(DiscTag::from_nbt(&DiscTag { seconds: DISC_SECONDS_MAX, ..disc() }.to_nbt()).is_some());
    assert!(DiscTag::from_nbt(&DiscTag { seconds: 360, ..disc() }.to_nbt()).is_some(), "the 6 minute default fits");
    // stacks: no tag, an empty tag, the wrong item, a tag under another key, the key holding a non-compound
    assert!(PaintingTag::from_stack(&ItemStack::new(CUSTOM_PAINTING, 1, 0)).is_none());
    let mut empty = ItemStack::new(CUSTOM_PAINTING, 1, 0);
    empty.nbt = Some(NbtCompound::new());
    assert!(PaintingTag::from_stack(&empty).is_none());
    let mut wrong_item = painting().to_stack();
    wrong_item.id = CUSTOM_DISC;
    assert!(PaintingTag::from_stack(&wrong_item).is_none() && DiscTag::from_stack(&wrong_item).is_none());
    let mut odd = ItemStack::new(CUSTOM_PAINTING, 1, 0);
    let mut t = NbtCompound::new();
    t.put("CustomArt", Nbt::Int(5));
    odd.nbt = Some(t);
    assert!(PaintingTag::from_stack(&odd).is_none());
    assert!(PaintingTag::from_stack(&ItemStack::new(1, 1, 0)).is_none() && DiscTag::from_stack(&ItemStack::new(2256, 1, 0)).is_none());
}

#[test]
fn the_tooltips_name_the_art() {
    assert_eq!(tooltip_lines(&painting().to_stack()), ["Sunset", "by Steve", "3 x 2"]);
    assert_eq!(tooltip_lines(&disc().to_stack()), ["by Alex", "3:35"]);
    assert_eq!(tooltip_lines(&DiscTag { seconds: 360, title: String::new(), author: String::new(), ..disc() }.to_stack()), ["6:00"]);
    assert_eq!(item_name(&disc().to_stack()).as_deref(), Some("Song"), "DISC-NAME: the item is named after the track");
    assert_eq!(item_name(&DiscTag { title: String::new(), ..disc() }.to_stack()), None, "an untitled disc keeps the item's name");
    assert_eq!(item_name(&painting().to_stack()), None);
    assert_eq!(item_name(&ItemStack::new(CUSTOM_DISC, 1, 0)), None, "a disc without a tag");
    assert!(tooltip_lines(&ItemStack::new(CUSTOM_PAINTING, 1, 0)).is_empty(), "a stack without art has no lines");
    assert!(tooltip_lines(&ItemStack::new(BLANK_DISC, 1, 0)).is_empty() && tooltip_lines(&ItemStack::new(1, 1, 0)).is_empty());
}

// ---------------------------------------------------------------------------------------------------------------- comparator

#[test]
fn the_jukebox_signal_is_the_stored_one_for_a_custom_disc_and_vanillas_for_the_rest() {
    // 1.6.4: record id + 1 - 2256
    assert_eq!(jukebox_signal(&ItemStack::new(2256, 1, 0)), 1);
    assert_eq!(jukebox_signal(&ItemStack::new(2267, 1, 0)), 12);
    for signal in 1..=15 {
        assert_eq!(jukebox_signal(&DiscTag { signal, ..disc() }.to_stack()), signal);
    }
    // never the raw id (147), also for a disc with no or a broken tag
    assert_eq!(jukebox_signal(&ItemStack::new(CUSTOM_DISC, 1, 0)), 1);
    let mut broken = disc().to_stack();
    broken.nbt.as_mut().unwrap().put("CustomArt", Nbt::Int(1));
    assert_eq!(jukebox_signal(&broken), 1);
}

// ---------------------------------------------------------------------------------------------------------------- strip

#[test]
fn the_strip_routine_turns_art_content_into_vanilla_stand_ins() {
    assert_eq!((strip_block(EASEL), strip_block(DISC_LATHE), strip_block(1), strip_block(0), strip_block(234)), (Some(58), Some(84), None, None, None));
    let mut p = painting().to_stack();
    p.size = 3;
    let cases = [
        (ItemStack::new(EASEL, 2, 0), Some((58, 2))),
        (ItemStack::new(DISC_LATHE, 1, 0), Some((84, 1))),
        (p, Some((PAINTING_ITEM, 3))),
        (disc().to_stack(), Some((2256, 1))),
        (ItemStack::new(CUSTOM_DISC, 1, 0), Some((2256, 1))),
        (ItemStack::new(BLANK_DISC, 5, 0), None),
    ];
    for (s, want) in cases {
        match (strip_stack(&s), want) {
            (Stripped::Replace(r), Some((id, size))) => {
                assert_eq!((r.id, r.size, r.metadata), (id, size, 0));
                assert!(r.nbt.is_none(), "the art tag is gone");
            }
            (Stripped::Remove, None) => {}
            (other, want) => panic!("{} -> {other:?}, wanted {want:?}", s.id),
        }
    }
    for id in [1, 58, 84, 321, 2256, 2403, 0] {
        assert!(matches!(strip_stack(&ItemStack::new(id, 1, 0)), Stripped::Keep), "{id}");
    }
    assert_eq!((painting_drop().id, painting_drop().size), (PAINTING_ITEM, 1));
}

#[test]
fn strip_slots_handles_empty_inventories_and_mixed_ones() {
    assert_eq!(strip_slots(&mut []), 0);
    let mut empty: Vec<Option<ItemStack>> = vec![None; 27];
    assert_eq!(strip_slots(&mut empty), 0);
    assert!(empty.iter().all(Option::is_none));
    let mut slots = vec![None, Some(ItemStack::new(EASEL, 1, 0)), Some(ItemStack::new(1, 64, 0)), Some(ItemStack::new(BLANK_DISC, 1, 0)), Some(disc().to_stack()), None];
    assert_eq!(strip_slots(&mut slots), 3);
    let ids: Vec<Option<i32>> = slots.iter().map(|s| s.as_ref().map(|s| s.id)).collect();
    assert_eq!(ids, [None, Some(58), Some(1), None, Some(2256), None]);
    assert_eq!(strip_slots(&mut slots), 0, "stripping twice changes nothing more");
}

// ---------------------------------------------------------------------------------------------------------------- the Disc Lathe (A5)

#[test]
fn the_lathe_takes_blank_custom_and_vanilla_discs_only() {
    for id in [BLANK_DISC, CUSTOM_DISC, 2256, 2261, 2267] {
        assert!(lathe_accepts(&ItemStack::new(id, 1, 0)), "{id}");
    }
    for id in [2255, 2268, CUSTOM_PAINTING, EASEL, DISC_LATHE, 1, 84] {
        assert!(!lathe_accepts(&ItemStack::new(id, 1, 0)), "{id}");
    }
    assert!(!lathe_accepts(&ItemStack::new(BLANK_DISC, 0, 0)), "an empty stack");
}

#[test]
fn the_lathe_writes_one_disc_of_the_input_into_the_output() {
    let mut g = vec![Some(ItemStack::new(BLANK_DISC, 2, 0)), None];
    assert_eq!(lathe_write(&mut g, &disc()), Ok(()));
    assert_eq!(g[0].as_ref().map(|s| s.size), Some(1));
    assert_eq!(g[1].as_ref().and_then(DiscTag::from_stack), Some(disc()));
    assert_eq!(lathe_write(&mut g, &disc()), Err(LatheRefusal::OutputFull));
    assert_eq!(g[0].as_ref().map(|s| s.size), Some(1), "nothing used");
    g[1] = None;
    assert_eq!(lathe_write(&mut g, &disc()), Ok(()));
    assert!(g[0].is_none(), "the last disc used up");
    g[1] = None;
    assert_eq!(lathe_write(&mut g, &disc()), Err(LatheRefusal::NoInput));
    g[0] = Some(ItemStack::new(1, 1, 0));
    assert_eq!(lathe_write(&mut g, &disc()), Err(LatheRefusal::NoInput), "not a disc");
    // a custom disc is written again, a vanilla record becomes a custom one
    for id in [CUSTOM_DISC, 2260] {
        let mut g = vec![Some(ItemStack::new(id, 1, 0)), None];
        assert_eq!(lathe_write(&mut g, &disc()), Ok(()));
        assert!(g[0].is_none());
    }
    assert_eq!(lathe_write(&mut [], &disc()), Err(LatheRefusal::NoInput));
}

#[test]
fn the_lathe_menu_takes_one_disc_refuses_the_output_moves_by_shift_click_and_gives_both_back() {
    use crate::inventory::PlayerInventory;
    use crate::menu::{Menu, MenuEvent, MenuKind, PlayerMenu};
    let mut inv = PlayerInventory::default();
    let mut menu = PlayerMenu::new(MenuKind::DiscLathe(1, 2, 3));
    assert_eq!((menu.grid.len(), menu.slots(), menu.main_start()), (2, 38, 2));
    inv.items[0] = Some(ItemStack::new(BLANK_DISC, 5, 0));
    inv.items[1] = Some(ItemStack::new(1, 10, 0));
    {
        let mut m = Menu { inv: &mut inv, menu: &mut menu, creative: false, events: Vec::new(), world: None };
        // hotbar 0 is menu slot 29: pick up, put one in the input (it holds one), none in the output
        m.click(29, 0, 0);
        m.click(0, 0, 0);
        m.click(1, 0, 0);
        m.click(29, 0, 0);
    }
    assert_eq!(menu.grid[0].as_ref().map(|s| (s.id, s.size)), Some((BLANK_DISC, 1)));
    assert!(menu.grid[1].is_none());
    assert_eq!(inv.items[0].as_ref().map(|s| s.size), Some(4));
    // a shift-click of stone does not go into the input; the written disc goes to the player by shift-click
    menu.grid[1] = Some(disc().to_stack());
    {
        let mut m = Menu { inv: &mut inv, menu: &mut menu, creative: false, events: Vec::new(), world: None };
        m.click(30, 0, 1);
        m.click(1, 0, 1);
    }
    assert!(menu.grid[1].is_none());
    assert_eq!(menu.grid[0].as_ref().map(|s| s.id), Some(BLANK_DISC));
    assert!(inv.items.iter().flatten().any(|s| s.id == CUSTOM_DISC));
    assert!(inv.items.iter().flatten().any(|s| s.id == 1 && s.size == 10), "the stone stayed in the player's inventory");
    // closing gives both back
    menu.grid[1] = Some(disc().to_stack());
    let mut m = Menu { inv: &mut inv, menu: &mut menu, creative: false, events: Vec::new(), world: None };
    m.close();
    let dropped: Vec<i32> = m.events.iter().filter_map(|e| if let MenuEvent::Drop(s) = e { Some(s.id) } else { None }).collect();
    assert_eq!(dropped, vec![BLANK_DISC, CUSTOM_DISC]);
}

// ---------------------------------------------------------------------------------------------------------------- the Easel (A4)

fn canvas(painting: i32, dye: i32) -> Vec<Option<ItemStack>> {
    vec![(painting > 0).then(|| ItemStack::new(PAINTING_ITEM, painting, 0)), (dye > 0).then(|| ItemStack::new(DYE_ITEM, dye, 4)), None]
}

#[test]
fn the_easel_uses_one_painting_and_the_dye_the_size_costs() {
    // 1 dye up to 4 blocks of area, 2 above
    for ((w, h), cost) in [((1, 1), 1), ((2, 1), 1), ((2, 2), 1), ((3, 1), 1), ((1, 3), 1), ((3, 3), 2), ((3, 2), 2), ((4, 2), 2), ((4, 3), 2), ((4, 4), 2)] {
        assert_eq!(dye_cost(w, h), cost, "{w}x{h}");
        let tag = PaintingTag { w, h, ..painting() };
        let mut g = canvas(2, 5);
        assert_eq!(easel_write(&mut g, &tag, false), Ok(()));
        assert_eq!(g[0].as_ref().map(|s| s.size), Some(1), "one painting used");
        assert_eq!(g[1].as_ref().map(|s| s.size), Some(5 - cost), "{w}x{h}");
        let out = g[2].as_ref().expect("the written painting");
        assert_eq!(PaintingTag::from_stack(out), Some(tag));
    }
    // the last painting and the last dye empty their slots
    let mut g = canvas(1, 1);
    assert_eq!(easel_write(&mut g, &painting_of(1, 1), false), Ok(()));
    assert!(g[0].is_none() && g[1].is_none() && g[2].is_some());
}

fn painting_of(w: i32, h: i32) -> PaintingTag {
    PaintingTag { w, h, ..painting() }
}

#[test]
fn the_easel_refuses_without_the_materials_with_a_full_output_or_a_bad_size() {
    let t = painting_of(4, 3);
    let mut g = canvas(1, 1);
    assert_eq!(easel_write(&mut g, &t, false), Err(EaselRefusal::NoMaterial), "4x3 needs 2 dye");
    assert_eq!(easel_write(&mut canvas(0, 5), &t, false), Err(EaselRefusal::NoMaterial), "no painting");
    assert_eq!(easel_write(&mut canvas(1, 0), &t, false), Err(EaselRefusal::NoMaterial), "no dye");
    // the wrong item in a slot is not a canvas
    let mut wrong = canvas(1, 5);
    wrong[0] = Some(ItemStack::new(280, 1, 0));
    assert_eq!(easel_write(&mut wrong, &t, false), Err(EaselRefusal::NoMaterial));
    let mut full = canvas(1, 5);
    full[2] = Some(painting().to_stack());
    assert_eq!(easel_write(&mut full, &t, false), Err(EaselRefusal::OutputFull));
    assert_eq!(easel_write(&mut canvas(1, 5), &painting_of(5, 5), false), Err(EaselRefusal::BadSize));
    assert_eq!(easel_write(&mut canvas(1, 5), &painting_of(0, 1), false), Err(EaselRefusal::BadSize));
    assert_eq!(easel_write(&mut [], &t, false), Err(EaselRefusal::NoMaterial));
    // a refusal changes nothing
    let mut g = canvas(1, 1);
    let before = format!("{g:?}");
    let _ = easel_write(&mut g, &t, false);
    assert_eq!(format!("{g:?}"), before);
}

#[test]
fn a_creative_player_pays_nothing_and_needs_no_inputs() {
    let mut g = canvas(0, 0);
    assert_eq!(easel_write(&mut g, &painting(), true), Ok(()));
    assert!(g[0].is_none() && g[1].is_none());
    assert_eq!(PaintingTag::from_stack(g[2].as_ref().unwrap()), Some(painting()));
    // the checks that are not about cost stay
    assert_eq!(easel_write(&mut canvas(0, 0), &painting_of(7, 7), true), Err(EaselRefusal::BadSize));
    let mut full = canvas(0, 0);
    full[2] = Some(painting().to_stack());
    assert_eq!(easel_write(&mut full, &painting(), true), Err(EaselRefusal::OutputFull));
}

#[test]
fn the_easel_menu_takes_a_painting_and_dye_only_and_gives_everything_back() {
    use crate::inventory::PlayerInventory;
    use crate::menu::{Menu, MenuEvent, MenuKind, PlayerMenu};
    let mut inv = PlayerInventory::default();
    let mut menu = PlayerMenu::new(MenuKind::Easel(1, 2, 3));
    assert_eq!((menu.grid.len(), menu.slots(), menu.main_start()), (3, 39, 3));
    inv.items[0] = Some(ItemStack::new(PAINTING_ITEM, 3, 0));
    inv.items[1] = Some(ItemStack::new(DYE_ITEM, 6, 1));
    inv.items[2] = Some(ItemStack::new(1, 10, 0));
    {
        let mut m = Menu { inv: &mut inv, menu: &mut menu, creative: false, events: Vec::new(), world: None };
        // hotbar 0 is menu slot 30: the whole stack of paintings goes into slot 0 (no one-item limit)
        m.click(30, 0, 0);
        m.click(0, 0, 0);
        // dye (slot 31) into slot 1; the painting cannot go there, the dye cannot go into slot 0
        m.click(31, 0, 0);
        m.click(1, 0, 0);
        // stone into the canvas slot or the output: refused (it stays on the cursor, then goes back)
        m.click(32, 0, 0);
        m.click(0, 0, 0);
        m.click(2, 0, 0);
        m.click(32, 0, 0);
    }
    assert_eq!(menu.grid[0].as_ref().map(|s| (s.id, s.size)), Some((PAINTING_ITEM, 3)));
    assert_eq!(menu.grid[1].as_ref().map(|s| (s.id, s.size)), Some((DYE_ITEM, 6)));
    assert!(menu.grid[2].is_none());
    assert_eq!(inv.items[2].as_ref().map(|s| (s.id, s.size)), Some((1, 10)), "the stone is back");
    // the written painting leaves by shift-click; a shift-clicked painting and dye go to their slots, stone to the hotbar and back
    menu.grid[2] = Some(painting().to_stack());
    inv.items[3] = Some(ItemStack::new(PAINTING_ITEM, 2, 0));
    inv.items[4] = Some(ItemStack::new(DYE_ITEM, 1, 1));
    {
        let mut m = Menu { inv: &mut inv, menu: &mut menu, creative: false, events: Vec::new(), world: None };
        m.click(2, 0, 1);
        m.click(33, 0, 1);
        m.click(34, 0, 1);
    }
    assert!(menu.grid[2].is_none());
    assert!(inv.items.iter().flatten().any(|s| s.id == CUSTOM_PAINTING));
    assert_eq!(menu.grid[0].as_ref().map(|s| s.size), Some(5), "merged into the canvas slot");
    assert_eq!(menu.grid[1].as_ref().map(|s| s.size), Some(7), "merged into the dye slot");
    // closing gives all three back
    menu.grid[2] = Some(painting().to_stack());
    let mut m = Menu { inv: &mut inv, menu: &mut menu, creative: false, events: Vec::new(), world: None };
    m.close();
    let dropped: Vec<i32> = m.events.iter().filter_map(|e| if let MenuEvent::Drop(s) = e { Some(s.id) } else { None }).collect();
    assert_eq!(dropped, vec![PAINTING_ITEM, DYE_ITEM, CUSTOM_PAINTING]);
}

#[test]
fn a_discs_look_round_trips_through_the_tag_and_is_clamped() {
    let s = disc().to_stack();
    assert_eq!(DiscTag::from_stack(&s).unwrap().look, DiscLook { pattern: 3, color_a: 1, color_b: 14 });
    let mut saved = NbtCompound::new();
    s.write_nbt(&mut saved);
    let loaded = crate::chunk::read_item_stack_pub(&saved).unwrap().unwrap();
    assert_eq!(DiscTag::from_stack(&loaded).unwrap().look, disc().look);
    // out of range reads as the last valid value, a missing look as the default
    let mut raw = disc().to_nbt();
    raw.put("Pattern", Nbt::Int(99));
    raw.put("ColorA", Nbt::Int(-4));
    raw.put("ColorB", Nbt::Int(16));
    assert_eq!(DiscTag::from_nbt(&raw).unwrap().look, DiscLook { pattern: tag::DISC_PATTERNS - 1, color_a: 0, color_b: 15 });
    for k in ["Pattern", "ColorA", "ColorB"] {
        raw.remove(k);
    }
    assert_eq!(DiscTag::from_nbt(&raw).unwrap().look, DiscLook::default(), "a disc from before the look");
    assert_eq!(DiscLook { pattern: 200, color_a: 200, color_b: 3 }.clamped(), DiscLook { pattern: tag::DISC_PATTERNS - 1, color_a: 15, color_b: 3 });
    assert_eq!(DiscLook::new(1, 0, 15).rgb(), (0x1e1b1b, 0xf0f0f0));
}

/// DISC-LOOK-VANILLA: the twelve vanilla labels, the version key, and a disc of the old five-pattern look.
#[test]
fn the_look_is_versioned_and_an_old_disc_gets_the_default_label() {
    assert_eq!(tag::DISC_PATTERNS as usize, tag::DISC_PATTERN_NAMES.len());
    assert_eq!(&tag::DISC_PATTERN_NAMES[..3], &["13", "cat", "blocks"]);
    assert_eq!(tag::DISC_PATTERN_NAMES[11], "wait");
    // every pattern of the new look survives the tag
    for p in 0..tag::DISC_PATTERNS {
        let mut d = disc();
        d.look.pattern = p;
        let raw = d.to_stack().nbt.unwrap().get_compound(tag::KEY).unwrap().clone();
        assert_eq!(raw.get_int("LookV"), Some(tag::LOOK_VERSION));
        assert_eq!(DiscTag::from_nbt(&raw).unwrap().look.pattern, p);
    }
    // a disc written before `LookV` (patterns 0..5 of the invented set) keeps its colours and gets the default label, whatever its old number
    for old in 0..5 {
        let mut raw = disc().to_nbt();
        raw.remove("LookV");
        raw.put("Pattern", Nbt::Int(old));
        let look = DiscTag::from_nbt(&raw).unwrap().look;
        assert_eq!(look, DiscLook { pattern: tag::OLD_LOOK_PATTERN, color_a: 1, color_b: 14 }, "old pattern {old}");
    }
    // re-saving such a disc writes the new version
    let mut raw = disc().to_nbt();
    raw.remove("LookV");
    let again = DiscTag::from_nbt(&raw).unwrap().to_nbt();
    assert_eq!(again.get_int("LookV"), Some(tag::LOOK_VERSION));
    assert_eq!(again.get_int("Pattern"), Some(0));
}

#[test]
fn the_transparent_flag_is_stored_only_when_set_and_survives_the_stack_and_the_save() {
    // an opaque painting writes no flag at all (its tag is what older worlds hold)
    assert!(painting().to_nbt().get_int("Clear").is_none());
    assert!(!PaintingTag::from_nbt(&painting().to_nbt()).unwrap().clear);
    let clear = PaintingTag { clear: true, ..painting() };
    assert_eq!(clear.to_nbt().get_int("Clear"), Some(1));
    let s = clear.to_stack();
    assert_eq!(PaintingTag::from_stack(&s), Some(clear.clone()));
    // through the save format
    let mut saved = NbtCompound::new();
    s.write_nbt(&mut saved);
    let loaded = crate::chunk::read_item_stack_pub(&saved).unwrap().unwrap();
    assert_eq!(PaintingTag::from_stack(&loaded), Some(clear.clone()));
    // a transparent painting and an opaque one of the same picture are different art
    assert_ne!(PaintingTag::from_stack(&clear.to_stack()), PaintingTag::from_stack(&painting().to_stack()));
    // a flag of the wrong type or 0 reads as opaque, never as a failure
    let mut raw = painting().to_nbt();
    raw.put("Clear", Nbt::String(mc_jvm::JString::from("yes")));
    assert!(!PaintingTag::from_nbt(&raw).unwrap().clear);
    raw.put("Clear", Nbt::Int(0));
    assert!(!PaintingTag::from_nbt(&raw).unwrap().clear);
    // the Easel writes it into the output
    let mut g = canvas(1, 1);
    assert_eq!(easel_write(&mut g, &PaintingTag { clear: true, ..painting_of(1, 3) }, false), Ok(()));
    assert!(PaintingTag::from_stack(g[2].as_ref().unwrap()).unwrap().clear);
}
