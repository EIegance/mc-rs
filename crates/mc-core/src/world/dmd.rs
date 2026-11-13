//! Dynamic Mob Difficulty, the world side (design section 2): a hostile mob's speed, melee damage and follow range follow the
//! experience level of the player it targets, as attribute modifiers with three fixed UUIDs (not saved; health is never touched).
//! `dmd_reconcile` runs at the start of a mob's AI step and again after it picked a target, in both 1.6.4 AI systems, so a target or
//! level change is seen by every reader of the attributes in the same tick. With `World.dmd` `None` nothing here is reached.

use super::*;
use crate::dmd_ext::{self, DmdConfig, DmdMobState, Unlocks, MOBS};
use crate::entity::{AttrMod, Entity, EntityBase, LivingBase, ModList};

/// Makes the modifier of `id` in `list` carry `amount` (a 0.0 amount is never added; an existing one is removed). Returns whether
/// the list changed. A modifier that already has the amount stays where it is.
pub(super) fn set_modifier(list: &mut ModList, id: (i64, i64), name: &str, operation: i32, amount: f64) -> bool {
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
    st.detection = u.map_or(0.0, |u| u.detection_blocks);
    st.tracking = u.is_some_and(|u| u.tracking);
    st.lunge = st.mob == 3 && u.is_some_and(|u| u.lunge);
    st.burst = st.mob == 1 && u.is_some_and(|u| u.burst);
    st.parkour = dmd_ext::new_ai(st.mob) && u.is_some_and(|u| u.parkour);
    if !st.parkour {
        st.reset_leap();
    }
    st.ai = st.mob != 9 && u.is_some_and(|u| u.ai);
    if !st.ai {
        st.reset_pursuit();
    }
    st.aim = st.mob == 1 && u.is_some_and(|u| u.aim);
    st.aim_scale = if st.aim { u.map_or(1.0, |u| u.aim_inaccuracy_scale) } else { 1.0 };
    if !st.aim {
        st.reset_aim();
    }
    st.blast_bonus = if st.mob == 3 { u.map_or(0.0, |u| u.blast_bonus) } else { 0.0 };
    if !st.burst {
        st.reset_burst();
    }
    st.arrow_speed = if st.mob == 1 { u.map_or(1.0, |u| u.arrow_speed) } else { 1.0 };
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

/// The range at which a player is noticed: the mob's `range` plus the player's detection bonus; a sneaking player is only seen within
/// 0.8 of that (`World.getNearestPlayerToAttack` applies the 0.8 to the range, here to the sum).
pub fn detect_range(range: f64, bonus: f64, sneaking: bool) -> f64 {
    let mut r = range + bonus;
    if sneaking {
        r *= 0.8f32 as f64;
    }
    r
}

/// The creeper lunge velocity (design 4.4): the spider's leap formula with the configured strengths. `dx` / `dz` is the vector to the
/// target, `d` its horizontal length, `(vx, vz)` the creeper's current horizontal velocity. Returns the new `(vx, vy, vz)`.
pub fn lunge_velocity(cfg: &DmdConfig, dx: f64, dz: f64, d: f64, vx: f64, vz: f64) -> (f64, f64, f64) {
    (
        dx / d * cfg.lunge_horizontal * 0.8f32 as f64 + vx * 0.2f32 as f64,
        cfg.lunge_vertical,
        dz / d * cfg.lunge_horizontal * 0.8f32 as f64 + vz * 0.2f32 as f64,
    )
}

/// A creeper's explosion power: vanilla's `radius` (3, charged 6), plus `bonus` (Dynamic Mob Difficulty, design addendum "creeper
/// blast"). A bonus of 0.0 gives vanilla's exact value.
pub fn blast_power(radius: i32, bonus: f64) -> f32 {
    let power = radius as f32;
    if bonus != 0.0 {
        power + bonus as f32
    } else {
        power
    }
}

/// The offset of a tracking ping from the true position: uniform in `[-inaccuracy, inaccuracy)` per axis from two draws of the
/// extension's Random (`r1` for x, `r2` for z).
pub fn ping_offset(r1: f64, r2: f64, inaccuracy: f64) -> (f64, f64) {
    ((r1 * 2.0 - 1.0) * inaccuracy, (r2 * 2.0 - 1.0) * inaccuracy)
}

impl World {
    /// The detection bonus (blocks) the mobs get against `p`: 0 for an exempt player or below the unlock level.
    fn dmd_player_detection(d: &dmd_ext::DmdWorld, p: &crate::entity::PlayerEntity) -> f64 {
        if d.is_exempt(&p.name) {
            return 0.0;
        }
        Unlocks::for_level(&d.config, p.xp_level).detection_blocks
    }

    /// Once per world tick before the entities tick (design 4.1): the largest detection bonus among the online players. 0 keeps every
    /// target search on vanilla's code path.
    pub(super) fn dmd_update_detect(&mut self) {
        let Some(d) = self.dmd.as_deref() else { return };
        let mut best = 0.0f64;
        if d.config.detection_enabled {
            for id in &self.player_ids {
                if let Some(Entity::Player(p)) = self.entity_map.get(id) {
                    best = best.max(Self::dmd_player_detection(d, p));
                }
            }
        }
        if let Some(d) = self.dmd.as_deref_mut() {
            d.max_detect_bonus = best;
        }
    }

    /// Does the mob with this state search for players with the detection bonus (extension on, kind scaled, a bonus online)?
    pub(super) fn dmd_detects(&self, st: Option<&DmdMobState>) -> bool {
        match (self.dmd.as_deref(), st) {
            (Some(d), Some(st)) => d.max_detect_bonus > 0.0 && d.mob_on(st),
            _ => false,
        }
    }

    /// The candidate filter of the new AI's player search: the player's box must meet the mob's box grown by `range` plus the bonus
    /// of this player's level (vanilla's own test with a per-player range).
    pub(super) fn dmd_player_in_reach(&self, e: &EntityBase, range: f64, id: u64) -> bool {
        let (Some(d), Some(Entity::Player(p))) = (self.dmd.as_deref(), self.entity_map.get(&id)) else { return true };
        let g = range + Self::dmd_player_detection(d, p);
        e.shape.grown(g, 4.0, g).intersects(&p.base.shape)
    }

    /// `World.getNearestPlayerToAttack` with the per-player detection bonus (the old AI, design 4.1).
    pub(super) fn dmd_nearest_player(&self, x: f64, y: f64, z: f64, range: f64) -> Option<u64> {
        let d = self.dmd.as_deref()?;
        let mut best = -1.0f64;
        let mut found = None;
        for &id in &self.player_ids {
            let Some(Entity::Player(p)) = self.entity_map.get(&id) else { continue };
            if !p.abilities.invulnerable && !p.base.removed && p.living.health > 0.0 {
                let (dx, dy, dz) = (p.base.x - x, p.base.y - y, p.base.z - z);
                let dist = dx * dx + dy * dy + dz * dz;
                let r = detect_range(range, Self::dmd_player_detection(d, p), p.base.sneaking);
                if (range < 0.0 || dist < r * r) && (best == -1.0 || dist < best) {
                    best = dist;
                    found = Some(id);
                }
            }
        }
        found
    }

    /// `tracking.hear-range`: a player of a tracking level within that distance is noticed without line of sight.
    pub(super) fn dmd_hears(&self, e: &EntityBase, st: Option<&DmdMobState>, target: u64) -> bool {
        let (Some(d), Some(st)) = (self.dmd.as_deref(), st) else { return false };
        let hear = d.config.tracking_hear_range;
        if hear <= 0.0 || !d.mob_on(st) {
            return false;
        }
        let Some(Entity::Player(p)) = self.entity_map.get(&target) else { return false };
        if d.is_exempt(&p.name) || !Unlocks::for_level(&d.config, p.xp_level).tracking {
            return false;
        }
        let (dx, dy, dz) = (e.x - p.base.x, e.y - p.base.y, e.z - p.base.z);
        dx * dx + dy * dy + dz * dz <= hear * hear
    }

    /// Through-wall tracking, once per AI tick after the target was chosen (design 4.2): counts the ticks the target is out of sight
    /// and takes a ping (target feet position plus an offset from the extension's Random) when `DmdMobState::sight_step` says so.
    pub(super) fn dmd_sight_tick(&mut self, e: &EntityBase, l: &LivingBase, st: &mut DmdMobState, target: Option<u64>) {
        let Some(t) = target else { return };
        if !st.tracking {
            return;
        }
        let Some(d) = self.dmd.as_deref() else { return };
        let (refresh, inaccuracy) = (d.config.tracking_refresh_ticks, d.config.tracking_inaccuracy);
        let sees = self.mob_can_see_cached(e, l, t);
        if st.sight_step(sees, refresh) {
            let Some((tx, _, tz, _, min_y, _)) = self.target_body(t) else { return };
            let d = self.dmd.as_deref().expect("checked above");
            let (r1, r2) = (d.random.next_double(), d.random.next_double());
            let (ox, oz) = ping_offset(r1, r2, inaccuracy);
            st.ping_pos = Some((tx + ox, min_y, tz + oz));
        }
    }
}

impl World {
    /// Once per AI tick before the goals: the lunge cooldown runs down.
    pub(super) fn dmd_cooldown_tick(st: &mut DmdMobState) {
        if st.lunge_cooldown > 0 {
            st.lunge_cooldown -= 1;
        }
    }

    /// The creeper lunge (design 4.4), called from the ignite goal's tick when the fuse burns up (`target` in sight within 7 blocks):
    /// a grounded creeper whose fuse reached `lunge.min-fuse-ticks`, with the target between the two distances and the cooldown over,
    /// leaps at it. The chance draw (only below 1.0) comes from the extension's Random, and only once everything else allows.
    pub(super) fn dmd_creeper_lunge(&self, e: &mut EntityBase, l: &LivingBase, st: &mut DmdMobState, target: (f64, f64)) {
        let Some(d) = self.dmd.as_deref() else { return };
        let cfg = &*d.config;
        if !st.lunge || st.lunge_cooldown > 0 || !e.on_ground || !d.mob_on(st) {
            return;
        }
        if l.creeper_fuse.unwrap_or(0) < cfg.lunge_min_fuse_ticks {
            return;
        }
        let (dx, dz) = (target.0 - e.x, target.1 - e.z);
        let dist = (dx * dx + dz * dz).sqrt();
        if !(dist > cfg.lunge_min_distance && dist < cfg.lunge_max_distance) {
            return;
        }
        if cfg.lunge_chance < 1.0 && f64::from(d.random.next_float()) >= cfg.lunge_chance {
            return;
        }
        let (vx, vy, vz) = lunge_velocity(cfg, dx, dz, dist, e.velocity_x, e.velocity_z);
        e.velocity_x = vx;
        e.velocity_y = vy;
        e.velocity_z = vz;
        e.velocity_dirty = true;
        st.lunge_cooldown = cfg.lunge_cooldown_ticks;
    }

    /// The improved aim of a skeleton's shot (PT9-SKELAIM): the target's estimated velocity with the lead settings, and the factor for the
    /// arrow spread. `None`: the shot is vanilla's (extension off, kind not scaled, aim not unlocked for the target).
    pub(super) fn dmd_aim_info(&self, st: &DmdMobState) -> Option<(dmd_ext::aim::DmdAim, f64)> {
        let d = self.dmd.as_deref()?;
        if !st.aim || !d.mob_on(st) {
            return None;
        }
        let cfg = &*d.config;
        Some((dmd_ext::aim::DmdAim { vel: st.aim_vel, lead: cfg.aim_lead_strength, max_lead: cfg.aim_max_lead, speed: dmd_ext::aim::ARROW_SPEED * st.arrow_speed }, st.aim_scale))
    }

    /// After a skeleton's vanilla shot (design 4.5): a burst-unlocked target starts a burst of `burst.shots` arrows and the reload
    /// grows by `burst.extra-cooldown-ticks`. Returns the extra ticks to add to the reload (0: no burst).
    pub(super) fn dmd_burst_start(&self, st: &mut DmdMobState) -> i32 {
        let Some(d) = self.dmd.as_deref() else { return 0 };
        let cfg = &*d.config;
        if !st.burst || cfg.burst_shots <= 1 || !d.mob_on(st) {
            return 0;
        }
        st.burst_left = cfg.burst_shots - 1;
        st.burst_timer = cfg.burst_interval_ticks;
        cfg.burst_extra_cooldown_ticks
    }

    /// One tick of a running burst, before vanilla's reload countdown: at the end of the interval the next arrow is shot when the
    /// target is in sight and in range (`(divergence scale, damage scale)` for the arrow is returned), otherwise the burst is dropped.
    pub(super) fn dmd_burst_step(&self, st: &mut DmdMobState, can_shoot: bool) -> Option<(f64, f64)> {
        if st.burst_left <= 0 {
            return None;
        }
        let Some(d) = self.dmd.as_deref().filter(|d| st.burst && d.mob_on(st)) else {
            st.reset_burst();
            return None;
        };
        st.burst_timer -= 1;
        if st.burst_timer > 0 {
            return None;
        }
        if !can_shoot {
            st.reset_burst();
            return None;
        }
        st.burst_left -= 1;
        st.burst_timer = d.config.burst_interval_ticks;
        Some((d.config.burst_divergence_scale, d.config.burst_damage_scale))
    }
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
        if key.map(|k| k.0) != st.applied.map(|k| k.0) {
            st.reset_tracking();
            st.reset_burst();
            st.reset_leap();
            st.reset_aim();
            st.reset_pursuit();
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
    fn creeper_blast_is_vanilla_up_to_the_unlock_level_then_grows_to_the_cap() {
        let cfg = DmdConfig::default();
        let power = |level: i32, radius: i32| blast_power(radius, Unlocks::for_level(&cfg, level).blast_bonus);
        assert_eq!((power(0, 3), power(30, 3), power(30, 6)), (3.0, 3.0, 6.0), "vanilla at and below the unlock level");
        assert_eq!(power(31, 3), 3.0 + 0.02f64 as f32);
        assert_eq!(power(40, 3), 3.0 + (0.02f64 * 10.0) as f32);
        // level 80: 50 levels x 0.02 = exactly the cap of 1.0; level 200 stays at the cap, charged creepers too
        assert_eq!((power(80, 3), power(80, 6)), (4.0, 7.0));
        assert_eq!((power(200, 3), power(200, 6)), (4.0, 7.0), "capped");
        // the switches
        let off = DmdConfig { blast_enabled: false, ..DmdConfig::default() };
        assert_eq!(Unlocks::for_level(&off, 80).blast_bonus, 0.0);
        let custom = DmdConfig { blast_unlock_level: 10, blast_power_per_level: 0.5, blast_max_bonus: 2.0, ..DmdConfig::default() };
        assert_eq!(Unlocks::for_level(&custom, 12).blast_bonus, 1.0);
        assert_eq!(Unlocks::for_level(&custom, 50).blast_bonus, 2.0);
        // only a creeper carries it, and only while it has a scaled target
        let mut st = DmdMobState::new(3);
        dmd_apply(&cfg, &mut living(), &mut st, Some(80));
        assert_eq!(st.blast_bonus, 1.0);
        dmd_apply(&cfg, &mut living(), &mut st, None);
        assert_eq!(st.blast_bonus, 0.0);
        let mut zombie = DmdMobState::new(0);
        dmd_apply(&cfg, &mut living(), &mut zombie, Some(80));
        assert_eq!(zombie.blast_bonus, 0.0);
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

    #[test]
    fn the_detection_range_adds_the_bonus_and_a_sneaking_player_is_seen_at_four_fifths_of_the_sum() {
        assert_eq!(detect_range(16.0, 0.0, false), 16.0);
        assert_eq!(detect_range(16.0, 8.0, false), 24.0);
        assert_eq!(detect_range(16.0, 8.0, true), 24.0 * 0.8f32 as f64);
        assert_eq!(detect_range(8.0, 0.0, true), 8.0 * 0.8f32 as f64, "vanilla's own sneaking range with no bonus");
    }

    #[test]
    fn the_detection_bonus_of_a_level_is_the_curve_from_its_unlock_level() {
        let cfg = DmdConfig::default();
        // unlock 20, max 16, half 20: 0 up to the unlock level, then 16 * x / (x + 20)
        for (level, want) in [(0, 0.0), (19, 0.0), (20, 0.0), (40, 8.0), (60, 16.0 * 40.0 / 60.0)] {
            assert_eq!(Unlocks::for_level(&cfg, level).detection_blocks, want, "level {level}");
        }
        let off = DmdConfig { detection_enabled: false, ..DmdConfig::default() };
        assert_eq!(Unlocks::for_level(&off, 60).detection_blocks, 0.0);
    }

    #[test]
    fn a_ping_offset_is_uniform_within_the_inaccuracy_and_zero_inaccuracy_is_exact() {
        assert_eq!(ping_offset(0.0, 1.0, 3.0), (-3.0, 3.0));
        assert_eq!(ping_offset(0.5, 0.5, 3.0), (0.0, 0.0));
        assert_eq!(ping_offset(0.25, 0.75, 4.0), (-2.0, 2.0));
        assert_eq!(ping_offset(0.123, 0.987, 0.0), (0.0, 0.0));
        let r = mc_jvm::JavaRandom::new(7);
        for _ in 0..1000 {
            let (x, z) = ping_offset(r.next_double(), r.next_double(), 3.0);
            assert!((-3.0..3.0).contains(&x) && (-3.0..3.0).contains(&z));
        }
    }

    #[test]
    fn tracking_is_applied_with_the_modifiers_and_dropped_with_the_target() {
        let cfg = DmdConfig::default();
        let mut st = DmdMobState::new(0);
        dmd_apply(&cfg, &mut living(), &mut st, Some(24));
        assert!(!st.tracking && st.detection > 0.0);
        dmd_apply(&cfg, &mut living(), &mut st, Some(25));
        assert!(st.tracking);
        assert_eq!(st.detection, Unlocks::for_level(&cfg, 25).detection_blocks);
        dmd_apply(&cfg, &mut living(), &mut st, None);
        assert!(!st.tracking && st.detection == 0.0);
        // a kind outside mobs= gets neither
        let cfg = DmdConfig { mobs: 0b10, ..DmdConfig::default() };
        let mut st = DmdMobState::new(0);
        dmd_apply(&cfg, &mut living(), &mut st, Some(60));
        assert!(!st.tracking && st.detection == 0.0);
        // tracking.enabled=false never unlocks it
        let cfg = DmdConfig { tracking_enabled: false, ..DmdConfig::default() };
        let mut st = DmdMobState::new(0);
        dmd_apply(&cfg, &mut living(), &mut st, Some(60));
        assert!(!st.tracking);
    }
}
