//! VOX guard gear (alpha 2, package E2; alpha 5, A5-1): the forge caps of the village's smiths (`VoxVillage::forge_armour` / `forge_weapon`, set at each dawn by
//! `barracks.rs`) set the tier of a billeted guard; any other guard wears at most leather and a stone sword. No ingots from players (user round 17).
//!
//! Alpha 5 (`vox-village-work`): a guard with a post keeps its gear in the post's store (`stores.rs`) and wears it only on duty (`duty.rs`): `vox_gear_up` takes the best
//! sound piece of each slot out of the store, `vox_gear_down` puts the body's gear back. The free starter kit (what the forge caps allowed) goes into a post's store when its
//! guard is hired. A night on duty wears each piece (`gear.wear-night` points of `gear.durability`, as real item damage); a worn-out piece stays in the store until a smith
//! repairs it (A5-3). The gear is lost with the guard (`vox_villager_died` drops the store).

use super::guards::{damage_of, guard_damage, health_of};
use super::DawnV;
use super::*;
use crate::vox_ext::forge::guard_gear;
use crate::vox_ext::work::{GearPiece, GearSlot};

/// H2 (F7): the pieces of the five a night on duty wears (no setting: part of the overhaul, user 2026-11-16).
const NIGHT_PIECES: i32 = 2;
/// H2 (F7): the wear a sword takes for each blow that lands.
const SWORD_WEAR_STRIKE: i32 = 1;

/// What each of the [`NIGHT_PIECES`] takes: the night's `gear.wear-night` of all five pieces, spread over two of them.
fn night_piece_wear(cfg: &VoxConfig) -> i32 {
    cfg.gear_wear_night * 5 / NIGHT_PIECES
}

/// Armour item ids by tier (leather, chain, iron, diamond), helmet first.
pub(super) const ARMOUR: [i32; 4] = [298, 302, 306, 310];
/// Sword ids by tier (wood, stone, iron, diamond).
pub(super) const SWORDS: [i32; 4] = [268, 272, 267, 276];

/// The slot and the tier (0 leather / wood .. 3 diamond) of a piece of guard gear, by item id.
pub fn gear_of(id: i32) -> Option<(GearSlot, i32)> {
    if (298..=313).contains(&id) {
        let off = id - 298;
        let slot = [GearSlot::Helmet, GearSlot::Chest, GearSlot::Legs, GearSlot::Boots][(off % 4) as usize];
        return Some((slot, off / 4));
    }
    SWORDS.iter().position(|&s| s == id).map(|t| (GearSlot::Weapon, t as i32))
}

/// Where a slot sits in `LivingBase::equipment` (0 hand, 1 boots .. 4 helmet).
fn equip_index(slot: GearSlot) -> usize {
    match slot {
        GearSlot::Weapon => 0,
        GearSlot::Boots => 1,
        GearSlot::Legs => 2,
        GearSlot::Chest => 3,
        GearSlot::Helmet => 4,
    }
}

/// The item id of a piece of gear of `slot` and `tier` (armour in tiers 0..=3, a weapon likewise).
pub fn gear_id(slot: GearSlot, tier: i32) -> i32 {
    let t = tier.clamp(0, 3) as usize;
    match slot {
        GearSlot::Weapon => SWORDS[t],
        GearSlot::Helmet => ARMOUR[t],
        GearSlot::Chest => ARMOUR[t] + 1,
        GearSlot::Legs => ARMOUR[t] + 2,
        GearSlot::Boots => ARMOUR[t] + 3,
    }
}

/// The condition of a stack of gear in percent (100 new, 0 used up).
pub fn condition_pct(st: &ItemStack) -> i32 {
    let m = max_damage(st.id);
    if m <= 0 {
        return 100;
    }
    ((m - st.metadata.clamp(0, m)) * 100) / m
}

/// What a piece is worth when a post chooses between two of one slot: the tier first, then the condition.
pub fn gear_value(st: &ItemStack) -> i32 {
    gear_of(st.id).map_or(0, |(_, t)| t * 1000) + condition_pct(st)
}

/// A smith's day of repair on one stack (`gear.repair-per-day` points of `gear.durability`, as real item damage; at least 1).
pub fn repair_stack(cfg: &VoxConfig, st: &mut ItemStack) {
    let m = max_damage(st.id);
    if m <= 0 || st.metadata <= 0 {
        return;
    }
    let dur = i64::from(cfg.gear_durability.max(1));
    let d = ((i64::from(m) * i64::from(cfg.gear_repair_per_day) + dur - 1) / dur).max(1) as i32;
    st.metadata = (st.metadata - d).max(0);
}

fn max_damage(id: i32) -> i32 {
    crate::item::by_id(id).map_or(0, |p| p.max_damage)
}

/// Whether a stack of gear is used up (its damage at its maximum): it stays in the store until it is repaired.
pub(super) fn worn_out(st: &ItemStack) -> bool {
    let m = max_damage(st.id);
    m > 0 && st.metadata >= m
}

/// The real item damage of a stack after `points` more wear of `gear.durability` (at least one more damage for any wear).
pub(super) fn wear_stack(cfg: &VoxConfig, st: &mut ItemStack, points: i32) {
    let m = max_damage(st.id);
    if m <= 0 || points <= 0 {
        return;
    }
    let dur = i64::from(cfg.gear_durability.max(1));
    let wear = ((i64::from(st.metadata) * dur + i64::from(m) - 1) / i64::from(m)) as i32;
    let mut p = GearPiece { slot: GearSlot::Weapon, tier: 0, wear };
    p.wear_by(cfg, points);
    st.metadata = p.item_damage(cfg, m).max(st.metadata + 1).min(m);
}

impl World {
    /// The gear slot of the guard's dawn evaluation: sets `guard.armour_tier` / `weapon_tier` and the equipment. Runs after `vox_guard_dawn` (morale, ranks).
    /// (The brief: gear changes at the muster; the dawn applies them here because E1's muster hook is a separate file.) With the work switch a guard that has a post
    /// keeps its gear in the post's store instead (`vox_duty_dawn`).
    pub(in crate::world) fn vox_gear_dawn(&mut self, d: &DawnV, l: &mut LivingBase, v: &mut VoxVillager) {
        if super::duty::duty_applies(d.cfg, v) {
            self.vox_duty_dawn(d, l, v);
            return;
        }
        let billeted = v.guard.as_ref().is_some_and(|g| g.billet.is_some());
        let (at, wt) = self.vox_guard_stats(d.cfg, l, v, d.village, billeted);
        if let Some(g) = v.guard.as_mut() {
            (g.armour_tier, g.weapon_tier) = (at, wt);
        }
    }

    /// The health a guard has by level and clothing; the dawn's part of `vox_guard_stats`.
    fn vox_guard_health(&mut self, cfg: &VoxConfig, l: &mut LivingBase, v: &VoxVillager, village: Option<usize>) {
        let mut max = health_of(cfg, v.level);
        if cfg.parts.village_life {
            // E4 clothing: the village's leatherworker level adds max health (a guard's max health is set here, not by a modifier)
            let cl = village.and_then(|i| self.vox.as_ref().and_then(|w| w.villages.get(i))).map_or(0, |r| r.clothing_level);
            max += super::clothing::health_bonus(cfg, cl);
        }
        if (l.max_health - max).abs() > f32::EPSILON {
            l.max_health = max;
            l.max_health_dirty = true;
        }
        l.health = l.health.min(max);
    }

    /// The guard's health, damage and gear (plan 1.8, round 17): a billeted guard wears the village's forge caps (`min(level tier, forge quality)` of the best
    /// smith), any other guard at most leather and a stone sword. Drop chances 0.
    pub(in crate::world) fn vox_guard_stats(&mut self, cfg: &VoxConfig, l: &mut LivingBase, v: &VoxVillager, village: Option<usize>, billeted: bool) -> (i32, i32) {
        let (cap_a, cap_w) = village.and_then(|i| self.vox.as_ref().and_then(|w| w.villages.get(i))).map_or((0, 0), |r| (r.forge_armour as i32, r.forge_weapon as i32));
        let (at, wt) = guard_gear(billeted, cap_a, cap_w);
        let morale = v.guard.as_ref().map_or(cfg.morale_start, |g| g.morale);
        self.vox_guard_health(cfg, l, v, village);
        l.attack_damage = Some(damage_of(cfg, v.level, wt, morale));
        l.equipment[0] = Some(ItemStack::new(SWORDS[wt as usize], 1, 0));
        for slot in 1..=4usize {
            l.equipment[slot] = Some(ItemStack::new(ARMOUR[at as usize] + (4 - slot as i32), 1, 0));
        }
        l.drop_chances = [0.0; 5];
        (at, wt)
    }

    /// The dawn of a guard under the duty system (A5-1): its health; a guard that is off duty but wears gear (a save from before alpha 5, or an interrupted visit) puts it
    /// into its post's store; the target range follows the duty (8 off, 16 on).
    fn vox_duty_dawn(&mut self, d: &DawnV, l: &mut LivingBase, v: &mut VoxVillager) {
        self.vox_guard_health(d.cfg, l, v, d.village);
        let Some(post) = v.job else { return };
        // H2 (F7): the wear of the night that just ended, for a guard that was on duty in it (the night watch, a patrol, the day watch that stayed on)
        if v.flags & crate::vox_ext::types::flag::NIGHT_DUTY != 0 || v.duty == crate::vox_ext::types::duty::ON {
            v.flags &= !crate::vox_ext::types::flag::NIGHT_DUTY;
            self.vox_night_wear(d.cfg, l, post, d.id, d.day);
        }
        if v.duty == crate::vox_ext::types::duty::OFF {
            if l.equipment.iter().flatten().any(|s| gear_of(s.id).is_some()) {
                self.vox_gear_down(d.cfg, l, v, post);
            }
            l.follow_base = super::duty::OFF_DUTY_RANGE;
        }
        l.attack_damage = Some(guard_damage(d.cfg, v, l));
    }

    /// A new post's free starter kit goes into its store (what the forge caps allowed a guard with that billet): idempotent, only a post with no store gets one.
    pub(in crate::world) fn vox_post_seed(&mut self, post: [i32; 3], village: Option<usize>, billeted: bool) {
        let Some(vox) = self.vox.as_mut() else { return };
        if vox.stores.contains_key(&post) {
            return;
        }
        let (cap_a, cap_w) = village.and_then(|i| vox.villages.get(i)).map_or((0, 0), |r| (i32::from(r.forge_armour), i32::from(r.forge_weapon)));
        // (the free kit is at least leather and a stone sword, ALPHA5 1.2)
        let (at, wt) = guard_gear(billeted, cap_a, cap_w);
        let wt = wt.max(1);
        let prof = Prof::Guard.id();
        for slot in 1..=4i32 {
            vox.store_put(post, prof, &ItemStack::new(ARMOUR[at as usize] + (4 - slot), 1, 0));
        }
        vox.store_put(post, prof, &ItemStack::new(SWORDS[wt as usize], 1, 0));
    }

    /// The guard puts its gear on: the best sound piece of each slot out of the post's store (a slot already worn is left alone). A night's duty wears each piece first.
    pub(in crate::world) fn vox_gear_up(&mut self, cfg: &VoxConfig, l: &mut LivingBase, v: &mut VoxVillager, post: [i32; 3], village: Option<usize>, night: bool) {
        let billeted = v.guard.as_ref().is_some_and(|g| g.billet.is_some());
        self.vox_post_seed(post, village, billeted);
        let _ = night;
        let Some(vox) = self.vox.as_mut() else { return };
        for slot in GearSlot::ALL {
            let idx = equip_index(slot);
            if l.equipment[idx].is_some() {
                continue;
            }
            let best = vox
                .store_view(post)
                .and_then(|s| s.items.iter().filter(|st| !worn_out(st)).filter_map(|st| gear_of(st.id).filter(|g| g.0 == slot).map(|(_, t)| (t, -st.metadata, st.id))).max());
            if let Some((_, neg, id)) = best {
                if vox.store_take(post, id, -neg, 1) == 1 {
                    // (H2: the night's wear is no longer taken here: the dawn takes it, `vox_night_wear`)
                    l.equipment[idx] = Some(ItemStack::new(id, 1, -neg));
                }
            }
        }
        l.drop_chances = [0.0; 5];
        Self::vox_gear_tiers(cfg, l, v);
        self.vox_post_worn(post, l);
    }

    /// A5-3: a guard post's store records how many pieces the guard wears now (`Store::fill`), so the smiths do not make a second set for a guard on duty.
    pub(super) fn vox_post_worn(&mut self, post: [i32; 3], l: &LivingBase) {
        let worn = l.equipment.iter().flatten().filter(|s| gear_of(s.id).is_some()).count() as u8;
        if let Some(s) = self.vox.as_mut().and_then(|v| v.stores.get_mut(&post)) {
            s.fill = worn;
        }
    }

    /// A5-3: a blow on a guard wears the armour it has on (`gear.wear-hurt` points per piece). One branch for any villager hit; nothing without the overhaul.
    pub(in crate::world) fn vox_guard_hit_wear(&mut self, l: &mut LivingBase) {
        let Some(cfg) = self.vox.as_ref().filter(|v| v.cfg.parts.work && v.cfg.gear_wear_hurt > 0).map(|v| v.cfg.clone()) else { return };
        for slot in 1..=4usize {
            if let Some(st) = l.equipment[slot].as_mut().filter(|s| gear_of(s.id).is_some()) {
                wear_stack(&cfg, st, cfg.gear_wear_hurt);
            }
        }
    }

    /// H2 (F7): a night on duty wears two of the five pieces (`gear.wear-night` for the five pieces, split over the two), chosen by a hash of the guard and the day and the next slot, so the pieces
    /// of a set do not cross `gear.repair-below` on the same night. A piece the guard has on is worn on the body, else the best sound one of the slot in its post's store.
    pub(in crate::world) fn vox_night_wear(&mut self, cfg: &VoxConfig, l: &mut LivingBase, post: [i32; 3], id: u64, day: i64) {
        if !cfg.parts.work || cfg.gear_wear_night <= 0 {
            return;
        }
        let k = (crate::vox_ext::beats::mix(id, day as u64) % 5) as usize;
        for slot in [GearSlot::ALL[k], GearSlot::ALL[(k + 1) % 5]] {  // NIGHT_PIECES = 2
            let idx = equip_index(slot);
            if let Some(st) = l.equipment[idx].as_mut().filter(|s| gear_of(s.id).is_some_and(|g| g.0 == slot)) {
                wear_stack(cfg, st, night_piece_wear(cfg));
            } else if let Some(s) = self.vox.as_mut().and_then(|w| w.stores.get_mut(&post)) {
                if let Some(st) = s.items.iter_mut().filter(|st| !worn_out(st) && gear_of(st.id).is_some_and(|g| g.0 == slot)).max_by_key(|st| gear_value(st)) {
                    wear_stack(cfg, st, night_piece_wear(cfg));
                }
            }
        }
    }

    /// H2 (F7, #10): a blow that lands wears the sword the guard holds (`SWORD_WEAR_STRIKE`). Nothing without the overhaul or the work switch.
    pub(in crate::world) fn vox_guard_strike_wear(&mut self, l: &mut LivingBase) {
        let Some(cfg) = self.vox.as_ref().filter(|v| v.cfg.parts.work).map(|v| v.cfg.clone()) else { return };
        if let Some(st) = l.equipment[0].as_mut().filter(|s| gear_of(s.id).is_some()) {
            wear_stack(&cfg, st, SWORD_WEAR_STRIKE);
        }
    }

    /// The guard takes its gear off into the post's store (a piece the store has no room for stays on).
    pub(in crate::world) fn vox_gear_down(&mut self, cfg: &VoxConfig, l: &mut LivingBase, v: &mut VoxVillager, post: [i32; 3]) {
        if let Some(vox) = self.vox.as_mut() {
            for slot in GearSlot::ALL {
                let idx = equip_index(slot);
                let Some(st) = l.equipment[idx].take() else { continue };
                if st.id == super::fletcher::BOW {
                    // (the archer's bow in hand is a copy: the store holds the bow, and the sword it put away comes back at the next gear-up)
                    continue;
                }
                if gear_of(st.id).is_some() && vox.store_put(post, Prof::Guard.id(), &st) == 0 {
                    continue;
                }
                l.equipment[idx] = Some(st);
            }
        }
        Self::vox_gear_tiers(cfg, l, v);
        self.vox_post_worn(post, l);
    }

    /// `armour_tier` / `weapon_tier` (the record's, what the Ledger and the damage read) from what the body wears, and the damage that follows.
    pub(super) fn vox_gear_tiers(cfg: &VoxConfig, l: &mut LivingBase, v: &mut VoxVillager) {
        let tier_at = |l: &LivingBase, i: usize| l.equipment[i].as_ref().and_then(|s| gear_of(s.id)).map(|g| g.1);
        let armour = (1..=4).filter_map(|i| tier_at(l, i)).min().unwrap_or(0);
        let weapon = tier_at(l, 0).unwrap_or(0);
        if let Some(g) = v.guard.as_mut() {
            (g.armour_tier, g.weapon_tier) = (armour, weapon);
        }
        l.attack_damage = Some(guard_damage(cfg, v, l));
    }
}
