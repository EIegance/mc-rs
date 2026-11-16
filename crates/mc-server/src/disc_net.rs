//! CUSTOM-ART discs on the server (`docs/extensions/custom-art/PLAN.md` slices A5 / A6; extension `ca-enabled`, default on; not vanilla): the Disc Lathe's
//! window and its write, and the playback of a Custom Disc in a jukebox for the players near it.
//!
//! - **Disc Lathe** (window type 14, `MenuKind::DiscLathe`): a right-click opens it ([`Net::open_disc_lathe`]). The client uploads the processed sound over
//!   `MCRS|Art` (A2) and, once it is stored, sends `WriteDisc`: [`Net::disc_lathe_write`] checks that the player's open window is that lathe, that the hash is a
//!   stored, live disc, then one disc of the input is used up and the Custom Disc (title, author = the player, seconds from the store, signal) is put in the
//!   output, sent like any slot change.
//! - **Playback**: a disc goes into a jukebox through `World::jukebox_insert` (a player's click; a dispenser can call it too), which raises world event 1005 with
//!   the item id. [`Net::disc_event`] sees every event 1005 the server sends: a Custom Disc's (id 2402) starts a [`Playing`] entry with its start tick and sends
//!   `PlayDisc` (at 0 ms) to the registered players within 64 blocks; any other 1005 at that jukebox (data 0: ejected or broken) ends it and sends `StopDisc`
//!   to everybody who was told it plays. [`Net::disc_join`] (every [`JOIN_EVERY`] ticks per player) sends `PlayDisc` with the time since the start to a player
//!   who comes within 64 blocks (walks up, joins the server, comes back from another dimension, comes back after going beyond [`LEAVE_RANGE`], where it was sent `StopDisc`): user answer 9, "joins in at the current position". An entry
//!   ends when the disc is over, or when the jukebox (in a loaded chunk) no longer holds that disc.
//!
//! **Off** (`ca-enabled=false`: no store): nothing here sends anything; a Custom Disc in a jukebox is silent, as in A1. Vanilla records are never touched.

use crate::handler::with_player;
use crate::Net;
use mc_core::block_entity::BlockEntity;
use mc_core::custom_art::{self, tag::DiscTag};
use mc_core::entity::Entity;
use mc_core::menu::{MenuKind, PlayerMenu};
use mc_core::world::World;
use mc_net::art_channel::{self as ch, Code, Hash, Meta, PlayDisc, ToClient};
use mc_net::packets::OpenInventoryMenu;
use std::collections::{BTreeMap, HashSet};

/// How often (ticks) a player is checked for discs that play near it.
pub const JOIN_EVERY: i32 = 10;
/// The range of the jukebox's sound and of world event 1005 (`sendToAllNear` 64).
pub const RANGE: f64 = 64.0;
/// A player told of a disc who goes farther than this from its jukebox is told it stopped (its client drops the stream), and told again with the current
/// position when it comes back within [`RANGE`]. The margin keeps a player at the edge from being told over and over.
pub const LEAVE_RANGE: f64 = RANGE + 16.0;
/// Ticks an entry lives past the end of its disc (the clients' decode start-up).
const GRACE_TICKS: i32 = 40;

/// A Custom Disc playing in a jukebox.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Playing {
    pub hash: Hash,
    pub title: String,
    pub seconds: u16,
    /// The server tick it started at.
    pub start_tick: i32,
    /// The connections told it plays (and not told it stopped).
    pub sent: HashSet<u32>,
}

impl Playing {
    /// The `PlayDisc` for a player arriving at `tick`.
    fn message(&self, pos: (i32, i32, i32), tick: i32) -> ToClient {
        let at_ms = (tick.saturating_sub(self.start_tick).max(0) as u32).saturating_mul(50);
        ToClient::PlayDisc(PlayDisc { x: pos.0, y: pos.1, z: pos.2, hash: self.hash, seconds: self.seconds, at_ms, title: self.title.clone() })
    }

    fn over(&self, tick: i32) -> bool {
        tick.saturating_sub(self.start_tick) > self.seconds as i32 * 20 + GRACE_TICKS
    }
}

/// The custom discs playing on this server, by (dimension, x, y, z).
#[derive(Default, Debug)]
pub struct Discs {
    pub playing: BTreeMap<(i32, i32, i32, i32), Playing>,
}

/// The Custom Disc a jukebox at x y z holds, if its chunk is loaded: `Some(None)` for a loaded jukebox without one, `None` when the chunk is not loaded.
fn jukebox_disc(world: &World, x: i32, y: i32, z: i32) -> Option<Option<DiscTag>> {
    let chunk = world.chunk(x >> 4, z >> 4)?;
    let key = mc_core::chunk::BlockPos { x: x & 15, y, z: z & 15 };
    Some(match chunk.block_entities.get(&key) {
        Some(BlockEntity::RecordPlayer(Some(stack))) => DiscTag::from_stack(stack),
        _ => None,
    })
}

fn player_pos(world: &World, eid: u64) -> Option<(f64, f64, f64)> {
    match world.entity_map.get(&eid) {
        Some(Entity::Player(p)) => Some((p.base.x, p.base.y, p.base.z)),
        _ => None,
    }
}

/// What a check of a player's place does about one disc.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscVisit {
    /// Come within range and not told: send `PlayDisc` at the current position.
    Join,
    /// Told, and gone beyond [`LEAVE_RANGE`]: send `StopDisc` and forget it was told.
    Leave,
    Stay,
}

/// The decision for a player at `p` and a disc at `pos`, `told` when the player was sent `PlayDisc` and not `StopDisc` since.
pub fn disc_visit(told: bool, p: (f64, f64, f64), pos: (i32, i32, i32)) -> DiscVisit {
    let (dx, dy, dz) = (pos.0 as f64 - p.0, pos.1 as f64 - p.1, pos.2 as f64 - p.2);
    let d2 = dx * dx + dy * dy + dz * dz;
    if !told && d2 < RANGE * RANGE {
        DiscVisit::Join
    } else if told && d2 > LEAVE_RANGE * LEAVE_RANGE {
        DiscVisit::Leave
    } else {
        DiscVisit::Stay
    }
}

impl Net {
    /// World event 1005 at a jukebox of `world` (from `world_event`, before the packets go out): the playback there ends, and a Custom Disc's starts.
    pub(crate) fn disc_event(&mut self, world: &World, x: i32, y: i32, z: i32, data: i32) {
        if !self.art.enabled() {
            return;
        }
        let key = (world.dimension, x, y, z);
        if let Some(old) = self.discs.playing.remove(&key) {
            self.disc_stop_to(&old, (x, y, z));
        }
        if data != custom_art::CUSTOM_DISC {
            return;
        }
        let Some(Some(tag)) = jukebox_disc(world, x, y, z) else { return };
        let Some(hash) = ch::unhex(&tag.hash) else { return };
        let playing = Playing { hash, title: tag.title, seconds: tag.seconds.clamp(1, u16::MAX as i32) as u16, start_tick: self.ticks, sent: HashSet::new() };
        self.discs.playing.insert(key, playing);
        for i in 0..self.players.len() {
            if self.players[i].dim == world.dimension && !self.players[i].disconnected {
                self.disc_join_now(world, i);
            }
        }
    }

    fn disc_stop_to(&mut self, old: &Playing, pos: (i32, i32, i32)) {
        for i in 0..self.players.len() {
            if old.sent.contains(&self.players[i].conn) && !self.players[i].disconnected {
                self.disc_send(i, &ToClient::StopDisc { x: pos.0, y: pos.1, z: pos.2 });
            }
        }
    }

    fn disc_send(&mut self, idx: usize, msg: &ToClient) {
        let data = msg.encode().expect("a disc message encodes");
        let tick = self.ticks;
        self.send(idx, tick, &mc_net::packets::CustomPayload { channel: mc_net::JString::from(ch::CHANNEL), size: data.len() as i32, data: Some(data) });
    }

    /// Player `idx` (in `world`, its dimension): every [`JOIN_EVERY`] ticks, the discs that play near it and it was not told of are sent with the time since
    /// their start; entries that are over or whose jukebox lost the disc end.
    pub(crate) fn disc_join(&mut self, world: &World, idx: usize) {
        if self.discs.playing.is_empty() || self.ticks % JOIN_EVERY != 0 {
            return;
        }
        self.disc_join_now(world, idx);
    }

    fn disc_join_now(&mut self, world: &World, idx: usize) {
        let tick = self.ticks;
        let conn = self.players[idx].conn;
        let dim = world.dimension;
        // the ends: over, or the jukebox (loaded) holds something else
        let ended: Vec<_> = self
            .discs
            .playing
            .iter()
            .filter(|(k, p)| p.over(tick) || (k.0 == dim && jukebox_disc(world, k.1, k.2, k.3).is_some_and(|d| d.and_then(|t| ch::unhex(&t.hash)) != Some(p.hash))))
            .map(|(k, _)| *k)
            .collect();
        for k in ended {
            if let Some(old) = self.discs.playing.remove(&k) {
                if !old.over(tick) {
                    self.disc_stop_to(&old, (k.1, k.2, k.3));
                }
            }
        }
        if !self.art.is_registered(conn) || self.players[idx].dim != dim {
            return;
        }
        let Some(pos) = player_pos(world, self.players[idx].eid) else { return };
        let mut out = Vec::new();
        for (k, p) in self.discs.playing.iter_mut() {
            if k.0 != dim {
                // (another dimension: the client stopped its record when it left; coming back plays it again)
                p.sent.remove(&conn);
                continue;
            }
            match disc_visit(p.sent.contains(&conn), pos, (k.1, k.2, k.3)) {
                DiscVisit::Join => {
                    p.sent.insert(conn);
                    out.push(p.message((k.1, k.2, k.3), tick));
                }
                DiscVisit::Leave => {
                    p.sent.remove(&conn);
                    out.push(ToClient::StopDisc { x: k.1, y: k.2, z: k.3 });
                }
                DiscVisit::Stay => {}
            }
        }
        for m in out {
            self.disc_send(idx, &m);
        }
    }

    /// The Disc Lathe's use (`BlockUse::OpenDiscLathe`): `OpenInventoryMenu` (type 14, "Disc Lathe", 2 slots), the menu (its slots live in the menu itself), its
    /// listener.
    pub fn open_disc_lathe(&mut self, world: &mut World, idx: usize, pos: (i32, i32, i32)) {
        // (FALLBACKS F3: a client that lacks the window is not sent it: the use does nothing for it)
        if !mc_core::fallback::window_allowed(custom_art::WINDOW_DISC_LATHE, self.players[idx].fb_level) {
            return;
        }
        self.rescue_replaced_menu(world, idx);
        let tick = self.ticks;
        let sp = &mut self.players[idx];
        sp.menu_counter = sp.menu_counter % 100 + 1;
        let id = sp.menu_counter;
        self.send(idx, tick, &OpenInventoryMenu { menuId: id, type_: custom_art::WINDOW_DISC_LATHE as i32, displayName: mc_net::JString::from("Disc Lathe"), size: 2, hasCustomName: true, ownerId: 0 });
        let eid = self.players[idx].eid;
        with_player(world, eid, |_w, p| {
            p.open_menu = Some(PlayerMenu::new(MenuKind::DiscLathe(pos.0, pos.1, pos.2)));
        });
        let sp = &mut self.players[idx];
        if sp.open_id == 0 {
            sp.own_synced = sp.menu_synced;
        }
        sp.menu_synced = true;
        sp.open_id = id;
        sp.open_tracked = vec![None; 38];
        self.send_menu_contents(world, idx);
        self.menu_update_listeners(world, idx);
    }

    /// `WriteDisc` from player `idx`: the Disc Lathe of its open window `window` writes the stored disc `hash`. Refused (a `Result` with the reason, nothing
    /// changed) unless the window is that lathe, the hash is a live disc in the store, the input holds a disc and the output is empty.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn disc_lathe_write(&mut self, world: &mut World, idx: usize, window: u8, hash: Hash, signal: u8, look: custom_art::tag::DiscLook, title: &str) {
        let conn = self.players[idx].conn;
        if !self.art.enabled() || !self.art.is_registered(conn) {
            return;
        }
        let refuse = |n: &mut Net, code: Code| n.disc_send(idx, &ToClient::Result { hash, code, offset: 0 });
        if self.players[idx].open_id != window as i32 {
            return refuse(self, Code::Invalid);
        }
        let Some((meta, state, row_title)) = self.art.store().and_then(|s| s.row(&crate::art_store::key(&hash))).map(|r| (r.meta, r.state, r.title.clone())) else {
            return refuse(self, Code::Invalid);
        };
        // (ART-MANAGE: only a file the writer owns or co-owns, or an operator's)
        let (name, op) = (self.players[idx].name.clone(), self.is_op(&self.players[idx].name));
        if !self.art.may_write(&crate::art_store::key(&hash), &name, op) {
            return refuse(self, Code::NotAllowed);
        }
        let seconds = match (meta, state) {
            (Meta::Disc { seconds, .. }, crate::art_store::State::Live) => seconds,
            (Meta::Disc { .. }, crate::art_store::State::Pending) => return refuse(self, Code::Pending),
            (Meta::Disc { .. }, crate::art_store::State::Removed) => return refuse(self, Code::NotAllowed),
            _ => return refuse(self, Code::Invalid),
        };
        let title = custom_art::tag::clean_text(title);
        let title = if title.is_empty() { row_title } else { title };
        let tag = DiscTag { hash: ch::hex(&hash), title, author: self.players[idx].name.clone(), seconds: seconds as i32, signal: signal as i32, look: look.clamped() };
        let eid = self.players[idx].eid;
        let written = with_player(world, eid, |_w, p| match p.open_menu.as_mut() {
            Some(m) if matches!(m.kind, MenuKind::DiscLathe(..)) => custom_art::lathe_write(&mut m.grid, &tag).is_ok(),
            _ => false,
        });
        if !written {
            return refuse(self, Code::Invalid);
        }
        self.menu_update_listeners(world, idx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_player_is_told_on_entering_range_and_dropped_beyond_the_leave_range_and_told_again_on_return() {
        let pos = (0, 64, 0);
        let at = |d: f64| (d, 64.0, 0.0);
        assert_eq!(disc_visit(false, at(70.0), pos), DiscVisit::Stay, "outside, not told");
        assert_eq!(disc_visit(false, at(63.0), pos), DiscVisit::Join);
        assert_eq!(disc_visit(true, at(63.0), pos), DiscVisit::Stay, "never twice");
        assert_eq!(disc_visit(true, at(70.0), pos), DiscVisit::Stay, "the margin: the stream goes on silently");
        assert_eq!(disc_visit(true, at(81.0), pos), DiscVisit::Leave);
        assert_eq!(disc_visit(false, at(81.0), pos), DiscVisit::Stay, "gone and forgotten");
        assert_eq!(disc_visit(false, at(60.0), pos), DiscVisit::Join, "back: told again");
    }
}
