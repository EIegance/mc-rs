//! CUSTOM-ART paintings on the server (`docs/extensions/custom-art/PLAN.md` slices A3 / A4; extension `ca-enabled`, default on; not vanilla): the Easel's
//! window and its write. The Custom Painting entity itself (placement, drop, save) lives in `mc_core`, its spawn message in the tracker.
//!
//! - **Easel** (window type 13, `MenuKind::Easel`): a right-click opens it ([`Net::open_easel`]): a vanilla Painting in slot 0, dye in slot 1, the written
//!   Custom Painting comes out of slot 2. The client downsamples the player's picture to the chosen size, uploads the PNG over `MCRS|Art` (A2, `Begin.window` 13)
//!   and, once it is stored, sends `WritePainting`: [`Net::easel_write`] checks that the player's open window is that easel, that the hash is a stored, live painting
//!   of exactly that size, then one Painting and [`custom_art::dye_cost`] dye are used up (a creative player pays nothing) and the Custom Painting (title, author =
//!   the player, size, hash) is put in the output, sent like any slot change.
//!
//! **Off** (`ca-enabled=false`: no store): nothing is written.

use crate::handler::with_player;
use crate::Net;
use mc_core::custom_art::{self, tag::PaintingTag};
use mc_core::menu::{MenuKind, PlayerMenu};
use mc_core::world::World;
use mc_net::art_channel::{self as ch, Code, Hash, Meta, ToClient};
use mc_net::packets::OpenInventoryMenu;

impl Net {
    fn easel_send(&mut self, idx: usize, msg: &ToClient) {
        let data = msg.encode().expect("an art message encodes");
        let tick = self.ticks;
        self.send(idx, tick, &mc_net::packets::CustomPayload { channel: mc_net::JString::from(ch::CHANNEL), size: data.len() as i32, data: Some(data) });
    }

    /// The Easel's use (`BlockUse::OpenEasel`): `OpenInventoryMenu` (type 13, "Easel", 3 slots), the menu (its slots live in the menu itself), its listener.
    pub fn open_easel(&mut self, world: &mut World, idx: usize, pos: (i32, i32, i32)) {
        // (FALLBACKS F3: a client that lacks the window is not sent it: the use does nothing for it)
        if !mc_core::fallback::window_allowed(custom_art::WINDOW_EASEL, self.players[idx].fb_level) {
            return;
        }
        self.rescue_replaced_menu(world, idx);
        let tick = self.ticks;
        let sp = &mut self.players[idx];
        sp.menu_counter = sp.menu_counter % 100 + 1;
        let id = sp.menu_counter;
        self.send(idx, tick, &OpenInventoryMenu { menuId: id, type_: custom_art::WINDOW_EASEL as i32, displayName: mc_net::JString::from("Easel"), size: 3, hasCustomName: true, ownerId: 0 });
        let eid = self.players[idx].eid;
        with_player(world, eid, |_w, p| {
            p.open_menu = Some(PlayerMenu::new(MenuKind::Easel(pos.0, pos.1, pos.2)));
        });
        let sp = &mut self.players[idx];
        if sp.open_id == 0 {
            sp.own_synced = sp.menu_synced;
        }
        sp.menu_synced = true;
        sp.open_id = id;
        sp.open_tracked = vec![None; 39];
        self.send_menu_contents(world, idx);
        self.menu_update_listeners(world, idx);
    }

    /// `WritePainting` from player `idx`: the Easel of its open window `window` writes the stored painting `hash` of `size` blocks. Refused (a `Result` with the
    /// reason, nothing changed) unless the window is that easel, the hash is a live painting of exactly that size in the store, the size is allowed, the materials
    /// are in (creative: none needed) and the output is empty.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn easel_write(&mut self, world: &mut World, idx: usize, window: u8, hash: Hash, size: (u8, u8), clear: bool, title: &str) {
        let conn = self.players[idx].conn;
        if !self.art.enabled() || !self.art.is_registered(conn) {
            return;
        }
        let refuse = |n: &mut Net, code: Code| n.easel_send(idx, &ToClient::Result { hash, code, offset: 0 });
        if self.players[idx].open_id != window as i32 {
            return refuse(self, Code::Invalid);
        }
        let Some((meta, state, row_title)) = self.art.store().and_then(|s| s.row(&crate::art_store::key(&hash))).map(|r| (r.meta, r.state, r.title.clone())) else {
            return refuse(self, Code::Invalid);
        };
        // (ART-MANAGE: only a file the writer owns or co-owns, or an operator's: a modified client could name any hash it saw)
        let (name, op) = (self.players[idx].name.clone(), self.is_op(&self.players[idx].name));
        if !self.art.may_write(&crate::art_store::key(&hash), &name, op) {
            return refuse(self, Code::NotAllowed);
        }
        let (w, h) = match (meta, state) {
            (Meta::Painting { w, h, .. }, crate::art_store::State::Live) => (w, h),
            (Meta::Painting { .. }, crate::art_store::State::Pending) => return refuse(self, Code::Pending),
            (Meta::Painting { .. }, crate::art_store::State::Removed) => return refuse(self, Code::NotAllowed),
            _ => return refuse(self, Code::Invalid),
        };
        if (w, h) != size || !custom_art::size_allowed(w as i32, h as i32) {
            return refuse(self, Code::Invalid);
        }
        let title = custom_art::tag::clean_text(title);
        let title = if title.is_empty() { row_title } else { title };
        let tag = PaintingTag { hash: ch::hex(&hash), w: w as i32, h: h as i32, title, author: self.players[idx].name.clone(), clear };
        let eid = self.players[idx].eid;
        let written = with_player(world, eid, |_w, p| {
            let creative = p.abilities.creative_mode;
            match p.open_menu.as_mut() {
                Some(m) if matches!(m.kind, MenuKind::Easel(..)) => custom_art::easel_write(&mut m.grid, &tag, creative).is_ok(),
                _ => false,
            }
        });
        if !written {
            return refuse(self, Code::Invalid);
        }
        self.menu_update_listeners(world, idx);
    }
}
