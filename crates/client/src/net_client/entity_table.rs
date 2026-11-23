//! PERF O4: the client's entity table, a dense replacement for `BTreeMap<i32, RemoteEntity>`.
//!
//! The entities live in one sorted vector of `(network id, boxed entity)`: a lookup is a binary search over a few KB that stay in the L1
//! cache (the end of the vector first: the ids arrive almost in order), a walk is a plain slice scan in id order (which is what the map
//! gave: the entity tick and `Entities::hover`'s random draws follow it), and the tick's `take` / `put` of one entity moves a pointer
//! where the tree moved the whole struct through a leaf's shifted key-value pairs (an entity is over a kilobyte). The API is the part of
//! `BTreeMap`'s that the client uses, with the same meaning, so the 150 call sites read as before.
//!
//! A *checked-out* entity ([`EntityTable::take`]) keeps its place (the id, an empty slot) and is absent for every lookup and walk, as
//! it was after a `BTreeMap::remove`; [`EntityTable::put`] fills the place again (a plain `insert` does too).

use super::entities::RemoteEntity;
use std::ops::Index;

#[derive(Default)]
pub struct EntityTable {
    /// Sorted by id, ids unique. `None` = checked out by the tick.
    slots: Vec<(i32, Option<Box<RemoteEntity>>)>,
    /// How many slots hold an entity.
    live: usize,
    /// The slot indices in [`RemoteEntity::seq`] order, kept between frames ([`EntityTable::in_seq_order_where`] checks it is still the order and
    /// sorts again when it is not). A `Mutex` so the table stays `Sync`; only the frame thread takes it.
    seq_order: std::sync::Mutex<Vec<u32>>,
}

impl EntityTable {
    pub fn new() -> Self {
        Self::default()
    }

    /// The slot of `id` (`Err`: where it would go).
    #[inline]
    fn find(&self, id: i32) -> Result<usize, usize> {
        match self.slots.last() {
            Some(&(last, _)) if last == id => Ok(self.slots.len() - 1),
            Some(&(last, _)) if last < id => Err(self.slots.len()),
            None => Err(0),
            _ => self.slots.binary_search_by_key(&id, |s| s.0),
        }
    }

    pub fn len(&self) -> usize {
        self.live
    }

    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    pub fn clear(&mut self) {
        self.slots.clear();
        self.live = 0;
    }

    #[inline]
    pub fn get(&self, id: &i32) -> Option<&RemoteEntity> {
        let k = self.find(*id).ok()?;
        self.slots[k].1.as_deref()
    }

    #[inline]
    pub fn get_mut(&mut self, id: &i32) -> Option<&mut RemoteEntity> {
        let k = self.find(*id).ok()?;
        self.slots[k].1.as_deref_mut()
    }

    pub fn contains_key(&self, id: &i32) -> bool {
        self.get(id).is_some()
    }

    /// `BTreeMap::insert`: the entity of the id before, if there was one.
    pub fn insert(&mut self, id: i32, r: RemoteEntity) -> Option<RemoteEntity> {
        self.put(id, Box::new(r)).map(|b| *b)
    }

    /// Puts a (checked-out or new) entity in its place; the entity that was there, if any.
    pub fn put(&mut self, id: i32, r: Box<RemoteEntity>) -> Option<Box<RemoteEntity>> {
        match self.find(id) {
            Ok(k) => {
                let old = self.slots[k].1.replace(r);
                if old.is_none() {
                    self.live += 1;
                }
                old
            }
            Err(k) => {
                self.slots.insert(k, (id, Some(r)));
                self.live += 1;
                None
            }
        }
    }

    /// `BTreeMap::remove`: the entity leaves the table, its place with it (a checked-out entity is not in the table: nothing happens).
    pub fn remove(&mut self, id: &i32) -> Option<RemoteEntity> {
        let k = self.find(*id).ok()?;
        self.slots[k].1.as_ref()?;
        self.live -= 1;
        self.slots.remove(k).1.map(|b| *b)
    }

    /// Checks the entity out for the tick: absent to every lookup until [`EntityTable::put`] gives it back (a pointer move each way).
    pub fn take(&mut self, id: &i32) -> Option<Box<RemoteEntity>> {
        let k = self.find(*id).ok()?;
        let r = self.slots[k].1.take()?;
        self.live -= 1;
        Some(r)
    }

    /// The entities `keep` accepts, in `seq` order (the order they joined the world). The order of the slots by seq only changes when an entity is
    /// added or removed, so the last order is reused: one pass checks it still holds (every seq at least the one before; the checked-out slots
    /// have none) and the walk is the same pass. Anything else (a new entity, a removal that shifted the slots) sorts again.
    pub fn in_seq_order_where(&self, keep: impl Fn(&RemoteEntity) -> bool) -> Vec<&RemoteEntity> {
        let mut order = self.seq_order.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::with_capacity(self.live);
        if order.len() == self.slots.len() {
            let mut prev = 0u64;
            let mut valid = true;
            for &i in order.iter() {
                if let Some(r) = self.slots[i as usize].1.as_deref() {
                    if r.seq < prev {
                        valid = false;
                        break;
                    }
                    prev = r.seq;
                    if keep(r) {
                        out.push(r);
                    }
                }
            }
            if valid {
                return out;
            }
            out.clear();
        }
        order.clear();
        order.extend(0..self.slots.len() as u32);
        order.sort_unstable_by_key(|&i| self.slots[i as usize].1.as_deref().map_or(u64::MAX, |r| r.seq));
        out.extend(order.iter().filter_map(|&i| self.slots[i as usize].1.as_deref()).filter(|r| keep(r)));
        out
    }

    /// The ids in order (what the entity tick walks).
    pub fn keys(&self) -> impl Iterator<Item = &i32> + '_ {
        self.slots.iter().filter(|s| s.1.is_some()).map(|s| &s.0)
    }

    pub fn values(&self) -> impl Iterator<Item = &RemoteEntity> + '_ {
        self.slots.iter().filter_map(|s| s.1.as_deref())
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut RemoteEntity> + '_ {
        self.slots.iter_mut().filter_map(|s| s.1.as_deref_mut())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&i32, &RemoteEntity)> + '_ {
        self.slots.iter().filter_map(|s| s.1.as_deref().map(|r| (&s.0, r)))
    }
}

impl Index<&i32> for EntityTable {
    type Output = RemoteEntity;
    fn index(&self, id: &i32) -> &RemoteEntity {
        self.get(id).expect("no entity with that id")
    }
}

impl<'a> IntoIterator for &'a EntityTable {
    type Item = (&'a i32, &'a RemoteEntity);
    type IntoIter = Box<dyn Iterator<Item = (&'a i32, &'a RemoteEntity)> + 'a>;
    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.iter())
    }
}
