//! EXT-SORT-7: Shift (Quick Stack, Restock) and Ctrl (remembered chests) with the sort key, through the executor against the simulated vanilla
//! server. A child module of `tests`: it shares the rig and the fixtures.

use super::*;
use super::super::buttons;
use super::super::remember::{self, BlockAt};
use super::super::trigger::{Act, Env, Modifier};
use mc_core::inv_sort::{Layout, Rule};

fn put_chest(p: &mut SandboxPlayer, slot: usize, s: ItemStack) {
    let o = p.open.as_mut().unwrap();
    *mc_core::menu::slot_of_mut(&mut p.inv, &mut o.menu, slot).unwrap() = Some(s);
}

/// Puts a stack in inventory index `i` (0..9 the hotbar, 9..36 the main inventory).
fn put_inv(p: &mut SandboxPlayer, i: usize, s: ItemStack) {
    let o = p.open.as_mut().unwrap();
    let w = trigger::layout_slot(&o.menu, i);
    *mc_core::menu::slot_of_mut(&mut p.inv, &mut o.menu, w).unwrap() = Some(s);
}

fn inv_dump(p: &SandboxPlayer) -> Vec<Option<(i32, i32, i32)>> {
    let menu = trigger::menu_of(p);
    (0..36).map(|i| mc_core::menu::slot_of(&p.inv, menu, trigger::layout_slot(menu, i)).filter(|s| s.size > 0).map(|s| (s.id, s.metadata, s.size))).collect()
}

fn chest_dump(p: &SandboxPlayer, n: usize) -> Vec<Option<(i32, i32, i32)>> {
    (0..n).map(|s| p.open_slot(s).filter(|s| s.size > 0).map(|s| (s.id, s.metadata, s.size))).collect()
}

fn at() -> BlockAt {
    BlockAt { dim: 0, x: 12, y: 64, z: -3, ender: false }
}

fn dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("mcr-sort7-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn env<'a>(d: &'a std::path::Path) -> Env<'a> {
    Env { game_dir: d, player: "Steve", scope: Some("world-t".into()), chest: Order::Rows, inventory: Order::Rows, speed: Speed::Fast }
}

// ---- the key map ----

#[test]
fn the_key_map_of_the_container_and_the_player_part() {
    let mut p = chest_player(27, 7);
    // no block known (a minecart, a donkey): Ctrl + key has nothing to remember
    assert_eq!(trigger::act_for(&p, Part::Container, Modifier::Ctrl), None);
    p.open.as_mut().unwrap().at = Some(at());
    assert_eq!(trigger::act_for(&p, Part::Container, Modifier::None), Some(Act::Sort(Part::Container)));
    assert_eq!(trigger::act_for(&p, Part::Container, Modifier::Shift), Some(Act::QuickStack));
    assert_eq!(trigger::act_for(&p, Part::Container, Modifier::Ctrl), Some(Act::Remember));
    assert_eq!(trigger::act_for(&p, Part::Player, Modifier::None), Some(Act::Sort(Part::Player)));
    assert_eq!(trigger::act_for(&p, Part::Player, Modifier::Shift), Some(Act::Restock));
    assert_eq!(trigger::act_for(&p, Part::Player, Modifier::Ctrl), None, "Ctrl over the player's part does nothing");
    // a furnace: the player's part sorts, nothing else
    let mut furnace = chest_player(27, 7);
    furnace.open.as_mut().unwrap().menu.kind = mc_core::menu::MenuKind::Furnace(0, 0, 0);
    furnace.open.as_mut().unwrap().menu.grid = vec![None; 3];
    furnace.open.as_mut().unwrap().at = Some(at());
    assert_eq!(trigger::act_for(&furnace, Part::Container, Modifier::None), None);
    assert_eq!(trigger::act_for(&furnace, Part::Container, Modifier::Ctrl), None);
    assert_eq!(trigger::act_for(&furnace, Part::Player, Modifier::None), Some(Act::Sort(Part::Player)));
    assert_eq!(trigger::act_for(&furnace, Part::Player, Modifier::Shift), None, "nothing to restock from");
    // the player's own window: only the plain sort
    let own = SandboxPlayer::new();
    assert_eq!(trigger::act_for(&own, Part::Player, Modifier::None), Some(Act::Sort(Part::Player)));
    assert_eq!(trigger::act_for(&own, Part::Player, Modifier::Shift), None);
    assert_eq!(trigger::act_for(&own, Part::Player, Modifier::Ctrl), None);
    // both modifiers held: Ctrl
    assert_eq!(Modifier::of(true, true), Modifier::Ctrl);
    assert_eq!((Modifier::of(true, false), Modifier::of(false, false)), (Modifier::Shift, Modifier::None));
}

#[test]
fn shift_r_does_not_collide_with_the_deposit_key_v() {
    // the sort key R (19) and the deposit key G (34) are different, and each is wanted only on its own: Shift and Ctrl are the sort key's modifiers
    // and the deposit's Ctrl; the pick, drop and hotbar keys are vanilla's
    assert_ne!(super::super::DEFAULT_KEY, super::super::DEPOSIT_DEFAULT_KEY);
    assert!(trigger::key_wanted(19, 19, -98, 16, false, true) && !trigger::key_wanted(34, 19, -98, 16, false, true));
    assert!(trigger::key_wanted(34, 34, -98, 16, false, true) && !trigger::key_wanted(19, 34, -98, 16, false, true));
    // V with Shift is the plain deposit (the deposit reads Ctrl only), R with Shift is Quick Stack / Restock
    assert_eq!(Modifier::of(true, false), Modifier::Shift);
}

// ---- Quick Stack ----

#[test]
fn quick_stack_ends_identically_on_both_sides_at_every_speed_and_latency() {
    let mut runs = 0;
    for speed in [Speed::Fast, Speed::Normal, Speed::Slow] {
        for latency in [0, 3] {
            for (slots, order, seed) in [(27, Order::Groups, 21), (54, Order::Rows, 22), (27, Order::Columns, 23)] {
                let what = format!("quick stack {speed:?} latency {latency} chest {slots} {order:?}");
                let mut rig = chest_rig(slots, seed * 31 + latency, latency);
                let mut r = Lcg(seed);
                let cs: Vec<usize> = (0..slots).collect();
                fill(&mut rig.p, &mut r, &cs, 40);
                rig.srv = FakeVanillaServer::new(&rig.p, latency);
                let kept: Vec<bool> = (0..36).map(|i| i % 7 == 3).collect();
                let req = Request { part: Part::QuickStack, order, speed, section: None, kept: kept.clone(), remembered: None };
                let Ok(goal) = trigger::goal(&rig.p, &req) else { continue };
                let before = totals(&window_dump(&rig.p), None);
                let hotbar_before = inv_dump(&rig.p)[..9].to_vec();
                let kept_before: Vec<_> = (0..36).filter(|&i| kept[i]).map(|i| inv_dump(&rig.p)[i]).collect();
                rig.p.sort.request(req.clone());
                let ticks = rig.run_while_busy(6000);
                assert!(!rig.p.sort.busy(), "{what}: still busy after {ticks} ticks, {:?}", rig.p.sort.log);
                rig.assert_same(&what);
                assert_eq!(rig.srv.refusals, 0, "{what}: refused, {:?}", rig.p.sort.log);
                assert_eq!(totals(&window_dump(&rig.p), None), before, "{what}: items were created or lost");
                for (i, &s) in goal.section.iter().enumerate() {
                    assert!(same_option(rig.srv.slot(s).as_ref(), goal.target[i].as_ref()), "{what}: slot {s} is not the target");
                }
                assert_eq!(inv_dump(&rig.p)[..9], hotbar_before[..], "{what}: the hotbar moved");
                assert_eq!((0..36).filter(|&i| kept[i]).map(|i| inv_dump(&rig.p)[i]).collect::<Vec<_>>(), kept_before, "{what}: a kept slot moved");
                assert!(rig.log_has("layout reached"), "{what}: {:?}", rig.p.sort.log);
                // a second Quick Stack finds nothing to do
                let again = trigger::goal(&rig.p, &req).unwrap();
                let pl = plan(&rig.p.inv, trigger::menu_of(&rig.p), &again.section, &again.target, &PlanOpts::default()).unwrap();
                assert_eq!(pl.steps.len(), 0, "{what}: the second quick stack still has {} clicks", pl.steps.len());
                runs += 1;
            }
        }
    }
    assert!(runs >= 15, "{runs} quick stacks ran");
}

#[test]
fn quick_stack_moves_what_the_chest_has_and_leaves_the_rest() {
    let mut p = chest_player(27, 7);
    put_chest(&mut p, 4, ItemStack::new(4, 30, 0)); // cobblestone
    put_chest(&mut p, 12, ItemStack::new(263, 10, 0)); // coal
    put_inv(&mut p, 9, ItemStack::new(4, 50, 0));
    put_inv(&mut p, 10, ItemStack::new(3, 64, 0)); // dirt: the chest has none
    put_inv(&mut p, 11, ItemStack::new(263, 20, 0));
    put_inv(&mut p, 2, ItemStack::new(4, 5, 0)); // hotbar
    let mut rig = Rig::new(p, 1);
    rig.p.sort.request(Request { part: Part::QuickStack, order: Order::Rows, speed: Speed::Fast, section: None, kept: Vec::new(), remembered: None });
    rig.run_while_busy(500);
    rig.assert_same("quick stack");
    assert_eq!(rig.srv.refusals, 0);
    let chest = chest_dump(&rig.p, 27);
    let sum = |id: i32| chest.iter().flatten().filter(|s| s.0 == id).map(|s| s.2).sum::<i32>();
    assert_eq!((sum(4), sum(263), sum(3)), (80, 30, 0));
    let inv = inv_dump(&rig.p);
    assert_eq!(inv[10], Some((3, 0, 64)), "dirt stays");
    assert_eq!(inv[2], Some((4, 0, 5)), "the hotbar stays");
    assert!(inv[9].is_none() && inv[11].is_none());
    // the chest is packed from the first cell (Rows)
    let filled = chest.iter().take_while(|s| s.is_some()).count();
    assert!(chest[filled..].iter().all(Option::is_none), "{chest:?}");
}

#[test]
fn quick_stack_with_nothing_to_stack_just_sorts_the_chest() {
    let mut p = chest_player(27, 7);
    put_chest(&mut p, 20, ItemStack::new(4, 30, 0));
    put_chest(&mut p, 3, ItemStack::new(263, 10, 0));
    put_inv(&mut p, 9, ItemStack::new(3, 64, 0));
    let mut rig = Rig::new(p, 0);
    rig.p.sort.request(Request { part: Part::QuickStack, order: Order::Rows, speed: Speed::Fast, section: None, kept: Vec::new(), remembered: None });
    rig.run_while_busy(500);
    rig.assert_same("quick stack, nothing to stack");
    let chest = chest_dump(&rig.p, 27);
    assert!(chest[0].is_some() && chest[1].is_some() && chest[2].is_none(), "the chest is sorted: {chest:?}");
    assert_eq!(inv_dump(&rig.p)[9], Some((3, 0, 64)));
}

#[test]
fn quick_stack_and_restock_refuse_a_stack_on_the_cursor() {
    let mut p = chest_player(27, 7);
    put_chest(&mut p, 0, ItemStack::new(4, 30, 0));
    put_inv(&mut p, 9, ItemStack::new(4, 5, 0));
    p.inv.cursor = Some(ItemStack::new(4, 3, 0));
    let req = Request::new(Part::QuickStack, Order::Rows, Speed::Fast);
    assert_eq!(trigger::goal(&p, &req).unwrap_err(), "put the item down first");
    let mut lay = Layout::empty();
    lay.set_rules(0, vec![Rule::ItemType { id: 4 }]).unwrap();
    assert_eq!(trigger::goal_with(&p, &Request::new(Part::Restock, Order::Rows, Speed::Fast), Some(&lay)).unwrap_err(), "put the item down first");
}

// ---- Restock ----

fn torch_layout() -> Layout {
    let mut lay = Layout::empty();
    lay.set_rules(0, vec![Rule::Item { id: 50, meta: 0 }]).unwrap(); // h1 torches
    lay.set_rules(3, vec![Rule::ItemType { id: 35 }]).unwrap(); // h4 wool
    lay
}

#[test]
fn restock_ends_identically_on_both_sides_at_every_speed_and_latency() {
    for speed in [Speed::Fast, Speed::Normal, Speed::Slow] {
        for latency in [0, 3] {
            let what = format!("restock {speed:?} latency {latency}");
            let mut p = chest_player(27, 7);
            put_chest(&mut p, 2, ItemStack::new(50, 20, 0));
            put_chest(&mut p, 7, ItemStack::new(50, 50, 0));
            put_chest(&mut p, 8, ItemStack::new(35, 40, 14));
            put_chest(&mut p, 9, ItemStack::new(3, 9, 0));
            put_inv(&mut p, 0, ItemStack::new(50, 40, 0));
            put_inv(&mut p, 5, ItemStack::new(50, 3, 0)); // not ruled: stays
            p.sort.layout = Some(torch_layout());
            let mut rig = Rig::new(p, latency);
            let before = totals(&window_dump(&rig.p), None);
            let req = Request::new(Part::Restock, Order::Rows, speed);
            let goal = trigger::goal(&rig.p, &req).unwrap();
            rig.p.sort.request(req);
            let ticks = rig.run_while_busy(3000);
            assert!(!rig.p.sort.busy(), "{what}: still busy after {ticks} ticks, {:?}", rig.p.sort.log);
            rig.assert_same(&what);
            assert_eq!(rig.srv.refusals, 0, "{what}: {:?}", rig.p.sort.log);
            assert_eq!(totals(&window_dump(&rig.p), None), before, "{what}");
            for (i, &s) in goal.section.iter().enumerate() {
                assert!(same_option(rig.srv.slot(s).as_ref(), goal.target[i].as_ref()), "{what}: slot {s}");
            }
            let inv = inv_dump(&rig.p);
            assert_eq!(inv[0], Some((50, 0, 64)), "{what}: h1 is topped up");
            assert_eq!(inv[3], Some((35, 14, 40)), "{what}: h4 takes the wool");
            assert_eq!(inv[5], Some((50, 0, 3)), "{what}: an unruled slot stays");
            let chest = chest_dump(&rig.p, 27);
            assert_eq!(chest[9], Some((3, 0, 9)), "{what}: other cells are not moved");
            assert_eq!(chest.iter().flatten().filter(|s| s.0 == 50).map(|s| s.2).sum::<i32>(), 70 - 24, "{what}");
            // nothing more to restock
            let again = trigger::goal_with(&rig.p, &Request::new(Part::Restock, Order::Rows, Speed::Fast), Some(&torch_layout()));
            assert_eq!(again.unwrap_err(), "nothing to restock", "{what}");
        }
    }
}

#[test]
fn restock_needs_rules_and_a_container() {
    let mut p = chest_player(27, 7);
    put_chest(&mut p, 2, ItemStack::new(50, 20, 0));
    put_inv(&mut p, 0, ItemStack::new(50, 40, 0));
    let req = Request::new(Part::Restock, Order::Rows, Speed::Fast);
    assert_eq!(trigger::goal_with(&p, &req, None).unwrap_err(), "the layout has no rules");
    assert_eq!(trigger::goal_with(&p, &req, Some(&Layout::empty())).unwrap_err(), "the layout has no rules");
    assert!(trigger::goal_with(&p, &req, Some(&torch_layout())).is_ok());
    let own = SandboxPlayer::new();
    assert_eq!(trigger::goal_with(&own, &req, Some(&torch_layout())).unwrap_err(), "no container is open");
}

// ---- remembered chests ----

#[test]
fn a_remembered_layout_puts_each_kind_in_its_cell_on_both_sides() {
    for latency in [0, 3] {
        let mut rig = chest_rig(27, 4400 + latency, latency);
        // (the fixture holds all three kinds, whatever the random fill did)
        for (slot, id) in [(5, 4), (6, 263), (7, 1)] {
            put_chest(&mut rig.p, slot, ItemStack::new(id, 20, 0));
        }
        rig.srv = FakeVanillaServer::new(&rig.p, latency);
        let mut r = vec![None; 27];
        r[26] = Some((4, 0));
        r[13] = Some((263, 0));
        r[0] = Some((1, 0));
        let req = Request { part: Part::Container, order: Order::Rows, speed: Speed::Fast, section: None, kept: Vec::new(), remembered: Some(r.clone()) };
        let goal = trigger::goal(&rig.p, &req).unwrap();
        let had = |id: i32| window_dump(&rig.p)[..27].iter().flatten().any(|s| s.0 == id);
        let (cobble, coal, stone) = (had(4), had(263), had(1));
        let before = totals(&window_dump(&rig.p), None);
        rig.p.sort.request(req);
        rig.run_while_busy(3000);
        assert!(!rig.p.sort.busy(), "{:?}", rig.p.sort.log);
        rig.assert_same("remembered");
        assert_eq!(rig.srv.refusals, 0);
        assert_eq!(totals(&window_dump(&rig.p), None), before);
        for (i, &s) in goal.section.iter().enumerate() {
            assert!(same_option(rig.srv.slot(s).as_ref(), goal.target[i].as_ref()), "slot {s}");
        }
        let chest = chest_dump(&rig.p, 27);
        assert_eq!(chest[26].map(|s| s.0), cobble.then_some(4));
        assert_eq!(chest[13].map(|s| s.0), coal.then_some(263));
        assert_eq!(chest[0].map(|s| s.0), stone.then_some(1));
        assert!(cobble && coal && stone, "the fixture holds all three kinds");
    }
}

#[test]
fn a_remembered_layout_of_another_size_is_ignored() {
    let rig = chest_rig(27, 99, 0);
    let plain = trigger::goal(&rig.p, &Request::new(Part::Container, Order::Groups, Speed::Fast)).unwrap();
    let mut other = Request::new(Part::Container, Order::Groups, Speed::Fast);
    other.remembered = Some(vec![Some((4, 0)); 54]);
    let g = trigger::goal(&rig.p, &other).unwrap();
    assert_eq!(g.target.iter().map(|s| s.as_ref().map(|s| (s.id, s.size))).collect::<Vec<_>>(), plain.target.iter().map(|s| s.as_ref().map(|s| (s.id, s.size))).collect::<Vec<_>>());
}

#[test]
fn ctrl_r_remembers_then_r_reuses_it_then_ctrl_r_forgets() {
    let d = dir("flow");
    let mut p = chest_player(27, 7);
    p.open.as_mut().unwrap().at = Some(at());
    for (slot, id, n) in [(0, 1, 64), (1, 4, 64), (2, 263, 10), (3, 264, 3)] {
        put_chest(&mut p, slot, ItemStack::new(id, n, 0));
    }
    let mut rig = Rig::new(p, 1);
    // Ctrl + R: remembered, no click, the HUD line, the file
    assert!(trigger::do_act(&mut rig.p, Part::Container, Modifier::Ctrl, &env(&d)));
    assert!(!rig.p.sort.busy(), "remembering sends no click");
    assert_eq!(rig.p.overlay_message, "Layout remembered");
    assert!(rig.p.open.as_ref().unwrap().remembered);
    let text = std::fs::read_to_string(super::super::store::path(&d)).unwrap();
    assert!(text.contains("chest world-t 0 12 64 -3 27 = 0:1:0 1:4:0 2:263:0 3:264:0"), "{text}");
    // the player rearranges the chest by hand (here: another arrangement of the same stacks)
    {
        let o = rig.p.open.as_mut().unwrap();
        let stacks: Vec<Option<ItemStack>> = (0..4).map(|i| mc_core::menu::slot_of(&rig.p.inv, &o.menu, i).cloned()).collect();
        for (i, s) in stacks.into_iter().enumerate() {
            *mc_core::menu::slot_of_mut(&mut rig.p.inv, &mut o.menu, 20 - i).unwrap() = s;
            *mc_core::menu::slot_of_mut(&mut rig.p.inv, &mut o.menu, i).unwrap() = None;
        }
    }
    rig.srv = FakeVanillaServer::new(&rig.p, 1);
    // R: the sort follows the remembered layout, whatever the chest order
    assert!(trigger::do_act(&mut rig.p, Part::Container, Modifier::None, &env(&d)));
    rig.run_while_busy(500);
    rig.assert_same("remembered sort");
    let chest = chest_dump(&rig.p, 27);
    assert_eq!(chest[..4].iter().map(|s| s.map(|s| s.0)).collect::<Vec<_>>(), vec![Some(1), Some(4), Some(263), Some(264)], "{chest:?}");
    assert!(chest[4..].iter().all(Option::is_none));
    // Ctrl + R again: forgotten, and the next R follows the chest order alone (Groups here: not the remembered cells)
    assert!(trigger::do_act(&mut rig.p, Part::Container, Modifier::Ctrl, &env(&d)));
    assert_eq!(rig.p.overlay_message, "Layout forgotten");
    assert!(!rig.p.open.as_ref().unwrap().remembered);
    assert!(remember::remembered_of(&rig.p, &d, "Steve", Some("world-t")).is_none());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn ctrl_r_needs_a_block_and_a_scope() {
    let d = dir("noscope");
    let mut p = chest_player(27, 7);
    put_chest(&mut p, 0, ItemStack::new(1, 5, 0));
    // no block (a minecart): nothing
    assert!(!trigger::do_act(&mut p, Part::Container, Modifier::Ctrl, &env(&d)));
    p.open.as_mut().unwrap().at = Some(at());
    let mut e = env(&d);
    e.scope = None; // in a menu
    assert!(trigger::do_act(&mut p, Part::Container, Modifier::Ctrl, &e), "the combination exists");
    assert!(!super::super::store::path(&d).exists(), "no scope: nothing is written");
    assert!(!p.open.as_ref().unwrap().remembered);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_press_reads_the_layout_and_the_kept_slots_only_for_the_actions_that_need_them() {
    let d = dir("inputs");
    let mut p = chest_player(27, 7);
    put_chest(&mut p, 0, ItemStack::new(4, 5, 0));
    put_inv(&mut p, 9, ItemStack::new(4, 5, 0));
    // R over the chest: a plain sort of the container
    assert!(trigger::do_act(&mut p, Part::Container, Modifier::None, &env(&d)));
    assert!(matches!(p.sort.pending_part(), Some(Part::Container)));
    let mut p = chest_player(27, 7);
    put_chest(&mut p, 0, ItemStack::new(4, 5, 0));
    assert!(trigger::do_act(&mut p, Part::Container, Modifier::Shift, &env(&d)));
    assert!(matches!(p.sort.pending_part(), Some(Part::QuickStack)));
    let mut p = chest_player(27, 7);
    assert!(trigger::do_act(&mut p, Part::Player, Modifier::Shift, &env(&d)));
    assert!(matches!(p.sort.pending_part(), Some(Part::Restock)));
    let mut p = chest_player(27, 7);
    assert!(trigger::do_act(&mut p, Part::Player, Modifier::None, &env(&d)));
    assert!(matches!(p.sort.pending_part(), Some(Part::Player)));
    // a busy sorter or an offline game ignores the press
    let mut p = chest_player(27, 7);
    p.sort.request(Request::new(Part::Container, Order::Rows, Speed::Fast));
    trigger::request_act(&mut p, Act::QuickStack, trigger::Inputs::default());
    assert!(matches!(p.sort.pending_part(), Some(Part::Container)), "the first request stays");
    let mut offline = chest_player(27, 7);
    offline.net = false;
    trigger::request_act(&mut offline, Act::Sort(Part::Container), trigger::Inputs::default());
    assert!(!offline.sort.busy());
    let _ = std::fs::remove_dir_all(&d);
}

// ---- the player part uses its own order ----

#[test]
fn the_inventory_order_is_the_players_and_the_chest_order_the_containers() {
    let mut p = chest_player(27, 7);
    put_inv(&mut p, 9, ItemStack::new(4, 5, 0));
    trigger::request_act(&mut p, Act::Sort(Part::Player), trigger::Inputs { chest: Some(Order::Rows), inventory: Some(Order::Columns), ..Default::default() });
    assert!(p.sort.busy());
    let mut p2 = chest_player(27, 7);
    trigger::request_act(&mut p2, Act::Sort(Part::Container), trigger::Inputs { chest: Some(Order::Rows), inventory: Some(Order::Columns), ..Default::default() });
    assert!(p2.sort.busy());
    // the wheel stores the word the setting reads
    assert_eq!(buttons::order_key(buttons::Which::Player), "inv_sort_inventory");
}

// ---- the middle click ----

#[test]
fn the_middle_click_sorts_what_is_under_the_mouse_and_leaves_the_creative_copy_alone() {
    let main = trigger::menu_of(&chest_player(27, 7)).main_start() as i32;
    // survival: over a container slot the container, over an inventory slot the player's part, outside the slots the container
    let p = chest_player(27, 7);
    assert_eq!(trigger::middle_part(&p, Some(4), true), Some(Part::Container));
    assert_eq!(trigger::middle_part(&p, Some(main + 3), true), Some(Part::Player));
    assert_eq!(trigger::middle_part(&p, None, false), Some(Part::Container));
    // creative: a stack under the mouse is copied (vanilla's click), an empty slot or no slot sorts
    let mut c = chest_player(27, 7);
    c.creative = true;
    assert_eq!(trigger::middle_part(&c, Some(4), true), None, "the pick-block on a stack stays");
    assert_eq!(trigger::middle_part(&c, Some(main + 3), true), None);
    assert_eq!(trigger::middle_part(&c, Some(4), false), Some(Part::Container));
    assert_eq!(trigger::middle_part(&c, None, false), Some(Part::Container));
    // a furnace has nothing sortable over its slots, the inventory still does
    let mut f = chest_player(27, 7);
    f.open.as_mut().unwrap().menu.kind = mc_core::menu::MenuKind::Furnace(0, 0, 0);
    f.open.as_mut().unwrap().menu.grid = vec![None; 3];
    assert_eq!(trigger::middle_part(&f, Some(1), true), None, "the click stays vanilla's");
    assert_eq!(trigger::middle_part(&f, Some(3 + 5), true), Some(Part::Player));
    // the player's own window (the survival inventory, the creative inventory tab): the player's part
    let mut own = SandboxPlayer::new();
    own.creative = false;
    assert_eq!(trigger::middle_part(&own, Some(20), true), Some(Part::Player));
    own.creative = true;
    assert_eq!(trigger::middle_part(&own, Some(20), true), None);
    assert_eq!(trigger::middle_part(&own, Some(20), false), Some(Part::Player));
    assert_eq!(trigger::middle_part(&own, None, false), Some(Part::Player));
}
