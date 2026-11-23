//! `PlayerMenu` (the inventory screen) and `InventoryMenu.onClickSlot`: the 45 slots (0 the crafting result, 1-4 the 2x2
//! grid, 5-8 the armour from the helmet down, 9-35 the main slots, 36-44 the hotbar), every click mode, `moveItem`,
//! `quickMoveItem`, dragging, and the crafting result slot. Java shares stack objects between slots and the cursor; the
//! port keeps values and repeats the original's effects (an in-place size change of a grid stack does not refresh the
//! result, as `markDirty` does nothing there). What the server must do (stats, drops) comes back as ordered events.

use crate::crafting;
use crate::inventory::PlayerInventory;
use crate::item::ItemStack;
use std::sync::atomic::{AtomicBool, Ordering};

/// Which menu: the player's own (`PlayerMenu`), a crafting table's (`CraftingTableMenu`, at a block) or a chest's
/// (`ChestMenu` over one or two chests: their slots are kept in `grid` while a click runs).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum MenuKind {
    #[default]
    Player,
    CraftingTable(i32, i32, i32),
    /// `TraderMenu` over a villager (the two payments and the result: `grid`).
    Trade(TradeCtx),
    Chest(crate::world::chests::ChestInventory),
    /// `FurnaceMenu` over the furnace at a block (input, fuel, result: kept in `grid` while a click runs).
    Furnace(i32, i32, i32),
    /// `DispenserMenu` over the dispenser or dropper at a block (9 slots, kept in `grid` while a click runs).
    Dispenser(i32, i32, i32),
    /// `HopperMenu` over the hopper at a block (5 slots, kept in `grid` while a click runs).
    Hopper(i32, i32, i32),
    /// `EnchantingTableMenu` at a block: the one item slot is `grid[0]`; its state is [`PlayerMenu::enchant`].
    Enchant(i32, i32, i32),
    /// `BrewingStandMenu` over the brewing stand at a block (three potion slots and the ingredient, kept in `grid`
    /// while a click runs).
    Brewing(i32, i32, i32),
    /// `ChestMenu` over the player's ender chest inventory (27 slots, the player's `ender_items`, kept in `grid` while a
    /// click runs) with the ender chest block at these coordinates as its current block entity.
    EnderChest(i32, i32, i32),
    /// `AnvilMenu` at an anvil block: the two inputs and the result in `grid[0..3]`; its state is [`PlayerMenu::anvil`].
    Anvil(i32, i32, i32),
    /// `BeaconMenu` over the beacon at a block: the payment slot is `grid[0]` (the beacon's own inventory, kept in
    /// `grid` while a click runs).
    Beacon(i32, i32, i32),
    /// `HorseMenu` over a tame horse's inventory (the saddle, the armour, a donkey's or mule's 15 chest slots: kept in
    /// `grid` while a click runs).
    Horse(HorseCtx),
    /// `ChestMenu` (27 slots) or, with the flag, `HopperMenu` (5 slots) over a chest or hopper minecart's inventory (kept in
    /// `grid` while a click runs).
    Cart(u64, bool),
    /// `StonecutterMenu` at a stonecutter block (`bp_stonecutter`, window type 12): the input is `grid[0]`, the result `grid[1]`; the chosen cut is
    /// [`PlayerMenu::cutter`].
    Stonecutter(i32, i32, i32),
    /// CUSTOM-ART: the Disc Lathe's menu at its block (window type 14, `custom_art::WINDOW_DISC_LATHE`): a disc to write on is `grid[0]`, the written Custom Disc
    /// `grid[1]` (the server puts it there when the upload is stored, `custom_art::lathe_write`; it only takes items out). Both are given back on close.
    DiscLathe(i32, i32, i32),
    /// CUSTOM-ART: the Easel's menu at its block (window type 13, `custom_art::WINDOW_EASEL`): a vanilla Painting is `grid[0]`, the dye `grid[1]`, the written Custom
    /// Painting `grid[2]` (the server puts it there when the upload is stored, `custom_art::easel_write`; it only takes items out). All are given back on close.
    Easel(i32, i32, i32),
}

/// The stonecutter menu's own state: which cut of the input's list is chosen (`-1` none) and the kind of the input the list was made for (modern
/// `StonecutterMenu.selectedRecipeIndex` / `input`). The list is [`crate::bp_ext::stonecutter::cuts_for`] of the input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CutterState {
    pub selected: i32,
    pub input: Option<(i32, i32)>,
}

impl Default for CutterState {
    fn default() -> Self {
        Self { selected: -1, input: None }
    }
}

/// What `HorseMenu` knows of its horse: the entity id, `canHaveArmor()` and the inventory's size (2 or 17).
#[derive(Clone, Debug, PartialEq)]
pub struct HorseCtx {
    pub horse: u64,
    pub armor: bool,
    /// The inventory's size (`inventory.getSize()`: 2 or 17).
    pub size: usize,
    /// `horse.hasChest()`: the menu has the 15 chest slots. A horse killed with a chest has the flag cleared (`dropChest`) and its
    /// 17 slots kept: the menu then has only the saddle and armour slots, with `size` 17.
    pub chest: bool,
}

impl HorseCtx {
    /// The number of container slots of the menu: 2, plus the 15 chest slots with a chest.
    pub fn slots(&self) -> usize {
        if self.chest { self.size } else { 2 }
    }
}

/// `EnchantingTableMenu`'s fields besides the item slot: its own `Random` (`new Random()` in vanilla: the oracle pins it,
/// live play seeds it from the world), the last `seed`, the three `enchantingCosts`, and the bookshelf count the caller
/// measured around the table (the world does not change during a click).
#[derive(Clone, Debug, Default)]
pub struct EnchantState {
    pub random: Option<mc_jvm::JavaRandom>,
    pub seed: i64,
    pub costs: [i32; 3],
    pub bookshelves: i32,
}

/// What `TraderMenu` / `TraderInventory` keep: the villager (its entity id), a copy of its offers (the menu runs without
/// the world; a trade changes both copies alike), the offer index the client selected and the offer in use.
#[derive(Clone, Debug)]
pub struct TradeCtx {
    pub villager: u64,
    pub offers: Vec<crate::village::TradeOffer>,
    pub offer_index: i32,
    pub current: Option<usize>,
}

impl PartialEq for TradeCtx {
    fn eq(&self, other: &Self) -> bool {
        self.villager == other.villager
    }
}

/// A menu's own state (the grid and result inventories, dragging, `CraftingResultSlot.removeAmount`).
#[derive(Clone, Debug)]
pub struct PlayerMenu {
    pub kind: MenuKind,
    pub grid: Vec<Option<ItemStack>>,
    pub result: Option<ItemStack>,
    pub drag_stage: i32,
    pub drag_mode: i32,
    pub drag_slots: Vec<usize>,
    pub remove_amount: i32,
    pub enchant: EnchantState,
    pub anvil: crate::anvil::AnvilState,
    /// While a shift-click moves the stack of a slot (`moveItem`), that slot's stack as the moving object is now: the slot
    /// itself is empty in the model, but the listener's snapshots see the stack (Java moves the slot's own object).
    pub moving: Option<(usize, ItemStack)>,
    /// The menu of a multiplayer client (`world.isMultiplayer`): what the server decides (the enchanting costs) is not worked
    /// out here, it arrives as window properties.
    pub client: bool,
    /// The enchanting rework's state of this table window (ENCH-4, extension; `None` = vanilla, always so with the extension off).
    pub ench_ext: Option<EnchExt>,
    /// The table's lapis slot (menu slot 37) of an ext-capable client: not part of the vanilla layout, so it is kept apart from `grid`.
    pub lapis: Option<ItemStack>,
    /// The stonecutter menu's chosen cut (unused by every other menu).
    pub cutter: CutterState,
}

/// What the enchanting rework needs of one table window: its configuration and whether the client has the second (lapis) slot.
/// A client without it (a vanilla one) pays the lapis from its inventory and is shown the level cost as window property.
#[derive(Clone, Debug)]
pub struct EnchExt {
    pub cfg: std::sync::Arc<crate::ench_ext::EnchConfig>,
    /// The client acknowledged the `MCRS|Ench` Config: menu slot 37 is the lapis slot.
    pub capable: bool,
}

impl Default for PlayerMenu {
    fn default() -> Self {
        Self::new(MenuKind::Player)
    }
}

impl PlayerMenu {
    pub fn new(kind: MenuKind) -> Self {
        let n = match &kind {
            MenuKind::Player => 4,
            MenuKind::CraftingTable(..) => 9,
            MenuKind::Trade(_) => 3,
            MenuKind::Chest(inv) => inv.size / 9 * 9,
            MenuKind::Furnace(..) => 3,
            MenuKind::Dispenser(..) => 9,
            MenuKind::Hopper(..) => 5,
            MenuKind::Enchant(..) => 1,
            MenuKind::Brewing(..) => 4,
            MenuKind::EnderChest(..) => 27,
            MenuKind::Anvil(..) => 3,
            MenuKind::Beacon(..) => 1,
            MenuKind::Horse(c) => c.slots(),
            MenuKind::Cart(_, hopper) => {
                if *hopper {
                    5
                } else {
                    27
                }
            }
            MenuKind::Stonecutter(..) => 2,
            MenuKind::DiscLathe(..) => 2,
            MenuKind::Easel(..) => 3,
        };
        Self { kind, grid: vec![None; n], result: None, drag_stage: 0, drag_mode: 0, drag_slots: Vec::new(), remove_amount: 0, enchant: EnchantState::default(), anvil: Default::default(), moving: None, client: false, ench_ext: None, lapis: None, cutter: CutterState::default() }
    }

    /// The crafting grid's width.
    pub fn width(&self) -> usize {
        if self.kind == MenuKind::Player { 2 } else { 3 }
    }

    /// The number of slots (45 for the player menu, 46 for a crafting table, the chests' and 36 for a chest menu).
    pub fn slots(&self) -> usize {
        self.main_start() + 36 + usize::from(self.lapis_slot())
    }

    /// The table menu of an ext-capable client has a second container slot, appended after the hotbar (menu slot 37).
    pub fn lapis_slot(&self) -> bool {
        matches!(self.kind, MenuKind::Enchant(..)) && self.ench_ext.as_ref().is_some_and(|e| e.capable)
    }

    /// The menu slot of the lapis slot (only a menu with [`PlayerMenu::lapis_slot`] has it).
    fn lapis_index(&self) -> usize {
        self.main_start() + 36
    }

    /// The three window properties the client is told (`EnchantingTableMenu.updateListeners`): the offer levels, also for a
    /// vanilla client of an extended table, whose own button check `xpLevel >= property` is then the rework's requirement (an
    /// offer of level L needs level L; only `table_cost` levels are taken).
    pub fn window_costs(&self) -> [i32; 3] {
        match &self.ench_ext {
            Some(e) if !e.capable => self.enchant.costs.map(|c| if c > 0 { crate::ench_ext::table::table_required(&e.cfg, c) } else { 0 }),
            _ => self.enchant.costs,
        }
    }

    /// The first slot of the player's main inventory (27 slots, then the hotbar's 9).
    pub fn main_start(&self) -> usize {
        match &self.kind {
            MenuKind::Player => 9,
            MenuKind::CraftingTable(..) => 10,
            MenuKind::Chest(_) | MenuKind::Furnace(..) | MenuKind::Dispenser(..) | MenuKind::Hopper(..) | MenuKind::Enchant(..) | MenuKind::Trade(_) | MenuKind::Brewing(..) | MenuKind::EnderChest(..) | MenuKind::Anvil(..) | MenuKind::Beacon(..) | MenuKind::Horse(_) | MenuKind::Cart(..) | MenuKind::Stonecutter(..) | MenuKind::DiscLathe(..) | MenuKind::Easel(..) => self.grid.len(),
        }
    }

    /// Slot 0 is a crafting result.
    pub fn has_result(&self) -> bool {
        !matches!(self.kind, MenuKind::Chest(_) | MenuKind::Furnace(..) | MenuKind::Dispenser(..) | MenuKind::Hopper(..) | MenuKind::Enchant(..) | MenuKind::Trade(_) | MenuKind::Brewing(..) | MenuKind::EnderChest(..) | MenuKind::Anvil(..) | MenuKind::Beacon(..) | MenuKind::Horse(_) | MenuKind::Cart(..) | MenuKind::Stonecutter(..) | MenuKind::DiscLathe(..) | MenuKind::Easel(..))
    }

    /// Slot 2 of a furnace menu (`FurnaceResultSlot`).
    pub fn is_furnace_result(&self, slot: usize) -> bool {
        matches!(self.kind, MenuKind::Furnace(..)) && slot == 2
    }

    /// The menu slot of container slot `i` (for a chest menu the container's slots come first).
    fn container_base(&self) -> usize {
        if self.has_result() { 1 } else { 0 }
    }

    /// The menu slot showing inventory slot `i` (`getSlot(inventory, i)`).
    pub fn slot_of_inventory(&self, i: usize) -> usize {
        let m = self.main_start();
        if i < 9 { m + 27 + i } else { m + i - 9 }
    }
}

/// Something the menu asks of the player's side.
#[derive(Clone, Debug)]
pub enum MenuEvent {
    /// `incrementStat(Stats.ITEMS_CRAFTED[item], amount)`.
    Crafted { item: i32, amount: i32 },
    /// `incrementStat(achievement, 1)` for a crafted item (`CraftingResultSlot.checkAchievements`).
    Achievement(&'static str),
    /// `player.dropItem(stack)`.
    Drop(ItemStack),
    /// `updateListeners()` inside the click (the double-click collection): the changed slots are sent.
    UpdateListeners,
    /// `FurnaceResultSlot.checkAchievements`: the experience for `amount` smelted `item`s (`Math.random` rounds it;
    /// orbs are spawned at the player).
    SmeltXp { item: i32, amount: i32 },
    /// `EnchantingTableMenu.updateListeners()` inside `onContentsChanged` (not held back by `useItemCooldown`): the
    /// slots as they were at that moment (the listener sends the ones that differ from what it tracks), then the three
    /// costs as window properties 0..2.
    EnchantUpdate { slots: Vec<Option<ItemStack>>, costs: [i32; 3] },
    /// `player.addXp(levels)` (`addExperienceLevel`).
    AddLevels(i32),
    /// `TraderInventory.updateOffer`'s last step, `trader.updateOffer(result)`: the villager's yes / no sound (when its
    /// delay allows).
    TradeUpdate { villager: u64, has_result: bool },
    /// `trader.trade(offer)` (`TradeResultSlot.onItemRemoved`): the offer (an index in the villager's offers).
    Trade { villager: u64, offer: usize },
    /// `trader.setCustomer(null)` (`TraderMenu.close`).
    TradeClosed { villager: u64 },
    /// `AnvilMenu.updateListeners()` inside `onContentsChanged` / `updateResult` (not held back by `useItemCooldown`): the
    /// slots as they were at that moment (the listener sends the ones that differ from what it tracks).
    AnvilUpdate { slots: Vec<Option<ItemStack>> },
    /// The end of `AnvilMenu`'s result slot `onItemRemoved`: the anvil at these coordinates is damaged (12 %), destroyed
    /// or just heard (world events 1020 / 1021), with the player's Random.
    AnvilUsed { x: i32, y: i32, z: i32 },
    /// The rework's table refused a click (ENCH-4): the reason for the player, a `mc_net::ench_channel` notice code and its text
    /// (an ext-capable client gets it as a `MCRS|Ench` Notice, a vanilla one as a chat line). Nothing was consumed.
    EnchantNotice { code: u8, text: String },
    /// The rework's anvil finished `updateResult` (ENCH-5): the level cost as window property 0 (vanilla's server only sends it when
    /// the window opens; a vanilla client computes its own result and must be told the real one), the result slot as it is now (a
    /// vanilla client is sent it even when unchanged: it recomputed a vanilla result on every input change), and the line for its chat.
    AnvilExt { levels: i32, result: Option<ItemStack>, quote_line: Option<String> },
    /// A result was taken out of the stonecutter at these coordinates (`bp_stonecutter`): the server plays the cut sound there.
    CutterTake { x: i32, y: i32, z: i32 },
}


fn copy(s: &ItemStack) -> ItemStack {
    s.copy()
}

/// `ItemStack.split(amount)`.
fn split(s: &mut ItemStack, amount: i32) -> ItemStack {
    let mut out = ItemStack::new(s.id, amount, s.metadata);
    out.nbt = s.nbt.as_ref().map(|n| n.copy());
    s.size -= amount;
    out
}

/// `ItemStack.matchesNbt(a, b)` of two stacks.
fn matches_nbt(a: &ItemStack, b: &ItemStack) -> bool {
    crate::world::World::item_nbt_matches(a.nbt.as_ref(), b.nbt.as_ref())
}

/// Lapis lazuli: the dye (351) with damage 4.
fn is_lapis(s: &ItemStack) -> bool {
    s.id == 351 && s.metadata == 4
}

fn props(id: i32) -> &'static crate::item_table::ItemProps {
    crate::item::by_id(id).expect("a registered item")
}

fn is_stackable(s: &ItemStack) -> bool {
    let p = props(s.id);
    p.max_stack_size > 1 && (p.max_damage <= 0 || s.metadata <= 0)
}

/// `ArmorItem.slot` for an armour item (helmet 0 .. boots 3).
fn armor_slot(id: i32) -> Option<usize> {
    (298..=317).contains(&id).then(|| ((id - 298) % 4) as usize)
}

/// `CraftingResultSlot.checkAchievements`'s crafted items.
fn achievement(id: i32) -> Option<&'static str> {
    Some(match id {
        58 => "buildWorkBench",
        270 => "buildPickaxe",
        61 => "buildFurnace",
        290 => "buildHoe",
        297 => "makeBread",
        354 => "bakeCake",
        274 => "buildBetterPickaxe",
        268 => "buildSword",
        116 => "enchantments",
        47 => "bookcase",
        _ => return None,
    })
}

/// The button of a shift-click that puts an inventory stack into a crafting table's grid first (`craft_shift_into_grid`): a window click in
/// mode 1 with button 2 (a vanilla shift-click has button 0 or 1). A client sends it only when its server announced the switch (`MCRS|Ext`).
pub const CRAFT_SHIFT_BUTTON: i32 = 2;

static CRAFT_SHIFT_ANNOUNCED: AtomicBool = AtomicBool::new(false);

/// Whether the server this client plays on announced the grid shift-click (set by the client's `MCRS|Ext` handler, cleared when a
/// connection starts). A server honours the button only while its `craft-shift-into-grid` is on (`World::craft_shift_grid`).
pub fn set_craft_shift_announced(on: bool) {
    CRAFT_SHIFT_ANNOUNCED.store(on, Ordering::Relaxed);
}

/// See [`set_craft_shift_announced`].
pub fn craft_shift_announced() -> bool {
    CRAFT_SHIFT_ANNOUNCED.load(Ordering::Relaxed)
}

/// The menu over a player's inventory.
pub struct Menu<'a> {
    pub inv: &'a mut PlayerInventory,
    pub menu: &'a mut PlayerMenu,
    pub creative: bool,
    pub events: Vec<MenuEvent>,
    /// The world the menu works in, for the recipes that read its saved map data (`None` on the client: no map data).
    pub world: Option<&'a mut crate::world::World>,
}

impl Menu<'_> {
    pub fn get(&self, slot: usize) -> Option<&ItemStack> {
        slot_of(self.inv, self.menu, slot)
    }

    fn get_mut(&mut self, slot: usize) -> Option<&mut ItemStack> {
        if slot >= self.menu.slots() {
            return None;
        }
        self.raw(slot).as_mut()
    }

    fn raw(&mut self, slot: usize) -> &mut Option<ItemStack> {
        let g = self.menu.grid.len();
        let m = self.menu.main_start();
        let base = self.menu.container_base();
        if slot == 0 && base == 1 {
            &mut self.menu.result
        } else if slot < base + g {
            &mut self.menu.grid[slot - base]
        } else if slot < m {
            // the player menu's armour slots, helmet first
            &mut self.inv.armor[3 - (slot - 5)]
        } else if slot < m + 27 {
            &mut self.inv.items[slot - m + 9]
        } else if slot < m + 36 {
            &mut self.inv.items[slot - m - 27]
        } else {
            &mut self.menu.lapis
        }
    }

    fn is_grid(&self, slot: usize) -> bool {
        self.menu.has_result() && slot >= 1 && slot <= self.menu.grid.len()
    }

    fn is_result(&self, slot: usize) -> bool {
        slot == 0 && self.menu.has_result()
    }

    /// `PlayerMenu.onContentsChanged`: the result follows the grid.
    pub fn update_result(&mut self) {
        let w = self.menu.width();
        let maps = self.world.as_deref_mut().map(|w| w as &mut dyn crafting::MapAccess);
        self.menu.result = crafting::result_in(w, w, &mut self.menu.grid, maps);
    }

    /// `menu.setItem(slot, item)` (`InventoryMenu.setItem`: the slot's `setItem`).
    pub fn set_item(&mut self, slot: usize, item: Option<ItemStack>) {
        self.set(slot, item);
    }

    /// `slot.setItem(item)`.
    fn set(&mut self, slot: usize, item: Option<ItemStack>) {
        let mut item = item;
        let trade = self.is_trade_slot(slot);
        if trade {
            // TraderInventory.setItem: the stack is cut to 64 in place
            if let Some(i) = item.as_mut() {
                if i.size > 64 {
                    i.size = 64;
                }
            }
        }
        let enchant = self.is_enchant_slot(slot);
        if enchant {
            // SimpleInventory.setItem: the stack is cut to getMaxStackSize() (1) in place
            if let Some(i) = item.as_mut() {
                if i.size > 1 {
                    i.size = 1;
                }
            }
        }
        let anvil_in = self.is_anvil_input(slot);
        if anvil_in {
            // SimpleInventory.setItem: the stack is cut to getMaxStackSize() (64) in place
            if let Some(i) = item.as_mut() {
                if i.size > 64 {
                    i.size = 64;
                }
            }
        }
        *self.raw(slot) = item;
        if self.is_grid(slot) {
            self.update_result();
        }
        if self.is_cutter_input(slot) {
            self.cutter_changed();
        }
        if anvil_in {
            // inventory.setItem -> markDirty, then InventorySlot.setItem -> markDirty
            self.anvil_dirty();
            self.anvil_dirty();
        }
        if enchant {
            // inventory.setItem -> markDirty, then InventorySlot.setItem -> markDirty
            self.enchant_dirty();
            self.enchant_dirty();
        }
        if trade {
            // inventory.setItem (an input slot: updateOffer), then InventorySlot.setItem -> markDirty -> updateOffer
            if slot < 2 {
                self.trade_update_offer();
            }
            self.trade_update_offer();
        }
    }

    /// One of a brewing stand menu's three potion slots (`BrewingStandMenu.PotionSlot`).
    fn is_potion_slot(&self, slot: usize) -> bool {
        slot < 3 && matches!(self.menu.kind, MenuKind::Brewing(..))
    }

    /// One of an anvil menu's two input slots.
    fn is_anvil_input(&self, slot: usize) -> bool {
        slot < 2 && matches!(self.menu.kind, MenuKind::Anvil(..))
    }

    /// The output slot of an anvil menu.
    fn is_anvil_result(&self, slot: usize) -> bool {
        slot == 2 && matches!(self.menu.kind, MenuKind::Anvil(..))
    }

    /// The stonecutter menu's input slot.
    fn is_cutter_input(&self, slot: usize) -> bool {
        slot == 0 && matches!(self.menu.kind, MenuKind::Stonecutter(..))
    }

    /// The stonecutter menu's result slot.
    fn is_cutter_result(&self, slot: usize) -> bool {
        slot == 1 && matches!(self.menu.kind, MenuKind::Stonecutter(..))
    }

    /// `StonecutterMenu.slotsChanged`: when the input is another kind of item than the list was made for, the list is made again - no cut chosen and no
    /// result (modern clears the choice whenever the input item changes, also when it runs out). The same kind keeps the choice and the result.
    fn cutter_changed(&mut self) {
        let key = self.menu.grid[0].as_ref().filter(|s| s.size > 0).map(crate::bp_ext::stonecutter::key_of);
        if key != self.menu.cutter.input {
            self.menu.cutter.input = key;
            self.menu.cutter.selected = -1;
            self.menu.grid[1] = None;
        }
    }

    /// `StonecutterMenu.setupResultSlot`: the chosen cut of the input's list is the result, else the slot is empty.
    fn cutter_setup_result(&mut self) {
        let key = self.menu.grid[0].as_ref().filter(|s| s.size > 0).map(crate::bp_ext::stonecutter::key_of);
        self.menu.grid[1] = key.and_then(|k| crate::bp_ext::stonecutter::result_of(k, self.menu.cutter.selected));
    }

    /// `StonecutterMenu.clickMenuButton(player, id)`: choose cut `id` of the input's list (an index past the list is refused).
    fn cutter_select(&mut self, id: i32) -> bool {
        let Some(input) = self.menu.grid[0].as_ref().filter(|s| s.size > 0).map(crate::bp_ext::stonecutter::key_of) else { return false };
        if id < 0 || id as usize >= crate::bp_ext::stonecutter::count_for(input) {
            return false;
        }
        self.menu.cutter.input = Some(input);
        self.menu.cutter.selected = id;
        self.cutter_setup_result();
        true
    }

    /// `StonecutterMenu.resultSlot.onTake`: the cut costs one of the input; the result is made again while the input lasts (and the cut sounds).
    fn cutter_result_taken(&mut self, item: &ItemStack) {
        // (the crafted statistic: what the take counted in `remove` / `on_quick_moved`)
        self.events.push(MenuEvent::Crafted { item: item.id, amount: self.menu.remove_amount });
        self.menu.remove_amount = 0;
        if let Some(inp) = self.menu.grid[0].as_mut() {
            inp.size -= 1;
            if inp.size <= 0 {
                self.menu.grid[0] = None;
            }
        }
        // (the input changed: a stack that ran out resets the choice, one that did not keeps it and gets its result again)
        self.cutter_changed();
        if self.menu.grid[0].is_some() {
            self.cutter_setup_result();
        }
        if let MenuKind::Stonecutter(x, y, z) = self.menu.kind {
            self.events.push(MenuEvent::CutterTake { x, y, z });
        }
    }

    /// Whether `item` fits whole into the menu's slots `from..to` (merging into stacks, then empty slots): the stonecutter moves a result by shift-click
    /// only when all of it has room (the take consumes an input, so a part-moved result would be paid for once and given twice).
    fn cutter_room_for(&self, item: &ItemStack, from: usize, to: usize) -> bool {
        let mut left = item.size;
        let max = item.max_size();
        for i in from..to {
            match self.get(i) {
                None => left -= max,
                Some(s) if s.id == item.id && s.metadata == item.metadata && matches_nbt(item, s) => left -= (max - s.size).max(0),
                _ => {}
            }
            if left <= 0 {
                return true;
            }
        }
        false
    }

    /// `slot.canPickUp(player)`: the anvil result needs the levels (or creative mode), a cost, and an item.
    fn can_pick_up(&self, slot: usize) -> bool {
        if self.is_anvil_result(slot) {
            let a = &self.menu.anvil;
            return (self.creative || a.xp_level >= a.repair_cost) && (a.repair_cost > 0 || self.menu.ench_ext.is_some()) && self.menu.grid[2].is_some() && self.anvil_ext_result_valid();
        }
        true
    }

    /// `bp_dupe_guards`: a double-click collect (mode 6) leaves an anvil's or a trader's result alone. `remove` hands the whole result over but the cursor
    /// is credited `n` only (as in vanilla, `decrStackSize` of the result inventory), so the rest of the stack vanished and the inputs were spent.
    fn collect_skips_whole_result(&self, slot: usize) -> bool {
        (self.is_anvil_result(slot) || (self.is_trade_slot(slot) && slot == 2)) && self.world.as_ref().is_some_and(|w| w.backports.is(mc_backports::Feature::DupeGuards))
    }

    /// The slots as the listener would see them now (`updateListeners()` inside the menu).
    fn push_anvil_update(&mut self) {
        let slots = (0..self.menu.slots()).map(|s| self.get(s).cloned()).collect();
        self.events.push(MenuEvent::AnvilUpdate { slots });
    }

    /// `AnvilMenu.onContentsChanged(repairInventory)`: `updateListeners()` (the slots as they are), then `updateResult()`.
    fn anvil_dirty(&mut self) {
        self.push_anvil_update();
        self.anvil_update_result();
    }

    /// `AnvilMenu.updateResult()`: the output slot follows the inputs; the listeners are told at its end.
    fn anvil_update_result(&mut self) {
        if let Some(cfg) = self.menu.ench_ext.as_ref().map(|e| e.cfg.clone()) {
            return self.anvil_update_result_ext(&cfg);
        }
        let (a, b) = (self.menu.grid[0].clone(), self.menu.grid[1].clone());
        let creative = self.creative;
        let (res, end) = crate::anvil::update_result(&mut self.menu.anvil, &a, &b, creative);
        self.menu.grid[2] = res;
        if end {
            self.push_anvil_update();
        }
    }

    /// `MC|Beacon`: the payment slot's `removeItem(1)` if it has an item. True if it had.
    pub fn beacon_take_payment(&mut self) -> bool {
        if !self.is_beacon_slot(0) || self.menu.grid[0].is_none() {
            return false;
        }
        self.remove(0, 1);
        true
    }

    /// `updateResult` of the enchanting rework's anvil (ENCH-5): `ench_ext::anvil` classifies and prices the two inputs; the
    /// 40-level refusal is gone, the repair operations use the repair economy. It sets the same state vanilla's does (`repairCost`,
    /// `minRepairItemCount`, the output slot) and tells the net layer the cost, the result and the notices.
    fn anvil_update_result_ext(&mut self, cfg: &crate::ench_ext::EnchConfig) {
        let (a, b) = (self.menu.grid[0].clone(), self.menu.grid[1].clone());
        self.menu.anvil.repair_cost = 0;
        let Some(left) = a else {
            self.menu.grid[2] = None;
            self.menu.anvil.last_notice = None;
            return;
        };
        self.menu.anvil.min_repair_item_count = 0;
        let (_op, out) = crate::ench_ext::anvil::update(cfg, &left, b.as_ref(), &self.menu.anvil.item_name, self.creative, self.menu.anvil.xp_level);
        self.menu.anvil.repair_cost = out.levels;
        self.menu.anvil.min_repair_item_count = out.material_units;
        self.menu.grid[2] = out.result.clone();
        if out.end {
            self.push_anvil_update();
        }
        // a refusal or note is told once, until it changes
        let text = out.message.as_ref().map(|m| m.text.clone());
        if text != self.menu.anvil.last_notice {
            if let Some(m) = &out.message {
                self.events.push(MenuEvent::EnchantNotice { code: m.code, text: m.text.clone() });
            }
            self.menu.anvil.last_notice = text;
        }
        self.events.push(MenuEvent::AnvilExt { levels: out.levels, result: out.result, quote_line: out.quote_line });
    }

    /// The take of the rework's anvil is allowed only for what the pure functions give for the inputs now (the exceptional check
    /// and the quote are made again at take time): a result slot that is not that is never taken.
    fn anvil_ext_result_valid(&self) -> bool {
        let Some(e) = &self.menu.ench_ext else { return true };
        let Some(left) = &self.menu.grid[0] else { return false };
        let (_op, out) = crate::ench_ext::anvil::update(&e.cfg, left, self.menu.grid[1].as_ref(), &self.menu.anvil.item_name, self.creative, self.menu.anvil.xp_level);
        let (Some(want), Some(have)) = (&out.result, &self.menu.grid[2]) else { return false };
        want.id == have.id
            && want.size == have.size
            && want.metadata == have.metadata
            && crate::world::World::item_nbt_matches(want.nbt.as_ref(), have.nbt.as_ref())
            && out.levels == self.menu.anvil.repair_cost
            && out.material_units == self.menu.anvil.min_repair_item_count
    }

    /// `AnvilMenu.setItemName(name)` (`MC|ItemName`).
    pub fn anvil_set_item_name(&mut self, name: &str) {
        if !matches!(self.menu.kind, MenuKind::Anvil(..)) {
            return;
        }
        self.menu.anvil.item_name = Some(name.to_string());
        if let Some(r) = self.menu.grid[2].as_mut() {
            crate::anvil::rename_result(r, name);
        }
        self.anvil_update_result();
    }

    /// The result slot's `onItemRemoved(player, item)`: the levels, the inputs used up, the anvil worn.
    fn anvil_result_removed(&mut self) {
        let cost = self.menu.anvil.repair_cost;
        if !self.creative {
            self.events.push(MenuEvent::AddLevels(-cost));
        }
        self.menu.grid[0] = None;
        self.anvil_dirty();
        let min = self.menu.anvil.min_repair_item_count;
        if min > 0 {
            match self.menu.grid[1].clone() {
                Some(mut s) if s.size > min => {
                    s.size -= min;
                    self.menu.grid[1] = Some(s);
                }
                _ => self.menu.grid[1] = None,
            }
        } else {
            self.menu.grid[1] = None;
        }
        self.anvil_dirty();
        self.menu.anvil.repair_cost = 0;
        if let MenuKind::Anvil(x, y, z) = self.menu.kind {
            self.events.push(MenuEvent::AnvilUsed { x, y, z });
        }
    }

    /// The beacon menu's payment slot.
    fn is_beacon_slot(&self, slot: usize) -> bool {
        slot == 0 && matches!(self.menu.kind, MenuKind::Beacon(..))
    }

    /// A slot of the trader menu's own inventory (the payments and the result).
    fn is_trade_slot(&self, slot: usize) -> bool {
        slot < 3 && matches!(self.menu.kind, MenuKind::Trade(_))
    }

    /// `TraderInventory.updateOffer()`: the offer the payments fit (the selected one, else the first), its result in the
    /// result slot, then the villager is told (`trader.updateOffer(result)`).
    fn trade_update_offer(&mut self) {
        let m = &mut *self.menu;
        let MenuKind::Trade(ctx) = &mut m.kind else { return };
        ctx.current = None;
        let (mut a, mut b) = (m.grid[0].clone(), m.grid[1].clone());
        if a.is_none() {
            a = b.take();
        }
        let find = |ctx: &TradeCtx, first: &ItemStack, second: Option<&ItemStack>| {
            crate::village::offers_get(&ctx.offers, first, second, ctx.offer_index).filter(|&i| !ctx.offers[i].is_disabled())
        };
        let mut result = None;
        if let Some(first) = &a {
            if let Some(i) = find(ctx, first, b.as_ref()) {
                ctx.current = Some(i);
                result = Some(ctx.offers[i].result.copy());
            } else if let Some(second) = &b {
                if let Some(i) = find(ctx, second, Some(first)) {
                    ctx.current = Some(i);
                    result = Some(ctx.offers[i].result.copy());
                }
            }
        }
        if let Some(r) = result.as_mut() {
            if r.size > 64 {
                r.size = 64;
            }
        }
        m.grid[2] = result;
        let (villager, has_result) = (ctx.villager, m.grid[2].is_some());
        self.events.push(MenuEvent::TradeUpdate { villager, has_result });
    }

    /// `TraderMenu.setRecipeIndex(index)` (`MC|TrSel`).
    pub fn trade_select(&mut self, index: i32) {
        if let MenuKind::Trade(ctx) = &mut self.menu.kind {
            ctx.offer_index = index;
            self.trade_update_offer();
        }
    }

    /// VOX (`MCRS|Vox` Pick, the 1.14 click-to-fill, `MerchantMenu.tryMoveItems`): selects offer `index`, puts what is in the payment slots back into the
    /// inventory, then moves the payments of the offer from the inventory into the payment slots (as much as the offer asks, at most a stack each).
    /// Does nothing for an index the offer list does not have. Returns whether the payments were found in full.
    pub fn trade_fill(&mut self, index: usize) -> bool {
        let (primary, secondary) = match &self.menu.kind {
            MenuKind::Trade(ctx) => match ctx.offers.get(index) {
                Some(o) => (o.primary.copy(), o.secondary.as_ref().map(ItemStack::copy)),
                None => return false,
            },
            _ => return false,
        };
        let start = self.menu.main_start();
        // 1. the payment slots back into the inventory (merging into stacks first, then the empty slots)
        for slot in 0..2 {
            let Some(mut stack) = self.raw(slot).take() else { continue };
            for pass in 0..2 {
                for i in start..start + 36 {
                    if stack.size <= 0 {
                        break;
                    }
                    let target = self.raw(i);
                    if pass == 0 {
                        if let Some(t) = target {
                            if Self::same_payment(t, &stack) {
                                let room = (t.max_size() - t.size).max(0).min(stack.size);
                                t.size += room;
                                stack.size -= room;
                            }
                        }
                    } else if target.is_none() {
                        *target = Some(stack.copy());
                        stack.size = 0;
                    }
                }
            }
            if stack.size > 0 {
                // no room anywhere: it stays where it was (the offer then cannot be filled)
                *self.raw(slot) = Some(stack);
            }
        }
        if let MenuKind::Trade(ctx) = &mut self.menu.kind {
            ctx.offer_index = index as i32;
        }
        // 2. the payments out of the inventory
        let mut found = true;
        for (slot, want) in [(0usize, Some(primary)), (1, secondary)] {
            let Some(want) = want else { continue };
            if self.raw(slot).is_some() {
                found = false;
                continue;
            }
            let mut need = want.size.min(want.max_size());
            let mut put: Option<ItemStack> = None;
            for i in start..start + 36 {
                if need <= 0 {
                    break;
                }
                if let Some(t) = self.raw(i) {
                    if Self::same_payment(t, &want) {
                        let take = t.size.min(need);
                        let mut moved = t.copy();
                        moved.size = take;
                        match put.as_mut() {
                            Some(p) => p.size += take,
                            None => put = Some(moved),
                        }
                        t.size -= take;
                        need -= take;
                        if t.size <= 0 {
                            *self.raw(i) = None;
                        }
                    }
                }
            }
            found &= need <= 0;
            *self.raw(slot) = put;
        }
        self.trade_update_offer();
        found
    }

    /// The same item for a payment: the id, the damage of an item that has none to wear, and the tag.
    fn same_payment(a: &ItemStack, b: &ItemStack) -> bool {
        a.id == b.id && (a.metadata == b.metadata || crate::item::by_id(a.id).is_some_and(|p| p.max_damage > 0)) && a.nbt.is_none() == b.nbt.is_none()
    }

    /// `TradeResultSlot.onItemRemoved`: the trade, if the payments still fit the offer in use.
    fn trade_result_removed(&mut self, item_id: i32) {
        // checkAchievements: item.onResult (the crafted statistic only)
        self.events.push(MenuEvent::Crafted { item: item_id, amount: self.menu.remove_amount });
        self.menu.remove_amount = 0;
        let m = &mut *self.menu;
        let MenuKind::Trade(ctx) = &mut m.kind else { return };
        let Some(oi) = ctx.current else { return };
        let accept = |offer: &crate::village::TradeOffer, p: &mut Option<ItemStack>, q: &mut Option<ItemStack>| -> bool {
            let (o1, o2) = (&offer.primary, &offer.secondary);
            if let Some(pp) = p.as_mut().filter(|pp| pp.id == o1.id) {
                if let (Some(o2), Some(qq)) = (o2, q.as_mut()) {
                    if o2.id == qq.id {
                        pp.size -= o1.size;
                        qq.size -= o2.size;
                        return true;
                    }
                }
                if o2.is_none() && q.is_none() {
                    pp.size -= o1.size;
                    return true;
                }
            }
            false
        };
        let offer = ctx.offers[oi].clone();
        let (mut a, mut b) = (m.grid[0].clone(), m.grid[1].clone());
        if accept(&offer, &mut a, &mut b) || accept(&offer, &mut b, &mut a) {
            // trader.trade(offer): offer.use() on both copies
            ctx.offers[oi].uses += 1;
            let villager = ctx.villager;
            self.events.push(MenuEvent::Trade { villager, offer: oi });
            if a.as_ref().is_some_and(|x| x.size <= 0) {
                a = None;
            }
            if b.as_ref().is_some_and(|x| x.size <= 0) {
                b = None;
            }
            // traderInventory.setItem(0 / 1, ..): each updates the offer
            self.menu.grid[0] = a;
            self.trade_update_offer();
            self.menu.grid[1] = b;
            self.trade_update_offer();
        }
    }

    /// The enchanting table's item slot.
    fn is_enchant_slot(&self, slot: usize) -> bool {
        slot == 0 && matches!(self.menu.kind, MenuKind::Enchant(..))
    }

    /// `InventorySlot.markDirty()` (only the table's inventory reacts).
    fn mark_dirty_slot(&mut self, slot: usize) {
        if self.is_cutter_input(slot) {
            self.cutter_changed();
        }
        if self.is_anvil_input(slot) {
            self.anvil_dirty();
        }
        if self.is_enchant_slot(slot) {
            self.enchant_dirty();
        }
        if self.is_trade_slot(slot) {
            self.trade_update_offer();
        }
    }

    /// `EnchantingTableMenu.onContentsChanged(inventory)` on the server: an enchantable item draws a new seed
    /// (`nextLong`) and the three costs (`getRequiredXpLevel`) from the menu's Random and updates the listeners; anything
    /// else zeroes the costs.
    fn enchant_dirty(&mut self) {
        if self.menu.client {
            // (a client draws the seed from a Random nobody sees and, for an enchantable item, waits for the server's costs)
            if !self.menu.grid[0].as_ref().is_some_and(crate::enchant::is_enchantable) {
                self.menu.enchant.costs = [0; 3];
            }
            return;
        }
        // (the rework: a stack the table does not accept, a book, is "not enchantable" here: costs 0, no draw)
        let ext = self.menu.ench_ext.as_ref().map(|e| e.cfg.clone());
        let stack = self.menu.grid[0].as_ref().filter(|s| crate::enchant::is_enchantable(s) && ext.as_ref().is_none_or(|c| crate::ench_ext::table::table_accepts(c, s))).cloned();
        match stack {
            Some(st) => {
                let shelves = self.menu.enchant.bookshelves;
                let r = self.menu.enchant.random.as_ref().expect("the enchanting table menu's unseeded Random is not pinned");
                let seed = r.next_long();
                // (the rework's enchantability: a hoe is a tool of its tier there, vanilla's 0 otherwise)
                let (_, enchantability) = if ext.is_some() { crate::ench_ext::hoes::rework_class(st.id) } else { crate::enchant::item_class(st.id) };
                let mut costs = [0; 3];
                for (i, c) in costs.iter_mut().enumerate() {
                    *c = crate::enchant::required_xp_level_as(r, i as i32, shelves, enchantability);
                }
                self.menu.enchant.seed = seed;
                self.menu.enchant.costs = costs;
                let slots = (0..self.menu.slots()).map(|s| self.get(s).cloned()).collect();
                let costs = self.menu.window_costs();
                self.events.push(MenuEvent::EnchantUpdate { slots, costs });
            }
            None => self.menu.enchant.costs = [0; 3],
        }
    }

    /// `EnchantingTableMenu.onButtonClick(player, id)`: the level check, the enchantments picked with the menu's Random,
    /// the cost in levels, a book turning into an enchanted book with one of them.
    pub fn button_click(&mut self, id: i32, xp_level: i32) -> bool {
        // the base `onButtonClick` (the player's inventory, a chest, a furnace, a cart's menu ...) is `return false`: nothing
        // changes, and the caller still updates the listeners
        if matches!(self.menu.kind, MenuKind::Stonecutter(..)) {
            return self.cutter_select(id);
        }
        if !matches!(self.menu.kind, MenuKind::Enchant(..)) {
            return false;
        }
        if self.menu.ench_ext.is_some() {
            return self.button_click_ext(id, xp_level);
        }
        let cost = self.menu.enchant.costs[id as usize];
        let Some(stack) = self.menu.grid[0].clone() else { return false };
        if !(cost > 0 && (xp_level >= cost || self.creative)) {
            return false;
        }
        let entries = {
            let r = self.menu.enchant.random.as_ref().expect("the enchanting table menu's unseeded Random is not pinned");
            crate::enchant::enchantment_entries(r, stack.id, cost)
        };
        let book = stack.id == 340;
        if let Some(entries) = entries {
            self.events.push(MenuEvent::AddLevels(-cost));
            let it = self.menu.grid[0].as_mut().expect("the item");
            if book {
                it.id = 403;
            }
            let pick = if book {
                let r = self.menu.enchant.random.as_ref().expect("the enchanting table menu's unseeded Random is not pinned");
                r.next_int_bounded(entries.len() as i32)
            } else {
                -1
            };
            let it = self.menu.grid[0].as_mut().expect("the item");
            for (i, e) in entries.iter().enumerate() {
                if !book || i as i32 == pick {
                    if book {
                        crate::enchant::add_stored_enchantment(it, e.id, e.level);
                    } else {
                        crate::enchant::add_enchantment(it, e.id, e.level);
                    }
                }
            }
            self.enchant_dirty();
        }
        true
    }

    /// The lapis lazuli the player can pay at the rework's table: the lapis slot (ext-capable client) or the 36 inventory slots.
    fn lapis_available(&self) -> i32 {
        if self.menu.lapis_slot() {
            return self.menu.lapis.as_ref().filter(|s| is_lapis(s)).map_or(0, |s| s.size);
        }
        self.inv.items.iter().flatten().filter(|s| is_lapis(s)).map(|s| s.size).sum()
    }

    /// Takes `n` lapis lazuli (checked available): from the lapis slot, or from the first inventory slots holding any (index order).
    fn take_lapis(&mut self, mut n: i32) {
        if self.menu.lapis_slot() {
            let slot = &mut self.menu.lapis;
            if let Some(s) = slot {
                s.size -= n;
                if s.size <= 0 {
                    *slot = None;
                }
            }
            return;
        }
        for slot in self.inv.items.iter_mut() {
            if n == 0 {
                break;
            }
            if let Some(s) = slot.as_mut().filter(|s| is_lapis(s)) {
                let k = n.min(s.size);
                s.size -= k;
                n -= k;
                if s.size == 0 {
                    *slot = None;
                }
            }
        }
    }

    /// The rework's `EnchantingTableMenu.onButtonClick` (design 2.1), in this order, nothing consumed before the last step:
    /// first the offer exists and the table accepts the item (no books); then the player has the levels the offer costs
    /// (`table_cost`); then the lapis is there; then the quality-biased generator (the menu's Random) and the above-vanilla roll
    /// find something; last, levels and lapis are taken, the enchantments applied and vanilla's `onContentsChanged` runs
    /// (a new seed and three new offers, if the item is still enchantable). Creative players pay neither.
    fn button_click_ext(&mut self, id: i32, xp_level: i32) -> bool {
        use crate::ench_ext::table;
        let cfg = self.menu.ench_ext.as_ref().expect("the rework's state").cfg.clone();
        let offer = self.menu.enchant.costs[id as usize];
        let Some(stack) = self.menu.grid[0].clone() else { return false };
        if !(offer > 0 && table::table_accepts(&cfg, &stack)) {
            return false;
        }
        let levels = table::table_cost(&cfg, offer);
        let required = table::table_required(&cfg, offer);
        if !(self.creative || xp_level >= required) {
            self.events.push(MenuEvent::EnchantNotice { code: crate::ench_ext::notice::LEVELS, text: format!("Not enough experience levels: this option needs level {required}.") });
            return false;
        }
        let lapis = table::lapis_cost(&cfg, id as usize);
        if !(self.creative || self.lapis_available() >= lapis) {
            self.events.push(MenuEvent::EnchantNotice { code: crate::ench_ext::notice::LAPIS, text: format!("Not enough lapis lazuli: this option needs {lapis}.") });
            return false;
        }
        let book = stack.id == 340;
        let (entries, pick) = {
            let r = self.menu.enchant.random.as_ref().expect("the enchanting table menu's unseeded Random is not pinned");
            let Some(entries) = table::generate(&cfg, r, stack.id, offer) else { return false };
            let (entries, _bonus) = table::bonus_roll(&cfg, r, &entries);
            // (table.books = true: a book keeps one of the entries, as vanilla)
            let pick = if book { r.next_int_bounded(entries.len() as i32) } else { -1 };
            (entries, pick)
        };
        if !self.creative {
            self.events.push(MenuEvent::AddLevels(-levels));
            self.take_lapis(lapis);
        }
        let it = self.menu.grid[0].as_mut().expect("the item");
        if book {
            it.id = 403;
        }
        for (i, e) in entries.iter().enumerate() {
            if !book || i as i32 == pick {
                if book {
                    crate::enchant::add_stored_enchantment(it, e.id, e.level);
                } else {
                    crate::enchant::add_enchantment(it, e.id, e.level);
                }
            }
        }
        self.enchant_dirty();
        true
    }

    /// `slot.removeItem(amount)` with each inventory's rules.
    fn remove(&mut self, slot: usize, amount: i32) -> Option<ItemStack> {
        if self.menu.is_furnace_result(slot) {
            // FurnaceResultSlot.removeItem counts, then the furnace splits as an inventory does
            if let Some(r) = &self.menu.grid[2] {
                self.menu.remove_amount += amount.min(r.size);
            }
        }
        if self.is_anvil_result(slot) {
            // ResultInventory.removeItem hands over the whole stack
            return self.menu.grid[2].take();
        }
        if self.is_cutter_result(slot) {
            // the result slot counts what it hands over (the whole stack)
            if let Some(r) = &self.menu.grid[1] {
                self.menu.remove_amount += amount.min(r.size);
            }
            return self.menu.grid[1].take();
        }
        if self.is_beacon_slot(slot) {
            // BeaconBlockEntity.removeItem: the whole stack, or `amount` of it as a new stack (the tag is not copied)
            let inv = self.menu.grid[0].as_mut()?;
            return if amount >= inv.size {
                self.menu.grid[0].take()
            } else {
                inv.size -= amount;
                Some(ItemStack::new(inv.id, amount, inv.metadata))
            };
        }
        if self.is_trade_slot(slot) && slot == 2 {
            // TradeResultSlot.removeItem counts, then TraderInventory.removeItem hands over the whole stack
            if let Some(r) = &self.menu.grid[2] {
                self.menu.remove_amount += amount.min(r.size);
            }
            return self.menu.grid[2].take();
        }
        if self.is_result(slot) {
            // CraftingResultSlot.removeItem counts, then ResultInventory hands over the whole stack
            if let Some(r) = &self.menu.result {
                self.menu.remove_amount += amount.min(r.size);
            }
            return self.menu.result.take();
        }
        if slot < 4 && matches!(self.menu.kind, MenuKind::Brewing(..)) {
            // BrewingStandBlockEntity.removeItem(slot, amount): the whole stack and the slot emptied, whatever the amount (a mode 0
            // right-click takes it all, Q drops it all, a double-click takes `amount` for the cursor and the slot's rest is gone)
            return self.menu.grid[slot].take();
        }
        let s = self.raw(slot);
        let out = match s {
            None => return None,
            Some(cur) if cur.size <= amount => s.take(),
            Some(cur) => {
                let o = split(cur, amount);
                if cur.size == 0 {
                    *s = None;
                }
                Some(o)
            }
        };
        if self.is_grid(slot) {
            self.update_result();
        }
        // SimpleInventory.removeItem marks the inventory dirty after taking
        self.mark_dirty_slot(slot);
        out
    }

    fn max_stack(&self, slot: usize) -> i32 {
        // (BrewingStandMenu.PotionSlot.getMaxStackSize() is 1; the ingredient slot's 64)
        if self.menu.kind == MenuKind::Player && (5..=8).contains(&slot) || self.is_enchant_slot(slot) || self.is_potion_slot(slot) || self.is_beacon_slot(slot) || (slot == 0 && matches!(self.menu.kind, MenuKind::DiscLathe(..))) {
            1
        } else {
            64
        }
    }

    /// `slot.isItemAllowed(item)`.
    fn allowed(&self, slot: usize, item: &ItemStack) -> bool {
        if self.is_cutter_result(slot) {
            return false;
        }
        if self.is_beacon_slot(slot) {
            // PaymentSlot.isItemAllowed
            return matches!(item.id, 388 | 264 | 266 | 265);
        }
        if matches!(self.menu.kind, MenuKind::Easel(..)) && slot < 3 {
            // CUSTOM-ART: the easel's canvas slot takes a vanilla Painting, the next any dye; its output only gives
            return match slot {
                0 => item.id == crate::custom_art::PAINTING_ITEM,
                1 => item.id == crate::custom_art::DYE_ITEM,
                _ => false,
            };
        }
        if matches!(self.menu.kind, MenuKind::DiscLathe(..)) && slot < 2 {
            // CUSTOM-ART: the lathe's input takes a disc to write on; its output only gives
            return slot == 0 && crate::custom_art::lathe_accepts(item);
        }
        if self.menu.lapis_slot() && slot == self.menu.lapis_index() {
            // the rework's lapis slot takes lapis lazuli (the dye with damage 4) only
            return is_lapis(item);
        }
        if let MenuKind::Horse(c) = &self.menu.kind {
            // HorseMenu: the saddle slot takes a saddle while it is empty; the armour slot a horse armour, for a horse
            return match slot {
                0 => item.id == 329 && self.menu.grid[0].is_none(),
                1 => c.armor && crate::world::is_horse_armor(item.id),
                _ => true,
            };
        }
        if matches!(self.menu.kind, MenuKind::Brewing(..)) && slot < 4 {
            // PotionSlot.isItemAllowed: a potion or a glass bottle; IngredientSlot: a potion ingredient
            return if slot < 3 { item.id == 373 || item.id == 374 } else { crate::potion::is_potion_ingredient(item.id) };
        }
        match slot {
            0 if self.menu.has_result() => false,
            2 if self.menu.is_furnace_result(2) => false,
            2 if matches!(self.menu.kind, MenuKind::Trade(_) | MenuKind::Anvil(..)) => false,
            5..=8 if self.menu.kind == MenuKind::Player => match armor_slot(item.id) {
                Some(a) => a == slot - 5,
                // a pumpkin or a skull goes on the head
                None => (item.id == 86 || item.id == 397) && slot == 5,
            },
            _ => true,
        }
    }

    /// `FurnaceResultSlot.checkAchievements(item)`: the crafted stat, the experience, the iron and fish achievements.
    fn furnace_check_achievements(&mut self, id: i32) {
        self.events.push(MenuEvent::Crafted { item: id, amount: self.menu.remove_amount });
        self.events.push(MenuEvent::SmeltXp { item: id, amount: self.menu.remove_amount });
        self.menu.remove_amount = 0;
        if id == 265 {
            self.events.push(MenuEvent::Achievement("acquireIron"));
        }
        if id == 350 {
            self.events.push(MenuEvent::Achievement("cookFish"));
        }
    }

    /// `CraftingResultSlot.checkAchievements(item)`.
    /// Returns the item's new damage when `FilledMapItem.onResult` changed it (a scaled map takes a new data id).
    fn check_achievements(&mut self, item: &ItemStack) -> Option<i32> {
        let id = item.id;
        // item.onResult: the crafted stat, then Item.onResult (FilledMapItem: the scaled map's new data)
        self.events.push(MenuEvent::Crafted { item: id, amount: self.menu.remove_amount });
        self.menu.remove_amount = 0;
        let mut new_meta = None;
        if id == crate::world::FILLED_MAP && item.nbt.as_ref().is_some_and(|n| matches!(n.get("map_is_scaling"), Some(crate::nbt::Nbt::Byte(b)) if *b != 0)) {
            if let Some(w) = self.world.as_deref_mut() {
                new_meta = Some(w.map_on_result(item));
            }
        }
        if let Some(a) = achievement(id) {
            self.events.push(MenuEvent::Achievement(a));
        }
        new_meta
    }

    /// `slot.onItemRemoved(player, item)`: for the result, the craft takes one of each grid item. Returns the item's new
    /// damage when the result slot's `onResult` changed it.
    fn on_item_removed(&mut self, slot: usize, item: &ItemStack) -> Option<i32> {
        let (item_id, item_meta) = (item.id, item.metadata);
        if self.is_potion_slot(slot) && item_id == 373 && item_meta > 0 {
            // BrewingStandMenu.PotionSlot.onItemRemoved: the "potion" achievement (the super's markDirty follows)
            self.events.push(MenuEvent::Achievement("potion"));
        }
        if self.is_anvil_result(slot) {
            // (the anonymous slot does not call the super's markDirty)
            self.anvil_result_removed();
            return None;
        }
        if self.is_cutter_result(slot) {
            self.cutter_result_taken(item);
            return None;
        }
        if self.is_trade_slot(slot) {
            if slot == 2 {
                self.trade_result_removed(item_id);
            } else {
                // InventorySlot.onItemRemoved: markDirty
                self.trade_update_offer();
            }
            return None;
        }
        // InventorySlot.onItemRemoved -> markDirty
        self.mark_dirty_slot(slot);
        if self.menu.is_furnace_result(slot) {
            self.furnace_check_achievements(item_id);
            return None;
        }
        if !self.is_result(slot) {
            return None;
        }
        let new_meta = self.check_achievements(item);
        for i in 0..self.menu.grid.len() {
            if let Some(s) = &self.menu.grid[i] {
                let id = s.id;
                self.remove(1 + i, 1);
                // Item.hasRecipeRemainder: the water, lava and milk buckets leave a bucket (`insertable` is always true): into the
                // inventory, else back into the emptied grid cell, else dropped
                if matches!(id, 326 | 327 | 335) {
                    let mut rem = ItemStack::new(325, 1, 0);
                    let creative = self.creative;
                    if !self.inv.add_item(&mut rem, creative) {
                        if self.menu.grid[i].is_none() {
                            self.set(1 + i, Some(rem));
                        } else {
                            self.events.push(MenuEvent::Drop(rem));
                        }
                    }
                }
            }
        }
        new_meta
    }

    /// `slot.onQuickMoved(old, new)`.
    fn on_quick_moved(&mut self, slot: usize, old: &mut ItemStack, new: &ItemStack) {
        if self.is_trade_slot(slot) && slot == 2 {
            if old.id == new.id && new.size - old.size > 0 {
                // TradeResultSlot.onQuickMoved(item, amount): removeAmount += amount, then checkAchievements
                self.menu.remove_amount += new.size - old.size;
                self.events.push(MenuEvent::Crafted { item: old.id, amount: self.menu.remove_amount });
                self.menu.remove_amount = 0;
            }
            return;
        }
        if self.is_cutter_result(slot) {
            if old.id == new.id && new.size - old.size > 0 {
                self.menu.remove_amount += new.size - old.size;
            }
            return;
        }
        if self.menu.is_furnace_result(slot) && old.id == new.id {
            let n = new.size - old.size;
            if n > 0 {
                // FurnaceResultSlot.onQuickMoved(item, amount)
                self.menu.remove_amount += n;
                self.furnace_check_achievements(old.id);
            }
            return;
        }
        if self.is_result(slot) && old.id == new.id {
            let n = new.size - old.size;
            if n > 0 {
                // CraftingResultSlot.onQuickMoved(item, amount)
                self.menu.remove_amount += n;
                if let Some(m) = self.check_achievements(old) {
                    old.metadata = m;
                }
            }
        }
    }

    /// `InventoryMenu.moveItem(item, from, to, reverse)`: `item` is the moving stack (its size goes down).
    fn move_item(&mut self, item: &mut ItemStack, from: usize, to: usize, reverse: bool) -> bool {
        let mut moved = false;
        let mut i = if reverse { to as isize - 1 } else { from as isize };
        if is_stackable(item) {
            while item.size > 0 && (!reverse && i < to as isize || reverse && i >= from as isize) {
                let max = item.max_size();
                let custom = props(item.id).has_custom_data;
                let (id, meta) = (item.id, item.metadata);
                let item_size = item.size;
                let nbt_ok = self.get(i as usize).is_none_or(|s| matches_nbt(item, s));
                let mut merged = false;
                if let Some(s) = self.get_mut(i as usize) {
                    if s.id == id && (!custom || meta == s.metadata) && nbt_ok {
                        let total = s.size + item_size;
                        if total <= max {
                            item.size = 0;
                            s.size = total;
                            moved = true;
                            merged = true;
                        } else if s.size < max {
                            item.size -= max - s.size;
                            s.size = max;
                            moved = true;
                            merged = true;
                        }
                    }
                }
                if merged {
                    self.sync_moving(item);
                    self.mark_dirty_slot(i as usize);
                }
                i += if reverse { -1 } else { 1 };
            }
        }
        if item.size > 0 {
            i = if reverse { to as isize - 1 } else { from as isize };
            while !reverse && i < to as isize || reverse && i >= from as isize {
                if self.get(i as usize).is_none() {
                    self.sync_moving(item);
                    self.set(i as usize, Some(copy(item)));
                    self.mark_dirty_slot(i as usize);
                    item.size = 0;
                    moved = true;
                    break;
                }
                i += if reverse { -1 } else { 1 };
            }
        }
        moved
    }

    /// `PlayerMenu.quickMoveItem(player, slot)` (shift-click).
    fn quick_move(&mut self, slot: usize, craft: bool) -> Option<ItemStack> {
        let mut st = self.get(slot)?.clone();
        let orig = copy(&st);
        let n = self.menu.grid.len();
        let ok = if let MenuKind::Furnace(..) = self.menu.kind {
            // FurnaceMenu.quickMoveItem: the result to the player (from the end); input and fuel to the player; a
            // smeltable to the input, a fuel to the fuel slot, else between the main slots and the hotbar
            if slot == 2 {
                let r = self.move_item_from_slot(slot, &mut st, 3, 39, true);
                if r {
                    self.on_quick_moved(slot, &mut st, &orig);
                }
                r
            } else if slot != 1 && slot != 0 {
                if crate::world::World::smelting_result_for(&orig).is_some() {
                    self.move_item_from_slot(slot, &mut st, 0, 1, false)
                } else if crate::world::World::furnace_fuel_time(&Some(orig.clone())) > 0 {
                    self.move_item_from_slot(slot, &mut st, 1, 2, false)
                } else if (3..30).contains(&slot) {
                    self.move_item_from_slot(slot, &mut st, 30, 39, false)
                } else if (30..39).contains(&slot) {
                    self.move_item_from_slot(slot, &mut st, 3, 30, false)
                } else {
                    true
                }
            } else {
                self.move_item_from_slot(slot, &mut st, 3, 39, false)
            }
        } else if let MenuKind::Brewing(..) = self.menu.kind {
            // BrewingStandMenu.quickMoveItem: the stand's slots to the player (from the end); an ingredient into the empty
            // ingredient slot, a potion or bottle into the potion slots, else between the main slots and the hotbar
            if slot > 3 {
                if self.menu.grid[3].is_none() && crate::potion::is_potion_ingredient(orig.id) {
                    self.move_item_from_slot(slot, &mut st, 3, 4, false)
                } else if orig.id == 373 || orig.id == 374 {
                    self.move_item_from_slot(slot, &mut st, 0, 3, false)
                } else if (4..31).contains(&slot) {
                    self.move_item_from_slot(slot, &mut st, 31, 40, false)
                } else if (31..40).contains(&slot) {
                    self.move_item_from_slot(slot, &mut st, 4, 31, false)
                } else {
                    self.move_item_from_slot(slot, &mut st, 4, 40, false)
                }
            } else {
                let r = self.move_item_from_slot(slot, &mut st, 4, 40, true);
                if r {
                    self.on_quick_moved(slot, &mut st, &orig);
                }
                r
            }
        } else if let MenuKind::Beacon(..) = self.menu.kind {
            // BeaconMenu.quickMoveItem: the payment to the player (from the end); a single payment item into the empty
            // slot; the player's main slots to the hotbar and back
            if slot == 0 {
                self.move_item_from_slot(slot, &mut st, 1, 37, true)
            } else if self.menu.grid[0].is_none() && self.allowed(0, &orig) && orig.size == 1 {
                self.move_item_from_slot(slot, &mut st, 0, 1, false)
            } else if (1..28).contains(&slot) {
                self.move_item_from_slot(slot, &mut st, 28, 37, false)
            } else if (28..37).contains(&slot) {
                self.move_item_from_slot(slot, &mut st, 1, 28, false)
            } else {
                self.move_item_from_slot(slot, &mut st, 1, 37, false)
            }
        } else if let MenuKind::Stonecutter(..) = self.menu.kind {
            // StonecutterMenu.quickMoveStack: the result to the player (from the end, whole or not at all); the input to the player; an item that has
            // cuts into the input slot; the player's main slots to the hotbar and back
            if slot == 1 {
                let r = self.cutter_room_for(&orig, 2, 38) && self.move_item_from_slot(slot, &mut st, 2, 38, true);
                if r {
                    self.on_quick_moved(slot, &mut st, &orig);
                }
                r
            } else if slot == 0 {
                self.move_item_from_slot(slot, &mut st, 2, 38, false)
            } else if crate::bp_ext::stonecutter::is_input(&orig) {
                self.move_item_from_slot(slot, &mut st, 0, 1, false)
            } else if (2..29).contains(&slot) {
                self.move_item_from_slot(slot, &mut st, 29, 38, false)
            } else if (29..38).contains(&slot) {
                self.move_item_from_slot(slot, &mut st, 2, 29, false)
            } else {
                false
            }
        } else if let MenuKind::Easel(..) = self.menu.kind {
            // CUSTOM-ART: the written painting and the inputs to the player; a Painting or a dye into its slot; the main slots to the hotbar and back
            if slot < 3 {
                self.move_item_from_slot(slot, &mut st, 3, 39, slot == 2)
            } else if orig.id == crate::custom_art::PAINTING_ITEM {
                self.move_item_from_slot(slot, &mut st, 0, 1, false)
            } else if orig.id == crate::custom_art::DYE_ITEM {
                self.move_item_from_slot(slot, &mut st, 1, 2, false)
            } else if (3..30).contains(&slot) {
                self.move_item_from_slot(slot, &mut st, 30, 39, false)
            } else if (30..39).contains(&slot) {
                self.move_item_from_slot(slot, &mut st, 3, 30, false)
            } else {
                false
            }
        } else if let MenuKind::DiscLathe(..) = self.menu.kind {
            // CUSTOM-ART: the written disc and the input to the player; a disc into the input; the main slots to the hotbar and back
            if slot < 2 {
                self.move_item_from_slot(slot, &mut st, 2, 38, slot == 1)
            } else if crate::custom_art::lathe_accepts(&orig) && self.menu.grid[0].is_none() {
                self.move_item_from_slot(slot, &mut st, 0, 1, false)
            } else if (2..29).contains(&slot) {
                self.move_item_from_slot(slot, &mut st, 29, 38, false)
            } else if (29..38).contains(&slot) {
                self.move_item_from_slot(slot, &mut st, 2, 29, false)
            } else {
                false
            }
        } else if let MenuKind::Anvil(..) = self.menu.kind {
            // AnvilMenu.quickMoveItem: the result to the player (from the end); an input to the player; the player's slots
            // to the inputs
            if slot == 2 {
                self.move_item_from_slot(slot, &mut st, 3, 39, true)
            } else if slot != 0 && slot != 1 {
                if (3..39).contains(&slot) {
                    self.move_item_from_slot(slot, &mut st, 0, 2, false)
                } else {
                    true
                }
            } else {
                self.move_item_from_slot(slot, &mut st, 3, 39, false)
            }
        } else if let MenuKind::Trade(_) = self.menu.kind {
            // TraderMenu.quickMoveItem: the result to the player (from the end); a payment to the player; the player's
            // main slots to the hotbar and back
            if slot == 2 {
                let r = self.move_item_from_slot(slot, &mut st, 3, 39, true);
                if r {
                    self.on_quick_moved(slot, &mut st, &orig);
                }
                r
            } else if slot != 0 && slot != 1 {
                if (3..30).contains(&slot) {
                    self.move_item_from_slot(slot, &mut st, 30, 39, false)
                } else if (30..39).contains(&slot) {
                    self.move_item_from_slot(slot, &mut st, 3, 30, false)
                } else {
                    true
                }
            } else {
                self.move_item_from_slot(slot, &mut st, 3, 39, false)
            }
        } else if let MenuKind::Horse(c) = &self.menu.kind {
            // HorseMenu.quickMoveItem: the horse's slots to the player's (from the end); a horse armour into the empty armour
            // slot, a saddle into the empty saddle slot, anything else into the chest slots (if there are any). The bounds are
            // `inventory.getSize()`, which is 17 for a donkey whose chest is gone (the menu then has 2 container slots: the move
            // runs over player slots as if they were the horse's: bug-for-bug, as the Java does)
            let isz = c.size;
            let total = n + 36;
            if slot < isz {
                self.move_item_from_slot(slot, &mut st, isz, total, true)
            } else if self.allowed(1, &orig) && self.menu.grid[1].is_none() {
                self.move_item_from_slot(slot, &mut st, 1, 2, false)
            } else if self.allowed(0, &orig) {
                self.move_item_from_slot(slot, &mut st, 0, 1, false)
            } else {
                isz > 2 && self.move_item_from_slot(slot, &mut st, 2, isz, false)
            }
        } else if matches!(self.menu.kind, MenuKind::Chest(_) | MenuKind::Dispenser(..) | MenuKind::Hopper(..) | MenuKind::EnderChest(..) | MenuKind::Cart(..)) {
            // ChestMenu / DispenserMenu / HopperMenu.quickMoveItem: the container's slots to the player's (from the end),
            // the player's to the container
            if slot < n {
                self.move_item_from_slot(slot, &mut st, n, n + 36, true)
            } else {
                self.move_item_from_slot(slot, &mut st, 0, n, false)
            }
        } else if let MenuKind::Enchant(..) = self.menu.kind {
            // EnchantingTableMenu.quickMoveItem: the item to the player (from the end); one of a stack, or a tagged single
            // one, into the table's slot when it is empty
            if slot == 0 {
                self.move_item_from_slot(slot, &mut st, 1, 37, true)
            } else if self.menu.lapis_slot() && slot == self.menu.lapis_index() {
                // (the rework) the lapis slot to the player, from the end like the item slot
                self.move_item_from_slot(slot, &mut st, 1, 37, true)
            } else if self.menu.lapis_slot() && is_lapis(&st) {
                // (the rework) lapis from the inventory goes to the lapis slot only
                let lapis = self.menu.lapis_index();
                self.move_item_from_slot(slot, &mut st, lapis, lapis + 1, false)
            } else {
                if self.menu.grid[0].is_some() {
                    return None;
                }
                if st.nbt.is_some() && st.size == 1 {
                    self.set(0, Some(copy(&st)));
                    st.size = 0;
                } else if st.size >= 1 {
                    self.set(0, Some(ItemStack::new(st.id, 1, st.metadata)));
                    st.size -= 1;
                }
                // (the slot's own stack is `st` in Java)
                if let Some(h) = self.raw(slot).as_mut() {
                    h.size = st.size;
                }
                true
            }
        } else if let MenuKind::CraftingTable(..) = self.menu.kind {
            // CraftingTableMenu.quickMoveItem. With `craft` (craft_shift_into_grid) an inventory stack goes into the grid first, as
            // `moveItemStackTo(grid, 1, 10)` does it (the matching stacks, then the first empty slot); what is left goes the vanilla way.
            if slot == 0 {
                let r = self.move_item_from_slot(slot, &mut st, 10, 46, true);
                if r {
                    self.on_quick_moved(slot, &mut st, &orig);
                }
                r
            } else {
                let in_grid = craft && (10..46).contains(&slot) && self.move_item_from_slot(slot, &mut st, 1, 10, false);
                if in_grid && st.size == 0 {
                    true
                } else if (10..37).contains(&slot) {
                    self.move_item_from_slot(slot, &mut st, 37, 46, false) || in_grid
                } else if (37..46).contains(&slot) {
                    self.move_item_from_slot(slot, &mut st, 10, 37, false) || in_grid
                } else {
                    self.move_item_from_slot(slot, &mut st, 10, 46, false) || in_grid
                }
            }
        } else if slot == 0 {
            let r = self.move_item_from_slot(slot, &mut st, 9, 45, true);
            if r {
                self.on_quick_moved(slot, &mut st, &orig);
            }
            r
        } else if (1..5).contains(&slot) || (5..9).contains(&slot) {
            self.move_item_from_slot(slot, &mut st, 9, 45, false)
        } else if let Some(a) = armor_slot(orig.id).filter(|&a| self.get(5 + a).is_none()) {
            self.move_item_from_slot(slot, &mut st, 5 + a, 6 + a, false)
        } else if craft && self.menu.kind == MenuKind::Player && (9..45).contains(&slot) {
            // `craft_shift_into_grid` in the player's own menu: the 2x2 grid (slots 1..5) first, then the vanilla move (an armour piece for a free armour
            // slot was taken by the branch above, so it keeps priority)
            let in_grid = self.move_item_from_slot(slot, &mut st, 1, 5, false);
            if in_grid && st.size == 0 {
                true
            } else if slot < 36 {
                self.move_item_from_slot(slot, &mut st, 36, 45, false) || in_grid
            } else {
                self.move_item_from_slot(slot, &mut st, 9, 36, false) || in_grid
            }
        } else if (9..36).contains(&slot) {
            self.move_item_from_slot(slot, &mut st, 36, 45, false)
        } else if (36..45).contains(&slot) {
            self.move_item_from_slot(slot, &mut st, 9, 36, false)
        } else {
            self.move_item_from_slot(slot, &mut st, 9, 45, false)
        };
        if !ok {
            return None;
        }
        if st.size == 0 {
            self.set(slot, None);
        } else {
            self.mark_dirty_slot(slot);
        }
        // (HopperMenu.quickMoveItem has no such check and returns the copy)
        if st.size == orig.size && !matches!(self.menu.kind, MenuKind::Hopper(..) | MenuKind::Cart(_, true)) {
            return None;
        }
        self.on_item_removed(slot, &st);
        Some(orig)
    }

    /// The moving stack as the listener's snapshots see it (see [`PlayerMenu::moving`]).
    fn sync_moving(&mut self, item: &ItemStack) {
        if let Some((_, st)) = self.menu.moving.as_mut() {
            *st = item.clone();
        }
    }

    /// `moveItem` of the stack that is in `slot` (the slot keeps the same object in Java: its size follows).
    fn move_item_from_slot(&mut self, slot: usize, st: &mut ItemStack, from: usize, to: usize, reverse: bool) -> bool {
        // the moving stack is the slot's own: take it out while moving (a target is never the source slot), put the rest back
        let held = self.raw(slot).take();
        if held.is_some() {
            self.menu.moving = Some((slot, st.clone()));
        }
        let r = self.move_item(st, from, to, reverse);
        self.menu.moving = None;
        if let Some(mut h) = held {
            h.size = st.size;
            *self.raw(slot) = Some(h);
        }
        r
    }

    /// `InventoryMenu.canClickDragInto(slot, item, stackable)`.
    fn can_drag_into(&self, slot: Option<usize>, item: Option<&ItemStack>, stackable: bool) -> bool {
        let s = slot.and_then(|i| self.get(i));
        let mut ok = s.is_none();
        if let (Some(s), Some(item)) = (s, item) {
            if item.id == s.id && item.metadata == s.metadata && matches_nbt(s, item) {
                let extra = if stackable { 0 } else { item.size };
                ok |= s.size + extra <= item.max_size();
            }
        }
        ok
    }

    fn drop_dragging(&mut self) {
        self.menu.drag_stage = 0;
        self.menu.drag_slots.clear();
    }

    /// `this.slots.get(id)`: an index outside the menu's slots throws in Java (`IndexOutOfBoundsException`; a packet handler's
    /// exception kicks the player with "Internal server error", a client's closes the game).
    fn slot_at(&self, id: i32) -> usize {
        let n = self.menu.slots();
        if id < 0 || id as usize >= n {
            panic!("Index {id} out of bounds for length {n}");
        }
        id as usize
    }

    /// `InventoryMenu.onClickSlot(id, clickData, action, player)`: what the click picked (compared with the client's).
    pub fn click(&mut self, id: i32, click_data: i32, action: i32) -> Option<ItemStack> {
        // the grid shift-click is a shift-click (mode 1) whose grid part is `craft`; the button is then the vanilla one
        // (a server answers it only while its `craft-shift-into-grid` is on, else the button is nothing, as in 1.6.4; the client's menu has no world)
        let craft = action == 1 && click_data == CRAFT_SHIFT_BUTTON && self.world.as_ref().is_none_or(|w| w.craft_shift_grid);
        let click_data = if craft { 0 } else { click_data };
        let mut picked: Option<ItemStack> = None;
        if action == 5 {
            let before = self.menu.drag_stage;
            self.menu.drag_stage = click_data & 3;
            if (before != 1 || self.menu.drag_stage != 2) && before != self.menu.drag_stage || self.inv.cursor.is_none() {
                self.drop_dragging();
            } else if self.menu.drag_stage == 0 {
                self.menu.drag_mode = click_data >> 2 & 3;
                if self.menu.drag_mode == 0 || self.menu.drag_mode == 1 {
                    self.menu.drag_stage = 1;
                    self.menu.drag_slots.clear();
                } else {
                    self.drop_dragging();
                }
            } else if self.menu.drag_stage == 1 {
                let slot = self.slot_at(id);
                let cur = self.inv.cursor.clone().unwrap();
                if self.can_drag_into(Some(slot), Some(&cur), true)
                    && self.allowed(slot, &cur)
                    && cur.size > self.menu.drag_slots.len() as i32
                    && !self.menu.drag_slots.contains(&slot)
                {
                    self.menu.drag_slots.push(slot);
                }
            } else if self.menu.drag_stage == 2 {
                // (the original sets the slots in the iteration order of a HashSet of InventorySlot objects - identity hashes. Each slot
                // gets its own copy of the stack and the cursor is only replaced after the loop, so the order cannot show: the
                // enchanting table's slot, the one slot with a side effect, is a single draw of the menu's Random whatever the order)
                if !self.menu.drag_slots.is_empty() {
                    let base = self.inv.cursor.clone().unwrap();
                    let mut left = base.size;
                    let slots = self.menu.drag_slots.clone();
                    for s in slots {
                        let cur = self.inv.cursor.clone().unwrap();
                        if self.can_drag_into(Some(s), Some(&cur), true) && self.allowed(s, &cur) && cur.size >= self.menu.drag_slots.len() as i32 {
                            let mut put = copy(&base);
                            let had = self.get(s).map_or(0, |x| x.size);
                            // updateClickDragStackSize
                            match self.menu.drag_mode {
                                0 => put.size = (put.size as f32 / self.menu.drag_slots.len() as f32).floor() as i32,
                                1 => put.size = 1,
                                _ => {}
                            }
                            put.size += had;
                            if put.size > put.max_size() {
                                put.size = put.max_size();
                            }
                            if put.size > self.max_stack(s) {
                                put.size = self.max_stack(s);
                            }
                            left -= put.size - had;
                            self.set(s, Some(put));
                        }
                    }
                    let mut rest = base;
                    rest.size = left;
                    self.inv.cursor = if rest.size <= 0 { None } else { Some(rest) };
                }
                self.drop_dragging();
            } else {
                self.drop_dragging();
            }
        } else if self.menu.drag_stage != 0 {
            self.drop_dragging();
        } else if (action == 0 || action == 1) && (click_data == 0 || click_data == 1) {
            if id == -999 {
                if let Some(c) = self.inv.cursor.as_mut() {
                    if click_data == 0 {
                        let all = self.inv.cursor.take().unwrap();
                        self.events.push(MenuEvent::Drop(all));
                    } else {
                        let one = split(c, 1);
                        self.events.push(MenuEvent::Drop(one));
                        if self.inv.cursor.as_ref().unwrap().size == 0 {
                            self.inv.cursor = None;
                        }
                    }
                }
            } else if action == 1 {
                if id < 0 {
                    return None;
                }
                let slot = self.slot_at(id);
                if self.can_pick_up(slot) {
                    if let Some(moved) = self.quick_move(slot, craft) {
                        let mid = moved.id;
                        picked = Some(copy(&moved));
                        if self.get(slot).is_some_and(|s| s.id == mid) {
                            // clickSlot(id, clickData, true): again while the slot keeps the same item
                            self.click(id, if craft { CRAFT_SHIFT_BUTTON } else { click_data }, 1);
                        }
                    }
                }
            } else {
                if id < 0 {
                    return None;
                }
                let slot = self.slot_at(id);
                let have = self.get(slot).cloned();
                let cursor = self.inv.cursor.clone();
                if let Some(h) = &have {
                    picked = Some(copy(h));
                }
                // (the cases of a slot with an item are inside `canPickUp`)
                let pickable = self.can_pick_up(slot);
                match (have, cursor) {
                    (None, Some(cur)) => {
                        if self.allowed(slot, &cur) {
                            let mut n = if click_data == 0 { cur.size } else { 1 };
                            if n > self.max_stack(slot) {
                                n = self.max_stack(slot);
                            }
                            if cur.size >= n {
                                let part = split(self.inv.cursor.as_mut().unwrap(), n);
                                self.set(slot, Some(part));
                            }
                            if self.inv.cursor.as_ref().unwrap().size == 0 {
                                self.inv.cursor = None;
                            }
                        }
                    }
                    (None, None) => {}
                    (Some(_), _) if !pickable => {}
                    (Some(h), None) => {
                        let n = if click_data == 0 { h.size } else { (h.size + 1) / 2 };
                        let whole = self.is_result(slot) || h.size <= n;
                        let taken = self.remove(slot, n);
                        self.inv.cursor = taken;
                        // `if (slotStack.size == 0) slot.setItem(null)`: a split left the rest behind
                        let _ = whole;
                        let item = self.inv.cursor.clone().unwrap_or_else(|| h.clone());
                        if let Some(m) = self.on_item_removed(slot, &item) {
                            if let Some(c) = self.inv.cursor.as_mut() {
                                c.metadata = m;
                            }
                        }
                    }
                    (Some(h), Some(cur)) => {
                        if self.allowed(slot, &cur) {
                            if h.id == cur.id && h.metadata == cur.metadata && matches_nbt(&h, &cur) {
                                let mut n = if click_data == 0 { cur.size } else { 1 };
                                if n > self.max_stack(slot) - h.size {
                                    n = self.max_stack(slot) - h.size;
                                }
                                if n > cur.max_size() - h.size {
                                    n = cur.max_size() - h.size;
                                }
                                split(self.inv.cursor.as_mut().unwrap(), n);
                                if self.inv.cursor.as_ref().unwrap().size == 0 {
                                    self.inv.cursor = None;
                                }
                                // the slot's stack grows in place (no setItem: the result is not refreshed)
                                self.get_mut(slot).unwrap().size += n;
                            } else if cur.size <= self.max_stack(slot) {
                                // swap (setItem: a grid slot refreshes the result)
                                self.set(slot, Some(cur));
                                self.inv.cursor = Some(h);
                            }
                        } else if h.id == cur.id
                            && cur.max_size() > 1
                            && (!props(h.id).has_custom_data || h.metadata == cur.metadata)
                            && matches_nbt(&h, &cur)
                        {
                            let n = h.size;
                            if n > 0 && n + cur.size <= cur.max_size() {
                                self.inv.cursor.as_mut().unwrap().size += n;
                                let rest = self.remove(slot, n);
                                if rest.is_some_and(|r| r.size == 0) {
                                    self.set(slot, None);
                                }
                                let item = self.inv.cursor.clone().unwrap_or_else(|| h.clone());
                                if let Some(m) = self.on_item_removed(slot, &item) {
                                    if let Some(c) = self.inv.cursor.as_mut() {
                                        c.metadata = m;
                                    }
                                }
                            }
                        }
                    }
                }
                self.mark_dirty_slot(slot);
            }
        } else if action == 2 && (0..9).contains(&click_data) {
            let slot = self.slot_at(id);
            if !self.can_pick_up(slot) {
                return picked;
            }
            let hot = click_data as usize;
            let hot_item = self.inv.items[hot].clone();
            // `slot.inventory == playerInventory`: the main slots and the hotbar, and the armour slots of the player's menu (they are
            // slots of the player's inventory); not the result, the grid or a container's
            let in_inv = slot >= self.menu.main_start() || (self.menu.kind == MenuKind::Player && (5..9).contains(&slot));
            let mut fits = hot_item.is_none() || in_inv && hot_item.as_ref().is_some_and(|h| self.allowed(slot, h));
            let mut empty = -1;
            if !fits {
                empty = self.inv.empty_slot();
                fits |= empty > -1;
            }
            if self.get(slot).is_some() && fits {
                let st = self.get(slot).cloned().unwrap();
                self.inv.items[hot] = Some(copy(&st));
                let allowed_hot = hot_item.as_ref().is_some_and(|h| self.allowed(slot, h));
                if let Some(mut h) = hot_item.clone().filter(|_| !in_inv || !allowed_hot) {
                    if empty > -1 {
                        self.inv.add_item(&mut h, self.creative);
                        self.remove(slot, st.size);
                        self.set(slot, None);
                        self.on_item_removed(slot, &st);
                    }
                } else {
                    self.remove(slot, st.size);
                    self.set(slot, hot_item);
                    self.on_item_removed(slot, &st);
                }
            } else if self.get(slot).is_none() && hot_item.as_ref().is_some_and(|h| self.allowed(slot, h)) {
                self.inv.items[hot] = None;
                self.set(slot, hot_item);
            }
        } else if action == 3 && self.creative && self.inv.cursor.is_none() && id >= 0 {
            let slot = self.slot_at(id);
            if let Some(s) = self.get(slot) {
                let mut c = copy(s);
                c.size = c.max_size();
                self.inv.cursor = Some(c);
            }
        } else if action == 4 && self.inv.cursor.is_none() && id >= 0 {
            let slot = self.slot_at(id);
            if let Some(s) = self.get(slot).cloned().filter(|_| self.can_pick_up(slot)) {
                let n = if click_data == 0 { 1 } else { s.size };
                let mut taken = self.remove(slot, n);
                let m = self.on_item_removed(slot, taken.as_ref().unwrap_or(&s));
                if let (Some(m), Some(t)) = (m, taken.as_mut()) {
                    t.metadata = m;
                }
                if let Some(t) = taken {
                    self.events.push(MenuEvent::Drop(t));
                }
            }
        } else if action == 6 && id >= 0 {
            let slot = self.slot_at(id);
            let has_cursor = self.inv.cursor.is_some();
            if has_cursor && (self.get(slot).is_none() || !self.can_pick_up(slot)) {
                let (start, step) = if click_data == 0 { (0isize, 1isize) } else { (self.menu.slots() as isize - 1, -1) };
                for pass in 0..2 {
                    let mut i = start;
                    while i >= 0 && (i as usize) < self.menu.slots() && {
                        let c = self.inv.cursor.as_ref().unwrap();
                        c.size < c.max_size()
                    } {
                        let s = i as usize;
                        let cur = self.inv.cursor.clone().unwrap();
                        let ok = self.get(s).is_some()
                            && self.can_drag_into(Some(s), Some(&cur), true)
                            && !self.is_result(s)
                            && !self.is_cutter_result(s)
                            && !self.collect_skips_whole_result(s)
                            && self.can_pick_up(s)
                            && (pass != 0 || self.get(s).unwrap().size != self.get(s).unwrap().max_size());
                        if ok {
                            let n = (cur.max_size() - cur.size).min(self.get(s).unwrap().size);
                            let taken = self.remove(s, n).unwrap();
                            self.inv.cursor.as_mut().unwrap().size += n;
                            if taken.size <= 0 {
                                self.set(s, None);
                            }
                            self.on_item_removed(s, &taken);
                        }
                        i += step;
                    }
                }
            }
            self.events.push(MenuEvent::UpdateListeners);
        }
        picked
    }

    /// `PlayerMenu.close(player)`: the cursor and the grid are dropped, the result cleared.
    pub fn close(&mut self) {
        if let Some(c) = self.inv.cursor.take() {
            self.events.push(MenuEvent::Drop(c));
        }
        if let MenuKind::Trade(ctx) = &self.menu.kind {
            // TraderMenu.close: the villager forgets its customer, then both payments are dropped (removeItemQuietly)
            let villager = ctx.villager;
            self.events.push(MenuEvent::TradeClosed { villager });
            for i in 0..2 {
                if let Some(s) = self.menu.grid[i].take() {
                    self.events.push(MenuEvent::Drop(s));
                }
            }
            return;
        }
        if let MenuKind::Stonecutter(..) = self.menu.kind {
            // StonecutterMenu.removed: the input is given back (dropped after the cursor); the result is not an item of its own
            if let Some(s) = self.menu.grid[0].take() {
                self.events.push(MenuEvent::Drop(s));
            }
            self.menu.grid[1] = None;
            self.menu.cutter = CutterState::default();
            return;
        }
        if let MenuKind::Easel(..) = self.menu.kind {
            // CUSTOM-ART: the canvas, the dye and a written painting are given back (dropped after the cursor, as a crafting table's grid)
            for i in 0..3 {
                if let Some(s) = self.menu.grid[i].take() {
                    self.events.push(MenuEvent::Drop(s));
                }
            }
            return;
        }
        if let MenuKind::DiscLathe(..) = self.menu.kind {
            // CUSTOM-ART: the disc to write on and a written one are given back (dropped after the cursor, as a crafting table's grid)
            for i in 0..2 {
                if let Some(s) = self.menu.grid[i].take() {
                    self.events.push(MenuEvent::Drop(s));
                }
            }
            return;
        }
        if let MenuKind::Anvil(..) = self.menu.kind {
            // AnvilMenu.close: both inputs are dropped (removeItemQuietly), after the cursor
            for i in 0..2 {
                if let Some(s) = self.menu.grid[i].take() {
                    self.events.push(MenuEvent::Drop(s));
                }
            }
            self.menu.grid[2] = None;
            return;
        }
        // (EnchantingTableMenu.close: removeItemQuietly(0), dropped after the cursor)
        let grid = if self.menu.has_result() || matches!(self.menu.kind, MenuKind::Enchant(..)) { self.menu.grid.len() } else { 0 };
        for i in 0..grid {
            if let Some(s) = self.menu.grid[i].take() {
                self.events.push(MenuEvent::Drop(s));
            }
        }
        // (the rework's lapis slot is dropped like the item slot, after it)
        if let Some(s) = self.menu.lapis.take() {
            self.events.push(MenuEvent::Drop(s));
        }
        self.menu.result = None;
    }
}

/// The storage of menu slot `slot` of a player (a client that is told a slot's stack by the server stores it here:
/// `Menu.setItem(slot, stack)`); None past the menu's slots.
pub fn slot_of_mut<'a>(inv: &'a mut PlayerInventory, menu: &'a mut PlayerMenu, slot: usize) -> Option<&'a mut Option<ItemStack>> {
    let g = menu.grid.len();
    let m = menu.main_start();
    let base = menu.container_base();
    if slot >= menu.slots() {
        None
    } else if slot == 0 && menu.has_result() {
        Some(&mut menu.result)
    } else if slot < base + g {
        Some(&mut menu.grid[slot - base])
    } else if slot < m {
        Some(&mut inv.armor[3 - (slot - 5)])
    } else if slot < m + 27 {
        Some(&mut inv.items[slot - m + 9])
    } else if slot < m + 36 {
        Some(&mut inv.items[slot - m - 27])
    } else {
        Some(&mut menu.lapis)
    }
}

/// The stack in menu slot `slot` of a player (for the menu's listener).
pub fn slot_of<'a>(inv: &'a PlayerInventory, menu: &'a PlayerMenu, slot: usize) -> Option<&'a ItemStack> {
    if let Some((s, st)) = &menu.moving {
        if *s == slot {
            return Some(st);
        }
    }
    let g = menu.grid.len();
    let m = menu.main_start();
    if slot >= menu.slots() {
        None
    } else if slot == 0 && menu.has_result() {
        menu.result.as_ref()
    } else if slot < menu.container_base() + g {
        menu.grid[slot - menu.container_base()].as_ref()
    } else if slot < m {
        inv.armor[3 - (slot - 5)].as_ref()
    } else if slot < m + 27 {
        inv.items[slot - m + 9].as_ref()
    } else if slot < m + 36 {
        inv.items[slot - m - 27].as_ref()
    } else {
        menu.lapis.as_ref()
    }
}

#[cfg(test)]
mod vox_trade_fill_tests {
    use super::*;
    use crate::village::TradeOffer;

    fn run<R>(inv: &mut PlayerInventory, menu: &mut PlayerMenu, f: impl FnOnce(&mut Menu) -> R) -> R {
        let mut m = Menu { inv, menu, creative: false, events: Vec::new(), world: None };
        f(&mut m)
    }

    fn trader(offers: Vec<TradeOffer>) -> PlayerMenu {
        PlayerMenu::new(MenuKind::Trade(TradeCtx { villager: 1, offers, offer_index: 0, current: None }))
    }

    fn emerald(n: i32) -> ItemStack {
        ItemStack::new(388, n, 0)
    }

    /// The 1.14 click-to-fill: the payment comes out of the inventory (a stack of 5 emeralds and a stack of 2) into the payment slot, and the offer's result shows.
    #[test]
    fn the_payment_moves_from_the_inventory_into_the_slots() {
        let mut inv = PlayerInventory::default();
        inv.items[0] = Some(emerald(2));
        inv.items[4] = Some(emerald(5));
        inv.items[5] = Some(ItemStack::new(265, 3, 0));
        let mut menu = trader(vec![TradeOffer::new(emerald(6), Some(ItemStack::new(265, 1, 0)), ItemStack::new(276, 1, 0))]);
        let found = run(&mut inv, &mut menu, |m| m.trade_fill(0));
        assert!(found);
        assert_eq!(menu.grid[0].as_ref().map(|s| (s.id, s.size)), Some((388, 6)));
        assert_eq!(menu.grid[1].as_ref().map(|s| (s.id, s.size)), Some((265, 1)));
        assert_eq!(menu.grid[2].as_ref().map(|s| s.id), Some(276), "the result shows");
        let left: i32 = inv.items.iter().flatten().filter(|s| s.id == 388).map(|s| s.size).sum();
        assert_eq!(left, 1, "7 emeralds, 6 moved");
        assert_eq!(inv.items[5].as_ref().map(|s| s.size), Some(2));
    }

    /// A second fill for another offer first puts the payments back; what the player lacks is moved as far as it goes (and the offer then has no result).
    #[test]
    fn a_new_fill_returns_the_old_payment_and_a_short_one_does_not_trade() {
        let mut inv = PlayerInventory::default();
        inv.items[0] = Some(emerald(4));
        let mut menu = trader(vec![TradeOffer::new(emerald(2), None, ItemStack::new(297, 1, 0)), TradeOffer::new(emerald(9), None, ItemStack::new(276, 1, 0))]);
        assert!(run(&mut inv, &mut menu, |m| m.trade_fill(0)));
        assert_eq!(menu.grid[0].as_ref().map(|s| s.size), Some(2));
        let found = run(&mut inv, &mut menu, |m| m.trade_fill(1));
        assert!(!found, "only 4 of 9");
        assert_eq!(menu.grid[0].as_ref().map(|s| s.size), Some(4));
        assert!(menu.grid[2].is_none());
        let total: i32 = inv.items.iter().flatten().map(|s| s.size).sum::<i32>() + menu.grid[0].as_ref().map_or(0, |s| s.size);
        assert_eq!(total, 4, "nothing was lost or made");
    }

    /// An offer that does not exist, an empty inventory and a menu that is not a trader's change nothing and do not panic.
    #[test]
    fn nonsense_picks_are_harmless() {
        let mut inv = PlayerInventory::default();
        let mut menu = trader(vec![TradeOffer::new(emerald(1), None, ItemStack::new(1, 1, 0))]);
        assert!(!run(&mut inv, &mut menu, |m| m.trade_fill(5)));
        assert!(!run(&mut inv, &mut menu, |m| m.trade_fill(0)), "no emeralds at all");
        assert!(menu.grid[0].is_none() && menu.grid[2].is_none());
        let mut plain = PlayerMenu::new(MenuKind::Player);
        assert!(!run(&mut inv, &mut plain, |m| m.trade_fill(0)));
    }
}
