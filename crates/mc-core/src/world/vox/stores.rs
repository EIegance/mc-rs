//! VOX workstation stores (alpha 5, A5-0 contract; the producers and the deliveries are A5-3). A store is a record per workstation position in
//! `VoxWorld.stores`, saved in `mcrs_villages.dat` (`Stores`, `VILLAGES_VERSION` 4). Villager-only: no block entity, no chunk-format change, and no way for a
//! player to open it or take from it (they read a snapshot, [`VoxWorld::store_view`], through the Stores message). Breaking the workstation loses the items
//! (user 2026-11-15). Everything here is a HashMap lookup; nothing runs until a later slice calls it, and with `vox-village-work` off nothing calls it.

use super::food::{inventory_points, points_of, tidy};
use super::gear::{condition_pct, gear_id, gear_of, gear_value, repair_stack};
use super::schedule::{add_item, vox_mut};
use super::*;
use crate::vox_ext::work::{GearSlot, Store};
use crate::vox_ext::VoxWorld;

impl VoxWorld {
    /// Puts `stack` into the store at `pos` (made, as the store of profession `prof`, when there is none yet); returns how many did not fit
    /// (`stores.slots` stacks per store).
    pub fn store_put(&mut self, pos: [i32; 3], prof: u8, stack: &ItemStack) -> i32 {
        let slots = self.cfg.stores_slots.max(1) as usize;
        self.stores.entry(pos).or_insert_with(|| Store::new(prof)).put(slots, stack)
    }

    /// Takes up to `n` of `id`/`damage` out of the store at `pos`; returns how many came out (0 without a store).
    pub fn store_take(&mut self, pos: [i32; 3], id: i32, damage: i32, n: i32) -> i32 {
        self.stores.get_mut(&pos).map_or(0, |s| s.take(id, damage, n))
    }

    /// How many of `id`/`damage` the store at `pos` holds.
    pub fn store_count(&self, pos: [i32; 3], id: i32, damage: i32) -> i32 {
        self.stores.get(&pos).map_or(0, |s| s.count(id, damage))
    }

    /// The workstation at `pos` is gone: its store and everything in it are lost. Returns whether there was one.
    pub fn store_drop_at(&mut self, pos: [i32; 3]) -> bool {
        self.stores.remove(&pos).is_some()
    }

    /// A read-only look at a store (what the Economy tab and the trade screen's Village tab show; the player cannot change it).
    pub fn store_view(&self, pos: [i32; 3]) -> Option<&Store> {
        self.stores.get(&pos)
    }
}

impl World {
    /// The block-change hook of the stores (called from the POI hook, `poi.rs`): a block was written at `(x, y, z)`; when a store is there and the block is no longer
    /// the workstation of its profession, the store and its items are lost. One map lookup, none while there are no stores.
    pub(in crate::world) fn vox_stores_block_changed(&mut self, x: i32, y: i32, z: i32) {
        let Some(prof) = self.vox.as_ref().filter(|v| !v.stores.is_empty()).and_then(|v| v.stores.get(&[x, y, z])).map(|s| s.prof) else { return };
        let id = self.get_block(x, y, z);
        let still = Prof::from_id(prof).and_then(|p| p.workstation()).is_some_and(|b| i32::from(b) == id);
        if !still {
            if let Some(v) = self.vox.as_mut() {
                v.store_drop_at([x, y, z]);
            }
        }
    }
}

// ---- production (A5-3): what a producer makes into its station's store --------------------------------------------------------------------------------------

/// The production a village loses for its missing essential links (ALPHA5 user answers: an unfed village suffers a lot, no guards some, no mason next to nothing).
/// `profs` is the bit set of the professions at work (`1 << Prof::id`), `judged` the adults with a needs report and `unfed` those whose Food need failed. The
/// Food link is missing with no food role at all, or when half of the judged adults went unfed. Other professions are not production links (`essentials.other-loss`
/// is read by nothing yet).
pub fn village_loss(cfg: &VoxConfig, profs: u32, guards: i32, judged: i32, unfed: i32) -> i32 {
    use crate::vox_ext::work::{self, Link};
    let mut missing: Vec<Link> = Vec::new();
    let food_roles = [Prof::Farmer, Prof::Butcher, Prof::Fisherman].iter().any(|p| profs & (1 << p.id()) != 0);
    if !food_roles || (judged >= 2 && unfed * 2 >= judged) {
        missing.push(Link::Food);
    }
    if guards <= 0 {
        missing.push(Link::Guards);
    }
    if profs & (1 << Prof::Mason.id()) == 0 {
        missing.push(Link::Mason);
    }
    work::production_loss_pct(cfg, &missing)
}

/// How many of `n` units of a day's work are done when the village loses `loss` percent: each unit is rolled by a hash of the station and the day (no Random draw,
/// so a reload does not change the day).
pub fn thin(n: i32, loss: i32, h: u64, day: i64) -> i32 {
    if loss <= 0 {
        return n.max(0);
    }
    let k = (day as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (0..n.max(0)).filter(|i| crate::vox_ext::beats::mix(h, k.wrapping_add(*i as u64)) % 100 >= loss as u64).count() as i32
}

/// A hash of a block position (what a station's day rolls by).
pub fn pos_hash(p: [i32; 3]) -> u64 {
    crate::vox_ext::beats::mix(((p[0] as u64) << 32) | (p[2] as u32 as u64), p[1] as u64)
}

/// The gear slots a smith makes: armour (the armorer) or the weapon (the weaponsmith).
pub fn smith_slots(armour: bool) -> &'static [GearSlot] {
    if armour {
        &[GearSlot::Helmet, GearSlot::Chest, GearSlot::Legs, GearSlot::Boots]
    } else {
        &[GearSlot::Weapon]
    }
}

fn best_of(s: &Store, slot: GearSlot) -> Option<&ItemStack> {
    s.items.iter().filter(|st| gear_of(st.id).is_some_and(|g| g.0 == slot)).max_by_key(|st| gear_value(st))
}

/// How many slots of a set a guard post has covered: the distinct slots in its store plus the pieces the guard wears now (`Store::fill`).
fn slots_held(s: &Store) -> usize {
    GearSlot::ALL.iter().filter(|sl| best_of(s, **sl).is_some()).count() + s.fill as usize
}

/// A piece a smith should bring to a guard's post.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GearNeed {
    pub post: [i32; 3],
    pub slot: GearSlot,
    pub tier: i32,
}

/// What the village's guard posts lack of the smith's slots, the most under-geared guard first (a missing piece weighs most, then an upgrade to the forge cap
/// `cap`, then a worn piece; a guard on duty, `fill > 0`, is only asked for a piece it does not hold at all). Ties by post position. `posts` are the guard posts' stores.
pub fn guard_gear_needs(cfg: &VoxConfig, posts: &[([i32; 3], &Store)], armour: bool, cap: i32) -> Vec<GearNeed> {
    let mut rows: Vec<(i32, [i32; 3], Vec<GearNeed>)> = Vec::new();
    for (pos, s) in posts {
        let (mut score, mut needs) = (0, Vec::new());
        for &slot in smith_slots(armour) {
            let tier = cap.clamp(0, 3);
            match best_of(s, slot) {
                None if slots_held(s) < 5 => {
                    score += 10 + tier;
                    needs.push(GearNeed { post: *pos, slot, tier });
                }
                Some(old) if s.fill == 0 => {
                    let have = gear_of(old.id).map_or(0, |g| g.1);
                    if have < tier {
                        score += tier - have;
                        needs.push(GearNeed { post: *pos, slot, tier });
                    } else if have == tier && condition_pct(old) < cfg.gear_repair_below {
                        score += 1;
                        needs.push(GearNeed { post: *pos, slot, tier });
                    }
                }
                _ => {}
            }
        }
        if !needs.is_empty() {
            rows.push((score, *pos, needs));
        }
    }
    rows.sort_by_key(|(score, pos, _)| (-*score, *pos));
    rows.into_iter().flat_map(|(_, _, n)| n).collect()
}

/// Whether a guard post takes `piece`: it has no piece of that slot (and the set is not covered), or the new one is worth more and the guard is off duty.
pub fn post_accepts(post: &Store, piece: &ItemStack) -> bool {
    let Some((slot, _)) = gear_of(piece.id) else { return false };
    match best_of(post, slot) {
        None => slots_held(post) < 5,
        Some(old) => post.fill == 0 && gear_value(piece) > gear_value(old),
    }
}

/// Whether a stack of gear is fit to hand out (`gear.repair-below`: a worn piece waits at the smith for its repair).
pub fn deliverable(cfg: &VoxConfig, st: &ItemStack) -> bool {
    gear_of(st.id).is_some() && condition_pct(st) >= cfg.gear_repair_below
}

/// The delivery a smith makes: the piece of its store and the post it goes to (the first post of `guard_gear_needs` that takes one of the smith's pieces).
pub fn choose_delivery(cfg: &VoxConfig, own: &Store, posts: &[([i32; 3], &Store)], armour: bool, cap: i32) -> Option<([i32; 3], ItemStack)> {
    if !own.items.iter().any(|s| deliverable(cfg, s)) {
        return None;
    }
    for need in guard_gear_needs(cfg, posts, armour, cap) {
        let Some(post) = posts.iter().find(|(p, _)| *p == need.post).map(|(_, s)| *s) else { continue };
        let piece = own.items.iter().filter(|s| deliverable(cfg, s) && gear_of(s.id).is_some_and(|g| g.0 == need.slot)).max_by_key(|s| gear_value(s));
        if let Some(p) = piece.filter(|p| post_accepts(post, p)) {
            let mut one = p.copy();
            one.size = 1;
            return Some((need.post, one));
        }
    }
    None
}

impl World {
    /// The index of the VOX village a block position belongs to (centre within `radius + 16`, as the arena match; none when there is no record).
    pub(in crate::world) fn vox_rec_near(&self, p: [i32; 3]) -> Option<usize> {
        let vox = self.vox.as_ref()?;
        vox.villages.iter().position(|r| {
            let lim = i64::from(r.radius.max(16) + 16);
            let d = |a: i32, b: i32| i64::from(a - b) * i64::from(a - b);
            d(r.center.0, p[0]) + d(r.center.1, p[1]) + d(r.center.2, p[2]) <= lim * lim
        })
    }

    /// The production the village around `p` loses today (percent; 0 without a record or with the work switch off).
    pub(in crate::world) fn vox_prod_loss(&self, p: [i32; 3]) -> i32 {
        self.vox_rec_near(p).and_then(|i| self.vox.as_ref().map(|v| i32::from(v.villages[i].prod_loss))).unwrap_or(0)
    }

    /// The guard posts' stores of the village `vi`, sorted by position (the stores of villages are told apart by distance, as the villagers).
    pub(in crate::world) fn vox_post_stores(&self, vi: usize) -> Vec<([i32; 3], &Store)> {
        let Some(vox) = self.vox.as_ref() else { return Vec::new() };
        let mut v: Vec<([i32; 3], &Store)> = vox.stores.iter().filter(|(_, s)| s.prof == Prof::Guard.id()).filter(|(p, _)| self.vox_rec_near(**p) == Some(vi)).map(|(p, s)| (*p, s)).collect();
        v.sort_by_key(|(p, _)| *p);
        v
    }

    /// The day's work of a producer at its station (A5-3; the caller has checked the work switch): food roles store what they have beyond their own keep, a
    /// fisherman catches first; a smith repairs the worn pieces of its store and makes `smith.pieces` new ones for the guards that lack them. All of it is thinned by
    /// the village's missing essential links.
    pub(in crate::world) fn vox_work_produce(&mut self, cfg: &VoxConfig, e: &EntityBase, ax: &mut AnimalCtx, day: i64) {
        let Some(v) = ax.vil.vox.as_deref() else { return };
        let Some(job) = v.job else { return };
        if v.flags & crate::vox_ext::types::flag::WORKED == 0 {
            return;
        }
        let before = v.work_day;
        match v.prof {
            Prof::Farmer | Prof::Fisherman | Prof::Butcher => self.vox_food_work(cfg, e, ax, job, day),
            Prof::Armorer | Prof::Weaponsmith => self.vox_smith_work(cfg, ax, job, day),
            Prof::Fletcher => self.vox_fletcher_work(cfg, ax, job, day),
            _ => {}
        }
        // (VOX places P2: a producer that has just made its goods looks for something to carry at once, not after the 600-tick wait of an empty look: the day's last walk
        // of a high-level smith needs the end of its work window)
        if ax.vil.vox.as_deref().is_some_and(|v| v.work_day != before) {
            if let Some(w) = self.vox.as_mut() {
                w.rt.deliver_cd.remove(&e.id);
            }
        }
    }

    fn vox_food_work(&mut self, cfg: &VoxConfig, e: &EntityBase, ax: &mut AnimalCtx, job: [i32; 3], day: i64) {
        let loss = self.vox_prod_loss(job);
        if let Some(v) = ax.vil.vox.as_deref() {
            // (a fisherman's catch: `1 + level` cooked fish, with the basic role met at the last dawn)
            if v.prof == Prof::Fisherman && v.work_day != day && v.report.iter().any(|r| r.need == Need::RoleBasic && r.state == NeedState::Met) {
                // (VOX fisher: what the rod caught today counts; the station makes up only the rest of the day's catch, `fisher.rs`)
                let n = super::fisher::day_quota(cfg, v.level, loss, job, day) - super::fisher::fish_today(v, day);
                let v = vox_mut(ax);
                v.work_day = day;
                if n > 0 {
                    // (H2 #14: what a full pocket cannot hold lies at the fisherman's feet, the catch is not lost)
                    let rest = add_item(cfg, &mut v.inventory, ItemStack::new(350, n, 0));
                    self.vox_drop_at(e, ItemStack::new(350, rest, 0));
                }
            }
        }
        let Some(v) = ax.vil.vox.as_deref() else { return };
        // the larder must exist (the food goes on to it), else the food stays in the pocket as in alpha 2
        let Some(bell) = v.bell else { return };
        if self.vox_bell_chest((bell[0], bell[1], bell[2])).is_none() {
            return;
        }
        let keep = rules::ration(cfg, false, false) + cfg.breed_spare_points + cfg.breed_cost;
        let prof = v.prof.id();
        let mut inv = v.inventory.clone();
        tidy(cfg, &mut inv);
        let mut moved = false;
        while inventory_points(cfg, &inv) > keep {
            let Some(i) = inv.iter().position(|s| points_of(cfg, s.id) > 0 && inventory_points(cfg, &inv) - points_of(cfg, s.id) >= keep) else { break };
            let one = ItemStack::new(inv[i].id, 1, inv[i].metadata);
            if self.vox.as_mut().map_or(1, |w| w.store_put(job, prof, &one)) > 0 {
                break;
            }
            inv[i].size -= 1;
            if inv[i].size <= 0 {
                inv.remove(i);
            }
            moved = true;
        }
        if moved {
            vox_mut(ax).inventory = inv;
        }
    }

    fn vox_smith_work(&mut self, cfg: &VoxConfig, ax: &mut AnimalCtx, job: [i32; 3], day: i64) {
        let Some(v) = ax.vil.vox.as_deref() else { return };
        if v.work_day == day {
            return;
        }
        let (prof, level) = (v.prof, v.level);
        let armour = prof == Prof::Armorer;
        vox_mut(ax).work_day = day;
        let loss = self.vox_prod_loss(job);
        let h = pos_hash(job);
        // the repair of what the guards sent back
        if thin(1, loss, h, day) == 1 {
            if let Some(s) = self.vox.as_mut().and_then(|w| w.stores.get_mut(&job)) {
                for st in s.items.iter_mut().filter(|st| gear_of(st.id).is_some()) {
                    repair_stack(cfg, st);
                }
            }
        }
        let base = match level {
            ..=2 => cfg.smith_pieces_low,
            3 | 4 => cfg.smith_pieces_mid,
            _ => cfg.smith_pieces_high,
        };
        let k = thin(base, loss, h ^ 1, day);
        if k <= 0 {
            return;
        }
        let Some(vi) = self.vox_rec_near(job) else { return };
        let needs = {
            let Some(vox) = self.vox.as_ref() else { return };
            let rec = &vox.villages[vi];
            let cap = i32::from(if armour { rec.forge_armour } else { rec.forge_weapon });
            guard_gear_needs(cfg, &self.vox_post_stores(vi), armour, cap)
        };
        // (alpha 5 audit: a piece waiting in the store covers one need of ITS slot, not the first need of the list)
        let mut waiting: Vec<_> = self
            .vox
            .as_ref()
            .and_then(|w| w.stores.get(&job))
            .map_or_else(Vec::new, |s| s.items.iter().filter(|st| deliverable(cfg, st)).filter_map(|st| gear_of(st.id).filter(|g| smith_slots(armour).contains(&g.0)).map(|g| (g.0, st.size.max(1)))).collect());
        let needs = needs.into_iter().filter(|n| match waiting.iter().position(|(slot, k)| *slot == n.slot && *k > 0) {
            Some(i) => {
                waiting[i].1 -= 1;
                false
            }
            None => true,
        });
        let Some(vox) = self.vox.as_mut() else { return };
        for need in needs.take(k as usize) {
            if vox.store_put(job, prof.id(), &ItemStack::new(gear_id(need.slot, need.tier), 1, 0)) > 0 {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::walk_tests::{flat, put};
    use super::*;

    fn vox() -> VoxWorld {
        VoxWorld::new(std::sync::Arc::new(VoxConfig::default()))
    }

    #[test]
    fn vox_a5_the_store_api_puts_takes_counts_and_drops() {
        let mut v = vox();
        let at = [10, 64, 10];
        assert_eq!((v.store_count(at, 297, 0), v.store_take(at, 297, 0, 5), v.store_view(at).is_none()), (0, 0, true), "no store: zero, no panic");
        assert_eq!(v.store_put(at, 11, &ItemStack::new(297, 10, 0)), 0);
        assert_eq!(v.store_put(at, 11, &ItemStack::new(297, 4, 0)), 0);
        assert_eq!((v.store_count(at, 297, 0), v.store_view(at).map(|s| s.prof)), (14, Some(11)));
        assert_eq!(v.store_take(at, 297, 0, 6), 6);
        assert_eq!(v.store_count(at, 297, 0), 8);
        // a store holds `stores.slots` (9) stacks: ten different items leave one over
        let other = [11, 64, 10];
        let left: i32 = (1..=10).map(|i| v.store_put(other, 8, &ItemStack::new(256 + i, 1, 0))).sum();
        assert_eq!((left, v.store_view(other).unwrap().items.len()), (1, 9));
        // breaking the workstation loses the items
        assert!(v.store_drop_at(at));
        assert!(!v.store_drop_at(at));
        assert_eq!((v.store_count(at, 297, 0), v.store_view(at).is_none()), (0, true));
    }

    #[test]
    fn vox_a5_breaking_the_workstation_loses_the_items_and_other_blocks_do_not() {
        let mut w = flat(VoxConfig::default());
        let (at, other) = ([5, 61, 5], [7, 61, 5]);
        // a butcher's block (209) and a smoker-less neighbour: the store of the butcher stays while the block stands
        put(&mut w, 5, 61, 5, 209, 0);
        let v = w.vox.as_mut().unwrap();
        v.store_put(at, Prof::Butcher.id(), &ItemStack::new(320, 3, 0));
        v.store_put(other, Prof::Butcher.id(), &ItemStack::new(320, 3, 0));
        w.vox_poi_hook(5, 61, 5);
        assert_eq!(w.vox.as_ref().unwrap().store_count(at, 320, 0), 3, "the same workstation: nothing lost");
        w.vox_poi_hook(6, 61, 5);
        assert_eq!(w.vox.as_ref().unwrap().stores.len(), 2, "a change elsewhere touches nothing");
        put(&mut w, 5, 61, 5, 0, 0);
        w.vox_poi_hook(5, 61, 5);
        let v = w.vox.as_ref().unwrap();
        assert!(v.store_view(at).is_none(), "the station is gone, its items are lost (not dropped)");
        assert_eq!(v.store_count(other, 320, 0), 3, "the other store was not looked at");
        w.vox_poi_hook(7, 61, 5);
        assert!(w.vox.as_ref().unwrap().stores.is_empty(), "no workstation stands at the other store: it goes with its first look");
    }

    #[test]
    fn vox_a5_a_world_with_the_overhaul_off_has_no_stores_to_check() {
        let mut w = World::new(true);
        w.vox_poi_hook(1, 2, 3);
        w.vox_stores_block_changed(1, 2, 3);
        assert!(w.vox.is_none());
    }
}
