//! VOX food and families (plan 1.12 and the user's round 17): the personal 8-slot inventory, the evening meal, sharing (1.14), the food chest near the bell
//! that the food roles stock and the hungry eat from, and 1.14 breeding paid in food points with a free bed.

use super::rules;
use super::schedule::{add_item, take_item, vox_mut};
use super::*;
use crate::block_entity::BlockEntity;
use crate::entity::PathMob;
use crate::vox_ext::types::flag;
use std::sync::Arc;

/// The food points of every food item of the plan (bread, vegetables) and of the fish and meat the food roles bring (round 17).
pub fn points_of(cfg: &VoxConfig, item: i32) -> i32 {
    if cfg.parts.village_life {
        // alpha 2 (E3, round 17): the points come from the settings (cooked fish 2, chicken 3, pork 4, steak 4)
        return match item {
            350 => cfg.food_points_fish,
            366 => cfg.food_points_chicken,
            320 => cfg.food_points_pork,
            364 => cfg.food_points_steak,
            i => rules::food_points(cfg, i),
        };
    }
    match item {
        // cooked fish, cooked porkchop, steak, cooked chicken
        350 => 3,
        320 | 364 => 4,
        366 => 3,
        i => rules::food_points(cfg, i),
    }
}

pub fn inventory_points(cfg: &VoxConfig, inv: &[ItemStack]) -> i32 {
    inv.iter().map(|s| points_of(cfg, s.id) * s.size).sum()
}

/// 3 wheat become a bread (plan 1.12).
pub fn tidy(cfg: &VoxConfig, inv: &mut Vec<ItemStack>) {
    let per = cfg.food_wheat_per_bread.max(1);
    while super::schedule::count_item(inv, 296) >= per {
        take_item(inv, 296, per);
        add_item(cfg, inv, ItemStack::new(297, 1, 0));
    }
}

/// Eats items out of an inventory until `want` points are eaten; returns the points eaten (the smallest item that is enough, else the biggest).
pub fn eat_points(cfg: &VoxConfig, inv: &mut Vec<ItemStack>, want: i32) -> i32 {
    let mut eaten = 0;
    while eaten < want {
        let left = want - eaten;
        let pick = inv
            .iter()
            .enumerate()
            .filter(|(_, s)| points_of(cfg, s.id) > 0)
            .min_by_key(|(_, s)| {
                let p = points_of(cfg, s.id);
                if p >= left {
                    (0, p)
                } else {
                    (1, -p)
                }
            })
            .map(|(i, _)| i);
        let Some(i) = pick else { break };
        eaten += points_of(cfg, inv[i].id);
        inv[i].size -= 1;
        if inv[i].size <= 0 {
            inv.remove(i);
        }
    }
    eaten
}

/// What a food role puts into the bell chest at the end of work (alpha 2, E3): wheat becomes bread first; a farmer keeps `chest_farmer_keep` food points and
/// deposits the rest, a fisherman and a butcher deposit all their food (the chest feeds them at the meal). Returns (what it keeps, what it deposits).
pub fn deposit_split(cfg: &VoxConfig, prof: Prof, inv: &[ItemStack]) -> (Vec<ItemStack>, Vec<ItemStack>) {
    let mut keep_inv = inv.to_vec();
    tidy(cfg, &mut keep_inv);
    let mut give: Vec<ItemStack> = Vec::new();
    if !matches!(prof, Prof::Farmer | Prof::Fisherman | Prof::Butcher) {
        return (keep_inv, give);
    }
    let keep = if prof == Prof::Farmer { cfg.chest_farmer_keep } else { 0 };
    loop {
        let total = inventory_points(cfg, &keep_inv);
        let pick = keep_inv.iter().enumerate().filter(|(_, s)| points_of(cfg, s.id) > 0 && total - points_of(cfg, s.id) >= keep).min_by_key(|(_, s)| points_of(cfg, s.id)).map(|(i, _)| i);
        let Some(i) = pick else { break };
        let one = ItemStack::new(keep_inv[i].id, 1, keep_inv[i].metadata);
        keep_inv[i].size -= 1;
        if keep_inv[i].size <= 0 {
            keep_inv.remove(i);
        }
        match give.iter_mut().find(|g| g.id == one.id && g.metadata == one.metadata) {
            Some(g) => g.size += 1,
            None => give.push(one),
        }
    }
    (keep_inv, give)
}

impl World {
    /// The chest near a bell (within 8 blocks, 3 vertically), cached for the day.
    pub(in crate::world) fn vox_bell_chest(&mut self, bell: (i32, i32, i32)) -> Option<[i32; 3]> {
        let day = self.day_time / 24000;
        let key = [bell.0, bell.1, bell.2];
        if let Some((d, c)) = self.vox.as_ref().and_then(|v| v.chests.get(&key)) {
            if *d == day {
                return *c;
            }
        }
        let village_life = self.vox.as_ref().is_some_and(|v| v.cfg.parts.village_life);
        let mut found = None;
        'scan: for r in 1..=8i32 {
            for dy in -3..=3 {
                for dx in -r..=r {
                    for dz in -r..=r {
                        if dx.abs().max(dz.abs()) != r {
                            continue;
                        }
                        let id = self.vox_block(bell.0 + dx, bell.1 + dy, bell.2 + dz);
                        if id == 54 || id == 146 || (village_life && id == 207) {
                            found = Some([bell.0 + dx, bell.1 + dy, bell.2 + dz]);
                            break 'scan;
                        }
                    }
                }
            }
        }
        if let Some(v) = self.vox.as_mut() {
            v.chests.insert(key, (day, found));
        }
        found
    }

    /// Takes up to `points` food points out of a chest into `inv`; returns the points taken.
    pub(in crate::world) fn vox_chest_take(&mut self, cfg: &VoxConfig, c: [i32; 3], inv: &mut Vec<ItemStack>, points: i32) -> i32 {
        let got = self.vox_chest_take_inner(cfg, c, inv, points);
        if got > 0 {
            self.vox_chest_changed(c[0], c[1], c[2]);
        }
        got
    }

    fn vox_chest_take_inner(&mut self, cfg: &VoxConfig, c: [i32; 3], inv: &mut Vec<ItemStack>, points: i32) -> i32 {
        let Some(BlockEntity::Chest(ch)) = self.get_block_entity(c[0], c[1], c[2]) else { return 0 };
        let mut got = 0;
        for slot in ch.inventory.iter_mut() {
            while got < points {
                let Some(s) = slot.as_mut() else { break };
                let p = points_of(cfg, s.id);
                if p == 0 || s.size <= 0 {
                    break;
                }
                if add_item(cfg, inv, ItemStack::new(s.id, 1, s.metadata)) > 0 {
                    return got;
                }
                s.size -= 1;
                got += p;
                if s.size <= 0 {
                    *slot = None;
                }
            }
        }
        got
    }

    pub(in crate::world) fn vox_chest_put(&mut self, c: [i32; 3], stack: ItemStack) -> bool {
        let done = self.vox_chest_put_inner(c, stack);
        if done {
            self.vox_chest_changed(c[0], c[1], c[2]);
        }
        done
    }

    fn vox_chest_put_inner(&mut self, c: [i32; 3], stack: ItemStack) -> bool {
        let Some(BlockEntity::Chest(ch)) = self.get_block_entity(c[0], c[1], c[2]) else { return false };
        for s in ch.inventory.iter_mut().flatten() {
            if s.id == stack.id && s.metadata == stack.metadata && s.size + stack.size <= 64 {
                s.size += stack.size;
                return true;
            }
        }
        if let Some(slot) = ch.inventory.iter_mut().find(|s| s.is_none()) {
            *slot = Some(stack);
            return true;
        }
        false
    }

    /// The evening meal (plan 1.3): the full ration from the own inventory, else from the food chest at the bell. Sets the Food flag.
    pub(in crate::world) fn vox_meal(&mut self, cfg: &VoxConfig, _e: &EntityBase, ax: &mut AnimalCtx, bell: (i32, i32, i32), day: i64) {
        let Some(v) = ax.vil.vox.as_deref() else { return };
        if v.flags & flag::ATE != 0 {
            return;
        }
        let want = rules::ration(cfg, v.prof == Prof::Nitwit, ax.age < 0);
        let mut inv = v.inventory.clone();
        let mut eaten = if v.meal_day == day { v.meal_points } else { 0 };
        tidy(cfg, &mut inv);
        eaten += eat_points(cfg, &mut inv, want - eaten);
        if eaten < want {
            // alpha 5 (A5-3): a producer's own station store feeds it first
            eaten += self.vox_store_meal(cfg, v.job, want - eaten);
        }
        if eaten < want {
            if let Some(c) = self.vox_bell_chest(bell) {
                let got = self.vox_chest_take(cfg, c, &mut inv, want - eaten);
                let _ = got;
                eaten += eat_points(cfg, &mut inv, want - eaten);
            }
        }
        let v = vox_mut(ax);
        v.inventory = inv;
        v.meal_day = day;
        v.meal_points = eaten;
        if eaten >= want {
            v.flags |= flag::ATE;
        }
    }

    /// A5-3: eats up to `points` out of the store at the villager's workstation (a producer's food); returns the points eaten. Nothing without a store or the work switch.
    pub(in crate::world) fn vox_store_meal(&mut self, cfg: &VoxConfig, job: Option<[i32; 3]>, points: i32) -> i32 {
        let (Some(job), true) = (job, cfg.parts.work) else { return 0 };
        let Some(s) = self.vox.as_mut().and_then(|w| w.stores.get_mut(&job)) else { return 0 };
        let mut got = 0;
        while got < points {
            let Some(st) = s.items.iter().filter(|st| points_of(cfg, st.id) > 0).min_by_key(|st| points_of(cfg, st.id)).map(|st| (st.id, st.metadata)) else { break };
            if s.take(st.0, st.1, 1) == 0 {
                break;
            }
            let mut one = vec![ItemStack::new(st.0, 1, st.1)];
            got += eat_points(cfg, &mut one, points - got);
        }
        s.items.retain(|st| st.size > 0);
        got
    }

    /// The food roles stock the chest at the bell with what they have beyond their ration, the breeding spare and a margin (round 17).
    pub(in crate::world) fn vox_deposit(&mut self, cfg: &VoxConfig, ax: &mut AnimalCtx, bell: (i32, i32, i32)) {
        let Some(v) = ax.vil.vox.as_deref() else { return };
        if !matches!(v.prof, Prof::Farmer | Prof::Fisherman | Prof::Butcher) {
            return;
        }
        let keep = rules::ration(cfg, false, false) + cfg.breed_spare_points + cfg.breed_cost;
        let mut inv = v.inventory.clone();
        tidy(cfg, &mut inv);
        if inventory_points(cfg, &inv) <= keep {
            return;
        }
        let Some(c) = self.vox_bell_chest(bell) else { return };
        let mut moved = false;
        while inventory_points(cfg, &inv) > keep {
            // the smallest food item that leaves the keep intact
            let Some(i) = inv.iter().position(|s| points_of(cfg, s.id) > 0 && inventory_points(cfg, &inv) - points_of(cfg, s.id) >= keep) else { break };
            let one = ItemStack::new(inv[i].id, 1, inv[i].metadata);
            if !self.vox_chest_put(c, one) {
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

    /// 1.14 sharing: a villager with plenty hands food to a neighbour who is short (plan 1.12).
    pub(in crate::world) fn vox_share(&mut self, cfg: &VoxConfig, e: &EntityBase, ax: &mut AnimalCtx) {
        let Some(v) = ax.vil.vox.as_deref() else { return };
        if inventory_points(cfg, &v.inventory) < cfg.food_share_give {
            return;
        }
        for id in self.vox_villagers_near(e.x, e.y, e.z, 6.0, 3.0) {
            let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&id) else { continue };
            let Some(arc) = m.vil.vox.as_mut() else { continue };
            if m.age < 0 || inventory_points(cfg, &arc.inventory) >= cfg.food_share_take {
                continue;
            }
            // the biggest item the giver can spare
            let give = {
                let mine = &ax.vil.vox.as_ref().expect("a VOX villager").inventory;
                mine.iter().filter(|s| points_of(cfg, s.id) > 0).max_by_key(|s| points_of(cfg, s.id)).map(|s| s.id)
            };
            let Some(item) = give else { return };
            let rest = add_item(cfg, &mut Arc::make_mut(arc).inventory, ItemStack::new(item, 1, 0));
            if rest == 0 {
                take_item(&mut vox_mut(ax).inventory, item, 1);
            }
            return;
        }
    }

    /// 1.14 breeding (plan 1.12): two adults close together, each with the spare points above tonight's ration, and a bed nobody claims within reach:
    /// each pays `breed_cost` points and a baby appears.
    pub(in crate::world) fn vox_try_breed(&mut self, cfg: &VoxConfig, e: &EntityBase, l: &mut LivingBase, ax: &mut AnimalCtx, day: i64) {
        let Some(v) = ax.vil.vox.as_deref() else { return };
        if ax.age != 0 || v.bred_day == day || matches!(v.prof, Prof::Guard) {
            return;
        }
        let need = rules::ration(cfg, v.prof == Prof::Nitwit, false) + cfg.breed_spare_points;
        if inventory_points(cfg, &v.inventory) < need {
            return;
        }
        let my_uuid = e.id;
        let my_bed = v.bed;
        let mut partner = None;
        for id in self.vox_villagers_near(e.x, e.y, e.z, 6.0, 3.0) {
            let Some(Entity::PathMob(m)) = self.entity_map.get(&id) else { continue };
            let Some(pv) = m.vil.vox.as_deref() else { continue };
            let pneed = rules::ration(cfg, pv.prof == Prof::Nitwit, false) + cfg.breed_spare_points;
            if m.age == 0 && pv.bred_day != day && !matches!(pv.prof, Prof::Guard) && inventory_points(cfg, &pv.inventory) >= pneed {
                partner = Some(id);
                break;
            }
        }
        let Some(pid) = partner else { return };
        // a free bed: nobody's claim, a head block with room above
        let (ex, ey, ez) = Self::vox_cell_of(e);
        let beds = self.vox_poi_near(ex, ey, ez, cfg.breed_bed_radius, 16, |id| id == 26);
        // K1 (children, `kids.rs`): a child sleeps in the family's bed and holds a free bed for when it grows up: a birth needs one more free bed than there are
        // children around (else one free bed licensed a birth every day)
        let kids = if cfg.parts.work { self.vox_kids_near(ex, ey, ez, cfg.breed_bed_radius) } else { 0 };
        let mut free = 0;
        for b in beds.iter().take(24) {
            if my_bed == Some([b.x, b.y, b.z]) {
                continue;
            }
            if self.vox_claimed_by_other(false, [b.x, b.y, b.z], my_uuid) {
                continue;
            }
            if self.vox_block(b.x, b.y + 1, b.z) == 0 && self.vox_block(b.x, b.y + 2, b.z) == 0 {
                free += 1;
                if free > kids {
                    break;
                }
            }
        }
        if free <= kids {
            return;
        }
        // pay
        {
            let v = vox_mut(ax);
            eat_points(cfg, &mut v.inventory, cfg.breed_cost);
            v.bred_day = day;
        }
        let mut child_vox = VoxVillager::fresh(-1);
        if cfg.jobs_nitwit_one_in > 0 && l.random.next_int_bounded(cfg.jobs_nitwit_one_in) == 0 {
            child_vox.prof = Prof::Nitwit;
        }
        if cfg.parts.work {
            // K1: born fed (the parents paid for it): no meal on its first evening, no missed meal at its first dawn
            child_vox.flags |= flag::ATE;
        }
        if let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&pid) {
            if let Some(arc) = m.vil.vox.as_mut() {
                let pv = Arc::make_mut(arc);
                eat_points(cfg, &mut pv.inventory, cfg.breed_cost);
                pv.bred_day = day;
            }
        }
        self.vox_spawn_baby(e.x, e.y, e.z, child_vox);
        self.entity_notify(EntityEvent::Status { entity: e.network_id, status: 12 });
        self.vox_moment_birth(e, ax, pid);
    }

    /// A newborn villager (age -24000) carrying a `Vox` record.
    pub(in crate::world) fn vox_spawn_baby(&mut self, x: f64, y: f64, z: f64, vox: VoxVillager) -> Option<u64> {
        let baby_age = self.vox_baby_age();
        let mut child = self.new_villager(0, 0.0, 0.0, 0.0);
        Self::mob_initialize(&mut child);
        // (the vanilla draw stays; VOX-JOBLESS: the look is the record's profession, generic for a newborn)
        let _ = child.living.random.next_int_bounded(5);
        child.vil.profession = vox.prof.family();
        {
            let PathMob { base, living, age, kind, .. } = &mut child;
            let k = *kind;
            self.set_breeding_age(base, living, k, age, baby_age);
        }
        Self::set_position_and_angles(&mut child.base, &mut child.living, x, y, z, 0.0, 0.0);
        child.vil.vox = Some(Arc::new(vox));
        self.add_entity_id(Entity::PathMob(Box::new(child)))
    }

    /// Whether another villager (not the one with `me`) holds a claim on a bed or a job block.
    pub(in crate::world) fn vox_claimed_by_other(&self, job: bool, pos: [i32; 3], me: u64) -> bool {
        // A4-6: a player's spawn bed counts as claimed for good (a villager that held it lets it go in the claim pass)
        if !job && self.vox_is_spawn_bed(pos) {
            return true;
        }
        let ids = self.vox_villagers_near(pos[0] as f64, pos[1] as f64, pos[2] as f64, 64.0, 24.0);
        for id in ids {
            let Some(Entity::PathMob(m)) = self.entity_map.get(&id) else { continue };
            if id == me {
                continue;
            }
            if let Some(v) = m.vil.vox.as_deref() {
                if (job && v.job == Some(pos)) || (!job && v.bed == Some(pos)) {
                    return true;
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheat_becomes_bread_and_a_meal_eats_the_ration() {
        let cfg = VoxConfig::default();
        let mut inv = vec![ItemStack::new(296, 7, 0)];
        tidy(&cfg, &mut inv);
        assert_eq!(super::super::schedule::count_item(&inv, 297), 2);
        assert_eq!(super::super::schedule::count_item(&inv, 296), 1);
        // the adult ration is 4: one bread
        let eaten = eat_points(&cfg, &mut inv, cfg.needs_food_adult);
        assert_eq!(eaten, 4);
        assert_eq!(super::super::schedule::count_item(&inv, 297), 1);
        // too little: it eats what there is
        let mut poor = vec![ItemStack::new(391, 2, 0)];
        assert_eq!(eat_points(&cfg, &mut poor, 4), 2);
        assert!(poor.is_empty());
    }

    #[test]
    fn points_count_bread_carrots_and_the_food_roles_output() {
        let cfg = VoxConfig::default();
        let inv = vec![ItemStack::new(297, 2, 0), ItemStack::new(391, 3, 0), ItemStack::new(350, 1, 0), ItemStack::new(1, 5, 0)];
        assert_eq!(inventory_points(&cfg, &inv), 8 + 3 + 2);
    }
}
