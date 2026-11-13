//! `FakeVanillaServer` (EXT-SORT-3, design 14.3): the server side of the window protocol of the original server, as far as the executor can
//! tell. It holds its own copy of the window (`mc_core::menu::Menu::click`, the code that decides every click) and does what
//! `handleInventoryMenuClickSlot` / `handleInventoryMenuConfirm` / `onMenuChanged` do:
//!
//! * a click counts only when its window is the open one and the menu is synced; otherwise it is **ignored with no answer**;
//! * the click is run even when it is refused; a result equal to the client's prediction is answered with 106 accepted (and **no 103 echo**
//!   to the clicker: `useItemCooldown`), anything else is remembered in `transactions`, answered with 106 refused, the player is unsynced
//!   and sent the whole window (104) and the cursor (103 -1 -1);
//! * the client's 106 `(window, id)` for the remembered id synchronises again.
//!
//! The transport has a latency of N ticks in each direction. The tests drive the clock with [`Rig::step`].

use super::trigger::same_option;
use crate::player::{NetOut, OpenContainer, SandboxPlayer};
use mc_core::inv_sort::assist;
use mc_core::inventory::PlayerInventory;
use mc_core::item::ItemStack;
use mc_core::menu::{slot_of, slot_of_mut, Menu, MenuKind, PlayerMenu};
use std::collections::{HashMap, VecDeque};

/// What the server sends the client.
#[derive(Clone, Debug)]
pub enum ToClient {
    Confirm { window: i32, id: i16, accepted: bool },
    Slot { window: i32, slot: i32, item: Option<ItemStack> },
    Items { window: i32, items: Vec<Option<ItemStack>> },
    Close,
    /// `MCRS|Sort` (EXT-SORT-8): Done or Refused of an Apply.
    Sort(mc_net::sort_channel::ToClient),
}

/// `(slot, click_data, action, the client's prediction, the server's result)` of a refused click.
pub type RefusedClick = (i32, i32, i32, Option<ItemStack>, Option<ItemStack>);

pub struct FakeVanillaServer {
    pub inv: PlayerInventory,
    pub menu: PlayerMenu,
    /// The window the player has open (0: the player's own menu).
    pub window: i32,
    pub synced: bool,
    pub transactions: HashMap<i32, i16>,
    pub creative: bool,
    pub latency: u64,
    pub now: u64,
    to_server: VecDeque<(u64, NetOut)>,
    to_client: VecDeque<(u64, ToClient)>,
    /// Every packet that arrived, in order (the tests read the order of the close packet).
    pub received: Vec<NetOut>,
    pub refusals: u32,
    pub ignored: u32,
    pub accepted: u32,
    /// Answers nothing from now on (a plugin that swallows clicks).
    pub mute: bool,
    /// Refuses every click (to use up the re-plans).
    pub always_refuse: bool,
    /// The creative packets (107) that arrived.
    pub creative_slots: Vec<(i32, Option<ItemStack>)>,
    /// The 103s of changes a hopper made that the window's listener has not sent yet (`foreign_set_late`).
    late: Vec<usize>,
    /// The refused clicks as `(slot, click_data, action, the client's prediction, the server's result)` (the tests read them).
    pub refused_clicks: Vec<RefusedClick>,
    /// A Rust server with `sort-assist` on: it answers `MCRS|Sort` Applys (a vanilla one ignores the channel).
    pub assist: bool,
    /// Refuses every Apply with this reason.
    pub apply_refuse: Option<assist::Reason>,
    /// Applys that were carried out / refused.
    pub applied: u32,
    pub apply_refused: u32,
    /// Slot packets (103) of an Apply's result go out one tick late, after Done is not possible: they are sent before it, as the server does.
    pub applys_seen: Vec<mc_net::sort_channel::Apply>,
}

impl FakeVanillaServer {
    /// A server with the player's state as the client has it now.
    pub fn new(p: &SandboxPlayer, latency: u64) -> FakeVanillaServer {
        let (menu, window) = match p.open.as_ref() {
            Some(o) => (o.menu.clone(), o.network_id),
            None => (p.menu.clone(), 0),
        };
        let mut menu = menu;
        menu.client = false;
        FakeVanillaServer {
            inv: p.inv.clone(),
            menu,
            window,
            synced: true,
            transactions: HashMap::new(),
            creative: p.creative,
            latency,
            now: 0,
            to_server: VecDeque::new(),
            to_client: VecDeque::new(),
            received: Vec::new(),
            refusals: 0,
            ignored: 0,
            accepted: 0,
            mute: false,
            always_refuse: false,
            creative_slots: Vec::new(),
            late: Vec::new(),
            refused_clicks: Vec::new(),
            assist: false,
            apply_refuse: None,
            applied: 0,
            apply_refused: 0,
            applys_seen: Vec::new(),
        }
    }

    /// The client's packets of this tick go on the wire.
    pub fn send(&mut self, outs: Vec<NetOut>) {
        for o in outs {
            self.to_server.push_back((self.now + self.latency, o));
        }
    }

    /// The client's answer to a refusal (106 accepted for the same id).
    pub fn send_confirm(&mut self, window: i32, id: i16) {
        self.to_server.push_back((self.now + self.latency, NetOut::Payload { channel: "confirm", data: [window.to_be_bytes().as_slice(), &id.to_be_bytes()].concat() }));
    }

    fn reply(&mut self, m: ToClient) {
        self.to_client.push_back((self.now + self.latency, m));
    }

    /// The server's tick: the packets that have arrived are handled in order, then the listener of the window sends what changed (the hoppers' changes).
    pub fn process(&mut self) {
        self.handle_packets();
        for slot in std::mem::take(&mut self.late) {
            // (the listener sends the slot's contents NOW, which may include what a refused click did in between)
            let window = self.window;
            let item = slot_of(&self.inv, &self.menu, slot).cloned();
            self.reply(ToClient::Slot { window, slot: slot as i32, item });
        }
    }

    fn handle_packets(&mut self) {
        while self.to_server.front().is_some_and(|(due, _)| *due <= self.now) {
            let (_, o) = self.to_server.pop_front().unwrap();
            self.received.push(o.clone());
            if self.mute {
                continue;
            }
            match o {
                NetOut::Click { window, slot, click_data, action, item, id } => self.click(window, slot, click_data, action, item, id),
                NetOut::Close(w) => {
                    if w == self.window {
                        // doCloseMenu: the cursor is dropped (here: gone), the window is the player's own again
                        self.inv.cursor = None;
                    }
                }
                NetOut::Creative { slot, item } => {
                    self.creative_slots.push((slot, item.clone()));
                    if (0..45).contains(&slot) {
                        if let Some(dst) = slot_of_mut(&mut self.inv, &mut self.menu, slot as usize) {
                            *dst = item;
                        }
                    }
                }
                NetOut::Payload { channel: "MCRS|Sort", data } if self.assist => {
                    if let Ok(a) = mc_net::sort_channel::decode_apply(&data) {
                        self.apply(a);
                    }
                }
                NetOut::Payload { channel: "confirm", data } => {
                    let w = i32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                    let id = i16::from_be_bytes([data[4], data[5]]);
                    if self.transactions.get(&w) == Some(&id) {
                        self.synced = true;
                    }
                }
                _ => {}
            }
        }
    }

    /// `sort_net`'s checks and effect, on the fake's window.
    fn apply(&mut self, a: mc_net::sort_channel::Apply) {
        self.applys_seen.push(a.clone());
        let result = match self.apply_refuse {
            Some(r) => Err(r),
            None => self.try_apply(&a),
        };
        match result {
            Ok(changed) => {
                self.applied += 1;
                let window = self.window;
                for slot in changed {
                    let item = slot_of(&self.inv, &self.menu, slot).cloned();
                    self.reply(ToClient::Slot { window, slot: slot as i32, item });
                }
                self.reply(ToClient::Sort(mc_net::sort_channel::ToClient::Done { txn: a.txn }));
            }
            Err(reason) => {
                self.apply_refused += 1;
                self.reply(ToClient::Sort(mc_net::sort_channel::ToClient::Refused { txn: a.txn, reason: reason as u8 }));
            }
        }
    }

    fn try_apply(&mut self, a: &mc_net::sort_channel::Apply) -> Result<Vec<usize>, assist::Reason> {
        use assist::Reason;
        if i32::from(a.window) != self.window {
            return Err(Reason::Stale);
        }
        if !self.synced {
            return Err(Reason::Unsynced);
        }
        if self.inv.cursor.as_ref().is_some_and(|c| c.size > 0) {
            return Err(Reason::Unsynced);
        }
        let allowed: std::collections::HashSet<usize> = assist::allowed_slots(&self.menu).into_iter().collect();
        let mut seen = std::collections::HashSet::new();
        if a.slots.iter().any(|&s| !allowed.contains(&(s as usize)) || !seen.insert(s)) {
            return Err(Reason::NotAllowed);
        }
        let before: Vec<Option<ItemStack>> = a.slots.iter().map(|&s| self.slot(s as usize)).collect();
        if assist::section_hash(&a.slots, &before) != a.before {
            return Err(Reason::Stale);
        }
        let after = assist::result_of(&before, &a.entries)?;
        let mut changed = Vec::new();
        for ((&s, b), st) in a.slots.iter().zip(&before).zip(after) {
            if !same_option(b.as_ref(), st.as_ref()) {
                changed.push(s as usize);
            }
            let mut m = Menu { inv: &mut self.inv, menu: &mut self.menu, creative: self.creative, events: Vec::new(), world: None };
            m.set_item(s as usize, st);
        }
        Ok(changed)
    }

    fn click(&mut self, window: i32, slot: i32, click_data: i32, action: i32, item: Option<ItemStack>, id: i16) {
        if window != self.window || !self.synced {
            self.ignored += 1;
            return;
        }
        let result = {
            let mut m = Menu { inv: &mut self.inv, menu: &mut self.menu, creative: self.creative, events: Vec::new(), world: None };
            m.click(slot, click_data, action)
        };
        if !self.always_refuse && same_option(item.as_ref(), result.as_ref()) {
            self.accepted += 1;
            self.reply(ToClient::Confirm { window, id, accepted: true });
        } else {
            self.refusals += 1;
            self.refused_clicks.push((slot, click_data, action, item.clone(), result.clone()));
            self.transactions.insert(window, id);
            self.synced = false;
            self.reply(ToClient::Confirm { window, id, accepted: false });
            self.send_window(window);
        }
    }

    /// `onMenuChanged`: every slot of the window, then the cursor.
    pub fn send_window(&mut self, window: i32) {
        let items: Vec<Option<ItemStack>> = (0..self.menu.slots()).map(|i| slot_of(&self.inv, &self.menu, i).cloned()).collect();
        self.reply(ToClient::Items { window, items });
        let cursor = self.inv.cursor.clone();
        self.reply(ToClient::Slot { window: -1, slot: -1, item: cursor });
    }

    /// Somebody else changes a slot of the player's window (a hopper, another player): the server's state and a 103 to the client.
    pub fn foreign_set(&mut self, slot: usize, item: Option<ItemStack>) {
        if let Some(dst) = slot_of_mut(&mut self.inv, &mut self.menu, slot) {
            *dst = item.clone();
        }
        let window = self.window;
        self.reply(ToClient::Slot { window, slot: slot as i32, item });
    }

    /// A hopper changes a slot of the player's window the way the original server does it: `World.updateEntities` runs the players (their window
    /// listeners send what changed) BEFORE the tile entities, so the change is in the window now but its 103 goes out only with the next tick's
    /// `detectAndSendChanges`, after the network tick that may refuse a click on the slot (106 and 104 first, the 103 later).
    pub fn foreign_set_late(&mut self, slot: usize, item: Option<ItemStack>) {
        if let Some(dst) = slot_of_mut(&mut self.inv, &mut self.menu, slot) {
            *dst = item;
        }
        self.late.push(slot);
    }

    /// The server closes the window (101).
    pub fn close_window(&mut self) {
        self.inv.cursor = None;
        self.reply(ToClient::Close);
    }

    /// The messages that reach the client this tick.
    pub fn deliver(&mut self) -> Vec<ToClient> {
        let mut out = Vec::new();
        while self.to_client.front().is_some_and(|(due, _)| *due <= self.now) {
            out.push(self.to_client.pop_front().unwrap().1);
        }
        out
    }

    pub fn slot(&self, i: usize) -> Option<ItemStack> {
        slot_of(&self.inv, &self.menu, i).cloned().filter(|s| s.size > 0)
    }
}

/// A chest window of `slots` slots (27 or 54) opened by the server as window `id`.
pub fn chest_player(slots: usize, id: i32) -> SandboxPlayer {
    let mut p = SandboxPlayer::new();
    p.net = true;
    p.creative = false;
    p.inv = PlayerInventory::default();
    let chest = MenuKind::Chest(mc_core::world::chests::ChestInventory {
        parts: vec![(0, 0, 0); slots.div_ceil(27)],
        name: if slots == 27 { "container.chest" } else { "container.chestDouble" },
        size: slots,
    });
    let mut o = OpenContainer::new(chest, "container.chest");
    o.network_id = id;
    o.menu.client = true;
    p.open = Some(o);
    p
}
