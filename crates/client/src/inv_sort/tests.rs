//! The executor against the simulated vanilla server (EXT-SORT-3, design 14.3).

use super::executor::{Part, Request, Speed};
use super::fake_server::{chest_player, FakeVanillaServer, ToClient};
use super::trigger::{self, same_option};
use crate::player::{NetOut, SandboxPlayer};
use mc_core::inv_sort::{plan, Order, PlanOpts};
use mc_core::item::ItemStack;
use std::collections::BTreeMap;

// ---- fixtures ----

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// (id, metadata, max count in a generated stack): stackable blocks and items of many groups, wool colours, planks, logs, a tool.
const POOL: &[(i32, i32, i32)] = &[
    (1, 0, 64),
    (4, 0, 64),
    (5, 0, 64),
    (5, 1, 64),
    (17, 0, 64),
    (17, 2, 64),
    (35, 0, 64),
    (35, 14, 64),
    (263, 0, 64),
    (264, 0, 64),
    (265, 0, 64),
    (266, 0, 64),
    (280, 0, 64),
    (297, 0, 64),
    (332, 0, 16),
    (344, 0, 16),
    (276, 0, 1),
    (257, 0, 1),
];

fn random_stack(r: &mut Lcg) -> ItemStack {
    let (id, meta, max) = POOL[r.below(POOL.len() as u64) as usize];
    let meta = if max == 1 { r.below(50) as i32 } else { meta };
    ItemStack::new(id, 1 + r.below(max as u64) as i32, meta)
}

/// Fills `slots` of the player's window (container part and inventory part) with random stacks, `density` per cent of them.
fn fill(p: &mut SandboxPlayer, r: &mut Lcg, slots: &[usize], density: u64) {
    for &s in slots {
        let v = (r.below(100) < density).then(|| random_stack(r));
        match p.open.as_mut() {
            Some(o) => *mc_core::menu::slot_of_mut(&mut p.inv, &mut o.menu, s).unwrap() = v,
            None => *p.menu_slot_mut(s) = v,
        }
    }
}

fn window_dump(p: &SandboxPlayer) -> Vec<Option<(i32, i32, i32)>> {
    let menu = trigger::menu_of(p);
    (0..menu.slots()).map(|i| mc_core::menu::slot_of(&p.inv, menu, i).filter(|s| s.size > 0).map(|s| (s.id, s.metadata, s.size))).collect()
}

fn server_dump(srv: &FakeVanillaServer) -> Vec<Option<(i32, i32, i32)>> {
    (0..srv.menu.slots()).map(|i| srv.slot(i).map(|s| (s.id, s.metadata, s.size))).collect()
}

/// Every item of the window and the cursor by (id, metadata): the counts.
fn totals(dump: &[Option<(i32, i32, i32)>], cursor: Option<&ItemStack>) -> BTreeMap<(i32, i32), i32> {
    let mut m = BTreeMap::new();
    for (id, meta, n) in dump.iter().flatten() {
        *m.entry((*id, *meta)).or_insert(0) += n;
    }
    if let Some(c) = cursor.filter(|c| c.size > 0) {
        *m.entry((c.id, c.metadata)).or_insert(0) += c.size;
    }
    m
}

/// The client, the simulated server and the clock.
struct Rig {
    p: SandboxPlayer,
    srv: FakeVanillaServer,
    tick: u64,
    sent_per_tick_max: usize,
    flight_max: i64,
    clicks_sent: i64,
    confirms: i64,
}

impl Rig {
    fn new(p: SandboxPlayer, latency: u64) -> Rig {
        let srv = FakeVanillaServer::new(&p, latency);
        Rig { p, srv, tick: 0, sent_per_tick_max: 0, flight_max: 0, clicks_sent: 0, confirms: 0 }
    }

    /// One client tick (the executor, then the queue is flushed), the server's tick, then the client reads what arrived: the order of
    /// `Game::tick_remote`.
    fn step(&mut self) {
        self.tick += 1;
        self.srv.now = self.tick;
        self.p.sort_tick();
        let outs = std::mem::take(&mut self.p.net_out);
        let n = outs.iter().filter(|o| matches!(o, NetOut::Click { .. })).count();
        self.sent_per_tick_max = self.sent_per_tick_max.max(n);
        self.clicks_sent += n as i64;
        self.flight_max = self.flight_max.max(self.clicks_sent - self.confirms);
        self.srv.send(outs);
        self.srv.process();
        for m in self.srv.deliver() {
            match m {
                ToClient::Confirm { window, id, accepted } => {
                    self.confirms += 1;
                    if self.p.net_confirm(window, id, accepted) {
                        self.srv.send_confirm(window, id);
                    }
                }
                ToClient::Slot { window, slot, item } => self.p.slot_content(window, slot, item),
                ToClient::Items { window, items } => self.p.net_items(window, items),
                ToClient::Close => self.p.net_window_closed(),
                ToClient::Sort(m) => match m {
                    mc_net::sort_channel::ToClient::Done { txn } => self.p.sort.observe(super::Obs::SortDone { txn }),
                    mc_net::sort_channel::ToClient::Refused { txn, reason } => self.p.sort.observe(super::Obs::SortRefused { txn, reason }),
                    mc_net::sort_channel::ToClient::Hello { .. } => {}
                },
            }
        }
    }

    fn run_while_busy(&mut self, max: u64) -> u64 {
        let start = self.tick;
        while self.p.sort.busy() && self.tick - start < max {
            self.step();
        }
        // (a few ticks for the last answers)
        for _ in 0..30 {
            self.step();
        }
        self.tick - start
    }

    fn request(&mut self, part: Part, order: Order, speed: Speed) {
        self.p.sort.request(Request { part, order, speed, section: None, kept: Vec::new(), remembered: None });
    }

    fn log_has(&self, text: &str) -> bool {
        self.p.sort.log.iter().any(|l| l.contains(text))
    }

    /// Both sides hold the same window and cursor, the server is synced.
    fn assert_same(&self, what: &str) {
        assert_eq!(window_dump(&self.p), server_dump(&self.srv), "{what}: the window differs between the client and the server");
        assert_eq!(self.p.inv.cursor.as_ref().filter(|c| c.size > 0).map(|c| (c.id, c.size)), self.srv.inv.cursor.as_ref().filter(|c| c.size > 0).map(|c| (c.id, c.size)), "{what}: the cursor differs");
        assert!(self.srv.synced, "{what}: the server is still waiting for the client's answer");
    }

    /// Planning the same sort again from the state the two sides have now gives no click: the layout is reached.
    fn assert_sorted(&self, part: Part, order: Order, what: &str) {
        let req = Request { part, order, speed: Speed::Fast, section: None, kept: Vec::new(), remembered: None };
        let goal = trigger::goal(&self.p, &req).unwrap();
        let pl = plan(&self.p.inv, trigger::menu_of(&self.p), &goal.section, &goal.target, &PlanOpts::default()).unwrap();
        assert_eq!(pl.steps.len(), 0, "{what}: not sorted, {} clicks left", pl.steps.len());
    }
}

fn chest_rig(slots: usize, seed: u64, latency: u64) -> Rig {
    let mut r = Lcg(seed);
    let mut p = chest_player(slots, 7);
    let all: Vec<usize> = (0..slots + 36).collect();
    fill(&mut p, &mut r, &all, 55);
    Rig::new(p, latency)
}

// ---- a clean sort ----

#[test]
fn a_clean_sort_ends_identically_on_both_sides_at_every_speed_and_latency() {
    for speed in [Speed::Fast, Speed::Normal, Speed::Slow] {
        for latency in [0, 3, 10] {
            for (slots, order) in [(27, Order::Rows), (54, Order::Groups), (27, Order::GroupColumns), (54, Order::Columns)] {
                let what = format!("{speed:?} latency {latency} chest {slots} {order:?}");
                let mut rig = chest_rig(slots, 1000 + latency * 7 + slots as u64, latency);
                let before = totals(&window_dump(&rig.p), None);
                let goal = trigger::goal(&rig.p, &Request { part: Part::Container, order, speed, section: None, kept: Vec::new(), remembered: None }).unwrap();
                rig.request(Part::Container, order, speed);
                let ticks = rig.run_while_busy(6000);
                assert!(!rig.p.sort.busy(), "{what}: still busy after {ticks} ticks, log {:?}", rig.p.sort.log);
                rig.assert_same(&what);
                assert_eq!(rig.srv.refusals, 0, "{what}: the server refused a click, log {:?}", rig.p.sort.log);
                assert_eq!(rig.srv.ignored, 0, "{what}: the server ignored a click");
                assert_eq!(totals(&window_dump(&rig.p), None), before, "{what}: items were created or lost");
                for (i, &s) in goal.section.iter().enumerate() {
                    assert!(same_option(rig.srv.slot(s).as_ref(), goal.target[i].as_ref()), "{what}: slot {s} is not the layout's");
                }
                assert!(rig.log_has("layout reached"), "{what}: {:?}", rig.p.sort.log);
                assert!(!rig.p.sort.is_slow());
                assert_eq!(rig.p.sort.done, 1);
            }
        }
    }
}

#[test]
fn the_player_part_of_a_chest_window_sorts_too() {
    let mut rig = chest_rig(27, 77, 2);
    let before = totals(&window_dump(&rig.p), None);
    let chest_before: Vec<_> = window_dump(&rig.p)[..27].to_vec();
    rig.request(Part::Player, Order::Rows, Speed::Fast);
    rig.run_while_busy(2000);
    rig.assert_same("player part");
    assert_eq!(rig.srv.refusals, 0);
    assert_eq!(totals(&window_dump(&rig.p), None), before);
    assert_eq!(&window_dump(&rig.p)[..27], &chest_before[..], "the chest was not touched");
    rig.assert_sorted(Part::Player, Order::Rows, "player part");
}

#[test]
fn a_stack_on_the_cursor_is_put_down_first() {
    let mut rig = chest_rig(27, 5, 1);
    let held = ItemStack::new(264, 9, 0);
    rig.p.inv.cursor = Some(held.clone());
    rig.srv.inv.cursor = Some(held);
    let before = totals(&window_dump(&rig.p), rig.p.inv.cursor.as_ref());
    rig.request(Part::Container, Order::Rows, Speed::Fast);
    rig.run_while_busy(2000);
    rig.assert_same("cursor");
    assert!(rig.p.inv.cursor.is_none());
    assert_eq!(totals(&window_dump(&rig.p), None), before);
    assert_eq!(rig.srv.refusals, 0);
}

#[test]
fn an_unsortable_window_does_nothing() {
    let mut p = chest_player(27, 7);
    p.open.as_mut().unwrap().menu.kind = mc_core::menu::MenuKind::Furnace(0, 0, 0);
    p.open.as_mut().unwrap().menu.grid = vec![None; 3];
    assert!(trigger::container_section(&p.open.as_ref().unwrap().menu).is_none());
    // over its slots nothing; outside the slots and over the player's part the player part
    assert_eq!(trigger::part_for(&p, Some(1)), None);
    assert_eq!(trigger::part_for(&p, None), Some(Part::Player));
    assert_eq!(trigger::part_for(&p, Some(10)), Some(Part::Player));
    let mut rig = Rig::new(p, 0);
    rig.request(Part::Container, Order::Rows, Speed::Fast);
    rig.run_while_busy(100);
    assert!(rig.srv.received.is_empty(), "no packet");
}

#[test]
fn the_hover_picks_the_part() {
    let p = chest_player(54, 3);
    assert_eq!(trigger::part_for(&p, Some(0)), Some(Part::Container));
    assert_eq!(trigger::part_for(&p, Some(53)), Some(Part::Container));
    assert_eq!(trigger::part_for(&p, Some(54)), Some(Part::Player));
    assert_eq!(trigger::part_for(&p, Some(89)), Some(Part::Player));
    assert_eq!(trigger::part_for(&p, None), Some(Part::Container));
    let own = SandboxPlayer::new();
    assert_eq!(trigger::part_for(&own, Some(12)), Some(Part::Player));
}

#[test]
fn the_sort_key_is_wanted_only_when_on_and_free() {
    use trigger::key_wanted as w;
    assert!(w(19, 19, -98, 16, false, true));
    assert!(!w(19, 19, -98, 16, false, false), "off: nothing");
    assert!(!w(19, 19, 19, 16, false, true), "the pick key wins");
    assert!(!w(19, 19, -98, 19, false, true), "the drop key wins");
    assert!(!w(5, 5, -98, 16, false, true), "a hotbar number wins");
    assert!(!w(19, 19, -98, 16, true, true), "F3 + R is the flight recorder's");
    assert!(!w(20, 19, -98, 16, false, true), "another key");
}

#[test]
fn the_sort_key_is_the_last_binding_and_r_by_default() {
    let dir = std::env::temp_dir().join(format!("mcr-sort-key-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let o = crate::options::GameOptions::new(&dir);
    assert_eq!(super::KEY_INDEX, crate::voice::SCREEN_KEY_INDEX + 1);
    assert!(o.keys.len() > super::KEY_INDEX);
    assert_eq!((o.keys[super::KEY_INDEX].name, o.keys[super::KEY_INDEX].code), ("key.sort", 19));
}

#[test]
fn the_extension_is_off_by_default() {
    assert!(!super::enabled(), "no settings file: off");
    assert_eq!(super::chest_order(), Order::Groups);
    assert_eq!(super::speed(), Speed::Fast);
    // (the settings screens read the same words: the defaults)
    assert_eq!(super::inventory_order(), Order::Groups);
    assert!(!super::buttons_on() && !super::middle_on(), "the buttons and the middle click are off");
    let want = [("inv_sort", "off"), ("inv_sort_chest", "groups"), ("inv_sort_inventory", "groups"), ("inv_sort_speed", "fast"), ("inv_sort_buttons", "off"), ("inv_sort_middle", "off")];
    assert_eq!(super::words(), want.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>());
    // (an idle executor is never ticked and holds nothing back)
    let p = SandboxPlayer::new();
    assert!(!p.sort.busy());
}

#[test]
fn the_registry_rows_are_the_words_the_code_reads() {
    use mc_settings::{setting, Control, DefaultValue};
    let row = |k: &str| setting(k).unwrap_or_else(|| panic!("{k}"));
    let master = row("inv_sort");
    assert!(matches!(master.control, Control::Toggle));
    assert!(matches!(master.default, DefaultValue::Fixed("off")), "the extension is off by default");
    assert_eq!(master.page, mc_settings::PageId::QualityOfLife);
    assert_eq!(master.label, "Inventory Sorting");
    let Control::Choice(orders) = row("inv_sort_chest").control else { panic!("a choice") };
    let parsed: Vec<Order> = orders.iter().map(|(v, _)| super::parse_order(v)).collect();
    assert_eq!(parsed, [Order::Rows, Order::Columns, Order::Groups, Order::GroupColumns]);
    assert!(matches!(row("inv_sort_chest").default, DefaultValue::Fixed("groups")));
    let Control::Choice(speeds) = row("inv_sort_speed").control else { panic!("a choice") };
    let parsed: Vec<Speed> = speeds.iter().map(|(v, _)| Speed::parse(v).unwrap()).collect();
    assert_eq!(parsed, [Speed::Fast, Speed::Normal, Speed::Slow]);
    assert!(matches!(row("inv_sort_speed").default, DefaultValue::Fixed("fast")));
    for k in ["inv_sort_chest", "inv_sort_inventory", "inv_sort_speed", "inv_sort_buttons", "inv_sort_middle"] {
        assert_eq!(row(k).page, mc_settings::PageId::InventorySorting);
    }
    // (the buttons and the middle click change a vanilla screen or input: off by default, labels as short as vanilla's)
    for k in ["inv_sort_buttons", "inv_sort_middle"] {
        assert!(matches!(row(k).control, Control::Toggle) && matches!(row(k).default, DefaultValue::Fixed("off")), "{k}");
    }
    assert_eq!((row("inv_sort_buttons").label, row("inv_sort_middle").label, row("inv_sort_inventory").label), ("Sort Buttons", "Middle-Click Sort", "Inventory"));
    assert!(matches!(row("inv_sort_inventory").default, DefaultValue::Fixed("groups")));
}

// ---- rate limits ----

#[test]
fn the_speeds_bound_the_clicks_per_tick_and_in_flight() {
    for (speed, per_tick, flight) in [(Speed::Fast, 16, 32), (Speed::Normal, 4, 8), (Speed::Slow, 1, 1)] {
        assert_eq!(speed.limits().0, per_tick);
        assert_eq!(speed.limits().1, flight);
        let mut rig = chest_rig(54, 31, 8);
        rig.request(Part::Container, Order::Groups, speed);
        rig.run_while_busy(8000);
        rig.assert_same(&format!("{speed:?}"));
        assert!(rig.sent_per_tick_max <= per_tick, "{speed:?}: {} clicks in one tick", rig.sent_per_tick_max);
        assert!(rig.flight_max <= flight as i64, "{speed:?}: {} clicks in flight", rig.flight_max);
        assert_eq!(rig.flight_max, (flight as i64).min(rig.clicks_sent), "{speed:?}: the window of {flight} was used");
    }
}

#[test]
fn slow_sends_a_click_every_second_tick() {
    let mut rig = chest_rig(27, 9, 0);
    rig.request(Part::Container, Order::Rows, Speed::Slow);
    let mut ticks_with_click = Vec::new();
    for _ in 0..80 {
        let before = rig.clicks_sent;
        rig.step();
        if rig.clicks_sent > before {
            ticks_with_click.push(rig.tick);
        }
        if !rig.p.sort.busy() {
            break;
        }
    }
    assert!(ticks_with_click.len() > 3);
    assert!(ticks_with_click.windows(2).all(|w| w[1] - w[0] >= 2), "{ticks_with_click:?}");
}

// ---- foreign changes ----

#[test]
fn a_foreign_change_during_a_sort_leads_to_a_resync_and_a_new_plan() {
    let mut hit = 0;
    for t in 1..=7u64 {
        for (case, latency) in [(0, 3), (1, 3), (2, 0), (3, 6)] {
            let what = format!("t={t} case {case} latency {latency}");
            let mut rig = chest_rig(27, 4200 + t * 31 + case, latency);
            let before = totals(&window_dump(&rig.p), None);
            // the victim: a stack of the chest, a different one in each case
            let victim = (0..27).map(|s| (s + case as usize * 5) % 27).find(|&s| rig.srv.slot(s).is_some()).unwrap();
            rig.request(Part::Container, Order::Rows, Speed::Normal);
            for _ in 0..t {
                rig.step();
            }
            // a hopper takes half the stack (or all of it) from wherever it is now
            let Some(now) = rig.srv.slot(victim) else { continue };
            let left = if case % 2 == 0 || now.size < 2 { None } else { Some(ItemStack::new(now.id, now.size / 2, now.metadata)) };
            let taken = now.size - left.as_ref().map_or(0, |s| s.size);
            rig.srv.foreign_set(victim, left);
            let removed = now;
            rig.run_while_busy(4000);
            assert!(!rig.p.sort.busy(), "{what}: {:?}", rig.p.sort.log);
            rig.assert_same(&what);
            let after = totals(&window_dump(&rig.p), None);
            let mut want = before.clone();
            *want.get_mut(&(removed.id, removed.metadata)).unwrap() -= taken;
            want.retain(|_, v| *v != 0);
            assert_eq!(after, want, "{what}: no item but the hopper's lost or made, log {:?}", rig.p.sort.log);
            if rig.log_has("foreign change") {
                hit += 1;
                rig.assert_sorted(Part::Container, Order::Rows, &what);
                assert!(rig.log_has("plan 2"), "{what}: a new plan, log {:?}", rig.p.sort.log);
            }
        }
    }
    assert!(hit >= 8, "the foreign change reached a running sort in {hit} cases");
}

#[test]
fn a_hotbar_swap_that_crosses_a_pickup_is_repaired_by_the_resync() {
    // window 0 with the hotbar in the section: X clicks, which the server never refuses
    let section: Vec<usize> = (9..45).collect();
    let mut hits = 0;
    for t in 0..4u64 {
        for victim in [12usize, 30, 38, 44] {
            let what = format!("t={t} victim {victim}");
            let mut r = Lcg(900 + t * 13 + victim as u64);
            let mut p = SandboxPlayer::new();
            p.net = true;
            p.creative = false;
            p.inv = mc_core::inventory::PlayerInventory::default();
            let all: Vec<usize> = (9..45).collect();
            fill(&mut p, &mut r, &all, 60);
            let mut rig = Rig::new(p, 4);
            let before = totals(&window_dump(&rig.p), None);
            rig.p.sort.request(Request { part: Part::Player, order: Order::Rows, speed: Speed::Normal, section: Some(section.clone()), kept: Vec::new(), remembered: None });
            for _ in 0..t {
                rig.step();
            }
            // the pickup: an item lands in the victim slot (or is added to its stack) while clicks are on their way
            let add = ItemStack::new(264, 3, 0);
            let cur = rig.srv.slot(victim);
            let new = match cur {
                None => Some(add.clone()),
                Some(c) if c.id == 264 && c.size + 3 <= 64 => Some(ItemStack::new(264, c.size + 3, 0)),
                Some(_) => {
                    // an occupied slot of another kind: skip this combination
                    continue;
                }
            };
            rig.srv.foreign_set(victim, new);
            rig.run_while_busy(4000);
            assert!(!rig.p.sort.busy(), "{what}: {:?}", rig.p.sort.log);
            rig.assert_same(&what);
            let after = totals(&window_dump(&rig.p), None);
            let mut want = before;
            *want.entry((264, 0)).or_insert(0) += 3;
            assert_eq!(after, want, "{what}: items, log {:?}", rig.p.sort.log);
            if rig.log_has("foreign change") {
                hits += 1;
                let req = Request { part: Part::Player, order: Order::Rows, speed: Speed::Fast, section: Some(section.clone()), kept: Vec::new(), remembered: None };
                let goal = trigger::goal(&rig.p, &req).unwrap();
                let pl = plan(&rig.p.inv, trigger::menu_of(&rig.p), &goal.section, &goal.target, &PlanOpts::default()).unwrap();
                assert_eq!(pl.steps.len(), 0, "{what}: sorted after the pickup");
            }
        }
    }
    assert!(hits >= 4, "the pickup reached a running sort in {hits} cases");
}

#[test]
fn a_sort_with_hotbar_swaps_uses_mode_two_and_ends_identically() {
    let mut r = Lcg(31);
    let mut p = SandboxPlayer::new();
    p.net = true;
    p.creative = false;
    p.inv = mc_core::inventory::PlayerInventory::default();
    fill(&mut p, &mut r, &(9..45).collect::<Vec<_>>(), 70);
    let mut rig = Rig::new(p, 2);
    let before = totals(&window_dump(&rig.p), None);
    rig.p.sort.request(Request { part: Part::Player, order: Order::Rows, speed: Speed::Fast, section: Some((9..45).collect()), kept: Vec::new(), remembered: None });
    rig.run_while_busy(2000);
    rig.assert_same("hotbar swaps");
    assert_eq!(rig.srv.refusals, 0);
    assert_eq!(totals(&window_dump(&rig.p), None), before);
    assert!(rig.srv.received.iter().any(|o| matches!(o, NetOut::Click { action: 2, .. })), "a hotbar swap was used");
    assert!(rig.log_has("layout reached"));
}

// ---- refusals ----

#[test]
fn a_refusal_without_a_foreign_change_makes_the_sort_slow_and_replans() {
    let mut rig = chest_rig(27, 60, 2);
    let before = totals(&window_dump(&rig.p), None);
    // the server's slot differs and nobody told the client
    // (a stack the plan picks up with an empty cursor: its prediction carries the count the client believes in)
    let goal = trigger::goal(&rig.p, &Request { part: Part::Container, order: Order::Rows, speed: Speed::Fast, section: None, kept: Vec::new(), remembered: None }).unwrap();
    let pl = plan(&rig.p.inv, trigger::menu_of(&rig.p), &goal.section, &goal.target, &PlanOpts::default()).unwrap();
    let slot = pl.steps.iter().find(|st| st.action == 0 && st.pre_cursor.is_none() && st.pre_slot.is_some()).map(|st| st.slot).expect("a pick-up");
    let old = rig.srv.slot(slot).unwrap();
    *mc_core::menu::slot_of_mut(&mut rig.srv.inv, &mut rig.srv.menu, slot).unwrap() = Some(ItemStack::new(old.id, old.size.max(2) - 1, old.metadata));
    let lost = if old.size >= 2 { 1 } else { old.size };
    if old.size < 2 {
        *mc_core::menu::slot_of_mut(&mut rig.srv.inv, &mut rig.srv.menu, slot).unwrap() = None;
    }
    rig.request(Part::Container, Order::Rows, Speed::Fast);
    rig.run_while_busy(3000);
    assert!(!rig.p.sort.busy(), "{:?}", rig.p.sort.log);
    rig.assert_same("refusal");
    assert!(rig.srv.refusals >= 1);
    assert!(rig.p.sort.is_slow(), "an unexplained refusal slows the connection: {:?}", rig.p.sort.log);
    assert_eq!(rig.p.sort.effective_speed(Speed::Fast), Speed::Slow);
    assert!(rig.log_has("refused with no foreign change"));
    let mut want = before;
    *want.get_mut(&(old.id, old.metadata)).unwrap() -= lost;
    want.retain(|_, v| *v != 0);
    assert_eq!(totals(&window_dump(&rig.p), None), want);
    rig.assert_sorted(Part::Container, Order::Rows, "refusal");
    // the clicks after the refused one were dropped by the unsynced server, not counted as answers
    assert!(rig.srv.ignored > 0 || rig.srv.refusals >= 1);
}

/// EXT-SORT-4 (found against the original server, check_sorting.py `tower`): the original server runs the players' window listeners before the tile
/// entities, so a hopper's change to the chest is announced (103) only in the next tick, after the network tick that refuses a click made against
/// the old contents (106 and 104 first). The refusal is no prediction error and must not slow the connection down for good.
#[test]
fn a_refusal_against_a_hoppers_change_announced_after_the_refusal_is_not_an_unexplained_one() {
    let (mut refused, mut cleared) = (0, 0);
    for t in 1..=7u64 {
        for (case, latency) in [(0, 0), (1, 2), (2, 3), (3, 6)] {
            let what = format!("t={t} case {case} latency {latency}");
            let mut rig = chest_rig(27, 4300 + t * 29 + case, latency);
            let before = totals(&window_dump(&rig.p), None);
            let victim = (0..27).map(|s| (s + case as usize * 5) % 27).find(|&s| rig.srv.slot(s).is_some()).unwrap();
            rig.request(Part::Container, Order::Rows, Speed::Normal);
            for _ in 0..t {
                rig.step();
            }
            let Some(now) = rig.srv.slot(victim) else { continue };
            let left = if case % 2 == 0 || now.size < 2 { None } else { Some(ItemStack::new(now.id, now.size / 2, now.metadata)) };
            let taken = now.size - left.as_ref().map_or(0, |s| s.size);
            rig.srv.foreign_set_late(victim, left);
            rig.run_while_busy(4000);
            assert!(!rig.p.sort.busy(), "{what}: {:?}", rig.p.sort.log);
            rig.assert_same(&what);
            let after = totals(&window_dump(&rig.p), None);
            let mut want = before.clone();
            *want.get_mut(&(now.id, now.metadata)).unwrap() -= taken;
            want.retain(|_, v| *v != 0);
            assert_eq!(after, want, "{what}: no item but the hopper's lost or made, log {:?}", rig.p.sort.log);
            if rig.srv.refusals > 0 {
                refused += 1;
                assert!(!rig.p.sort.is_slow(), "{what}: the refusal was the hopper's, not a prediction error: {:?}", rig.p.sort.log);
                assert_eq!(rig.p.sort.effective_speed(Speed::Fast), Speed::Fast);
                // (with latency the 103 comes first when clicks are in flight, and the refusal says so; at latency 0 it is announced after the refusal)
                if rig.log_has("not Slow") {
                    cleared += 1;
                }
                rig.assert_sorted(Part::Container, Order::Rows, &what);
            }
        }
    }
    assert!(refused >= 6, "the hopper's change was refused against in {refused} cases");
    assert!(cleared >= 2, "the late 103 took the Slow back in {cleared} cases");
}

#[test]
fn two_plans_are_the_most_then_the_sort_gives_up() {
    let mut rig = chest_rig(27, 61, 1);
    rig.srv.always_refuse = true;
    rig.request(Part::Container, Order::Rows, Speed::Normal);
    rig.run_while_busy(3000);
    assert!(!rig.p.sort.busy());
    assert_eq!(rig.srv.refusals, 3, "one refusal for the first plan and for each of the two re-plans: {:?}", rig.p.sort.log);
    assert!(rig.log_has("the plans are used up"), "{:?}", rig.p.sort.log);
    assert!(rig.log_has("giving up"));
}

// ---- closing ----

#[test]
fn a_window_closed_by_the_server_ends_the_sort() {
    let mut rig = chest_rig(54, 12, 3);
    rig.request(Part::Container, Order::Groups, Speed::Slow);
    for _ in 0..8 {
        rig.step();
    }
    assert!(rig.p.sort.busy());
    rig.srv.close_window();
    for _ in 0..10 {
        rig.step();
    }
    assert!(!rig.p.sort.busy());
    assert!(rig.log_has("closed or replaced"));
    let clicks = rig.srv.received.iter().filter(|o| matches!(o, NetOut::Click { .. })).count();
    for _ in 0..20 {
        rig.step();
    }
    assert_eq!(rig.srv.received.iter().filter(|o| matches!(o, NetOut::Click { .. })).count(), clicks, "no click after the close");
}

#[test]
fn escape_in_the_middle_of_a_chain_puts_the_cursor_down_before_the_close_packet() {
    for latency in [0u64, 3] {
        let mut found = false;
        for seed in 0..6u64 {
            let mut rig = chest_rig(27, 77 + seed, latency);
            let before = totals(&window_dump(&rig.p), None);
            rig.request(Part::Container, Order::Rows, Speed::Slow);
            let mut guard = 0;
            while !(rig.p.sort.busy() && rig.p.inv.cursor.is_some()) {
                rig.step();
                guard += 1;
                if guard > 400 || !rig.p.sort.busy() {
                    break;
                }
            }
            if !(rig.p.sort.busy() && rig.p.inv.cursor.is_some()) {
                continue;
            }
            found = true;
            // Escape: the screen asks the executor first, then the close packet follows
            rig.p.sort_before_close();
            rig.p.net_close();
            assert!(rig.p.inv.cursor.is_none(), "the chain was finished locally");
            for _ in 0..30 {
                rig.step();
            }
            assert!(!rig.p.sort.busy());
            assert!(matches!(rig.srv.received.last(), Some(NetOut::Close(7))), "the close packet is the last one");
            assert!(rig.srv.inv.cursor.is_none(), "the server's cursor is empty, nothing was dropped");
            assert_eq!(totals(&server_dump(&rig.srv), None), before, "no item lost (latency {latency} seed {seed})");
            assert_eq!(rig.srv.refusals, 0);
            break;
        }
        assert!(found, "a chain was caught in the middle (latency {latency})");
    }
}

#[test]
fn no_answer_for_a_hundred_ticks_gives_up_and_puts_the_cursor_down() {
    let mut rig = chest_rig(27, 91, 1);
    let before = totals(&window_dump(&rig.p), None);
    rig.request(Part::Container, Order::Rows, Speed::Slow);
    let mut guard = 0;
    while !(rig.p.sort.busy() && rig.p.inv.cursor.is_some()) {
        rig.step();
        guard += 1;
        assert!(guard < 400 && rig.p.sort.busy(), "a chain in the middle: {:?}", rig.p.sort.log);
    }
    rig.srv.mute = true;
    let at = rig.tick;
    for _ in 0..140 {
        rig.step();
    }
    assert!(!rig.p.sort.busy());
    assert!(rig.log_has("giving up: no answer"), "{:?}", rig.p.sort.log);
    assert!(rig.log_has("rescue"), "{:?}", rig.p.sort.log);
    assert!(rig.p.inv.cursor.is_none(), "the cursor stack is back in the chest");
    assert!(rig.tick - at >= 100);
    // the client's chest holds every item
    assert_eq!(totals(&window_dump(&rig.p), None), before);
}

// ---- creative ----

#[test]
fn creative_sorts_window_zero_with_slot_packets_only() {
    let mut r = Lcg(404);
    let mut p = SandboxPlayer::new();
    p.net = true;
    p.creative = true;
    p.inv = mc_core::inventory::PlayerInventory::default();
    fill(&mut p, &mut r, &(9..36).collect::<Vec<_>>(), 60);
    let hotbar: Vec<_> = window_dump(&p)[36..45].to_vec();
    let before = totals(&window_dump(&p), None);
    let mut rig = Rig::new(p, 0);
    rig.request(Part::Player, Order::Rows, Speed::Fast);
    rig.step();
    rig.step();
    assert!(!rig.p.sort.busy());
    assert!(rig.srv.received.iter().all(|o| matches!(o, NetOut::Creative { .. })), "no window click: {:?}", rig.srv.received.len());
    assert!(!rig.srv.received.is_empty());
    assert_eq!(totals(&window_dump(&rig.p), None), before, "merged, nothing lost");
    assert_eq!(window_dump(&rig.p), server_dump(&rig.srv), "the server's slots are the client's");
    assert_eq!(window_dump(&rig.p)[36..45].to_vec(), hotbar, "the hotbar is left as it was");
    // one packet per changed slot, with the exact stack
    let changed = rig.srv.creative_slots.len();
    assert!(changed > 0 && changed <= 27);
    rig.assert_sorted(Part::Player, Order::Rows, "creative");
}

#[test]
fn creative_with_a_stack_on_the_cursor_does_nothing() {
    let mut p = SandboxPlayer::new();
    p.net = true;
    p.creative = true;
    p.inv.cursor = Some(ItemStack::new(1, 3, 0));
    let mut rig = Rig::new(p, 0);
    rig.request(Part::Player, Order::Rows, Speed::Fast);
    rig.step();
    assert!(rig.srv.received.is_empty());
}

#[test]
fn nothing_is_sent_while_not_on_a_server() {
    let mut p = chest_player(27, 7);
    p.net = false;
    let mut rig = Rig::new(p, 0);
    rig.request(Part::Container, Order::Rows, Speed::Fast);
    rig.step();
    assert!(rig.srv.received.is_empty());
    assert!(!rig.p.sort.busy());
}

// ---- Deposit (EXT-SORT-9) ----

fn kept_pattern() -> Vec<bool> {
    (0..36).map(|i| i % 5 == 0).collect()
}

/// The window slots of the inventory indices that are kept, and what they hold.
fn kept_stacks(p: &SandboxPlayer, kept: &[bool]) -> Vec<Option<(i32, i32, i32)>> {
    let menu = trigger::menu_of(p);
    (0..36).filter(|&i| kept[i]).map(|i| mc_core::menu::slot_of(&p.inv, menu, trigger::layout_slot(menu, i)).filter(|s| s.size > 0).map(|s| (s.id, s.metadata, s.size))).collect()
}

fn chest_sum(p: &SandboxPlayer, n: usize) -> i32 {
    (0..n).filter_map(|s| p.open_slot(s)).map(|s| s.size).sum()
}

#[test]
fn a_deposit_ends_identically_on_both_sides_at_every_speed_and_latency() {
    let mut deposits = 0;
    for mode in [mc_core::inv_sort::DepositMode::Smart, mc_core::inv_sort::DepositMode::All] {
        for speed in [Speed::Fast, Speed::Normal, Speed::Slow] {
            for latency in [0, 3] {
                for (slots, order, seed) in [(27, Order::Groups, 11), (54, Order::Rows, 12), (27, Order::GroupColumns, 13)] {
                    let what = format!("{mode:?} {speed:?} latency {latency} chest {slots} {order:?}");
                    let mut rig = chest_rig(slots, seed * 100 + latency, latency);
                    // (a lighter chest, so that something fits)
                    let mut r = Lcg(seed);
                    let cs: Vec<usize> = (0..slots).collect();
                    fill(&mut rig.p, &mut r, &cs, 35);
                    // the server mirrors the client's window
                    rig.srv = FakeVanillaServer::new(&rig.p, latency);
                    let kept = kept_pattern();
                    let req = Request { part: Part::Deposit(mode), order, speed, section: None, kept: kept.clone(), remembered: None };
                    let Ok(goal) = trigger::goal(&rig.p, &req) else { continue };
                    deposits += 1;
                    let before = totals(&window_dump(&rig.p), None);
                    let kept_before = kept_stacks(&rig.p, &kept);
                    let chest_before = chest_sum(&rig.p, slots);
                    rig.p.sort.request(req);
                    let ticks = rig.run_while_busy(6000);
                    assert!(!rig.p.sort.busy(), "{what}: still busy after {ticks} ticks, log {:?}", rig.p.sort.log);
                    rig.assert_same(&what);
                    assert_eq!(rig.srv.refusals, 0, "{what}: the server refused a click, log {:?}", rig.p.sort.log);
                    assert_eq!(totals(&window_dump(&rig.p), None), before, "{what}: items were created or lost");
                    for (i, &s) in goal.section.iter().enumerate() {
                        assert!(same_option(rig.srv.slot(s).as_ref(), goal.target[i].as_ref()), "{what}: slot {s} is not the deposit's target");
                    }
                    assert_eq!(kept_stacks(&rig.p, &kept), kept_before, "{what}: a kept slot changed");
                    assert!(chest_sum(&rig.p, slots) > chest_before, "{what}: the chest gained nothing");
                    assert!(rig.log_has("layout reached"), "{what}: {:?}", rig.p.sort.log);
                    assert!(rig.p.inv.cursor.is_none());
                    // a second press has nothing left to do (Smart) or finds the chest laid out (All)
                    let again = trigger::goal(&rig.p, &Request { part: Part::Deposit(mode), order, speed, section: None, kept: kept.clone(), remembered: None });
                    if let Ok(g) = again {
                        let pl = plan(&rig.p.inv, trigger::menu_of(&rig.p), &g.section, &g.target, &PlanOpts::default()).unwrap();
                        assert_eq!(pl.steps.len(), 0, "{what}: the second deposit still has {} clicks", pl.steps.len());
                    }
                }
            }
        }
    }
    assert!(deposits >= 20, "{deposits} deposits ran");
}

#[test]
fn a_foreign_change_during_a_deposit_plans_again_from_the_servers_state() {
    let mut hit = 0;
    for t in 1..=6u64 {
        let what = format!("t={t}");
        let mut rig = chest_rig(27, 700 + t, 3);
        let kept = kept_pattern();
        let victim = (0..27).find(|&s| rig.srv.slot(s).is_some()).unwrap();
        rig.p.sort.request(Request { part: Part::Deposit(mc_core::inv_sort::DepositMode::All), order: Order::Rows, speed: Speed::Normal, section: None, kept: kept.clone(), remembered: None });
        for _ in 0..t {
            rig.step();
        }
        let now = rig.srv.slot(victim);
        rig.srv.foreign_set(victim, None);
        rig.run_while_busy(6000);
        assert!(!rig.p.sort.busy(), "{what}: {:?}", rig.p.sort.log);
        rig.assert_same(&what);
        if rig.log_has("foreign change") {
            hit += 1;
        }
        let _ = now;
    }
    assert!(hit >= 3, "the foreign change reached a running deposit in {hit} cases");
}

#[test]
fn the_deposit_key_is_wanted_only_when_on_and_free() {
    use trigger::key_wanted as w;
    assert!(w(47, 47, -98, 16, false, true));
    assert!(!w(47, 47, -98, 16, false, false), "off: nothing");
    assert!(!w(47, 47, 47, 16, false, true), "the pick key wins");
    assert!(!w(47, 47, -98, 16, true, true), "F3 + key is vanilla's");
}

#[test]
fn the_deposit_key_is_the_twentieth_binding_and_g_by_default() {
    let dir = std::env::temp_dir().join(format!("mcr-deposit-key-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let o = crate::options::GameOptions::new(&dir);
    assert_eq!(super::DEPOSIT_KEY_INDEX, super::KEY_INDEX + 1);
    assert_eq!(o.keys.len(), crate::hires_shot::KEY_INDEX + 1);
    assert_eq!((o.keys[super::DEPOSIT_KEY_INDEX].name, o.keys[super::DEPOSIT_KEY_INDEX].code), ("key.sortdeposit", 34));
    // free: no other binding has G
    assert_eq!(o.keys.iter().filter(|k| k.code == 34).map(|k| k.name).collect::<Vec<_>>(), [super::DEPOSIT_KEY_NAME]);
}

#[test]
fn a_deposit_asks_for_a_container_that_takes_one_and_does_nothing_otherwise() {
    // the player's own window, a furnace, and a game that is not on a server
    let mut own = SandboxPlayer::new();
    own.net = true;
    trigger::press_deposit(&mut own, false, Vec::new(), None, Order::Groups, Speed::Fast);
    assert!(!own.sort.busy(), "no container open");
    let mut furnace = chest_player(27, 7);
    furnace.open.as_mut().unwrap().menu.kind = mc_core::menu::MenuKind::Furnace(0, 0, 0);
    furnace.open.as_mut().unwrap().menu.grid = vec![None; 3];
    trigger::press_deposit(&mut furnace, true, Vec::new(), None, Order::Groups, Speed::Fast);
    assert!(!furnace.sort.busy(), "a furnace takes no deposit");
    let mut offline = chest_player(27, 7);
    offline.net = false;
    trigger::press_deposit(&mut offline, true, Vec::new(), None, Order::Groups, Speed::Fast);
    assert!(!offline.sort.busy(), "not on a server");
    let mut chest = chest_player(27, 7);
    trigger::press_deposit(&mut chest, true, Vec::new(), None, Order::Groups, Speed::Fast);
    assert!(chest.sort.busy(), "a chest takes one");
    assert!(matches!(chest.sort.pending_part(), Some(Part::Deposit(mc_core::inv_sort::DepositMode::All))));
    let mut chest = chest_player(27, 7);
    trigger::press_deposit(&mut chest, false, Vec::new(), None, Order::Groups, Speed::Fast);
    assert!(matches!(chest.sort.pending_part(), Some(Part::Deposit(mc_core::inv_sort::DepositMode::Smart))));
}

#[test]
fn the_kept_and_locked_slots_come_from_the_players_layout_in_the_file() {
    use mc_core::inv_sort::{Layout, SortingFile};
    let dir = std::env::temp_dir().join(format!("mcr-deposit-kept-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = super::store::path(&dir);
    let _ = std::fs::remove_file(&path);
    assert_eq!(super::store::kept_slots(&dir, "Steve"), vec![false; 36], "no file: nothing is kept");
    let mut lay = Layout::empty();
    lay.set_kept(0, true).unwrap();
    lay.set_kept(8, true).unwrap();
    lay.set_kept(20, true).unwrap();
    lay.set_state(30, mc_core::inv_sort::SlotState::Locked).unwrap();
    let mut f = SortingFile::default();
    f.player_mut("Steve").set_layout("Mine", lay);
    f.player_mut("Steve").select("world-x", "Mine");
    super::store::save(&path, &f).unwrap();
    super::store::set_scope(Some("world-x"));
    let k = super::store::kept_slots(&dir, "Steve");
    super::store::set_scope(None);
    let want: Vec<bool> = (0..36).map(|i| [0, 8, 20, 30].contains(&i)).collect();
    assert_eq!(k, want);
    assert_eq!(super::store::kept_slots(&dir, "Alex"), vec![false; 36], "another player keeps nothing");
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- Shift / Ctrl actions, remembered chests (EXT-SORT-7) ----

#[path = "tests_modifiers.rs"]
mod modifiers;

// ---- the one-step path, `MCRS|Sort` (EXT-SORT-8) ----

#[path = "tests_assist.rs"]
mod assist;
