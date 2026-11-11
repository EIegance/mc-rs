//! The server's side of `MCRS|Sort` (see `mc_net::sort_channel`; inventory sorting, EXT-SORT-8, design 9): a Rust client that lists the channel
//! in its `REGISTER` is sent `Hello`, and may then send an Apply: the sort of a section of its open window in one message instead of a
//! chain of clicks. The server checks everything (the window, the sync state, the allowed slots, the state the client saw, that nothing is
//! created or lost), sets the slots and runs the menu's listeners, so the player and the other viewers get the normal slot packets, and replies
//! `Done`; a refused Apply changes nothing and the client plans clicks instead. With `sort-assist` off the `REGISTER` entry and the channel
//! are ignored: not one byte is sent.

use std::collections::HashSet;

use mc_core::inv_sort::assist::{self, Reason};
use mc_net::packets::CustomPayload;
use mc_net::sort_channel as ch;
use mc_net::JString;

use crate::Net;

/// Ticks that must lie between two Applys of a player.
const MIN_GAP: i32 = 2;

impl Net {
    fn sort_send(&mut self, to: usize, data: Vec<u8>) {
        let tick = self.ticks;
        let size = data.len() as i32;
        self.send(to, tick, &CustomPayload { channel: JString::from(ch::CHANNEL), size, data: Some(data) });
    }

    /// `REGISTER` from player `idx`: when it lists `MCRS|Sort` and `sort-assist` is on, the player is sent `Hello`, once.
    pub(crate) fn sort_register(&mut self, idx: usize, data: Option<&[u8]>) {
        if !self.sort_assist || self.players[idx].sort_registered || !data.is_some_and(ch::registers) {
            return;
        }
        self.players[idx].sort_registered = true;
        self.sort_send(idx, ch::encode_hello(ch::FLAG_PLAYER));
    }

    /// `MCRS|Sort` from player `idx`: an Apply of a player that registered (anything else, or a message that does not decode, is ignored).
    pub(crate) fn sort_message(&mut self, world: &mut mc_core::world::World, idx: usize, data: Option<&[u8]>) {
        if !self.sort_assist || !self.players[idx].sort_registered {
            return;
        }
        let Some(Ok(apply)) = data.map(ch::decode_apply) else { return };
        let reply = match self.sort_apply(world, idx, &apply) {
            Ok(()) => ch::encode_done(apply.txn),
            Err(reason) => ch::encode_refused(apply.txn, reason),
        };
        self.sort_send(idx, reply);
    }

    /// The Apply's checks and effect; all or nothing.
    fn sort_apply(&mut self, world: &mut mc_core::world::World, idx: usize, a: &ch::Apply) -> Result<(), Reason> {
        let now = self.ticks;
        if now.saturating_sub(self.players[idx].sort_last_tick) < MIN_GAP {
            return Err(Reason::Busy);
        }
        self.players[idx].sort_last_tick = now;
        if i32::from(a.window) != self.menu_id(idx) {
            return Err(Reason::Stale);
        }
        if !self.players[idx].menu_synced {
            return Err(Reason::Unsynced);
        }
        let result = self.with_menu(world, idx, |m| {
            if m.inv.cursor.as_ref().is_some_and(|c| c.size > 0) {
                return Err(Reason::Unsynced);
            }
            let allowed: HashSet<usize> = assist::allowed_slots(m.menu).into_iter().collect();
            let mut seen = HashSet::new();
            for &s in &a.slots {
                if !allowed.contains(&(s as usize)) || !seen.insert(s) {
                    return Err(Reason::NotAllowed);
                }
            }
            let before: Vec<_> = a.slots.iter().map(|&s| m.get(s as usize).filter(|st| st.size > 0).cloned()).collect();
            if assist::section_hash(&a.slots, &before) != a.before {
                return Err(Reason::Stale);
            }
            let after = assist::result_of(&before, &a.entries)?;
            for (&s, st) in a.slots.iter().zip(after) {
                m.set_item(s as usize, st);
            }
            Ok(())
        });
        result?;
        // (the player is told every changed slot: unlike a click, the client predicted nothing)
        self.menu_update_listeners(world, idx);
        Ok(())
    }
}

#[cfg(test)]
#[path = "sort_net_tests.rs"]
mod tests;
