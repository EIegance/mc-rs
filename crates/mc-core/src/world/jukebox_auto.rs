//! `bp_jukebox_automation` (modern 1.19.4): a jukebox that plays is a redstone source, and hoppers and droppers load and unload it.
//!
//! - The world keeps `jukebox_play`: the jukeboxes whose song is running, with the world time it ends at (`song_ticks`: the track's length plus 20 ticks).
//!   A disc that goes in (a player, a dispenser, a hopper, a dropper: all through [`World::jukebox_insert`]) starts it; the song's end, ejecting the disc
//!   and breaking the jukebox stop it. Each start and stop tells the six neighbours (the redstone around, the hoppers: a hopper next to a powered
//!   block is locked). The end time is saved with the chunk (`MCRS.Jukebox`, [`crate::chunk::Chunk::jukebox_songs`]) and the world rebuilds
//!   `jukebox_play` from it when the chunk loads, so a song that was running survives a save and a restart (an old chunk has none: no song).
//! - While it plays the jukebox gives a weak signal 15 to the blocks around it ([`World::get_signal`] answers it though the jukebox is a solid block);
//!   its comparator output is unchanged. The metadata (1 with a disc) is what observers see: it changes on insert and on eject, not when the song ends.
//! - As an inventory for hoppers and droppers (`hoppers.rs`): one slot; a disc goes in only when it is empty, one comes out only when it is not playing.
//!
//! With the switch off nothing here runs: the map stays empty and the jukebox is no inventory.

use super::*;
use crate::block_entity::BlockEntity;
use crate::item::ItemStack;

impl World {
    /// Whether the switch is on for this (server) world.
    pub(super) fn jukebox_auto_on(&self) -> bool {
        !self.is_multiplayer && self.backports.is(mc_backports::Feature::JukeboxAutomation)
    }

    /// Whether the jukebox at the cell has a song running (false for anything else).
    pub fn jukebox_is_playing(&self, x: i32, y: i32, z: i32) -> bool {
        self.jukebox_play.get(&(x, y, z)).is_some_and(|&end| self.time < end)
    }

    /// A disc went in (`World::jukebox_insert`): the song runs from now on.
    pub(super) fn jukebox_start_song(&mut self, x: i32, y: i32, z: i32, stack: &ItemStack) {
        if !self.jukebox_auto_on() {
            return;
        }
        let ticks = crate::bp_ext::jukebox::song_ticks(stack);
        if ticks == 0 {
            return;
        }
        let end = self.time + ticks;
        self.jukebox_play.insert((x, y, z), end);
        self.jukebox_save_song(x, y, z, Some(end));
        self.update_neighbors(x, y, z, 84);
    }

    /// The disc left or the jukebox went: the song stops (the neighbours hear of it when it was running).
    pub(super) fn jukebox_stop_song(&mut self, x: i32, y: i32, z: i32) {
        if self.jukebox_play.remove(&(x, y, z)).is_some() {
            self.jukebox_save_song(x, y, z, None);
            if self.get_block(x, y, z) == 84 {
                self.update_neighbors(x, y, z, 84);
            }
        }
    }

    /// Keeps the end time of the song at the cell in its chunk (None: forgets it), for the save.
    fn jukebox_save_song(&mut self, x: i32, y: i32, z: i32, end: Option<i64>) {
        if end.is_none() && self.chunk(x >> 4, z >> 4).is_none_or(|c| c.jukebox_songs.is_empty()) {
            return;
        }
        if let Some(c) = self.chunk_mut(x >> 4, z >> 4) {
            c.set_jukebox_song(x & 15, y, z & 15, end);
        }
    }

    /// A chunk joined the world (`insert_chunk`): the songs it saved run again, to the end time they had.
    pub(super) fn jukebox_chunk_loaded(&mut self, cx: i32, cz: i32) {
        if !self.jukebox_auto_on() {
            return;
        }
        let Some(c) = self.chunk(cx, cz) else { return };
        if c.jukebox_songs.is_empty() {
            return;
        }
        let songs = c.jukebox_song_cells();
        for (lx, y, lz, end) in songs {
            self.jukebox_play.insert((cx * 16 + lx, y, cz * 16 + lz), end);
        }
    }

    /// Each tick (`tick_server`): the songs that are over end. Free while nothing plays.
    pub(super) fn jukebox_play_tick(&mut self) {
        if self.jukebox_play.is_empty() {
            return;
        }
        let now = self.time;
        let over: Vec<(i32, i32, i32)> = self.jukebox_play.iter().filter(|(_, &end)| now >= end).map(|(&p, _)| p).collect();
        for (x, y, z) in over {
            self.jukebox_play.remove(&(x, y, z));
            self.jukebox_save_song(x, y, z, None);
            // (an unloaded chunk reads as air: nobody to tell)
            if self.is_chunk_loaded_at(x >> 4, z >> 4) && self.get_block(x, y, z) == 84 {
                self.update_neighbors(x, y, z, 84);
            }
        }
    }

    /// A hopper takes the disc out (`removeItem` of the jukebox's slot): no item entity; event 1005 with data 0 (a client stops its stream, `disc_net` ends
    /// its entry), the metadata back to 0 (observers and comparators see it), the song stopped. A jukebox without a disc gives nothing.
    pub(super) fn jukebox_take_record(&mut self, x: i32, y: i32, z: i32) -> Option<ItemStack> {
        let record = match self.get_block_entity(x, y, z) {
            Some(BlockEntity::RecordPlayer(r)) => r.take(),
            _ => None,
        }?;
        self.do_event(None, 1005, x, y, z, 0);
        self.block_entity_mark_dirty(x, y, z);
        self.set_block_metadata(x, y, z, 0, 2);
        self.jukebox_stop_song(x, y, z);
        Some(record)
    }

    /// The signal a jukebox gives: 15 while it plays.
    pub(super) fn jukebox_signal_out(&self, x: i32, y: i32, z: i32) -> i32 {
        if self.jukebox_is_playing(x, y, z) { 15 } else { 0 }
    }
}
