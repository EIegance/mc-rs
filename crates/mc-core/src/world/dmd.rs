//! Dynamic Mob Difficulty, the world side (design section 2): a hostile mob's speed, melee damage and follow range follow the
//! experience level of the player it targets, as attribute modifiers with three fixed UUIDs (not saved; health is never touched).
//! `dmd_reconcile` runs at the start of a mob's AI step and again after it picked a target, in both 1.6.4 AI systems, so a target or
//! level change is seen by every reader of the attributes in the same tick. With `World.dmd` `None` nothing here is reached.

use super::*;
use crate::dmd_ext::{self, DmdConfig, DmdMobState, Unlocks, MOBS};
use crate::entity::{AttrMod, Entity, LivingBase, ModList};

/// Makes the modifier of `id` in `list` carry `amount` (a 0.0 amount is never added; an existing one is removed). Returns whether
/// the list changed. A modifier that already has the amount stays where it is.
fn set_modifier(list: &mut ModList, id: (i64, i64), name: &str, operation: i32, amount: f64) -> bool {
    let current = list.iter().find(|m| m.id == id).map(|m| m.amount);
    let want = (amount != 0.0).then_some(amount);
    if current.map(f64::to_bits) == want.map(f64::to_bits) {
        return false;
    }
    list.retain(|m| m.id != id);
    if want.is_some() {
        list.push(AttrMod { name: mc_jvm::JString::from(name), amount, operation, id });
    }
    true
}

/// Puts the modifiers for a target at `level` (`None`: no scaled target) on a mob of the kind `st.mob`. The movement-speed
/// attribute is marked dirty only when its modifier really changed, so the tracker sends one Packet 44 per change.
pub fn dmd_apply(cfg: &DmdConfig, l: &mut LivingBase, st: &mut DmdMobState, level: Option<i32>) {
    let enabled = cfg.mob_enabled(MOBS[st.mob as usize]);
    let u = level.filter(|_| enabled).map(|lv| Unlocks::for_level(cfg, lv));
    let (speed, damage, follow) = match u {
        Some(u) => (
            u.speed,
            if dmd_ext::melee_scaled(st.mob) { u.damage } else { 0.0 },
            if dmd_ext::new_ai(st.mob) { u.detection_blocks } else { 0.0 },
        ),
        None => (0.0, 0.0, 0.0),
    };
    st.arrow_bonus = match u {
        Some(u) if st.mob == 1 && cfg.damage_arrows => u.damage,
        _ => 0.0,
    };
    if set_modifier(&mut l.speed_mods, dmd_ext::SPEED_UUID, dmd_ext::SPEED_NAME, 1, speed) {
        l.speed_dirty = true;
    }
    set_modifier(&mut l.attack_mods, dmd_ext::DAMAGE_UUID, dmd_ext::DAMAGE_NAME, 1, damage);
    set_modifier(&mut l.follow_mods, dmd_ext::FOLLOW_UUID, dmd_ext::FOLLOW_NAME, 0, follow);
}

impl World {
    /// The difficulty state of a mob of kind `kind` (skeleton type `skeleton_type`): `Some` when the extension is on and the kind is
    /// one it scales.
    pub(super) fn dmd_state_for(&self, kind: crate::entity::MobKind, skeleton_type: i32) -> Option<DmdMobState> {
        self.dmd.as_ref()?;
        dmd_ext::mob_index(kind, skeleton_type).map(DmdMobState::new)
    }

    /// The difficulty key of a target: `(id, level after level.cap, epoch)`, `None` when it is not a live, non-creative, non-exempt
    /// player (vanilla never targets a creative player; a villager, a golem or an exempt player carries no bonus).
    fn dmd_key(&self, d: &dmd_ext::DmdWorld, target: u64) -> Option<(u64, i32, u32)> {
        let Some(Entity::Player(p)) = self.entity_or_ghost(target) else { return None };
        if p.base.removed || p.living.health <= 0.0 || p.abilities.invulnerable || d.is_exempt(&p.name) {
            return None;
        }
        Some((target, d.config.effective_level(p.xp_level), d.epoch))
    }

    /// `dmd_reconcile` (design 2.1): compares the key of `target` with the one applied; on a difference removes the modifiers and
    /// adds those whose amount is not 0.0. The common case is one comparison.
    pub(super) fn dmd_reconcile(&self, l: &mut LivingBase, st: &mut DmdMobState, target: Option<u64>) {
        let Some(d) = self.dmd.as_deref() else { return };
        let key = target.and_then(|t| self.dmd_key(d, t));
        if key == st.applied {
            return;
        }
        st.applied = key;
        dmd_apply(&d.config, l, st, key.map(|k| k.1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dmd_ext::{bonus, DmdConfig};

    fn living() -> LivingBase {
        let mut l = LivingBase::new(20.0, 0.0, 0.5, 0.5, 1);
        l.movement_speed = 0.23f32 as f64;
        l.attack_damage = Some(3.0);
        l
    }

    fn amounts(l: &LivingBase) -> (Option<f64>, Option<f64>, Option<f64>) {
        let f = |m: &[AttrMod], id| m.iter().find(|a| a.id == id).map(|a| a.amount);
        (f(&l.speed_mods, dmd_ext::SPEED_UUID), f(&l.attack_mods, dmd_ext::DAMAGE_UUID), f(&l.follow_mods, dmd_ext::FOLLOW_UUID))
    }

    #[test]
    fn the_mob_table_names_the_kinds_the_system_scales() {
        use crate::entity::MobKind as K;
        let table = [(K::Zombie, 0, 0), (K::Skeleton, 0, 1), (K::Skeleton, 1, 2), (K::Creeper, 0, 3), (K::Witch, 0, 4), (K::Spider, 0, 5), (K::CaveSpider, 0, 6), (K::Silverfish, 0, 7), (K::ZombiePigman, 0, 8), (K::Blaze, 0, 9), (K::Enderman, 0, 10)];
        for (k, t, i) in table {
            assert_eq!(dmd_ext::mob_index(k, t), Some(i), "{k:?}");
        }
        for k in [K::Pig, K::Cow, K::Sheep, K::Chicken, K::Wolf, K::Horse, K::Villager, K::IronGolem, K::SnowGolem, K::Slime, K::MagmaCube, K::Ghast, K::Wither, K::EnderDragon, K::Squid, K::Ocelot, K::MushroomCow] {
            assert_eq!(dmd_ext::mob_index(k, 0), None, "{k:?}");
        }
        // melee kinds take the damage bonus; the new-AI kinds the follow-range one
        let melee: Vec<u8> = (0..11).filter(|i| dmd_ext::melee_scaled(*i)).collect();
        assert_eq!(melee, vec![0, 2, 5, 6, 7, 8, 9, 10]);
        let new_ai: Vec<u8> = (0..11).filter(|i| dmd_ext::new_ai(*i)).collect();
        assert_eq!(new_ai, vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn a_zombie_gets_the_three_modifiers_for_its_level_and_loses_them_with_the_target() {
        let cfg = DmdConfig::default();
        let mut l = living();
        let mut st = DmdMobState::new(0);
        dmd_apply(&cfg, &mut l, &mut st, Some(50));
        let u = Unlocks::for_level(&cfg, 50);
        assert_eq!(amounts(&l), (Some(bonus(&cfg.speed_curve(), 50)), Some(bonus(&cfg.damage_curve(), 50)), Some(bonus(&cfg.detection_curve(), 50))));
        assert_eq!(amounts(&l).0, Some(u.speed));
        assert!(l.speed_dirty);
        assert_eq!(l.speed_attribute(), 0.23f32 as f64 + 0.23f32 as f64 * u.speed);
        assert_eq!(l.attack_damage_value(), Some(3.0 + 3.0 * u.damage));
        // the operations: speed and damage multiply the base (1), the range adds blocks (0)
        let op = |m: &[AttrMod], id| m.iter().find(|a| a.id == id).map(|a| a.operation);
        assert_eq!((op(&l.speed_mods, dmd_ext::SPEED_UUID), op(&l.attack_mods, dmd_ext::DAMAGE_UUID), op(&l.follow_mods, dmd_ext::FOLLOW_UUID)), (Some(1), Some(1), Some(0)));
        dmd_apply(&cfg, &mut l, &mut st, None);
        assert_eq!(amounts(&l), (None, None, None));
        assert!(l.speed_mods.is_empty() && l.attack_mods.is_empty() && l.follow_mods.is_empty());
    }

    #[test]
    fn a_zero_bonus_is_never_added_and_marks_nothing() {
        let cfg = DmdConfig::default();
        for level in [Some(0), None] {
            let mut l = living();
            let mut st = DmdMobState::new(0);
            dmd_apply(&cfg, &mut l, &mut st, level);
            assert_eq!(amounts(&l), (None, None, None));
            assert!(!l.speed_dirty, "no Packet 44 for a level-0 target");
        }
        // below the detection unlock (level 19) there is no range bonus; at 20 the curve is still 0 blocks; at 21 it grows
        let mut l = living();
        dmd_apply(&cfg, &mut l, &mut DmdMobState::new(0), Some(19));
        assert!(amounts(&l).0.is_some() && amounts(&l).2.is_none());
        let mut l = living();
        dmd_apply(&cfg, &mut l, &mut DmdMobState::new(0), Some(20));
        assert!(amounts(&l).2.is_none(), "x = 0 at the unlock level");
        let mut l = living();
        dmd_apply(&cfg, &mut l, &mut DmdMobState::new(0), Some(21));
        assert!(amounts(&l).2.is_some());
    }

    #[test]
    fn the_speed_flag_is_set_only_when_the_speed_modifier_changes() {
        let cfg = DmdConfig::default();
        let mut l = living();
        let mut st = DmdMobState::new(0);
        dmd_apply(&cfg, &mut l, &mut st, Some(30));
        assert!(l.speed_dirty);
        l.speed_dirty = false;
        dmd_apply(&cfg, &mut l, &mut st, Some(30));
        assert!(!l.speed_dirty, "the same level again changes nothing");
        dmd_apply(&cfg, &mut l, &mut st, Some(31));
        assert!(l.speed_dirty, "another level, another amount");
        // a switched-off speed curve and a damage-only change leave the flag alone
        let no_speed = DmdConfig { speed_enabled: false, ..DmdConfig::default() };
        let mut l2 = living();
        dmd_apply(&no_speed, &mut l2, &mut DmdMobState::new(0), Some(50));
        assert!(!l2.speed_dirty && amounts(&l2).0.is_none() && amounts(&l2).1.is_some());
        // other modifiers of the mob are left alone
        let mut l3 = living();
        l3.speed_mods.push(AttrMod { name: mc_jvm::JString::from("Sprinting speed boost"), amount: 0.3, operation: 2, id: (1, 2) });
        dmd_apply(&cfg, &mut l3, &mut DmdMobState::new(0), Some(40));
        dmd_apply(&cfg, &mut l3, &mut DmdMobState::new(0), None);
        assert_eq!(l3.speed_mods.len(), 1);
        assert_eq!(l3.speed_mods[0].id, (1, 2));
    }

    #[test]
    fn each_kind_gets_only_the_modifiers_that_apply_to_it() {
        let cfg = DmdConfig::default();
        // (index, damage, follow range)
        for (idx, damage, follow) in [(0u8, true, true), (1, false, true), (2, true, true), (3, false, true), (4, false, true), (5, true, false), (6, true, false), (7, true, false), (8, true, false), (9, true, false), (10, true, false)] {
            let mut l = living();
            dmd_apply(&cfg, &mut l, &mut DmdMobState::new(idx), Some(60));
            let a = amounts(&l);
            assert!(a.0.is_some(), "{idx}: speed");
            assert_eq!(a.1.is_some(), damage, "{idx}: damage");
            assert_eq!(a.2.is_some(), follow, "{idx}: follow range");
        }
    }

    #[test]
    fn a_kind_missing_from_the_mobs_list_gets_nothing() {
        let cfg = DmdConfig { mobs: 0b10, ..DmdConfig::default() };
        let mut l = living();
        dmd_apply(&cfg, &mut l, &mut DmdMobState::new(0), Some(60));
        assert_eq!(amounts(&l), (None, None, None));
        let mut st = DmdMobState::new(1);
        dmd_apply(&cfg, &mut l, &mut st, Some(60));
        assert!(amounts(&l).0.is_some());
        assert_eq!(st.arrow_bonus, bonus(&cfg.damage_curve(), 60));
    }

    #[test]
    fn the_arrow_bonus_is_the_damage_curve_for_skeletons_only_and_obeys_the_switches() {
        let cfg = DmdConfig::default();
        let mut l = living();
        let mut st = DmdMobState::new(1);
        dmd_apply(&cfg, &mut l, &mut st, Some(60));
        assert_eq!(st.arrow_bonus, bonus(&cfg.damage_curve(), 60));
        dmd_apply(&cfg, &mut l, &mut st, Some(0));
        assert_eq!(st.arrow_bonus, 0.0);
        dmd_apply(&cfg, &mut l, &mut st, None);
        assert_eq!(st.arrow_bonus, 0.0);
        for cfg in [DmdConfig { damage_arrows: false, ..DmdConfig::default() }, DmdConfig { damage_enabled: false, ..DmdConfig::default() }] {
            let mut st = DmdMobState::new(1);
            dmd_apply(&cfg, &mut living(), &mut st, Some(60));
            assert_eq!(st.arrow_bonus, 0.0);
        }
        let mut other = DmdMobState::new(2);
        dmd_apply(&cfg, &mut living(), &mut other, Some(60));
        assert_eq!(other.arrow_bonus, 0.0, "a wither skeleton does not shoot");
    }

    #[test]
    fn the_modifiers_are_not_saved_in_the_nbt() {
        for id in [dmd_ext::SPEED_UUID, dmd_ext::DAMAGE_UUID, dmd_ext::FOLLOW_UUID] {
            assert!(!AttrMod { name: mc_jvm::JString::from("x"), amount: 0.1, operation: 1, id }.serialized());
        }
        assert!(AttrMod { name: mc_jvm::JString::from("x"), amount: 0.1, operation: 1, id: (1, 2) }.serialized());
    }

    #[test]
    fn the_uuids_are_the_designs() {
        let text = |u: (i64, i64)| {
            let (m, l) = (u.0 as u64, u.1 as u64);
            format!("{:08x}-{:04x}-{:04x}-{:04x}-{:012x}", m >> 32, (m >> 16) & 0xffff, m & 0xffff, l >> 48, l & 0xffff_ffff_ffff)
        };
        assert_eq!(text(dmd_ext::SPEED_UUID), "a5d886f6-914a-446e-a56c-82a3feb9d70c");
        assert_eq!(text(dmd_ext::DAMAGE_UUID), "36438da1-fbc6-49af-805b-9a289ca36936");
        assert_eq!(text(dmd_ext::FOLLOW_UUID), "6fc21252-8ea0-4a81-a21c-b9325e9d0d13");
    }
}
