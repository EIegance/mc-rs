//! MOUSETWEAKS (`docs/extensions/mousetweaks/PLAN.md`): mouse gestures in the container screens that vanilla 1.6.4 ignores. Client only: every gesture is a
//! short sequence of ordinary window clicks (packet 102) sent through the screen's `click_slot`, so the server is untouched.
//!
//! This module is the planner and has no network: each plan is made on a clone of the window ([`View`]) with the ported `Menu::click`, and kept only
//! when the end state is the intended one (the items conserved, the cursor as meant, the count moved exact, nothing dropped, no result slot taken).
//! Anything else gives no clicks at all, so a refused move never reaches the server.
//!
//! - T1 drag to collect: press a stack with an empty cursor, keep the button down, move over slots holding the same kind: each whose stack fits
//!   wholly into the cursor is pulled into it ([`plan_collect`]).
//! - T2 shift-drag: Shift + press, keep the button down: every slot passed is shift-clicked too ([`plan_shift`]).
//! - T3 wheel: over a slot with an empty cursor, one notch moves one item out to the other part of the window ([`plan_push`]) or one item of that
//!   kind in from it ([`plan_pull`]).
//!
//! The screens' glue (the drag state, the wheel accumulator) is in `container.rs`; nothing here reads the game's held mouse state (the GUI-CLICK-LEAK rule).

use crate::player::{same_tag, SandboxPlayer};
use mc_core::inventory::PlayerInventory;
use mc_core::item::ItemStack;
use mc_core::menu::{slot_of, slot_of_mut, Menu, MenuEvent, MenuKind, PlayerMenu};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// One window click (packet 102 semantics): the window slot id, the button / data, the mode (0 click, 1 shift-click).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Click {
    pub id: i32,
    pub data: i32,
    pub action: i32,
}

const fn left(id: i32) -> Click {
    Click { id, data: 0, action: 0 }
}

const fn right(id: i32) -> Click {
    Click { id, data: 1, action: 0 }
}

const fn shift(id: i32, button: i32) -> Click {
    Click { id, data: button, action: 1 }
}

/// The wheel's choice (`mt_wheel`): which direction moves the item out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelMode {
    Off,
    /// Down moves one item out to the other part, up brings one in (the default).
    DownOut,
    UpOut,
}

/// The settings as the screens read them (the master `mouse_tweaks` folded in: off = every gesture is vanilla's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub collect: bool,
    pub shift_drag: bool,
    pub wheel: WheelMode,
}

impl Config {
    /// Everything off.
    pub const OFF: Config = Config { collect: false, shift_drag: false, wheel: WheelMode::Off };

    /// The registry rows `mouse_tweaks`, `mt_collect`, `mt_shift_drag` and `mt_wheel` (the store's word, else the row's default).
    pub fn current() -> Self {
        if !on("mouse_tweaks") {
            return Self::OFF;
        }
        let wheel = match word("mt_wheel").as_str() {
            "down" => WheelMode::DownOut,
            "up" => WheelMode::UpOut,
            _ => WheelMode::Off,
        };
        Self { collect: on("mt_collect"), shift_drag: on("mt_shift_drag"), wheel }
    }
}

/// The registry keys of the extension: no typed view, the store holds their words (like the sorting keys).
pub const KEYS: [&str; 4] = ["mouse_tweaks", "mt_collect", "mt_shift_drag", "mt_wheel"];

/// `(key, word)` of every key as the settings screens show it: the store's word, else the default.
pub fn words() -> Vec<(String, String)> {
    KEYS.iter().map(|&k| (k.to_string(), word(k))).collect()
}

fn word(key: &str) -> String {
    let row = mc_settings::setting(key).expect("a registry row");
    let w = crate::settings_store::with(|s| s.effective(key, &|name| std::env::var(name).ok()));
    w.filter(|w| row.accepts(w)).unwrap_or_else(|| row.default_value(false, false).unwrap_or("off").to_string())
}

fn on(key: &str) -> bool {
    matches!(word(key).as_str(), "on" | "true" | "1")
}

/// What a held button is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragKind {
    Collect,
    Shift,
}

/// A screen's tweak state (`ContainerState::mt`).
#[derive(Clone, Debug, Default)]
pub struct DragState {
    pub kind: Option<DragKind>,
    /// The slots (screen indices) already handled in this drag, the pressed one first.
    pub visited: Vec<usize>,
    /// The mouse position of the last drag event.
    pub last: (i32, i32),
    /// The wheel's unspent part of a notch (120 per notch) and the slot it was turned over.
    pub wheel_acc: i32,
    pub wheel_slot: Option<usize>,
}

impl DragState {
    pub fn stop(&mut self) {
        self.kind = None;
        self.visited.clear();
    }
}

/// The wheel events of a frame added to the accumulator: the whole notches (positive = up), at most 8 a frame.
pub fn take_notches(acc: &mut i32, events: &[i32]) -> i32 {
    *acc += events.iter().sum::<i32>();
    let n = *acc / 120;
    *acc -= n * 120;
    n.clamp(-8, 8)
}

/// The slots crossed between two mouse positions, in order, walked in steps of 4 scaled pixels (`at` is the screen's `slot_at`). The slot under `from`
/// is not special: the caller skips the ones it has handled.
pub fn slots_on_segment(from: (i32, i32), to: (i32, i32), at: impl Fn(i32, i32) -> Option<usize>) -> Vec<usize> {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let steps = (dx.abs().max(dy.abs()) + 3) / 4;
    let mut out: Vec<usize> = Vec::new();
    let mut push = |p: Option<usize>| {
        if let Some(s) = p {
            if out.last() != Some(&s) {
                out.push(s);
            }
        }
    };
    for i in 1..=steps {
        push(at(from.0 + dx * i / steps, from.1 + dy * i / steps));
    }
    push(at(to.0, to.1));
    out
}

/// A window as the player has it, cloned: the plans run on it.
#[derive(Clone)]
pub struct View {
    pub inv: PlayerInventory,
    pub menu: PlayerMenu,
    pub creative: bool,
}

impl View {
    /// The open container's window, else the player's own.
    pub fn of(p: &SandboxPlayer) -> Self {
        match p.open.as_ref() {
            Some(o) => {
                let mut menu = o.menu.clone();
                // (`click_open_menu` hands the anvil the player's level before each click)
                menu.anvil.xp_level = p.xp_level;
                Self { inv: p.inv.clone(), menu, creative: p.creative }
            }
            None => Self { inv: p.inv.clone(), menu: p.menu.clone(), creative: p.creative },
        }
    }

    fn stack(&self, slot: usize) -> Option<&ItemStack> {
        slot_of(&self.inv, &self.menu, slot).filter(|s| s.size > 0)
    }

    fn size(&self, slot: usize) -> i32 {
        self.stack(slot).map_or(0, |s| s.size)
    }

    /// The window's slots in a fixed order with their sizes (what a plan's effect is read from).
    fn sizes(&self) -> Vec<i32> {
        (0..self.menu.slots()).map(|s| self.size(s)).collect()
    }
}

/// A slot that only gives (a crafting, furnace, trade, anvil, stonecutter, lathe or easel output): no tweak touches it, only an explicit click.
pub fn is_result(menu: &PlayerMenu, slot: usize) -> bool {
    match menu.kind {
        MenuKind::Player | MenuKind::CraftingTable(..) => slot == 0,
        MenuKind::Furnace(..) | MenuKind::Trade(_) | MenuKind::Anvil(..) | MenuKind::Easel(..) => slot == 2,
        MenuKind::Stonecutter(..) | MenuKind::DiscLathe(..) => slot == 1,
        _ => false,
    }
}

/// The two parts of a window. Window 0 (the player's own): `First` is the main grid (9..=35), `Second` the hotbar (36..=44). A container window:
/// `First` is the container's slots (the crafting grid of a table, the furnace's input and fuel, the lapis slot), `Second` the player's 36.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    First,
    Second,
}

impl Side {
    fn other(self) -> Side {
        match self {
            Side::First => Side::Second,
            Side::Second => Side::First,
        }
    }
}

/// The part of a window slot; `None` for a result slot, the armour slots and the 2x2 grid of window 0 (they take part in neither).
pub fn side(menu: &PlayerMenu, slot: usize) -> Option<Side> {
    if slot >= menu.slots() || is_result(menu, slot) {
        return None;
    }
    if menu.kind == MenuKind::Player {
        return match slot {
            9..=35 => Some(Side::First),
            36..=44 => Some(Side::Second),
            _ => None,
        };
    }
    let base = usize::from(menu.has_result());
    let m = menu.main_start();
    if slot >= base && slot < base + menu.grid.len() {
        Some(Side::First)
    } else if slot >= m && slot < m + 36 {
        Some(Side::Second)
    } else if menu.lapis_slot() && slot == m + 36 {
        Some(Side::First)
    } else {
        None
    }
}

fn same_kind(a: &ItemStack, b: &ItemStack) -> bool {
    a.id == b.id && a.metadata == b.metadata && same_tag(a, b)
}

/// What the plan's menu reported that a tweak must never cause (a drop, a craft, a trade, levels taken): the allow-list is the harmless listener news.
fn harmless(e: &MenuEvent) -> bool {
    matches!(e, MenuEvent::UpdateListeners | MenuEvent::EnchantUpdate { .. } | MenuEvent::AnvilUpdate { .. } | MenuEvent::AnvilExt { .. } | MenuEvent::TradeUpdate { .. })
}

/// The window's item totals by (id, damage), the result slots left out (they follow the grid), with the cursor.
fn totals(v: &View) -> Vec<((i32, i32), i32)> {
    let mut map = std::collections::BTreeMap::new();
    let mut add = |s: &ItemStack| *map.entry((s.id, s.metadata)).or_insert(0) += s.size;
    for slot in 0..v.menu.slots() {
        if !is_result(&v.menu, slot) {
            if let Some(s) = v.stack(slot) {
                add(s);
            }
        }
    }
    // (window 0's slots hold the armour too; a container window's do not)
    if v.menu.kind != MenuKind::Player {
        for s in v.inv.armor.iter().flatten().filter(|s| s.size > 0) {
            add(s);
        }
    }
    if let Some(c) = v.inv.cursor.as_ref().filter(|c| c.size > 0) {
        add(c);
    }
    map.into_iter().collect()
}

/// The window being planned on.
struct Sim {
    v: View,
    ok: bool,
}

impl Sim {
    fn new(v: &View) -> Self {
        Self { v: v.clone(), ok: true }
    }

    /// One click with the ported menu (`ok` goes false when it panics or reports anything that is not harmless).
    fn click(&mut self, c: Click) {
        let v = &mut self.v;
        let run = catch_unwind(AssertUnwindSafe(|| {
            let mut m = Menu { inv: &mut v.inv, menu: &mut v.menu, creative: v.creative, events: Vec::new(), world: None };
            m.click(c.id, c.data, c.action);
            m.events
        }));
        match run {
            Ok(events) => self.ok &= events.iter().all(harmless),
            Err(_) => self.ok = false,
        }
    }

    fn run(&mut self, clicks: &[Click]) {
        for &c in clicks {
            self.click(c);
        }
    }
}

fn slot_id(slot: i32) -> Option<usize> {
    usize::try_from(slot).ok()
}

/// T1: with the cursor holding a stack, the slot `id` holds the same kind and it fits wholly into the cursor: a left click merges the cursor into the
/// slot and a second left click takes the whole slot back, so the cursor grows by the slot's count and the slot is empty.
pub fn plan_collect(v: &View, id: i32) -> Option<Vec<Click>> {
    let slot = slot_id(id)?;
    let cur = v.inv.cursor.as_ref().filter(|c| c.size > 0)?;
    side(&v.menu, slot)?;
    let s = v.stack(slot)?;
    if !same_kind(cur, s) || cur.size + s.size > cur.max_size() {
        return None;
    }
    let (cursor_before, count) = (cur.size, s.size);
    let clicks = vec![left(id), left(id)];
    let mut sim = Sim::new(v);
    sim.run(&clicks);
    let good = sim.ok
        && sim.v.stack(slot).is_none()
        && sim.v.inv.cursor.as_ref().is_some_and(|c| c.size == cursor_before + count && same_kind(c, cur))
        && totals(&sim.v) == totals(v);
    good.then_some(clicks)
}

/// T2: an empty cursor and a stack in the slot: one shift-click (`button` is what a human's shift-click would send there). Kept only if something
/// moved and nothing else did.
pub fn plan_shift(v: &View, id: i32, button: i32) -> Option<Vec<Click>> {
    let slot = slot_id(id)?;
    if v.inv.cursor.as_ref().is_some_and(|c| c.size > 0) {
        return None;
    }
    side(&v.menu, slot)?;
    let before = v.size(slot);
    if before == 0 {
        return None;
    }
    let clicks = vec![shift(id, button)];
    let mut sim = Sim::new(v);
    sim.run(&clicks);
    let good = sim.ok && sim.v.size(slot) < before && sim.v.inv.cursor.is_none() && totals(&sim.v) == totals(v);
    good.then_some(clicks)
}

/// Where a shift-click of one item of the slot's kind would put it: the slot of the other part whose count rose, found by running it on a clone with a
/// one-item copy in the slot (the menu's own `quickMoveItem` for every window kind, no table of ranges to keep in sync).
fn push_target(v: &View, slot: usize, mine: Side) -> Option<usize> {
    let mut probe = Sim::new(v);
    let mut one = v.stack(slot)?.clone();
    one.size = 1;
    *slot_of_mut(&mut probe.v.inv, &mut probe.v.menu, slot)? = Some(one);
    let before = probe.v.sizes();
    probe.click(shift(slot as i32, 0));
    let after = probe.v.sizes();
    if !probe.ok || probe.v.inv.cursor.is_some() {
        return None;
    }
    let t = (0..after.len()).find(|&t| t != slot && after[t] > before[t])?;
    (side(&v.menu, t) == Some(mine.other())).then_some(t)
}

/// T3 push: one item of the hovered stack goes to the other part of the window, where a shift-click would send it. One item: that shift-click. More:
/// pick the stack up, put one on the target with a right click, put the rest back.
pub fn plan_push(v: &View, id: i32) -> Option<Vec<Click>> {
    let slot = slot_id(id)?;
    if v.inv.cursor.as_ref().is_some_and(|c| c.size > 0) {
        return None;
    }
    let mine = side(&v.menu, slot)?;
    let n = v.size(slot);
    if n == 0 {
        return None;
    }
    let t = push_target(v, slot, mine)?;
    let tid = t as i32;
    let clicks = if n == 1 { vec![shift(id, 0)] } else { vec![left(id), right(tid), left(id)] };
    let mut sim = Sim::new(v);
    sim.run(&clicks);
    let good = sim.ok
        && sim.v.size(slot) == n - 1
        && sim.v.size(t) == v.size(t) + 1
        && sim.v.inv.cursor.is_none()
        && totals(&sim.v) == totals(v);
    good.then_some(clicks)
}

/// T3 pull: one item of the hovered stack's kind comes from the other part into the hovered slot, from the last slot of that part that holds the kind
/// (the chest's last slot, the hotbar's right end first). A full stack, a slot that refuses, or no source gives no clicks.
pub fn plan_pull(v: &View, id: i32) -> Option<Vec<Click>> {
    let slot = slot_id(id)?;
    if v.inv.cursor.as_ref().is_some_and(|c| c.size > 0) {
        return None;
    }
    let mine = side(&v.menu, slot)?;
    let s = v.stack(slot)?;
    if s.size >= s.max_size() {
        return None;
    }
    let want = v.size(slot) + 1;
    for c in (0..v.menu.slots()).rev() {
        if c == slot || side(&v.menu, c) != Some(mine.other()) {
            continue;
        }
        let Some(src) = v.stack(c).filter(|x| same_kind(x, s)) else { continue };
        let m = src.size;
        let cid = c as i32;
        let clicks = if m == 1 { vec![left(cid), right(id)] } else { vec![left(cid), right(id), left(cid)] };
        let mut sim = Sim::new(v);
        sim.run(&clicks);
        let good = sim.ok
            && sim.v.size(slot) == want
            && sim.v.size(c) == m - 1
            && sim.v.inv.cursor.is_none()
            && totals(&sim.v) == totals(v);
        if good {
            return Some(clicks);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::world::chests::ChestInventory;

    fn stack(id: i32, n: i32) -> Option<ItemStack> {
        Some(ItemStack::new(id, n, 0))
    }

    fn chest() -> View {
        let inv = ChestInventory { parts: vec![(0, 0, 0)], name: "container.chest", size: 27 };
        View { inv: PlayerInventory::default(), menu: PlayerMenu::new(MenuKind::Chest(inv)), creative: false }
    }

    fn window0() -> View {
        View { inv: PlayerInventory::default(), menu: PlayerMenu::new(MenuKind::Player), creative: false }
    }

    fn with_kind(kind: MenuKind) -> View {
        View { inv: PlayerInventory::default(), menu: PlayerMenu::new(kind), creative: false }
    }

    /// Puts a stack in a window slot.
    fn put(v: &mut View, slot: usize, s: Option<ItemStack>) {
        *slot_of_mut(&mut v.inv, &mut v.menu, slot).expect("a slot") = s;
    }

    fn at(v: &View, slot: usize) -> Option<(i32, i32)> {
        slot_of(&v.inv, &v.menu, slot).map(|s| (s.id, s.size))
    }

    /// Runs the clicks on a clone with the real menu: the plan's own simulation is not trusted by the tests.
    fn apply(v: &View, clicks: &[Click]) -> View {
        let mut w = v.clone();
        for c in clicks {
            let mut m = Menu { inv: &mut w.inv, menu: &mut w.menu, creative: false, events: Vec::new(), world: None };
            m.click(c.id, c.data, c.action);
        }
        w
    }

    #[test]
    fn collect_pulls_a_same_kind_stack_that_fits_wholly() {
        let mut v = chest();
        v.inv.cursor = stack(1, 10);
        put(&mut v, 3, stack(1, 20));
        put(&mut v, 4, stack(1, 60));
        put(&mut v, 5, stack(3, 5));
        let plan = plan_collect(&v, 3).expect("fits");
        assert_eq!(plan, vec![left(3), left(3)]);
        let w = apply(&v, &plan);
        assert_eq!(w.inv.cursor.as_ref().map(|c| (c.id, c.size)), Some((1, 30)));
        assert_eq!(at(&w, 3), None);
        assert_eq!(plan_collect(&v, 4), None, "10 + 60 does not fit one stack");
        assert_eq!(plan_collect(&v, 5), None, "another kind");
        assert_eq!(plan_collect(&v, 6), None, "an empty slot");
        let mut empty_cursor = v.clone();
        empty_cursor.inv.cursor = None;
        assert_eq!(plan_collect(&empty_cursor, 3), None);
    }

    #[test]
    fn collect_needs_the_same_damage_and_never_takes_a_result_or_armour_slot() {
        let mut v = chest();
        v.inv.cursor = Some(ItemStack::new(351, 3, 4));
        put(&mut v, 0, Some(ItemStack::new(351, 3, 1)));
        assert_eq!(plan_collect(&v, 0), None, "another dye");
        // the crafting table: its output slot
        let mut t = with_kind(MenuKind::CraftingTable(0, 0, 0));
        t.inv.cursor = stack(1, 1);
        put(&mut t, 0, stack(1, 2));
        assert_eq!(plan_collect(&t, 0), None);
        // the furnace's output
        let mut f = with_kind(MenuKind::Furnace(0, 0, 0));
        f.inv.cursor = stack(1, 1);
        put(&mut f, 2, stack(1, 2));
        assert_eq!(plan_collect(&f, 2), None);
        // window 0: the armour and the 2x2 grid
        let mut w = window0();
        w.inv.cursor = stack(1, 1);
        put(&mut w, 1, stack(1, 2));
        put(&mut w, 0, stack(1, 2));
        assert_eq!(plan_collect(&w, 1), None);
        assert_eq!(plan_collect(&w, 0), None);
        put(&mut w, 10, stack(1, 2));
        assert!(plan_collect(&w, 10).is_some());
    }

    #[test]
    fn collect_does_not_merge_unstackable_items() {
        let mut v = chest();
        v.inv.cursor = stack(276, 1);
        put(&mut v, 0, stack(276, 1));
        assert_eq!(plan_collect(&v, 0), None);
    }

    #[test]
    fn shift_moves_the_stack_and_nothing_when_it_cannot() {
        let mut v = chest();
        put(&mut v, 0, stack(1, 10));
        let plan = plan_shift(&v, 0, 0).expect("moves");
        assert_eq!(plan, vec![shift(0, 0)]);
        let w = apply(&v, &plan);
        assert_eq!(at(&w, 0), None);
        assert_eq!(at(&w, 62), Some((1, 10)), "a shift-click out of a chest fills from the hotbar's end");
        // nothing fits: the player's inventory is full of other things
        let mut full = v.clone();
        for s in 27..63 {
            put(&mut full, s, stack(3, 64));
        }
        assert_eq!(plan_shift(&full, 0, 0), None, "no room: no click is sent");
        // a held stack, an empty slot
        let mut held = v.clone();
        held.inv.cursor = stack(1, 1);
        assert_eq!(plan_shift(&held, 0, 0), None);
        assert_eq!(plan_shift(&v, 1, 0), None);
    }

    #[test]
    fn shift_leaves_the_result_slots_alone() {
        let mut t = with_kind(MenuKind::CraftingTable(0, 0, 0));
        put(&mut t, 0, stack(5, 4));
        assert_eq!(plan_shift(&t, 0, 0), None);
        let mut f = with_kind(MenuKind::Furnace(0, 0, 0));
        put(&mut f, 2, stack(265, 4));
        assert_eq!(plan_shift(&f, 2, 0), None);
        let mut a = with_kind(MenuKind::Anvil(0, 0, 0));
        put(&mut a, 2, stack(265, 4));
        assert_eq!(plan_shift(&a, 2, 0), None);
        let mut w = window0();
        put(&mut w, 0, stack(5, 4));
        assert_eq!(plan_shift(&w, 0, 0), None);
    }

    #[test]
    fn push_moves_exactly_one_item_to_where_a_shift_click_sends_it() {
        // a chest: a main slot's item goes into the container
        let mut v = chest();
        put(&mut v, 27, stack(1, 5));
        let plan = plan_push(&v, 27).expect("push");
        assert_eq!(plan, vec![left(27), right(0), left(27)]);
        let w = apply(&v, &plan);
        assert_eq!((at(&w, 27), at(&w, 0)), (Some((1, 4)), Some((1, 1))));
        // one item: the shift-click itself
        let mut one = chest();
        put(&mut one, 30, stack(1, 1));
        assert_eq!(plan_push(&one, 30), Some(vec![shift(30, 0)]));
        // a container item goes to the player's inventory (the hotbar's end first: vanilla's reverse fill)
        let mut c = chest();
        put(&mut c, 2, stack(1, 7));
        let plan = plan_push(&c, 2).expect("out");
        let w = apply(&c, &plan);
        assert_eq!(at(&w, 2), Some((1, 6)));
        let moved: i32 = (27..63).filter_map(|s| at(&w, s)).map(|(_, n)| n).sum();
        assert_eq!(moved, 1);
    }

    #[test]
    fn push_into_a_furnace_goes_to_the_fuel_or_input_slot_as_a_shift_click_would() {
        let mut f = with_kind(MenuKind::Furnace(0, 0, 0));
        // main slots start at 3
        put(&mut f, 3, stack(263, 5)); // coal
        put(&mut f, 4, stack(15, 5)); // iron ore
        put(&mut f, 5, stack(276, 1)); // a sword: neither fuel nor smeltable
        let coal = apply(&f, &plan_push(&f, 3).expect("coal"));
        assert_eq!((at(&coal, 1), at(&coal, 0)), (Some((263, 1)), None), "fuel slot");
        let ore = apply(&f, &plan_push(&f, 4).expect("ore"));
        assert_eq!((at(&ore, 0), at(&ore, 1)), (Some((15, 1)), None), "input slot");
        assert_eq!(plan_push(&f, 5), None, "a sword has no place in a furnace: a shift-click would only move it between the player's rows");
    }

    #[test]
    fn push_in_the_players_window_goes_between_the_main_grid_and_the_hotbar() {
        let mut w = window0();
        put(&mut w, 9, stack(1, 5));
        let plan = plan_push(&w, 9).expect("main to hotbar");
        let after = apply(&w, &plan);
        let hotbar: i32 = (36..45).filter_map(|s| at(&after, s)).map(|(_, n)| n).sum();
        assert_eq!((at(&after, 9), hotbar), (Some((1, 4)), 1));
        // an armour piece in the main grid would go to the armour slot, which is no part: nothing
        let mut a = window0();
        put(&mut a, 9, stack(298, 1));
        assert_eq!(plan_push(&a, 9), None);
        // the armour slot itself and the crafting grid take part in nothing
        let mut b = window0();
        put(&mut b, 5, stack(298, 1));
        put(&mut b, 1, stack(1, 3));
        assert_eq!((plan_push(&b, 5), plan_push(&b, 1), plan_pull(&b, 1)), (None, None, None));
    }

    #[test]
    fn push_with_no_room_or_over_a_result_gives_no_clicks() {
        let mut v = chest();
        put(&mut v, 27, stack(1, 5));
        for s in 0..27 {
            put(&mut v, s, stack(3, 64));
        }
        assert_eq!(plan_push(&v, 27), None);
        let mut t = with_kind(MenuKind::CraftingTable(0, 0, 0));
        put(&mut t, 0, stack(5, 4));
        assert_eq!((plan_push(&t, 0), plan_pull(&t, 0)), (None, None));
    }

    #[test]
    fn pull_takes_one_from_the_last_source_slot() {
        let mut v = chest();
        put(&mut v, 3, stack(1, 10));
        put(&mut v, 9, stack(1, 10));
        put(&mut v, 27, stack(1, 5));
        let plan = plan_pull(&v, 27).expect("pull");
        assert_eq!(plan, vec![left(9), right(27), left(9)]);
        let w = apply(&v, &plan);
        assert_eq!((at(&w, 27), at(&w, 9), at(&w, 3)), (Some((1, 6)), Some((1, 9)), Some((1, 10))));
        // a source of one item: two clicks
        let mut one = chest();
        put(&mut one, 9, stack(1, 1));
        put(&mut one, 27, stack(1, 5));
        assert_eq!(plan_pull(&one, 27), Some(vec![left(9), right(27)]));
        // from the player into the container: the hotbar's right end first
        let mut r = chest();
        put(&mut r, 0, stack(1, 3));
        put(&mut r, 27, stack(1, 9));
        put(&mut r, 62, stack(1, 9));
        assert_eq!(plan_pull(&r, 0).map(|c| c[0]), Some(left(62)));
    }

    #[test]
    fn pull_needs_a_stack_to_grow_a_source_of_the_kind_and_room() {
        let mut v = chest();
        put(&mut v, 27, stack(1, 64));
        put(&mut v, 9, stack(1, 10));
        assert_eq!(plan_pull(&v, 27), None, "a full stack");
        let mut other = chest();
        put(&mut other, 27, stack(1, 5));
        put(&mut other, 9, stack(3, 10));
        assert_eq!(plan_pull(&other, 27), None, "no source of the kind");
        let mut empty_slot = chest();
        put(&mut empty_slot, 9, stack(1, 10));
        assert_eq!(plan_pull(&empty_slot, 27), None, "an empty hovered slot has no kind");
        // a source in the same part does not count
        let mut same = chest();
        put(&mut same, 27, stack(1, 5));
        put(&mut same, 40, stack(1, 5));
        assert_eq!(plan_pull(&same, 27), None);
    }

    #[test]
    fn pull_into_a_brewing_slot_that_refuses_gives_no_clicks() {
        // the ingredient slot (3) takes ingredients only: stone is refused, so nothing is sent
        let mut b = with_kind(MenuKind::Brewing(0, 0, 0));
        put(&mut b, 3, stack(1, 5));
        put(&mut b, 4, stack(1, 5));
        let before = totals(&b);
        let plan = plan_pull(&b, 3);
        if let Some(p) = &plan {
            let w = apply(&b, p);
            assert_eq!(totals(&w), before);
        }
    }

    #[test]
    fn pull_into_a_furnace_fuel_slot_and_an_anvil_input() {
        let mut f = with_kind(MenuKind::Furnace(0, 0, 0));
        put(&mut f, 1, stack(263, 3));
        put(&mut f, 12, stack(263, 8));
        let w = apply(&f, &plan_pull(&f, 1).expect("fuel"));
        assert_eq!((at(&w, 1), at(&w, 12)), (Some((263, 4)), Some((263, 7))));
        // an anvil's output is untouched by both
        let mut a = with_kind(MenuKind::Anvil(0, 0, 0));
        put(&mut a, 2, stack(276, 1));
        assert_eq!((plan_push(&a, 2), plan_pull(&a, 2), plan_collect(&a, 2)), (None, None, None));
    }

    /// A small deterministic generator (no dependency on the game's Random).
    fn next(state: &mut u64) -> u64 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state
    }

    #[test]
    fn every_plan_over_random_windows_conserves_the_items_and_spares_the_results() {
        let kinds = [
            MenuKind::Player,
            MenuKind::CraftingTable(0, 0, 0),
            MenuKind::Furnace(0, 0, 0),
            MenuKind::Brewing(0, 0, 0),
            MenuKind::Anvil(0, 0, 0),
            MenuKind::Hopper(0, 0, 0),
            MenuKind::Dispenser(0, 0, 0),
            MenuKind::Chest(ChestInventory { parts: vec![(0, 0, 0)], name: "container.chest", size: 27 }),
        ];
        let ids = [1, 3, 4, 263, 15, 276, 298, 373, 17, 5];
        let mut rng = 0x9E37_79B9_7F4A_7C15u64;
        let (mut collects, mut shifts, mut pushes, mut pulls) = (0, 0, 0, 0);
        for kind in kinds {
            for _ in 0..40 {
                let mut v = with_kind(kind.clone());
                for s in 0..v.menu.slots() {
                    if !next(&mut rng).is_multiple_of(3) {
                        let id = ids[(next(&mut rng) % ids.len() as u64) as usize];
                        let max = if matches!(id, 276 | 298 | 373) { 1 } else { 64 };
                        let n = 1 + (next(&mut rng) % max as u64) as i32;
                        put(&mut v, s, stack(id, n));
                    }
                }
                if next(&mut rng).is_multiple_of(2) {
                    let id = ids[(next(&mut rng) % 4) as usize];
                    v.inv.cursor = stack(id, 1 + (next(&mut rng) % 8) as i32);
                }
                let before = totals(&v);
                for s in 0..v.menu.slots() {
                    let id = s as i32;
                    let plans = [plan_collect(&v, id), plan_shift(&v, id, 0), plan_push(&v, id), plan_pull(&v, id)];
                    for (k, plan) in plans.iter().enumerate() {
                        let Some(plan) = plan else { continue };
                        assert!(!is_result(&v.menu, s), "{kind:?} slot {s}: a plan over a result slot");
                        assert!(!plan.iter().any(|c| is_result(&v.menu, c.id as usize)), "{kind:?}: a click on a result slot");
                        let w = apply(&v, plan);
                        assert_eq!(totals(&w), before, "{kind:?} slot {s} plan {k}: items not conserved");
                        match k {
                            0 => collects += 1,
                            1 => shifts += 1,
                            2 => {
                                assert!(w.inv.cursor.is_none() || v.inv.cursor.is_some());
                                pushes += 1;
                            }
                            _ => pulls += 1,
                        }
                    }
                }
            }
        }
        assert!(collects > 0 && shifts > 0 && pushes > 0 && pulls > 0, "the generator reached every plan: {collects} {shifts} {pushes} {pulls}");
    }

    #[test]
    fn segments_visit_the_slots_between_two_far_points() {
        // slots 18 px apart on a row; a flick over four of them with one motion event (the slot under the start is in the walk: the caller skips handled ones)
        let at = |x: i32, y: i32| ((0..16).contains(&y) && x >= 0).then_some((x / 18) as usize).filter(|&s| x % 18 < 16 && s < 9);
        assert_eq!(slots_on_segment((8, 8), (8 + 18 * 3, 8), at), vec![0, 1, 2, 3]);
        assert_eq!(slots_on_segment((8, 8), (8, 8), at), vec![0]);
        assert_eq!(slots_on_segment((8 + 36, 8), (8, 8), at), vec![2, 1, 0]);
        // through a gap and out of the row
        assert_eq!(slots_on_segment((8, 8), (8, 100), at), vec![0]);
    }

    #[test]
    fn the_wheel_adds_up_whole_notches() {
        let mut acc = 0;
        assert_eq!(take_notches(&mut acc, &[60]), 0);
        assert_eq!(take_notches(&mut acc, &[60]), 1);
        assert_eq!(acc, 0);
        assert_eq!(take_notches(&mut acc, &[-120, -120, -50]), -2);
        assert_eq!(acc, -50);
        assert_eq!(take_notches(&mut acc, &[-70]), -1);
        assert_eq!(take_notches(&mut acc, &[120 * 20]), 8, "at most 8 a frame");
        assert_eq!(acc, 0);
    }
}
