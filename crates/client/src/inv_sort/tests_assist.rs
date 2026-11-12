//! EXT-SORT-8: the one-step path (`MCRS|Sort`) through the executor against the simulated server: every container kind and part, no item created
//! or lost, the same end state as the clicks give, and the fallback to clicks when the server refuses, stays silent or the window changed.
//! A child module of `tests`: it shares the rig and the fixtures.

use super::*;
use crate::player::OpenContainer;
use mc_core::inv_sort::assist::Reason;
use mc_core::inv_sort::DepositMode;
use mc_core::menu::MenuKind;

impl Rig {
    /// The server says `Hello` and the fake answers Applys.
    fn assist(&mut self) {
        self.srv.assist = true;
        self.p.sort.set_assist(1);
    }

    fn clicks_received(&self) -> usize {
        self.srv.received.iter().filter(|o| matches!(o, NetOut::Click { .. })).count()
    }
}

/// A window of `kind` (`n` container slots) with random stacks everywhere.
fn small_rig(kind: MenuKind, n: usize, seed: u64, latency: u64) -> Rig {
    let mut r = Lcg(seed);
    let mut p = SandboxPlayer::new();
    p.net = true;
    p.creative = false;
    p.inv = mc_core::inventory::PlayerInventory::default();
    let mut o = OpenContainer::new(kind, "container");
    o.network_id = 7;
    o.menu.client = true;
    p.open = Some(o);
    let all: Vec<usize> = (0..n + 36).collect();
    fill(&mut p, &mut r, &all, 55);
    Rig::new(p, latency)
}

fn assisted(mut rig: Rig) -> Rig {
    rig.assist();
    rig
}

#[test]
fn an_apply_sorts_every_container_kind_and_part_in_one_message() {
    type Make = Box<dyn Fn(u64, u64) -> Rig>;
    let kinds: Vec<(&str, usize, Make)> = vec![
        ("chest 27", 27, Box::new(|seed, lat| assisted(chest_rig(27, seed, lat)))),
        ("chest 54", 54, Box::new(|seed, lat| assisted(chest_rig(54, seed, lat)))),
        ("dispenser", 9, Box::new(|seed, lat| assisted(small_rig(MenuKind::Dispenser(0, 0, 0), 9, seed, lat)))),
        ("hopper", 5, Box::new(|seed, lat| assisted(small_rig(MenuKind::Hopper(1, 2, 3), 5, seed, lat)))),
        ("ender chest", 27, Box::new(|seed, lat| assisted(small_rig(MenuKind::EnderChest(0, 0, 0), 27, seed, lat)))),
        ("minecart chest", 27, Box::new(|seed, lat| assisted(small_rig(MenuKind::Cart(5, false), 27, seed, lat)))),
        ("hopper minecart", 5, Box::new(|seed, lat| assisted(small_rig(MenuKind::Cart(5, true), 5, seed, lat)))),
    ];
    let mut applied = 0;
    for (name, _n, make) in &kinds {
        for latency in [0u64, 4] {
            for (part, order) in [
                (Part::Container, Order::Rows),
                (Part::Container, Order::Groups),
                (Part::Container, Order::GroupColumns),
                (Part::Player, Order::Rows),
                (Part::Player, Order::Groups),
                (Part::Deposit(DepositMode::All), Order::Groups),
                (Part::Deposit(DepositMode::Smart), Order::Rows),
                (Part::QuickStack, Order::Rows),
            ] {
                for seed in [11u64, 12, 13] {
                    let what = format!("{name} {part:?} {order:?} latency {latency} seed {seed}");
                    let mut rig = make(seed, latency);
                    let req = Request { part, order, speed: Speed::Fast, section: None, kept: if matches!(part, Part::Deposit(_) | Part::QuickStack) { vec![false; 36] } else { Vec::new() }, remembered: None };
                    let Ok(goal) = trigger::goal(&rig.p, &req) else { continue };
                    let before = totals(&window_dump(&rig.p), None);
                    let changes = goal.section.iter().zip(&goal.target).any(|(&s, t)| !same_option(rig.p.open_slot(s).filter(|x| x.size > 0).as_ref(), t.as_ref()));
                    rig.p.sort.request(req);
                    rig.run_while_busy(500);
                    assert!(!rig.p.sort.busy(), "{what}: still busy, {:?}", rig.p.sort.log);
                    rig.assert_same(&what);
                    assert_eq!(totals(&window_dump(&rig.p), None), before, "{what}: items were created or lost");
                    for (i, &s) in goal.section.iter().enumerate() {
                        assert!(same_option(rig.srv.slot(s).as_ref(), goal.target[i].as_ref()), "{what}: slot {s} is not the layout's");
                    }
                    if changes {
                        assert_eq!((rig.srv.applied, rig.srv.apply_refused, rig.clicks_received()), (1, 0, 0), "{what}: one Apply and no click, {:?}", rig.p.sort.log);
                        assert!(rig.log_has("layout reached"), "{what}: {:?}", rig.p.sort.log);
                        applied += 1;
                    } else {
                        assert_eq!(rig.srv.received.len(), 0, "{what}: nothing to change, no packet");
                    }
                }
            }
        }
    }
    assert!(applied >= 100, "{applied} Applys ran");
}

#[test]
fn an_apply_ends_the_same_as_the_clicks_do() {
    for (slots, order) in [(27, Order::Groups), (54, Order::Rows), (27, Order::Columns)] {
        let mut a = assisted(chest_rig(slots, 900 + slots as u64, 2));
        let mut c = chest_rig(slots, 900 + slots as u64, 2);
        a.request(Part::Container, order, Speed::Fast);
        c.request(Part::Container, order, Speed::Fast);
        a.run_while_busy(500);
        c.run_while_busy(6000);
        assert_eq!(a.clicks_received(), 0);
        assert!(c.clicks_received() > 0);
        assert_eq!(window_dump(&a.p), window_dump(&c.p), "chest {slots} {order:?}: the Apply and the clicks give different windows");
        assert_eq!(server_dump(&a.srv), server_dump(&c.srv));
    }
}

#[test]
fn a_refused_apply_is_sorted_by_clicks_and_not_allowed_turns_the_path_off() {
    for (reason, off) in [(Reason::Stale, false), (Reason::Busy, false), (Reason::Unsynced, false), (Reason::NotAllowed, true), (Reason::NotConserved, true)] {
        let mut rig = assisted(chest_rig(27, 31, 2));
        rig.srv.apply_refuse = Some(reason);
        let before = totals(&window_dump(&rig.p), None);
        rig.request(Part::Container, Order::Groups, Speed::Fast);
        rig.run_while_busy(6000);
        assert!(!rig.p.sort.busy(), "{reason:?}: {:?}", rig.p.sort.log);
        assert_eq!(rig.srv.apply_refused, 1, "{reason:?}");
        assert!(rig.clicks_received() > 0, "{reason:?}: the clicks took over");
        assert_eq!(rig.p.sort.assist_on(), !off, "{reason:?}");
        rig.assert_same("after the fallback");
        assert_eq!(totals(&window_dump(&rig.p), None), before, "{reason:?}: items were created or lost");
        rig.assert_sorted(Part::Container, Order::Groups, "after the fallback");
        assert_eq!(rig.srv.refusals, 0, "{reason:?}: a click was refused");
        // the next sort: an Apply again, unless the path was switched off
        let applys = rig.srv.applys_seen.len();
        rig.srv.apply_refuse = None;
        let h = server_dump(&rig.srv);
        // (coal into the last, empty slot: the layout merges it into the coal stack, so there is something to sort)
        rig.srv.foreign_set(26, Some(ItemStack::new(263, 3, 0)));
        rig.p.slot_content(7, 26, Some(ItemStack::new(263, 3, 0)));
        rig.request(Part::Container, Order::Groups, Speed::Fast);
        rig.run_while_busy(6000);
        assert_ne!(h, server_dump(&rig.srv));
        assert_eq!(rig.srv.applys_seen.len(), applys + usize::from(!off), "{reason:?}: the path stays {}", if off { "off" } else { "on" });
        rig.assert_same("the second sort");
    }
}

#[test]
fn a_silent_server_costs_the_timeout_and_then_the_clicks_sort() {
    let mut rig = chest_rig(27, 41, 1);
    // (the client believes in the path, the server never answers: a plugin that eats the channel)
    rig.p.sort.set_assist(1);
    let before = totals(&window_dump(&rig.p), None);
    rig.request(Part::Container, Order::Rows, Speed::Fast);
    rig.run_while_busy(6000);
    assert!(!rig.p.sort.busy(), "{:?}", rig.p.sort.log);
    assert!(rig.log_has("no answer to the Apply"), "{:?}", rig.p.sort.log);
    assert!(rig.clicks_received() > 0);
    assert_eq!(totals(&window_dump(&rig.p), None), before);
    rig.assert_same("after the timeout");
    rig.assert_sorted(Part::Container, Order::Rows, "after the timeout");
    assert!(rig.p.sort.assist_on(), "a silent server does not switch the path off");
}

#[test]
fn a_foreign_change_before_the_apply_arrives_is_refused_as_stale_and_the_clicks_follow() {
    let mut rig = assisted(chest_rig(27, 51, 3));
    rig.request(Part::Container, Order::Groups, Speed::Fast);
    rig.step();
    assert_eq!(rig.srv.applys_seen.len(), 0, "the Apply is still on the wire");
    // a hopper puts something into slot 4 now; its 103 reaches the client before the sort ends
    let item = Some(ItemStack::new(263, 12, 0));
    rig.srv.foreign_set(4, item);
    let before = totals(&server_dump(&rig.srv), None);
    rig.run_while_busy(6000);
    assert!(!rig.p.sort.busy(), "{:?}", rig.p.sort.log);
    assert_eq!(rig.srv.apply_refused, 1, "{:?}", rig.p.sort.log);
    assert!(rig.log_has("refused (reason 1)"), "{:?}", rig.p.sort.log);
    rig.assert_same("after the stale refusal");
    assert_eq!(totals(&window_dump(&rig.p), None), before, "items were created or lost");
    rig.assert_sorted(Part::Container, Order::Groups, "after the stale refusal");
    assert!(rig.p.sort.assist_on(), "a stale hash is no reason to give up the path");
}

#[test]
fn a_stack_on_the_cursor_is_not_applied_it_goes_the_click_way() {
    let mut rig = assisted(chest_rig(27, 61, 1));
    let held = ItemStack::new(264, 9, 0);
    rig.p.inv.cursor = Some(held.clone());
    rig.srv.inv.cursor = Some(held);
    let before = totals(&window_dump(&rig.p), rig.p.inv.cursor.as_ref());
    rig.request(Part::Container, Order::Rows, Speed::Fast);
    rig.run_while_busy(6000);
    assert_eq!(rig.srv.applys_seen.len(), 0, "no Apply with a stack on the cursor");
    assert!(rig.p.inv.cursor.is_none());
    assert_eq!(totals(&window_dump(&rig.p), None), before);
    rig.assert_same("cursor");
}

#[test]
fn an_empty_or_sorted_window_sends_nothing_and_a_closed_window_ends_the_wait() {
    let mut p = chest_player(27, 7);
    p.inv = mc_core::inventory::PlayerInventory::default();
    let mut rig = assisted(Rig::new(p, 0));
    rig.request(Part::Container, Order::Rows, Speed::Fast);
    rig.run_while_busy(100);
    assert!(rig.srv.received.is_empty(), "an empty window has nothing to sort");
    // sorted once, asked again: no second Apply
    let mut rig = assisted(chest_rig(27, 71, 0));
    rig.request(Part::Container, Order::Rows, Speed::Fast);
    rig.run_while_busy(500);
    assert_eq!(rig.srv.applys_seen.len(), 1);
    rig.request(Part::Container, Order::Rows, Speed::Fast);
    rig.run_while_busy(500);
    assert_eq!(rig.srv.applys_seen.len(), 1, "already sorted");
    // the window closes while the Apply is out
    let mut rig = assisted(chest_rig(27, 72, 5));
    rig.request(Part::Container, Order::Groups, Speed::Fast);
    rig.step();
    assert!(rig.p.sort.busy());
    rig.srv.close_window();
    rig.p.net_window_closed();
    rig.run_while_busy(100);
    assert!(!rig.p.sort.busy());
    assert!(rig.p.inv.cursor.is_none());
}

#[test]
fn a_vanilla_server_never_sees_a_sort_channel_byte() {
    // no Hello: the path is off and the clicks are all a vanilla server gets
    let mut rig = chest_rig(27, 81, 1);
    assert!(!rig.p.sort.assist_on());
    rig.request(Part::Container, Order::Rows, Speed::Fast);
    rig.run_while_busy(6000);
    assert!(rig.srv.received.iter().all(|o| !matches!(o, NetOut::Payload { channel: "MCRS|Sort", .. })));
    assert!(rig.clicks_received() > 0);
    // Hello without the player bit turns nothing on, and a new login forgets the path
    let mut s = super::super::Sorter::default();
    s.set_assist(0);
    assert!(!s.assist_on());
    s.set_assist(1);
    assert!(s.assist_on());
    s.reset_connection();
    assert!(!s.assist_on());
}

#[test]
fn the_players_own_window_is_sorted_by_an_apply_too() {
    for seed in [5u64, 6, 7] {
        let mut r = Lcg(seed);
        let mut p = SandboxPlayer::new();
        p.net = true;
        p.creative = false;
        p.inv = mc_core::inventory::PlayerInventory::default();
        let slots: Vec<usize> = (9..45).collect();
        fill(&mut p, &mut r, &slots, 60);
        let mut rig = assisted(Rig::new(p, 2));
        let before = totals(&window_dump(&rig.p), None);
        rig.request(Part::Player, Order::Groups, Speed::Fast);
        rig.run_while_busy(500);
        assert!(!rig.p.sort.busy(), "{:?}", rig.p.sort.log);
        assert_eq!((rig.srv.applied, rig.clicks_received()), (1, 0), "seed {seed}: {:?}", rig.p.sort.log);
        rig.assert_same("window 0");
        assert_eq!(totals(&window_dump(&rig.p), None), before, "seed {seed}");
        rig.assert_sorted(Part::Player, Order::Groups, "window 0");
    }
}
