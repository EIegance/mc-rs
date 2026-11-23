//! VOX bell chest (alpha 2, package E3, `vox_village_life`): the chests and barrels near the bell, found at dawn; a food role walks to one at the end of work
//! to deposit, a hungry villager walks to one at the meal to eat (`PHASE_CHEST`). The alpha-1 remote meal / deposit at the bell (`food.rs`) stays as the fallback.
//! (`docs/extensions/villagers/ALPHA2.md` E3, the user's round 17.)

use super::super::ai::Navigation;
use super::food::{deposit_split, eat_points, inventory_points, points_of, tidy};
use super::places::{AnchorKey, Ask, Claim, Kind, Prio};
use super::plaza::plaza_key;
use super::rules;
use super::schedule::{vox_mut, PHASE_CHEST};
use super::*;
use crate::block_entity::BlockEntity;
use crate::chunk::BlockPos;
use crate::vox_ext::types::flag;

/// The goal tick (`timer`) a villager that reached its seat at the chest counts from, and the ticks it stands there before it takes or puts food.
const CHEST_ARRIVED: i32 = 2000;
pub const CHEST_DWELL: i32 = 30;

/// A block that holds the village's food: a chest, a trapped chest, the VOX barrel.
fn is_store(id: i32) -> bool {
    matches!(id, 54 | 146 | 207)
}

/// A cheap test before `deposit_split` (which allocates): whether the inventory holds any food, or wheat for a bread.
fn has_food_to_split(cfg: &VoxConfig, inv: &[ItemStack]) -> bool {
    inv.iter().any(|s| points_of(cfg, s.id) > 0) || super::schedule::count_item(inv, 296) >= cfg.food_wheat_per_bread.max(1)
}

#[cfg(test)]
thread_local! {
    /// Test counter: how often the pick ran the (allocating) deposit split.
    pub(super) static SPLITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Whether the deposit split gives anything (the allocating part of the pick; it runs only for a chest with room).
fn split_has_deposit(cfg: &VoxConfig, prof: Prof, inv: &[ItemStack]) -> bool {
    #[cfg(test)]
    SPLITS.with(|c| c.set(c.get() + 1));
    !deposit_split(cfg, prof, inv).1.is_empty()
}

impl World {
    /// The village dawn slot (E3; runs when `vox_village_life` is on): finds up to `chest.max` bell chests (a 17x7x17 scan around the bell), stores them in
    /// `bell_chests`, counts `bell_food` / `bell_food_kinds`, and seeds the bell's chest cache for the day.
    pub(in crate::world) fn vox_larder_dawn(&mut self, cfg: &std::sync::Arc<VoxConfig>, vi: usize, day: i64) {
        let Some((c, r)) = self.vox.as_ref().and_then(|v| v.villages.get(vi)).map(|v| (v.center, v.radius)) else { return };
        let bell = self.vox_nearest_bell(c.0, c.1, c.2, r.max(16) + 16);
        let mut found: Vec<[i32; 3]> = Vec::new();
        if let Some(b) = bell {
            for dy in -cfg.chest_vertical..=cfg.chest_vertical {
                for dx in -cfg.chest_radius..=cfg.chest_radius {
                    for dz in -cfg.chest_radius..=cfg.chest_radius {
                        if is_store(self.vox_block(b[0] + dx, b[1] + dy, b[2] + dz)) {
                            found.push([b[0] + dx, b[1] + dy, b[2] + dz]);
                        }
                    }
                }
            }
            found.sort_by_key(|p| ((p[0] - b[0]).pow(2) + (p[1] - b[1]).pow(2) + (p[2] - b[2]).pow(2), *p));
            found.truncate(cfg.chest_max.max(1) as usize);
        }
        let (mut points, mut kinds) = (0, Vec::new());
        for p in &found {
            if let Some(BlockEntity::Chest(ch)) = self.get_block_entity(p[0], p[1], p[2]) {
                for s in ch.inventory.iter().flatten() {
                    let pts = points_of(cfg, s.id) * s.size;
                    if pts > 0 {
                        points += pts;
                        if !kinds.contains(&s.id) {
                            kinds.push(s.id);
                        }
                    }
                }
            }
        }
        if let Some(vox) = self.vox.as_mut() {
            if let Some(v) = vox.villages.get_mut(vi) {
                v.bell_chests = found.iter().map(|p| BlockPos { x: p[0], y: p[1], z: p[2] }).collect();
                v.bell_food = points;
                v.bell_food_kinds = kinds.len() as i32;
            }
            if let Some(b) = bell {
                vox.chests.insert(b, (day, found.first().copied()));
            }
        }
    }

    /// The schedule override for walking to the bell chest; `Some((PHASE_CHEST, chest))`. Eating at the meal when short of the ration (once a day), depositing
    /// after the end of work for the food roles while they hold a surplus and the chest has room. Cheap: the chest is the bell's cached one.
    pub(in crate::world) fn vox_chest_pick(&mut self, cfg: &VoxConfig, v: &VoxVillager, ax: &AnimalCtx, tod: i32) -> Option<(u8, (i32, i32, i32))> {
        if tod < cfg.chest_deposit_start || tod >= cfg.schedule_sleep_start {
            return None;
        }
        let bell = v.bell?;
        let day = self.day_time / 24000;
        let hungry = tod >= cfg.schedule_meal_start
            && v.flags & flag::ATE == 0
            && v.meal_day != day
            && inventory_points(cfg, &v.inventory) < rules::ration(cfg, v.prof == Prof::Nitwit, ax.age < 0);
        // (alpha 5, A5-3: the surplus goes into the station store first; the pocket walk is for what the store has no room for)
        let may_deposit = !hungry && matches!(v.prof, Prof::Farmer | Prof::Fisherman | Prof::Butcher) && !self.vox_store_has_room(cfg, v.job) && has_food_to_split(cfg, &v.inventory);
        if !hungry && !may_deposit {
            return None;
        }
        let chest = self.vox_bell_chest((bell[0], bell[1], bell[2]))?;
        // (a full chest first: the split below allocates, and a full chest is the common case once the food roles stocked it)
        if may_deposit && !self.vox_chest_room(chest) {
            return None;
        }
        let deposit = may_deposit && split_has_deposit(cfg, v.prof, &v.inventory);
        if !hungry && !deposit {
            return None;
        }
        if hungry && !self.vox_chest_has_food(cfg, chest) {
            return None;
        }
        Some((PHASE_CHEST, (chest[0], chest[1], chest[2])))
    }

    /// A5-3: whether the station store at `job` can take another stack (with the work switch on; a village without stores has no room to give: the alpha-2 walk).
    pub(in crate::world) fn vox_store_has_room(&self, cfg: &VoxConfig, job: Option<[i32; 3]>) -> bool {
        let (Some(job), true) = (job, cfg.parts.work) else { return false };
        let Some(vox) = self.vox.as_ref() else { return false };
        vox.stores.get(&job).is_none_or(|s| s.items.len() < cfg.stores_slots.max(1) as usize)
    }

    /// Whether a chest holds a free slot.
    pub(in crate::world) fn vox_chest_room(&mut self, c: [i32; 3]) -> bool {
        matches!(self.get_block_entity(c[0], c[1], c[2]), Some(BlockEntity::Chest(ch)) if ch.inventory.iter().any(|s| s.is_none()))
    }

    /// Whether a chest holds food.
    fn vox_chest_has_food(&mut self, cfg: &VoxConfig, c: [i32; 3]) -> bool {
        matches!(self.get_block_entity(c[0], c[1], c[2]), Some(BlockEntity::Chest(ch)) if ch.inventory.iter().flatten().any(|s| points_of(cfg, s.id) > 0))
    }

    /// A seat or a waiting cell at the chest for villager `e` (VOX places P2, `places.rs` `Kind::Chest`: two users beside the chest, three waiting cells nearby on the side
    /// of the bell; a full chest is `Full`, never a cell on the chest).
    pub(in crate::world) fn vox_chest_claim(&mut self, e: &EntityBase, bell: Option<[i32; 3]>, chest: [i32; 3], prio: Prio) -> Claim {
        let vk = bell.map_or(i32::MIN, plaza_key);
        self.place_ask(vk, e.id, AnchorKey { kind: Kind::Chest, at: chest }, prio, 0, 0, Ask { near: Some((e.x, e.z)), heart: bell, ..Ask::default() })
    }

    /// The chests of the village that holds `bell`'s chest `first` (up to `chest.max`), else only `first`.
    fn vox_village_chests(&mut self, at: (i32, i32, i32), first: [i32; 3]) -> Vec<[i32; 3]> {
        let mut out = vec![first];
        if let Some(vi) = self.vox_village_at(at.0, at.1, at.2) {
            if let Some(v) = self.vox.as_ref().and_then(|w| w.villages.get(vi)) {
                for p in &v.bell_chests {
                    let q = [p.x, p.y, p.z];
                    if !out.contains(&q) {
                        out.push(q);
                    }
                }
            }
        }
        out
    }

    /// The goal tick of `PHASE_CHEST` (`timer` counts the goal's ticks): walks to its seat beside the chest (or waits on its queue cell, `places.rs`), stands there
    /// `CHEST_DWELL` ticks, then deposits (before the meal) or eats (at the meal). `crop` is unused here.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_chest_tick(
        &mut self,
        cfg: &VoxConfig,
        e: &EntityBase,
        l: &mut LivingBase,
        nav: &mut Navigation,
        ax: &mut AnimalCtx,
        target: (i32, i32, i32),
        _spot: &mut Option<(i32, i32, i32)>,
        timer: &mut i32,
    ) {
        *timer += 1;
        super::show::set_activity(ax, crate::vox_ext::types::act::IDLE);
        let claim = match self.place_of(e.id) {
            Some((k, c)) if k.kind == Kind::Chest => Some(c),
            _ => None,
        };
        let walk = |w: &mut World, nav: &mut Navigation, ax: &AnimalCtx, l: &mut LivingBase, c: [i32; 3], timer: i32| {
            if nav.is_done() || timer % 40 == 1 {
                w.vox_walk_to(e, l, nav, (c[0] as f64 + 0.5, c[1] as f64, c[2] as f64 + 0.5), w.vox_pace(e, ax), ax.safe_fall);
            }
        };
        let near = |c: [i32; 3]| (c[0] as f64 + 0.5 - e.x).powi(2) + (c[1] as f64 - e.y).powi(2) + (c[2] as f64 + 0.5 - e.z).powi(2);
        match claim {
            Some(Claim::Seat { cell, .. }) => {
                // (the walk lasts at most 1200 ticks; then it is at the chest as far as it gets)
                if *timer < CHEST_ARRIVED && near(cell) > 2.25 && *timer < 1200 {
                    walk(self, nav, ax, l, cell, *timer);
                    return;
                }
                if *timer < CHEST_ARRIVED {
                    *timer = CHEST_ARRIVED;
                }
            }
            Some(Claim::Queue { cell, .. }) => {
                // (waiting its turn: it stands on its cell, the refresh of its goal promotes it to a seat when one is free)
                *timer = (*timer).min(CHEST_ARRIVED - 1);
                if near(cell) > 2.25 {
                    walk(self, nav, ax, l, cell, *timer);
                } else {
                    nav.path = None;
                }
                return;
            }
            // (no place: the pick takes the goal away at its next check)
            _ => return,
        }
        nav.path = None;
        // (it takes a moment at the chest: the seat is held while it does)
        if *timer < CHEST_ARRIVED + CHEST_DWELL {
            return;
        }
        let tod = (self.day_time % 24000) as i32;
        let day = self.day_time / 24000;
        let chests = self.vox_village_chests(Self::vox_cell_of(e), [target.0, target.1, target.2]);
        if tod >= cfg.schedule_meal_start {
            self.vox_chest_eat(cfg, ax, &chests, day);
        } else {
            self.vox_chest_deposit(cfg, ax, &chests);
        }
    }

    /// Takes food from the chests up to the ration and eats it; the meal is then done for the day (`meal_day`), fully eaten sets the Food flag.
    fn vox_chest_eat(&mut self, cfg: &VoxConfig, ax: &mut AnimalCtx, chests: &[[i32; 3]], day: i64) {
        let Some(v) = ax.vil.vox.as_deref() else { return };
        let want = rules::ration(cfg, v.prof == Prof::Nitwit, ax.age < 0);
        let mut inv = v.inventory.clone();
        let mut eaten = if v.meal_day == day { v.meal_points } else { 0 };
        tidy(cfg, &mut inv);
        eaten += eat_points(cfg, &mut inv, want - eaten);
        if eaten < want {
            // alpha 5 (A5-3): a producer's own station store feeds it first
            eaten += self.vox_store_meal(cfg, v.job, want - eaten);
        }
        for c in chests {
            if eaten >= want {
                break;
            }
            self.vox_chest_take(cfg, *c, &mut inv, want - eaten);
            eaten += eat_points(cfg, &mut inv, want - eaten);
        }
        let v = vox_mut(ax);
        v.inventory = inv;
        v.meal_day = day;
        v.meal_points = eaten;
        if eaten >= want {
            v.flags |= flag::ATE;
        }
    }

    /// Puts the food role's surplus into the chests; what does not fit stays in the pocket.
    fn vox_chest_deposit(&mut self, cfg: &VoxConfig, ax: &mut AnimalCtx, chests: &[[i32; 3]]) {
        let Some(v) = ax.vil.vox.as_deref() else { return };
        let (mut inv, give) = deposit_split(cfg, v.prof, &v.inventory);
        if give.is_empty() {
            return;
        }
        for s in give {
            for _ in 0..s.size {
                let one = ItemStack::new(s.id, 1, s.metadata);
                if !chests.iter().any(|c| self.vox_chest_put(*c, one.clone())) {
                    super::schedule::add_item(cfg, &mut inv, one);
                }
            }
        }
        vox_mut(ax).inventory = inv;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::{Chunk, Section};
    use crate::vox_ext::{NeedReport, VoxVillage, VoxWorld};
    use std::sync::Arc;

    fn put(w: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32) {
        let c = w.chunks.get_mut(&(x >> 4, z >> 4)).expect("chunk");
        let s = c.sections[(y >> 4) as usize].get_or_insert_with(|| Box::new(Section::new((y >> 4) << 4, true)));
        s.set_block(x & 15, y & 15, z & 15, id);
        if meta != 0 {
            s.set_metadata(x & 15, y & 15, z & 15, meta);
        }
    }

    fn flat() -> World {
        let mut w = World::new(true);
        for cx in -2..=2 {
            for cz in -2..=2 {
                w.insert_chunk(Chunk::empty(cx, cz));
            }
        }
        for x in -32..32 {
            for z in -32..32 {
                for y in 0..=60 {
                    put(&mut w, x, y, z, 1, 0);
                }
            }
        }
        w.difficulty = 2;
        w.vox = Some(Box::new(VoxWorld::new(Arc::new(VoxConfig::default()))));
        w
    }

    fn hut(w: &mut World, ox: i32, oz: i32, wd: i32, dp: i32) {
        for x in -1..=wd {
            for z in -1..=dp {
                for y in 61..=64 {
                    if y == 64 || x == -1 || x == wd || z == -1 || z == dp {
                        put(w, ox + x, y, oz + z, 5, 0);
                    }
                }
            }
        }
        put(w, ox - 1, 61, oz + 1, 64, 0);
        put(w, ox - 1, 62, oz + 1, 64, 8);
        put(w, ox + 1, 61, oz + 1, 26, 8);
    }

    fn villager(w: &mut World, x: f64, z: f64) -> u64 {
        let mut m = w.new_villager(0, x, 61.0, z);
        World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
        w.add_loaded_entity(Entity::PathMob(Box::new(m)));
        w.next_entity_id
    }

    fn ctx(w: &World, id: u64, v: VoxVillager) -> AnimalCtx {
        let Entity::PathMob(m) = &w.entity_map[&id] else { panic!() };
        let mut vil = m.vil.clone();
        vil.vox = Some(super::super::share(v));
        AnimalCtx { kind: MobKind::Villager, age: 0, in_love: 0, attack_target: None, safe_fall: 3, tame: m.tame.clone(), vil, witch_aggressive: false, dmd: None, hunter: false, hunt_cd: std::cell::Cell::new(0) }
    }

    fn chest_items(w: &mut World, c: [i32; 3]) -> Vec<(i32, i32)> {
        match w.get_block_entity(c[0], c[1], c[2]) {
            Some(BlockEntity::Chest(ch)) => ch.inventory.iter().flatten().map(|s| (s.id, s.size)).collect(),
            _ => panic!("a chest"),
        }
    }

    fn fill(w: &mut World, c: [i32; 3], slot: usize, s: ItemStack) {
        if let Some(BlockEntity::Chest(ch)) = w.get_block_entity(c[0], c[1], c[2]) {
            ch.inventory[slot] = Some(s);
        }
    }

    #[test]
    fn the_dawn_scan_finds_two_chests_near_the_bell_and_counts_their_food() {
        let mut w = flat();
        w.vox.as_mut().unwrap().villages.push(VoxVillage { id: 1, center: (0, 61, 0), radius: 32, ..Default::default() });
        put(&mut w, 0, 61, 0, 216, 1);
        put(&mut w, 0, 62, 0, 1, 0);
        for c in [[3, 61, 2], [-2, 61, 1], [4, 61, 4], [12, 61, 0]] {
            put(&mut w, c[0], c[1], c[2], 54, 0);
        }
        put(&mut w, 1, 62, 0, 207, 0);
        fill(&mut w, [3, 61, 2], 0, ItemStack::new(297, 4, 0));
        fill(&mut w, [-2, 61, 1], 0, ItemStack::new(391, 5, 0));
        fill(&mut w, [12, 61, 0], 0, ItemStack::new(297, 9, 0));
        let cfg = Arc::new(VoxConfig::default());
        w.vox_larder_dawn(&cfg, 0, 0);
        let v = &w.vox.as_ref().unwrap().villages[0];
        // at most 2, all inside the 17 x 17 box; the chest 12 blocks away is out
        assert_eq!(v.bell_chests.len(), 2, "{:?}", v.bell_chests);
        assert!(v.bell_chests.iter().all(|p| p.x.abs() <= 8));
        assert!(v.bell_food <= 16 + 5, "{}", v.bell_food);
    }

    #[test]
    fn a_hungry_villager_eats_from_the_chest_and_a_farmer_stocks_it_but_a_full_chest_keeps_the_rest() {
        let mut w = flat();
        let cfg = VoxConfig::default();
        let c = [5, 61, 5];
        put(&mut w, 5, 61, 5, 54, 0);
        fill(&mut w, c, 0, ItemStack::new(297, 2, 0));
        let id = villager(&mut w, 4.5, 4.5);
        let mut ax = ctx(&w, id, VoxVillager::fresh(0));
        w.vox_chest_eat(&cfg, &mut ax, &[c], 0);
        let v = ax.vil.vox.as_ref().unwrap();
        assert!(v.flags & flag::ATE != 0 && v.meal_points >= cfg.needs_food_adult);
        assert_eq!(chest_items(&mut w, c), vec![(297, 1)]);
        // a farmer with 20 loaves keeps 24 points (6 loaves) and the chest takes 14
        let mut f = VoxVillager::fresh(0);
        f.prof = Prof::Farmer;
        f.inventory = vec![ItemStack::new(297, 20, 0)];
        let mut ax = ctx(&w, id, f);
        w.vox_chest_deposit(&cfg, &mut ax, &[c]);
        let left = inventory_points(&cfg, &ax.vil.vox.as_ref().unwrap().inventory);
        assert_eq!(left, cfg.chest_farmer_keep);
        assert_eq!(chest_items(&mut w, c).iter().map(|s| s.1).sum::<i32>(), 1 + 14);
        // a full chest: nothing moves, the pocket keeps it all
        for slot in 0..27 {
            fill(&mut w, c, slot, ItemStack::new(1, 64, 0));
        }
        let mut f = VoxVillager::fresh(0);
        f.prof = Prof::Farmer;
        f.inventory = vec![ItemStack::new(297, 20, 0)];
        let mut ax = ctx(&w, id, f);
        w.vox_chest_deposit(&cfg, &mut ax, &[c]);
        assert_eq!(inventory_points(&cfg, &ax.vil.vox.as_ref().unwrap().inventory), 80);
        // no chest at all is not a crash and eats nothing
        let mut ax = ctx(&w, id, VoxVillager::fresh(0));
        w.vox_chest_eat(&cfg, &mut ax, &[], 0);
        assert!(ax.vil.vox.as_ref().unwrap().flags & flag::ATE == 0);
    }

    #[test]
    fn the_chest_pick_needs_a_chest_a_surplus_or_hunger_and_the_right_hour() {
        let mut w = flat();
        let cfg = VoxConfig::default();
        let c = [5, 61, 5];
        put(&mut w, 5, 61, 5, 54, 0);
        fill(&mut w, c, 0, ItemStack::new(297, 2, 0));
        let id = villager(&mut w, 4.5, 4.5);
        let mut f = VoxVillager::fresh(0);
        f.prof = Prof::Farmer;
        f.bell = Some([4, 61, 4]);
        f.inventory = vec![ItemStack::new(297, 20, 0)];
        let ax = ctx(&w, id, f.clone());
        assert!(w.vox_chest_pick(&cfg, &f, &ax, 9500).is_some());
        assert!(w.vox_chest_pick(&cfg, &f, &ax, 5000).is_none());
        // the surplus gone: nothing to carry
        f.inventory = vec![ItemStack::new(297, 6, 0)];
        assert!(w.vox_chest_pick(&cfg, &f, &ax, 9500).is_none());
        // hungry at the meal with food in the chest: it walks there; once fed it does not
        f.prof = Prof::Unemployed;
        f.inventory.clear();
        assert!(w.vox_chest_pick(&cfg, &f, &ax, 11500).is_some());
        f.flags |= flag::ATE;
        assert!(w.vox_chest_pick(&cfg, &f, &ax, 11500).is_none());
    }

    #[test]
    fn a_full_bell_chest_costs_no_deposit_split_per_pick() {
        let mut w = flat();
        let cfg = VoxConfig::default();
        let c = [5, 61, 5];
        put(&mut w, 5, 61, 5, 54, 0);
        for slot in 0..27 {
            fill(&mut w, c, slot, ItemStack::new(1, 64, 0));
        }
        let id = villager(&mut w, 4.5, 4.5);
        let mut f = VoxVillager::fresh(0);
        f.prof = Prof::Farmer;
        f.bell = Some([4, 61, 4]);
        f.inventory = vec![ItemStack::new(297, 20, 0)];
        let ax = ctx(&w, id, f.clone());
        SPLITS.with(|s| s.set(0));
        for _ in 0..100 {
            assert!(w.vox_chest_pick(&cfg, &f, &ax, 9500).is_none());
        }
        assert_eq!(SPLITS.with(|s| s.get()), 0, "a full chest is checked before the split");
        // a slot freed: the split runs and the farmer walks to the chest
        if let Some(BlockEntity::Chest(ch)) = w.get_block_entity(c[0], c[1], c[2]) {
            ch.inventory[1] = None;
        }
        assert!(w.vox_chest_pick(&cfg, &f, &ax, 9500).is_some());
        assert_eq!(SPLITS.with(|s| s.get()), 1);
    }

    fn rep_unmet(n: Need) -> NeedReport {
        NeedReport { need: n, state: NeedState::Unmet, hint: 0, have: 0, want: 0 }
    }

    #[test]
    fn a_villager_moves_into_the_better_decorated_room_not_a_worse_one_and_only_once_per_two_days() {
        let mut w = flat();
        let cfg = Arc::new(VoxConfig::default());
        hut(&mut w, -10, -10, 2, 2); // a closet
        hut(&mut w, -5, -10, 4, 3); // 4 x 3, bare, nearer
        hut(&mut w, 10, 10, 4, 3); // 4 x 3, with a carpet, a torch and a window
        put(&mut w, 12, 61, 12, 171, 0);
        put(&mut w, 13, 61, 11, 50, 0);
        put(&mut w, 12, 62, 9, 20, 0);
        let id = villager(&mut w, -9.5, -9.5);
        let report = [rep_unmet(Need::HomeSpace)];
        let dawn = |day: i64| super::super::DawnV { cfg: &cfg, id, at: (-9, 61, -9), village: None, day, report: &report, role: None, free_night: false };
        let mut v = VoxVillager::fresh(0);
        v.bed = Some([-9, 61, -9]);
        w.vox_moving_dawn(&dawn(5), &mut v);
        assert_eq!(v.bed, Some([11, 61, 11]), "the decorated room wins over the nearer bare one");
        assert_eq!(v.moved_day, 5);
        // the next day it stays, even with another bad report
        v.bed = Some([-9, 61, -9]);
        w.vox_moving_dawn(&dawn(6), &mut v);
        assert_eq!(v.bed, Some([-9, 61, -9]));
        // two days later it may move again
        w.vox_moving_dawn(&dawn(7), &mut v);
        assert_eq!(v.bed, Some([11, 61, 11]));
        // a bare 4 x 3 room is no reason to take the closet
        let mut w2 = flat();
        hut(&mut w2, -10, -10, 2, 2);
        hut(&mut w2, -5, -10, 4, 3);
        let id2 = villager(&mut w2, -3.5, -9.5);
        let mut v2 = VoxVillager::fresh(0);
        v2.bed = Some([-4, 61, -9]);
        let rep2 = [rep_unmet(Need::HomeDecor)];
        let d = super::super::DawnV { cfg: &cfg, id: id2, at: (-4, 61, -9), village: None, day: 9, report: &rep2, role: None, free_night: false };
        w2.vox_moving_dawn(&d, &mut v2);
        assert_eq!(v2.bed, Some([-4, 61, -9]));
        // a guard is skipped
        let mut g = VoxVillager::fresh(0);
        g.prof = Prof::Guard;
        w.vox_moving_dawn(&dawn(20), &mut g);
        assert_eq!(g.bed, None);
    }

    fn animal(w: &mut World, kind: MobKind, x: f64, z: f64, bred: bool, baby: bool, name: &str) -> u64 {
        let mut a = w.new_animal(kind, x, 61.0, z);
        World::mob_initialize(&mut a);
        if baby {
            let crate::entity::PathMob { base, living, age, kind, .. } = &mut a;
            let k = *kind;
            w.set_breeding_age(base, living, k, age, -24000);
        }
        World::set_position_and_angles(&mut a.base, &mut a.living, x, 61.0, z, 0.0, 0.0);
        a.vil.vox_bred = bred;
        if !name.is_empty() {
            a.living.custom_name = mc_jvm::JString::from(name);
        }
        w.add_loaded_entity(Entity::PathMob(Box::new(a)));
        w.next_entity_id
    }

    fn alive(w: &World, id: u64) -> bool {
        matches!(w.entity_map.get(&id), Some(Entity::PathMob(m)) if !m.base.removed)
    }

    #[test]
    fn the_butcher_culls_only_unnamed_voxbred_adults_above_target_and_keeps_the_minimum() {
        let mut w = flat();
        let cfg = VoxConfig::default();
        let job = [0, 61, 0];
        let id = villager(&mut w, 1.5, 1.5);
        let mut l = match &w.entity_map[&id] {
            Entity::PathMob(m) => m.living.clone(),
            _ => panic!(),
        };
        // 6 adult cows (target 4) and a baby: 2 are player-bred, 1 is named, 2 are VoxBred and unnamed
        let wild = [animal(&mut w, MobKind::Cow, 2.5, 2.5, false, false, ""), animal(&mut w, MobKind::Cow, 3.5, 2.5, false, false, "")];
        let named = animal(&mut w, MobKind::Cow, 4.5, 2.5, true, false, "Bessie");
        let baby = animal(&mut w, MobKind::Cow, 5.5, 2.5, true, true, "");
        let a = animal(&mut w, MobKind::Cow, 6.5, 2.5, true, false, "");
        let b = animal(&mut w, MobKind::Cow, 7.5, 2.5, true, false, "");
        let mut ax = ctx(&w, id, {
            let mut v = VoxVillager::fresh(0);
            v.prof = Prof::Butcher;
            v
        });
        w.vox_slaughter(&cfg, &mut l, &mut ax, job);
        // 5 adults (the baby does not count) > 4: exactly one of the two culls died
        let dead = [a, b].iter().filter(|x| !alive(&w, **x)).count();
        assert_eq!(dead, 1);
        assert!(wild.iter().all(|x| alive(&w, *x)) && alive(&w, named) && alive(&w, baby));
        let meat = super::super::schedule::count_item(&ax.vil.vox.as_ref().unwrap().inventory, 364);
        assert!((1..=3).contains(&meat), "{meat}");
        // 4 adults are left: at the target, nothing more dies
        w.vox_slaughter(&cfg, &mut l, &mut ax, job);
        assert!(wild.iter().all(|x| alive(&w, *x)) && alive(&w, named) && alive(&w, baby));
        assert_eq!([a, b].iter().filter(|x| alive(&w, **x)).count(), 1);
    }

    #[test]
    fn the_breeding_plan_wants_a_pair_below_target_plus_two_and_none_above() {
        let mut w = flat();
        let cfg = VoxConfig::default();
        let job = [0, 61, 0];
        for i in 0..2 {
            animal(&mut w, MobKind::Sheep, 2.5 + i as f64, 2.5, false, false, "");
        }
        assert!(w.vox_pen_plan(&cfg, Prof::Shepherd, job, (1.5, 61.0, 1.5)).is_some());
        // a fletcher keeps chickens, not sheep
        assert!(w.vox_pen_plan(&cfg, Prof::Fletcher, job, (1.5, 61.0, 1.5)).is_none());
        // one sheep is no pair
        let mut w2 = flat();
        animal(&mut w2, MobKind::Sheep, 2.5, 2.5, false, false, "");
        assert!(w2.vox_pen_plan(&cfg, Prof::Shepherd, job, (1.5, 61.0, 1.5)).is_none());
        // 10 sheep (target 8 + 2) stop the breeding
        for i in 0..8 {
            animal(&mut w, MobKind::Sheep, 3.5 + i as f64 * 0.5, 4.5, false, false, "");
        }
        assert!(w.vox_pen_plan(&cfg, Prof::Shepherd, job, (1.5, 61.0, 1.5)).is_none());
    }
}
