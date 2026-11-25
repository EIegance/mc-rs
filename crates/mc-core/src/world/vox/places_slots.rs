//! VOX places P5 (`docs/extensions/villagers/PLACES.md` section 10): the counted places of the activities that never had a seat to stand on. A farmer's field cell, a fisherman's
//! spot on the shore and the children's play of a hop have an owner count, not a seat list: `Kind::Field` (one farmer, a claim that runs out), `Kind::Shore` (one fisherman while it
//! is in the world) and `Kind::Play` (at most `PLAY_CAP` children per place and hop). They were three private maps (`rt.field_claims`, the fishermen's spot lists, `rt.kids.play`);
//! now they are one table, `PlacesRt::slots`, asked through `place_slot_claim` / `place_slot_release` / `place_slot_held`, with the behaviour of the maps: no seat is chosen, no
//! block is read, no hold of the seat service moves (a farmer's field claim never takes the place of its bell seat), no `Random` draw.
//! Runtime only, never saved.

use super::places::{Kind, PCell};
use super::*;
use std::collections::HashMap;

/// Ticks a field cell stays claimed without a new claim (the farmer's own: [`FIELD_TICKS`] is `farm.rs`'s cell time).
pub const FIELD_TICKS: i64 = 400;

/// A place with a count: the kind, the block it is about (the farmland cell, the stand cell, the play anchor) and an epoch (the hop of a play place, 0 otherwise).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SlotKey {
    pub kind: Kind,
    pub at: PCell,
    pub epoch: u64,
}

/// The holders of one place (villager id, tick of its last claim) and the most there may be.
#[derive(Clone, Debug, Default)]
pub struct Slot {
    pub holders: Vec<(u64, i64)>,
    pub cap: u8,
}

/// More places than this: the ones nobody holds any more are dropped (they are caches, rebuilt on use).
const KEEP: usize = 512;

#[derive(Clone, Debug, Default)]
pub struct Slots {
    pub map: HashMap<SlotKey, Slot>,
    /// The place a villager holds per releasable kind (`Field`, `Shore`): one at a time.
    pub of: HashMap<(u64, Kind), SlotKey>,
}

impl Slots {
    /// How many places are in the table (tests).
    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// The places of `kind` that list `id` as a holder (tests: a farmer holds at most one field cell).
    pub fn held_by(&self, id: u64, kind: Kind) -> Vec<PCell> {
        self.map.iter().filter(|(k, sl)| k.kind == kind && sl.holders.iter().any(|h| h.0 == id)).map(|(k, _)| k.at).collect()
    }
}

/// Whether a holder that claimed at `last` still holds a place of `kind` at `now`: a field claim runs out, a fishing spot is held while its fisherman is in the world, a child
/// that took a place in a hop has taken it for the hop (also when it walked away; the hop's key ends it).
fn holding(kind: Kind, last: i64, now: i64, alive: bool) -> bool {
    match kind {
        Kind::Field => now - last < FIELD_TICKS,
        Kind::Shore => alive,
        _ => true,
    }
}

impl World {
    /// Villager `id` takes a place at `key` (at most `cap` holders at once). True when it holds it now: it held it already (the claim is renewed) or there was room.
    /// A `Field` or `Shore` claim lets the villager's previous place of that kind go first (one field cell, one spot at a time).
    pub(in crate::world) fn place_slot_claim(&mut self, id: u64, key: SlotKey, cap: u8) -> bool {
        let now = self.time;
        let alive = &self.entity_map;
        let Some(v) = self.vox.as_mut() else { return true };
        let s = &mut v.rt.places.slots;
        if s.map.len() > KEEP {
            // (a play place of an older hop goes with it: the count of a hop that is over is of no use)
            s.map.retain(|k, sl| {
                sl.holders.retain(|(o, last)| holding(k.kind, *last, now, alive.contains_key(o)));
                !sl.holders.is_empty() && !(k.kind == Kind::Play && k.epoch != key.epoch)
            });
            let live: Vec<(u64, Kind)> = s.of.iter().filter(|(_, k)| !s.map.contains_key(k)).map(|(i, _)| *i).collect();
            for i in live {
                s.of.remove(&i);
            }
        }
        let releasable = matches!(key.kind, Kind::Field | Kind::Shore);
        if releasable {
            if let Some(old) = s.of.get(&(id, key.kind)).copied().filter(|o| *o != key) {
                if let Some(sl) = s.map.get_mut(&old) {
                    sl.holders.retain(|(o, _)| *o != id);
                    if sl.holders.is_empty() {
                        s.map.remove(&old);
                    }
                }
                s.of.remove(&(id, key.kind));
            }
        }
        let sl = s.map.entry(key).or_default();
        sl.cap = cap;
        sl.holders.retain(|(o, last)| *o == id || holding(key.kind, *last, now, alive.contains_key(o)));
        if let Some(h) = sl.holders.iter_mut().find(|h| h.0 == id) {
            h.1 = now;
            if releasable {
                s.of.insert((id, key.kind), key);
            }
            return true;
        }
        if sl.holders.len() >= usize::from(cap) {
            return false;
        }
        sl.holders.push((id, now));
        if releasable {
            s.of.insert((id, key.kind), key);
        }
        true
    }

    /// Villager `id` lets its `Field` or `Shore` place go (worked, given up, the goal ended).
    pub(in crate::world) fn place_slot_release(&mut self, id: u64, kind: Kind) {
        let Some(v) = self.vox.as_mut() else { return };
        let s = &mut v.rt.places.slots;
        if let Some(k) = s.of.remove(&(id, kind)) {
            if let Some(sl) = s.map.get_mut(&k) {
                sl.holders.retain(|(o, _)| *o != id);
                if sl.holders.is_empty() {
                    s.map.remove(&k);
                }
            }
        }
    }

    /// Like `place_slot_release`, for one named place only (a farmer that worked a cell lets that cell go, not another one it holds).
    pub(in crate::world) fn place_slot_release_at(&mut self, id: u64, key: SlotKey) {
        if self.vox.as_ref().and_then(|v| v.rt.places.slots.of.get(&(id, key.kind))) == Some(&key) {
            self.place_slot_release(id, key.kind);
        }
    }

    /// Whether a villager other than `me` holds the place `key` now.
    #[cfg(test)]
    pub(in crate::world) fn place_slot_held(&self, me: u64, key: SlotKey) -> bool {
        let now = self.time;
        let Some(v) = self.vox.as_ref() else { return false };
        v.rt.places.slots.map.get(&key).is_some_and(|sl| sl.holders.iter().any(|(o, last)| *o != me && holding(key.kind, *last, now, self.entity_map.contains_key(o))))
    }

    /// The places of `kind` that a villager other than `me` holds now (the spots the other fishermen stand on or walk to).
    pub(in crate::world) fn place_slots_held_by_others(&self, me: u64, kind: Kind) -> Vec<PCell> {
        let now = self.time;
        let Some(v) = self.vox.as_ref() else { return Vec::new() };
        v.rt.places.slots.map.iter().filter(|(k, _)| k.kind == kind).filter(|(_, sl)| sl.holders.iter().any(|(o, last)| *o != me && holding(kind, *last, now, self.entity_map.contains_key(o)))).map(|(k, _)| k.at).collect()
    }
}
