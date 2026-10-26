//! What a sort key press sorts and where the stacks should end up (EXT-SORT-3): the sections of the open window, the target layouts,
//! and the creative shortcut.

use super::executor::{Part, Request};
use crate::player::SandboxPlayer;
use mc_core::inv_sort::{
    deposit_with, layout_container, merged_multiset, quick_stack, resolve, restock, section_stacks, DepositMode, FreeHotbar, Grid, Layout, Options, Order, RankOptions, SlotState,
};
use mc_core::item::ItemStack;
use mc_core::menu::{MenuKind, PlayerMenu};

/// What a plan works on: the window, its section (window slot ids) and the layout wanted (`target[i]` for `section[i]`).
#[derive(Clone, Debug)]
pub struct Goal {
    pub window: i32,
    pub section: Vec<usize>,
    pub target: Vec<Option<ItemStack>>,
}

/// The container part of an open window that may be sorted (design 6.1: chests, ender chest, minecart chest, dispenser and dropper, hopper
/// and hopper minecart, a donkey's or mule's chest; never a furnace, brewing stand, anvil, beacon, table, trade or crafting table): the window
/// slot ids and the grid of the layouts.
pub fn container_section(menu: &PlayerMenu) -> Option<(Vec<usize>, Grid)> {
    match &menu.kind {
        MenuKind::Chest(_) | MenuKind::EnderChest(..) | MenuKind::Dispenser(..) | MenuKind::Hopper(..) | MenuKind::Cart(..) => {
            let n = menu.grid.len();
            Grid::for_slots(n).map(|g| ((0..n).collect(), g))
        }
        // (slots 0 and 1 are the saddle and the armour: never moved)
        MenuKind::Horse(c) if c.chest && menu.grid.len() == 17 => Some(((2..17).collect(), Grid::new(5, 3))),
        _ => None,
    }
}

/// The player's own part of a window: the 27 slots of the main inventory (the hotbar is left as it is until the slot rules of EXT-SORT-5).
pub fn player_section(menu: &PlayerMenu) -> Vec<usize> {
    let m = menu.main_start();
    (m..m + 27).collect()
}

/// The layout the player's section gets when no player layout has a rule: the main inventory is laid out like a chest of 9 x 3 with the chest
/// order, the hotbar stays. (With rules, [`layout_goal`] runs instead.)
pub fn player_target(inv: &mc_core::inventory::PlayerInventory, menu: &PlayerMenu, section: &[usize], order: Order) -> Option<Vec<Option<ItemStack>>> {
    if section.is_empty() || !section.len().is_multiple_of(9) {
        return None;
    }
    layout_of(inv, menu, section, &Grid::new(9, section.len() / 9), order)
}

fn layout_of(inv: &mc_core::inventory::PlayerInventory, menu: &PlayerMenu, section: &[usize], grid: &Grid, order: Order) -> Option<Vec<Option<ItemStack>>> {
    layout_of_remembered(inv, menu, section, grid, order, None)
}

/// [`layout_of`] for a container that may be remembered (`remembered[i]`: the `(id, meta)` slot `i` should hold; EXT-SORT-7). A remembered layout of
/// another size than the grid is ignored.
fn layout_of_remembered(
    inv: &mc_core::inventory::PlayerInventory,
    menu: &PlayerMenu,
    section: &[usize],
    grid: &Grid,
    order: Order,
    remembered: Option<&[Option<(i32, i32)>]>,
) -> Option<Vec<Option<ItemStack>>> {
    let merged: Vec<Option<ItemStack>> = merged_multiset(&section_stacks(inv, menu, section)).into_iter().map(Some).collect();
    let remembered = remembered.filter(|r| r.len() == grid.len());
    (merged.len() <= grid.cells() && grid.len() == section.len()).then(|| layout_container(&merged, grid, order, remembered))
}

/// Whether a layout sets anything (a rule, Keep Empty or Locked; a Kept mark alone changes nothing about a sort).
pub fn has_rules(l: &Layout) -> bool {
    l.slots.iter().any(|s| !s.is_unruled())
}

/// The inventory slot (0..9 the hotbar, 9..36 the main inventory) of a window slot of the player's part (the 27 main slots, then the 9 of the hotbar).
fn inv_index(menu: &PlayerMenu, slot: usize) -> usize {
    let r = slot - menu.main_start();
    if r < 27 {
        9 + r
    } else {
        r - 27
    }
}

/// The goal of a sort of the player's inventory by a layout with rules (EXT-SORT-5's `resolve`, design 5.2): the main inventory and the hotbar, but
/// not the Locked slots, which are left out of the section whole. The chest order is the order of the "Inventory" part of the layout (until it has a
/// row of its own) and unruled hotbar slots keep their stacks.
pub fn layout_goal(p: &SandboxPlayer, menu: &PlayerMenu, window: i32, layout: &Layout, order: Order) -> Result<Goal, String> {
    if p.inv.cursor.as_ref().is_some_and(|c| c.size > 0) {
        return Err("put the item down first".to_string());
    }
    let o = Options { free_hotbar: FreeHotbar::Keep, inventory_order: order, rank: RankOptions::default() };
    let r = resolve(&p.inv.items, layout, &o);
    let main = menu.main_start();
    let (section, target): (Vec<usize>, Vec<Option<ItemStack>>) =
        (main..main + 36).filter(|&s| layout.slots[inv_index(menu, s)].state != SlotState::Locked).map(|s| (s, r.target[inv_index(menu, s)].clone())).unzip();
    Ok(Goal { window, section, target })
}

/// The window the player has open: the container's network id, or 0 (the player's own menu).
pub fn window_of(p: &SandboxPlayer) -> i32 {
    p.open.as_ref().map_or(0, |o| o.network_id)
}

/// The menu of the window the player has open.
pub fn menu_of(p: &SandboxPlayer) -> &PlayerMenu {
    p.open.as_ref().map_or(&p.menu, |o| &o.menu)
}

/// The goal of a request on the window as it is now, with the player layout of the player's sorter (tests; the executor holds the sorter out of the
/// player while it runs and hands its own layout to [`goal_with`]).
#[cfg(test)]
pub fn goal(p: &SandboxPlayer, req: &Request) -> Result<Goal, String> {
    goal_with(p, req, p.sort.layout.as_ref())
}

/// The goal of a request on the window as it is now, the player part following `player_layout` when it has rules.
pub fn goal_with(p: &SandboxPlayer, req: &Request, player_layout: Option<&Layout>) -> Result<Goal, String> {
    let menu = menu_of(p);
    let window = window_of(p);
    match req.part {
        Part::Container => {
            let (section, grid) = container_section(menu).ok_or("this window is not sorted")?;
            let section = req.section.clone().unwrap_or(section);
            let target = layout_of_remembered(&p.inv, menu, &section, &grid, req.order, req.remembered.as_deref()).ok_or("the stacks do not fit the grid")?;
            Ok(Goal { window, section, target })
        }
        Part::Player => {
            if req.section.is_none() {
                if let Some(l) = player_layout.filter(|l| has_rules(l)) {
                    return layout_goal(p, menu, window, l, req.order);
                }
            }
            let section = req.section.clone().unwrap_or_else(|| player_section(menu));
            let target = player_target(&p.inv, menu, &section, req.order).ok_or("the stacks do not fit the inventory")?;
            Ok(Goal { window, section, target })
        }
        Part::Deposit(mode) => deposit_goal(p, req, mode),
        Part::QuickStack => quick_stack_goal(p, req),
        Part::Restock => restock_goal(p, req, player_layout),
    }
}

/// The window slot of the layout's inventory index `i` (0..9 the hotbar, 9..36 the main inventory) in `menu`.
pub fn layout_slot(menu: &PlayerMenu, i: usize) -> usize {
    let m = menu.main_start();
    if i < 9 {
        m + 27 + i
    } else {
        m + i - 9
    }
}

/// The goal of the Deposit bind: the container's slots and the inventory slots that give or take, with the arrangement `deposit` computes.
fn deposit_goal(p: &SandboxPlayer, req: &Request, mode: DepositMode) -> Result<Goal, String> {
    let menu = menu_of(p);
    let window = window_of(p);
    if window == 0 {
        return Err("no container is open".into());
    }
    let (csection, grid) = container_section(menu).ok_or("this window takes no deposit")?;
    let stack_at = |s: usize| mc_core::menu::slot_of(&p.inv, menu, s).filter(|x| x.size > 0).cloned();
    let chest: Vec<Option<ItemStack>> = csection.iter().map(|&s| stack_at(s)).collect();
    let player: Vec<Option<ItemStack>> = (0..36).map(|i| stack_at(layout_slot(menu, i))).collect();
    let mut kept = req.kept.clone();
    kept.resize(36, false);
    // (the container's grid cells are the section's order: a horse chest is slots 2..17 of a 5 x 3 grid)
    let d = deposit_with(&chest, &grid, &player, &kept, p.inv.cursor.as_ref(), mode, req.order, req.remembered.as_deref().filter(|r| r.len() == grid.len())).ok_or("nothing to deposit")?;
    let mut section = csection;
    section.extend(d.player_idx.iter().map(|&i| layout_slot(menu, i)));
    let mut target = d.chest;
    target.extend(d.player);
    Ok(Goal { window, section, target })
}

/// Which part of the window a key press sorts. `hovered` is the window slot id under the mouse (`None`: outside the slots). With a container
/// open: over its own slots the container (if it can be sorted, else nothing), over the player's slots the player part, outside the slots the
/// container if it can be sorted, else the player part. In the player's own window always the player part.
pub fn part_for(p: &SandboxPlayer, hovered: Option<i32>) -> Option<Part> {
    let Some(open) = p.open.as_ref() else { return Some(Part::Player) };
    let main = open.menu.main_start() as i32;
    let sortable = container_section(&open.menu).is_some();
    match hovered {
        Some(h) if h >= main => Some(Part::Player),
        Some(_) => sortable.then_some(Part::Container),
        None => Some(if sortable { Part::Container } else { Part::Player }),
    }
}

/// Whether a key press is the sort key and nothing else's: the extension is on, the key is the bound one, and it is not also the pick or
/// drop key, a hotbar number, or part of F3 + key (vanilla's function wins).
pub fn key_wanted(key: i32, sort: i32, pick: i32, drop: i32, f3_down: bool, enabled: bool) -> bool {
    enabled && key == sort && key != pick && key != drop && !(2..=10).contains(&key) && !f3_down
}

/// The plain sort key (no modifier) over the part under the mouse (tests; the screens use [`do_act`]).
#[cfg(test)]
pub fn press(p: &mut SandboxPlayer, hovered: Option<i32>, order: Order, speed: super::Speed) {
    if !p.net || p.sort.busy() {
        return;
    }
    if let Some(part) = part_for(p, hovered) {
        p.sort.request(Request::new(part, order, speed));
    }
}

/// The Deposit key was pressed with a container open (`all`: Ctrl was held). The caller checked that the extension is on. Nothing happens in a game
/// that is not on a server, while a sort runs, or when the open window takes no deposit (the player's own window, a furnace, a table).
pub fn press_deposit(p: &mut SandboxPlayer, all: bool, kept: Vec<bool>, remembered: Option<Vec<Option<(i32, i32)>>>, order: Order, speed: super::Speed) {
    if !p.net || p.sort.busy() || p.open.as_ref().is_none_or(|o| container_section(&o.menu).is_none()) {
        return;
    }
    let mode = if all { DepositMode::All } else { DepositMode::Smart };
    p.sort.request(Request { part: Part::Deposit(mode), order, speed, section: None, kept, remembered });
}

/// [`press`] with the player layout the sort follows (`None`: the plain tidy of the main inventory).
#[cfg(test)]
pub fn press_with(p: &mut SandboxPlayer, hovered: Option<i32>, order: Order, speed: super::Speed, layout: Option<Layout>) {
    if !p.net || p.sort.busy() {
        return;
    }
    p.sort.layout = layout;
    press(p, hovered, order, speed);
}

/// The goal of Quick Stack (EXT-SORT-7): the main-inventory stacks (not the hotbar, nothing kept or locked) whose item the container already holds
/// move into it, and the container is laid out afresh (its remembered layout, else the chest order). With nothing to stack the container is just
/// sorted.
fn quick_stack_goal(p: &SandboxPlayer, req: &Request) -> Result<Goal, String> {
    let menu = menu_of(p);
    let window = window_of(p);
    if window == 0 {
        return Err("no container is open".into());
    }
    if p.inv.cursor.as_ref().is_some_and(|c| c.size > 0) {
        return Err("put the item down first".into());
    }
    let (csection, grid) = container_section(menu).ok_or("this window takes no quick stack")?;
    let stack_at = |s: usize| mc_core::menu::slot_of(&p.inv, menu, s).filter(|x| x.size > 0).cloned();
    let chest: Vec<Option<ItemStack>> = csection.iter().map(|&s| stack_at(s)).collect();
    let player: Vec<Option<ItemStack>> = (0..36).map(|i| stack_at(layout_slot(menu, i))).collect();
    let mut kept = req.kept.clone();
    kept.resize(36, false);
    let remembered = req.remembered.as_deref().filter(|r| r.len() == grid.len());
    match quick_stack(&chest, &grid, &player, &kept, req.order, remembered) {
        Some(d) => {
            let mut section = csection;
            section.extend(d.player_idx.iter().map(|&i| layout_slot(menu, i)));
            let mut target = d.chest;
            target.extend(d.player);
            Ok(Goal { window, section, target })
        }
        None => {
            let target = layout_of_remembered(&p.inv, menu, &csection, &grid, req.order, remembered).ok_or("the stacks do not fit the grid")?;
            Ok(Goal { window, section: csection, target })
        }
    }
}

/// The goal of Restock (EXT-SORT-7): the ruled hotbar slots of `layout` that are empty or not full take stacks from the container. The container's
/// other cells stay where they are.
fn restock_goal(p: &SandboxPlayer, _req: &Request, layout: Option<&Layout>) -> Result<Goal, String> {
    let menu = menu_of(p);
    let window = window_of(p);
    if window == 0 {
        return Err("no container is open".into());
    }
    if p.inv.cursor.as_ref().is_some_and(|c| c.size > 0) {
        return Err("put the item down first".into());
    }
    let lay = layout.filter(|l| has_rules(l)).ok_or("the layout has no rules")?;
    let (csection, _) = container_section(menu).ok_or("this window gives nothing to restock")?;
    let stack_at = |s: usize| mc_core::menu::slot_of(&p.inv, menu, s).filter(|x| x.size > 0).cloned();
    let chest: Vec<Option<ItemStack>> = csection.iter().map(|&s| stack_at(s)).collect();
    let player: Vec<Option<ItemStack>> = (0..36).map(|i| stack_at(layout_slot(menu, i))).collect();
    let r = restock(&chest, &player, lay, &RankOptions::default()).ok_or("nothing to restock")?;
    let mut section: Vec<usize> = r.chest_idx.iter().map(|&i| csection[i]).collect();
    section.extend(r.player_idx.iter().map(|&i| layout_slot(menu, i)));
    let mut target = r.chest;
    target.extend(r.player);
    Ok(Goal { window, section, target })
}

/// The modifier held with the sort key (or a button's click): Ctrl wins when both are held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modifier {
    None,
    Shift,
    Ctrl,
}

impl Modifier {
    pub fn of(shift: bool, ctrl: bool) -> Modifier {
        if ctrl {
            Modifier::Ctrl
        } else if shift {
            Modifier::Shift
        } else {
            Modifier::None
        }
    }
}

/// What a press of the sort key (or a sort button, or the middle click) asks for. The key map (design 10):
///
/// | part | key | Shift + key | Ctrl + key |
/// |---|---|---|---|
/// | the container | sort it (its remembered layout, else the chest order) | Quick Stack, then sort it | remember / forget its layout |
/// | the player's part | sort it (the layout's rules, else the inventory order) | Restock the ruled hotbar slots from the container | nothing |
///
/// The Deposit key is V / Ctrl + V (`press_deposit`); Shift + the sort key never collides with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Sort(Part),
    QuickStack,
    Restock,
    Remember,
}

/// The action of `part` (`Part::Container` or `Part::Player`) with the modifier held, in the window the player has open. `None`: that combination
/// does nothing there (no sortable container, no block to remember, no container to restock from).
pub fn act_for(p: &SandboxPlayer, part: Part, m: Modifier) -> Option<Act> {
    let open = p.open.as_ref();
    let sortable = open.is_some_and(|o| container_section(&o.menu).is_some());
    match (part, m) {
        (Part::Container, Modifier::None) => sortable.then_some(Act::Sort(Part::Container)),
        (Part::Container, Modifier::Shift) => sortable.then_some(Act::QuickStack),
        (Part::Container, Modifier::Ctrl) => (sortable && open.is_some_and(|o| o.at.is_some())).then_some(Act::Remember),
        (Part::Player, Modifier::None) => Some(Act::Sort(Part::Player)),
        (Part::Player, Modifier::Shift) => sortable.then_some(Act::Restock),
        _ => None,
    }
}

/// Everything an action reads from the settings and the file at the press (the tick path reads none of it).
#[derive(Clone, Debug, Default)]
pub struct Inputs {
    pub chest: Option<Order>,
    pub inventory: Option<Order>,
    pub speed: Option<super::Speed>,
    /// The player's layout of this scope (`store::active_layout`).
    pub layout: Option<Layout>,
    /// The slots Quick Stack leaves alone (`store::kept_slots`).
    pub kept: Vec<bool>,
    /// The container's remembered layout.
    pub remembered: Option<Vec<Option<(i32, i32)>>>,
}

/// The part a middle click sorts, `None` when the click stays vanilla's pick-item click: the rule of `buttons::middle_sorts` (creative keeps its copy
/// on a stack) and a part that has something to do (`act_for`). `hovered`: the window slot id under the mouse (`None`: outside the slots).
pub fn middle_part(p: &SandboxPlayer, hovered: Option<i32>, slot_has_stack: bool) -> Option<Part> {
    if !super::buttons::middle_sorts(p.creative, slot_has_stack) {
        return None;
    }
    let part = part_for(p, hovered)?;
    act_for(p, part, Modifier::None).map(|_| part)
}

/// What a press needs to know about the game: where the files are, who plays where, and the settings.
#[derive(Clone, Debug)]
pub struct Env<'a> {
    pub game_dir: &'a std::path::Path,
    pub player: &'a str,
    /// The world or server the game is in (`store::scope`).
    pub scope: Option<String>,
    pub chest: Order,
    pub inventory: Order,
    pub speed: super::Speed,
}

/// The whole press: the action of `part` with the modifier, its inputs read from the file now, and the request (or, for Ctrl + key on a chest, the
/// remembering, which sends no click). True when the combination did something at all (the middle click then replaces the pick click).
pub fn do_act(p: &mut SandboxPlayer, part: Part, m: Modifier, env: &Env) -> bool {
    let Some(act) = act_for(p, part, m) else { return false };
    if act == Act::Remember {
        super::remember::remember_open(p, env.game_dir, env.player, env.scope.as_deref());
        return true;
    }
    let wants_layout = matches!(act, Act::Sort(Part::Player) | Act::Restock);
    let wants_remembered = matches!(act, Act::Sort(Part::Container) | Act::QuickStack);
    let inputs = Inputs {
        chest: Some(env.chest),
        inventory: Some(env.inventory),
        speed: Some(env.speed),
        layout: if wants_layout { super::store::active_layout(env.game_dir, env.player) } else { None },
        kept: if act == Act::QuickStack { super::store::kept_slots(env.game_dir, env.player) } else { Vec::new() },
        remembered: if wants_remembered { super::remember::remembered_of(p, env.game_dir, env.player, env.scope.as_deref()) } else { None },
    };
    request_act(p, act, inputs);
    true
}

/// Asks the executor for the action (not `Act::Remember`, which the screen does itself: it writes the file and sends no click). Nothing happens in
/// a game that is not on a server or while a sort runs.
pub fn request_act(p: &mut SandboxPlayer, act: Act, i: Inputs) {
    if !p.net || p.sort.busy() {
        return;
    }
    let chest = i.chest.unwrap_or(Order::Groups);
    let inventory = i.inventory.unwrap_or(Order::Groups);
    let speed = i.speed.unwrap_or_default();
    p.sort.layout = i.layout;
    let req = match act {
        Act::Sort(Part::Container) => Request { remembered: i.remembered, ..Request::new(Part::Container, chest, speed) },
        Act::Sort(part) => Request::new(part, inventory, speed),
        Act::QuickStack => Request { kept: i.kept, remembered: i.remembered, ..Request::new(Part::QuickStack, chest, speed) },
        Act::Restock => Request::new(Part::Restock, inventory, speed),
        Act::Remember => return,
    };
    p.sort.request(req);
}

/// Creative mode sorts the player's own window without clicks (design 8.6): the window-0 slots of the target are set, and each slot that
/// changed goes to the server as a `CreativeMenuSlotPacket` (107) with the exact stack (the same items, only moved and merged).
/// Returns the number of packets, or `None` when the cursor holds a stack (the creative screen's cursor exists only on the client).
pub fn creative_apply(p: &mut SandboxPlayer, goal: &Goal) -> Option<usize> {
    if p.inv.cursor.as_ref().is_some_and(|c| c.size > 0) {
        return None;
    }
    let mut sent = 0;
    for (i, &slot) in goal.section.iter().enumerate() {
        let new = goal.target[i].clone();
        let old = p.menu_slot(slot).cloned();
        if same_option(old.as_ref(), new.as_ref()) {
            continue;
        }
        *p.menu_slot_mut(slot) = new.clone();
        if let Some(t) = p.creative_tracked.get_mut(slot) {
            *t = new.clone();
        }
        p.creative_send(slot as i32, new);
        sent += 1;
    }
    Some(sent)
}

/// The same stack (id, count, damage and tag) or both empty; a stack of 0 is empty.
pub fn same_option(a: Option<&ItemStack>, b: Option<&ItemStack>) -> bool {
    let a = a.filter(|s| s.size > 0);
    let b = b.filter(|s| s.size > 0);
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.id == b.id && a.size == b.size && a.metadata == b.metadata && mc_core::inv_sort::Kind::of(a) == mc_core::inv_sort::Kind::of(b),
        _ => false,
    }
}
