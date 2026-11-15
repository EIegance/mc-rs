//! The extension `spectator-mode` (SPECTATOR, not vanilla; `Net::spectator_mode`, registry key `spectator_mode`): game mode 3.
//!
//! A spectator flies always, through blocks (`PlayerEntity::apply_game_mode`: `no_clip`, `allow_flying`, `flying`, `invulnerable`), is
//! invisible to every player who is not one (`tracker_update_player` never offers it; a switch of mode re-offers everything,
//! `tracker_refresh_spectators`), touches nothing (the packets below are dropped; `World::entities_in_box_of` leaves it out of every area
//! query, so no plate, blast, arrow or pickup meets it; `player_collide_entities` picks nothing up), and takes damage only from the void
//! and `/kill` (invulnerable: `PlayerDamage::OutOfWorld` alone passes). Spectators see each other as ordinary player entities (the client
//! draws no translucency; a decision, see docs/extensions/spectator.md). The names of the spectators online reach the clients through
//! `MCRS|Spec` for the tab list. With the switch off nothing here runs: the mode id 3 is survival, as in vanilla.

use crate::Net;
use mc_core::entity::{Entity, SPECTATOR};
use mc_core::world::World;
use mc_net::packets::CustomPayload;
use mc_net::JString;

/// The packets a spectator's client may send and the server still drops: use entity (7), dig / drop (14), place / use (15), swing (18),
/// window click (102), creative slot (107), enchant item (108), sign edit (130).
const DROPPED_FOR_SPECTATORS: [u8; 8] = [7, 14, 15, 18, 102, 107, 108, 130];

impl Net {
    /// `GameMode.byId` where the extension decides: the mode 3 is survival while `spectator-mode` is off.
    pub(crate) fn clamp_game_mode(&self, mode: i32) -> i32 {
        if mode == SPECTATOR && !self.spectator_mode {
            0
        } else {
            mode
        }
    }

    /// A player read from saved data (`nbt`) whose `playerGameType` is 3: with the extension on (and no `force-gamemode`) it is a spectator
    /// again, body and abilities included (`read_player` is vanilla's and reads the 3 as survival).
    pub(crate) fn restore_spectator(&self, p: &mut mc_core::entity::PlayerEntity, nbt: &mc_core::nbt::NbtCompound) {
        if self.spectator_mode && !self.force_game_mode && matches!(nbt.get("playerGameType"), Some(mc_core::nbt::Nbt::Int(3))) {
            p.game_mode = SPECTATOR;
            p.apply_game_mode();
        }
    }

    /// SAVE-AUDIT 1115 (3): a player saved in mode 3 while the switch is off (or the server forces its own mode): the mode stays 3 in the
    /// player file (`kept_spectators`, see `spectator_kept_nbt`) and the player logs in at the top block of its column, not inside stone or
    /// over the void as the survival body it now is. Returns whether the player was one.
    pub(crate) fn keep_saved_spectator(&mut self, name: &str, nbt: &mc_core::nbt::NbtCompound) -> bool {
        if self.spectator_mode || self.force_game_mode || !matches!(nbt.get("playerGameType"), Some(mc_core::nbt::Nbt::Int(3))) {
            return false;
        }
        if !self.kept_spectators.iter().any(|n| n == name) {
            self.kept_spectators.push(name.to_string());
        }
        true
    }

    /// The player is no longer a kept spectator (a mode was set, or it left).
    pub(crate) fn drop_kept_spectator(&mut self, name: &str) {
        self.kept_spectators.retain(|n| n != name);
    }

    /// The player file of a kept spectator that is still in the mode the load made of it (survival) says 3 again.
    pub(crate) fn spectator_kept_nbt(&self, name: &str, game_mode: i32, nbt: &mut mc_core::nbt::NbtCompound) {
        if game_mode == 0 && self.kept_spectators.iter().any(|n| n == name) {
            nbt.put("playerGameType", mc_core::nbt::Nbt::Int(SPECTATOR));
        }
    }

    /// A kept spectator is put on the highest block of its column (`world` is the world it logs in to); a column with nothing in it
    /// leaves the player where it was saved.
    pub(crate) fn relocate_kept_spectator(&self, world: &mut World, p: &mut mc_core::entity::PlayerEntity) {
        if !self.kept_spectators.iter().any(|n| *n == p.name) {
            return;
        }
        let (x, z) = (p.base.x.floor() as i32, p.base.z.floor() as i32);
        let mut y = world.max_y() - 1;
        while y >= world.min_y() {
            if world.get_block(x, y, z) != 0 {
                let (px, pz, yaw, pitch) = (p.base.x, p.base.z, p.base.yaw, p.living.pitch);
                World::set_position_and_angles(&mut p.base, &mut p.living, px, (y + 1) as f64, pz, yaw, pitch);
                return;
            }
            y -= 1;
        }
    }

    /// Whether the packet `id` of player `idx` is dropped: a spectator breaks, places, uses, attacks and clicks nothing.
    pub(crate) fn spectator_drops(&self, world: &World, idx: usize, id: u8) -> bool {
        self.spectator_mode
            && DROPPED_FOR_SPECTATORS.contains(&id)
            && matches!(world.entity_map.get(&self.players[idx].eid), Some(Entity::Player(p)) if p.is_spectator())
    }

    /// Player `idx` has just been put in `mode` (abilities and game event sent): who sees whom is worked out again and the tab list is told.
    pub(crate) fn spectator_mode_changed(&mut self, world: &mut World, idx: usize, mode: i32) {
        if !self.spectator_mode {
            return;
        }
        let name = self.players[idx].name.clone();
        let was = self.spectators.contains(&name);
        let now = mode == SPECTATOR;
        if was != now {
            if now {
                self.spectators.push(name);
            } else {
                self.spectators.retain(|n| *n != name);
            }
            self.spectator_broadcast();
        }
        self.tracker_refresh_spectators(world);
    }

    /// A player has logged in with game mode `mode`: it joins the spectators if it is one, and is told who they are.
    pub(crate) fn spectator_login(&mut self, idx: usize, mode: i32) {
        if !self.spectator_mode {
            return;
        }
        if mode == SPECTATOR {
            let name = self.players[idx].name.clone();
            if !self.spectators.contains(&name) {
                self.spectators.push(name);
            }
            self.spectator_broadcast();
        } else if !self.spectators.is_empty() {
            self.spectator_send(idx);
        }
    }

    /// The player `name` left: no longer a spectator.
    pub(crate) fn spectator_left(&mut self, name: &str) {
        if self.spectators.iter().any(|n| n == name) {
            self.spectators.retain(|n| n != name);
            self.spectator_broadcast();
        }
    }

    fn spectator_broadcast(&mut self) {
        for i in 0..self.players.len() {
            self.spectator_send(i);
        }
    }

    pub(crate) fn spectator_send(&mut self, idx: usize) {
        let data = mc_net::spec_channel::encode(&self.spectators);
        let tick = self.ticks;
        self.send(idx, tick, &CustomPayload { channel: JString::from(mc_net::spec_channel::CHANNEL), size: data.len() as i32, data: Some(data) });
    }
}
