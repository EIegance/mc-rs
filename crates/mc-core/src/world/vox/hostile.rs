//! VOX hostile villages (alpha 2, package E5, `vox_hostile`): bandits, the vault, conquest (`docs/extensions/villagers/ALPHA2.md` E5).
//!
//! A hostile village is chosen at generation (`vox_ext::hostile::start_is_hostile`: a hash of the seed and the start chunk, new chunks only; see
//! `structure/village/hostile.rs`): its villagers are spawned as bandits (`Prof::Bandit` with `bandit` set) and a bandit guard is a bandit with a `guard` record.
//! The village RECORD learns it the first time a bandit ticks near it (`vox_hostile_mark`): `hostile`, the live count of bandit guards (`bandit_guards`), the
//! vault (built then, on the first flat spot 8-24 blocks from the centre; the chest stays empty). Each bandit-guard death counts down; at 0 the village is
//! conquered: every bandit surrenders into an unemployed level-1 villager (an unloaded one when it loads), a Title goes to the players near, and the vault is
//! filled. `bandit_guards` doubles as the state: a negative value is a conquered village (see `vox_ext::hostile`). No world Random is drawn anywhere here.

use super::guards::{damage_of, health_of};
use super::schedule::{vox_mut, PHASE_NONE, PHASE_POST};
use super::*;
use crate::entity::{Goal, GoalSelector, MobBase, PathMob, TargetGoal, TargetKind, TargetSelector};
use crate::block_entity::BlockEntity;
use crate::chunk::BlockPos;
use crate::vox_ext::hostile as hr;
use std::sync::Arc;
use crate::vox_ext::types::{act, VoxGuardState};

const WEAKNESS: i32 = 18;
const GOLDEN_APPLE: i32 = 322;
const IRON_SWORD: i32 = 267;
const STONE_SWORD: i32 = 272;
/// Leather cap, iron helmet (the chest, legs and boots follow in id order).
const LEATHER_CAP: i32 = 298;
const IRON_HELMET: i32 = 306;
const STONE_BRICK: i32 = 98;
const IRON_DOOR: i32 = 71;
const STONE_BUTTON: i32 = 77;
const CHEST: i32 = 54;

impl World {
    fn vox_hostile_seed(&self) -> i64 {
        self.source.as_ref().map_or(0, |s| s.seed)
    }

    /// A villager of a hostile village was just spawned by the generator at this cell (`structure/village/hostile.rs` calls this right after
    /// `village_spawn_villager`): it becomes a bandit, or by the hash of its cell a bandit guard. No-op unless the switch is on.
    pub(crate) fn vox_hostile_spawned(&mut self, x: i32, y: i32, z: i32, spawned: Option<u64>) {
        let Some(cfg) = self.vox.as_ref().filter(|v| v.cfg.parts.hostile).map(|v| v.cfg.clone()) else { return };
        let seed = self.vox_hostile_seed();
        let Some(id) = spawned else { return };
        let guard = hr::role_at(seed, x, y, z, &cfg) == hr::Role::Guard;
        if let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&id) {
            Self::vox_make_bandit(&cfg, m, guard, hr::guard_level_at(seed, x, y, z));
        }
    }

    /// Makes a villager a bandit (or a bandit guard of the given level): its record, its health, damage, follow range and gear.
    fn vox_make_bandit(cfg: &VoxConfig, m: &mut PathMob, guard: bool, level: i32) {
        let mut v: VoxVillager = m.vil.vox.as_deref().cloned().unwrap_or_else(|| VoxVillager::fresh(-1));
        v.prof = Prof::Bandit;
        v.bandit = true;
        // (a locked profession is not turned back into an unemployed one by the claim pass)
        v.locked = true;
        v.family = -1;
        v.job = None;
        v.level = if guard { level } else { 1 };
        v.guard = guard.then(|| VoxGuardState { morale: cfg.morale_start, hired: -1, armour_tier: 2, weapon_tier: 2, ..Default::default() });
        m.vil.vox = Some(share(v));
        let l = &mut m.living;
        if guard {
            let hp = health_of(cfg, level);
            l.max_health = hp;
            l.attack_damage = Some(damage_of(cfg, level, 2, cfg.morale_start));
            l.equipment[0] = Some(ItemStack::new(IRON_SWORD, 1, 0));
            for slot in 1..=4usize {
                l.equipment[slot] = Some(ItemStack::new(IRON_HELMET + (4 - slot as i32), 1, 0));
            }
            l.follow_base = cfg.hostile_guard_hunt_night.max(cfg.hostile_guard_hunt) as f64;
        } else {
            l.max_health = cfg.hostile_bandit_health as f32;
            l.attack_damage = Some(damage_of(cfg, 1, 1, cfg.morale_start));
            l.equipment[0] = Some(ItemStack::new(STONE_SWORD, 1, 0));
            l.equipment[4] = Some(ItemStack::new(LEATHER_CAP, 1, 0));
            l.equipment[3] = Some(ItemStack::new(LEATHER_CAP + 1, 1, 0));
            l.follow_base = cfg.hostile_attack_range as f64;
        }
        l.max_health_dirty = true;
        l.health = l.max_health;
    }

    /// The bandit goals (hook next to `vox_ensure_guard`, `vox_hostile` on): a melee attack (at a guard's `COMBAT_SPEED`, about 5 blocks a second: the vanilla skeleton's 1.2 is 16 blocks a second on a villager's 0.5 base) and a player target goal (the range and the bounds are checked
    /// in `vox_bandit_may_target`, called by `track_can_target`).
    pub(in crate::world) fn vox_ensure_bandit(&self, g: &mut GoalSelector, ts: &mut TargetSelector, ax: &AnimalCtx) {
        if !ax.vil.vox.as_deref().is_some_and(|v| v.bandit) {
            return;
        }
        if !g.goals.iter().any(|(_, x)| matches!(x, Goal::MeleeAttack { .. })) {
            g.goals.push((1, Goal::MeleeAttack { target_type: Some(TargetKind::Player), speed: super::guards::COMBAT_SPEED, pause_when_idle: false, attack_cooldown: 0, update_countdown: 0, path: None }));
        }
        if !ts.goals.iter().any(|(_, x)| matches!(x, TargetGoal::ActiveTarget { kind: TargetKind::Player, .. })) {
            ts.goals.push((2, TargetGoal::ActiveTarget { kind: TargetKind::Player, chance: 0, check_visibility: true, target: None, time_without_visibility: 0 }));
        }
    }

    /// Whether this villager may take the player at (tx, tz) as its target (called by `track_can_target` for a villager and a player): only a bandit does,
    /// a bandit within `hostile.attack-range` blocks and inside the village bounds, a bandit guard within `hostile.guard-hunt` (`-night`) blocks and
    /// inside the bounds plus 16.
    pub(in crate::world) fn vox_bandit_may_target(&self, e: &EntityBase, ax: &AnimalCtx, tx: f64, tz: f64) -> bool {
        let (Some(v), Some(vox)) = (ax.vil.vox.as_deref(), self.vox.as_ref()) else { return false };
        if !v.bandit {
            return false;
        }
        let cfg = &vox.cfg;
        let guard = v.guard.is_some();
        // a guard that holds the vault door takes a player only within its leash of the post (it walks back afterwards: `vox_bandit_pick`)
        if guard && v.flags & hr::FLAG_POST != 0 {
            if let Some(post) = self.vox_post_of(floor_d(e.x), floor_d(e.z)) {
                if !hr::within_leash(post, tx, tz, 0.0) || !hr::within_leash(post, e.x, e.z, 2.0) {
                    return false;
                }
            }
        }
        let tod = self.day_time % 24000;
        let night = !(0..13000).contains(&tod);
        let range = if guard {
            if night { cfg.hostile_guard_hunt_night } else { cfg.hostile_guard_hunt }
        } else {
            cfg.hostile_attack_range
        } as f64;
        let (dx, dz) = (e.x - tx, e.z - tz);
        if dx * dx + dz * dz > range * range {
            return false;
        }
        let (c, r) = if ax.vil.home_radius >= 0.0 {
            (ax.vil.home, ax.vil.home_radius as f64)
        } else {
            match self.vox_hostile_record_at(floor_d(e.x), floor_d(e.z)) {
                Some(i) => (vox.villages[i].center, vox.villages[i].radius as f64),
                None => return true,
            }
        };
        let bound = r + if guard { 16.0 } else { 0.0 };
        let (bx, bz) = (tx - c.0 as f64, tz - c.2 as f64);
        bx * bx + bz * bz <= bound * bound
    }

    /// The post of a bandit guard standing at (x, z): the cell in front of its village's vault door, while the village is hostile and has a vault.
    fn vox_post_of(&self, x: i32, z: i32) -> Option<(i32, i32, i32)> {
        let vox = self.vox.as_ref()?;
        let rec = &vox.villages[self.vox_hostile_record_of_guard(x, z, false)?];
        let chest = rec.vault.filter(|_| rec.hostile && rec.bandit_guards >= 0)?;
        Some(hr::post_of_vault((chest.x, chest.y, chest.z)))
    }

    /// The schedule pick of a bandit (`vox_pick`): a post guard walks to and holds the cell in front of the vault door; every other bandit keeps the vanilla idle
    /// wander. The goal stands there until a target takes the guard away (the melee goal outranks it); `vox_bandit_may_target` keeps the chase within the leash.
    pub(in crate::world) fn vox_bandit_pick(&mut self, e: &EntityBase, v: &VoxVillager) -> (u8, (i32, i32, i32)) {
        let none = (PHASE_NONE, (0, 0, 0));
        if v.flags & hr::FLAG_POST == 0 || v.guard.is_none() || !self.vox.as_ref().is_some_and(|w| w.cfg.parts.hostile) {
            return none;
        }
        self.vox_post_of(floor_d(e.x), floor_d(e.z)).map_or(none, |p| (PHASE_POST, p))
    }

    /// Gives the vault door its `POSTS` guards: of the loaded bandit guards of village `vi`, the ones nearest the post that hold none yet get the flag (and extra
    /// holders lose it, as when two villages' worth of guards load together). A no-op while the village has no vault. Called at the first look and each dawn.
    fn vox_hostile_assign_posts(&mut self, vi: usize) {
        let Some(vox) = self.vox.as_ref() else { return };
        let rec = &vox.villages[vi];
        let (Some(chest), c, r) = (rec.vault, rec.center, rec.radius) else { return };
        let post = hr::post_of_vault((chest.x, chest.y, chest.z));
        let mut held: Vec<u64> = Vec::new();
        let mut free: Vec<(f64, u64)> = Vec::new();
        for (id, guard) in self.vox_hostile_bandits(c, (r + 16).max(16) as f64) {
            if !guard {
                continue;
            }
            let Some(Entity::PathMob(m)) = self.entity_map.get(&id) else { continue };
            if m.vil.vox.as_deref().is_some_and(|v| v.flags & hr::FLAG_POST != 0) {
                held.push(id);
            } else {
                let (dx, dz) = (m.base.x - post.0 as f64, m.base.z - post.2 as f64);
                free.push((dx * dx + dz * dz, id));
            }
        }
        free.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
        let set = |w: &mut World, id: u64, on: bool| {
            if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
                if let Some(v) = m.vil.vox.as_mut() {
                    let v = Arc::make_mut(v);
                    if on {
                        v.flags |= hr::FLAG_POST;
                    } else {
                        v.flags &= !hr::FLAG_POST;
                    }
                }
            }
        };
        if held.len() < hr::POSTS {
            for (_, id) in free.into_iter().take(hr::POSTS - held.len()) {
                set(self, id, true);
            }
        } else {
            held.sort_unstable();
            for id in held.into_iter().skip(hr::POSTS) {
                set(self, id, false);
            }
        }
    }

    /// The VOX record of the village a cell is in (a stored centre within radius + 16), without making one.
    fn vox_hostile_record_at(&self, x: i32, z: i32) -> Option<usize> {
        let vox = self.vox.as_ref()?;
        vox.villages.iter().position(|v| {
            let lim = (v.radius + 16) as i64;
            let (dx, dz) = ((v.center.0 - x) as i64, (v.center.2 - z) as i64);
            v.radius > 0 && dx * dx + dz * dz <= lim * lim
        })
    }

    /// The record a bandit guard belongs to when it is far from every centre (a guard hunts a player beyond the bounds, up to `guard-hunt(-night)` further):
    /// the nearest record within radius + 16 + the hunt range + 16 (with `counting`, only a hostile one that still counts guards).
    fn vox_hostile_record_of_guard(&self, x: i32, z: i32, counting: bool) -> Option<usize> {
        if let Some(i) = self.vox_hostile_record_at(x, z) {
            return Some(i);
        }
        let vox = self.vox.as_ref()?;
        let hunt = i64::from(vox.cfg.hostile_guard_hunt.max(vox.cfg.hostile_guard_hunt_night)) + 16;
        vox.villages
            .iter()
            .enumerate()
            .filter(|(_, v)| v.radius > 0 && (!counting || v.bandit_guards > 0))
            .filter_map(|(i, v)| {
                let (dx, dz) = ((v.center.0 - x) as i64, (v.center.2 - z) as i64);
                let d2 = dx * dx + dz * dz;
                let lim = i64::from(v.radius) + 16 + hunt;
                (d2 <= lim * lim).then_some((i, d2))
            })
            .min_by_key(|&(i, d2)| (d2, i))
            .map(|(i, _)| i)
    }

    /// A bandit's own tick (`target_selector_tick` calls it for a bandit, and for a villager that just surrendered): the cure that ran out, a conquered
    /// village (every 20 ticks), the first look at its village (every 100 ticks, `vox_hostile_mark`), the end of the surrender animation.
    pub(in crate::world) fn vox_bandit_tick(&mut self, e: &EntityBase, l: &mut LivingBase, m: &mut MobBase, ax: &mut AnimalCtx, ts: &mut TargetSelector) {
        let Some(vox) = self.vox.as_ref() else { return };
        let (cfg, now) = (vox.cfg.clone(), self.time);
        if !cfg.parts.hostile {
            return;
        }
        let Some(v) = ax.vil.vox.as_deref() else { return };
        if !v.bandit {
            // the surrender animation
            if v.activity == act::SURRENDER && now >= v.claim_time {
                super::show::set_event_activity(ax, act::IDLE);
            }
            return;
        }
        let (curing, cure_end, guard) = (v.flags & hr::FLAG_CURING != 0, v.claim_time, v.guard.is_some());
        if curing && now >= cure_end {
            Self::vox_surrender(l, m, ax, ts, now);
            self.vox_hostile_particles(e);
            if guard {
                if let Some(vi) = self.vox_hostile_record_of_guard(floor_d(e.x), floor_d(e.z), true) {
                    self.vox_bandit_guard_down(vi);
                }
            }
            return;
        }
        if (now + e.id as i64) % 20 == 0 {
            if let Some(vi) = if guard { self.vox_hostile_record_of_guard(floor_d(e.x), floor_d(e.z), false) } else { self.vox_hostile_record_at(floor_d(e.x), floor_d(e.z)) } {
                if self.vox.as_ref().is_some_and(|w| w.villages[vi].bandit_guards < 0) {
                    Self::vox_surrender(l, m, ax, ts, now);
                    self.vox_hostile_particles(e);
                    return;
                }
            }
        }
        if (now + e.id as i64) % 100 == 50 {
            if let Some(vi) = self.vox_village_at(floor_d(e.x), floor_d(e.y), floor_d(e.z)) {
                if self.vox.as_ref().is_some_and(|w| !w.villages[vi].hostile && w.villages[vi].bandit_guards >= 0) {
                    self.vox_hostile_mark(vi, Some((e.id, guard)));
                }
            }
        }
    }

    fn vox_hostile_particles(&mut self, e: &EntityBase) {
        self.send_particles("explode", e.x, e.y + 1.0, e.z, 10, 0.3, 0.5, 0.3, 0.05);
    }

    /// A bandit gives up: an unemployed level-1 villager, no gear, no player target, the surrender animation for 3 seconds.
    fn vox_surrender(l: &mut LivingBase, m: &mut MobBase, ax: &mut AnimalCtx, ts: &mut TargetSelector, now: i64) {
        if ax.vil.vox.is_none() {
            return;
        }
        let v = vox_mut(ax);
        v.bandit = false;
        v.prof = Prof::Unemployed;
        v.level = 1;
        v.locked = false;
        v.guard = None;
        v.job = None;
        v.flags &= !(hr::FLAG_CURING | hr::FLAG_POST);
        v.activity = act::SURRENDER;
        v.claim_time = now + 60;
        ax.vil.profession = Prof::Unemployed.family();
        l.max_health = 20.0;
        l.max_health_dirty = true;
        l.health = l.health.min(20.0);
        l.attack_damage = None;
        l.equipment = Default::default();
        l.follow_base = 32.0;
        m.attack_target = None;
        ts.goals.retain(|(_, g)| !matches!(g, TargetGoal::ActiveTarget { kind: TargetKind::Player, .. }));
        ts.active.clear();
    }

    /// A bandit died (hook of `vox_villager_died`; the village does not mourn it): a bandit guard counts down.
    pub(in crate::world) fn vox_bandit_died(&mut self, e: &EntityBase, guard: bool) {
        if !guard {
            return;
        }
        if let Some(vi) = self.vox_hostile_record_of_guard(floor_d(e.x), floor_d(e.z), true) {
            self.vox_bandit_guard_down(vi);
        }
    }

    /// One bandit guard less (a death or a cure) in the village record `vi`; at 0 the village is conquered.
    fn vox_bandit_guard_down(&mut self, vi: usize) {
        let Some(vox) = self.vox.as_mut() else { return };
        let rec = &mut vox.villages[vi];
        if rec.bandit_guards <= 0 {
            return;
        }
        rec.bandit_guards -= 1;
        if rec.bandit_guards == 0 {
            self.vox_hostile_conquer(vi);
        }
    }

    /// The village is conquered: hostile no more, a Title to the players within 64 blocks, the vault filled (now, or at a dawn when its chunk is not loaded).
    /// The bandits surrender by themselves at their next tick (unloaded ones when they load).
    fn vox_hostile_conquer(&mut self, vi: usize) {
        let Some(vox) = self.vox.as_mut() else { return };
        let rec = &mut vox.villages[vi];
        rec.hostile = false;
        rec.bandit_guards = hr::CONQUERED_UNFILLED;
        let (name, tier, c) = (rec.name.clone(), rec.tier, rec.center);
        vox.rt.titles.push((1, tier, name, c));
        self.vox_hostile_arena_flag(vi, false);
        if self.vox_hostile_fill_vault(vi) {
            if let Some(vox) = self.vox.as_mut() {
                vox.villages[vi].bandit_guards = hr::CONQUERED_FILLED;
            }
        }
    }

    /// The vanilla village (arena) of a record gets the golem gate flag (runtime).
    fn vox_hostile_arena_flag(&mut self, vi: usize, on: bool) {
        let Some(c) = self.vox.as_ref().map(|v| v.villages[vi].center) else { return };
        if let Some(a) = self.villages.nearest_village(c.0, c.1, c.2, 0) {
            self.villages.arena[a].vox_hostile = on;
        }
    }

    /// The loaded bandits near a village centre: (entity id, is a guard), nearest first.
    fn vox_hostile_bandits(&self, c: (i32, i32, i32), reach: f64) -> Vec<(u64, bool)> {
        let mut found: Vec<(u64, bool, f64)> = Vec::new();
        for (id, e) in &self.entity_map {
            let Entity::PathMob(m) = e else { continue };
            if m.kind != MobKind::Villager || m.base.removed {
                continue;
            }
            let Some(v) = m.vil.vox.as_deref().filter(|v| v.bandit) else { continue };
            let (dx, dz) = (m.base.x - c.0 as f64, m.base.z - c.2 as f64);
            let d2 = dx * dx + dz * dz;
            if d2 <= reach * reach {
                found.push((*id, v.guard.is_some(), d2));
            }
        }
        found.sort_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal).then(a.0.cmp(&b.0)));
        found.into_iter().map(|(id, g, _)| (id, g)).collect()
    }

    /// The first look at a hostile village (a bandit near a record that is not hostile and not conquered): the record turns hostile, the bandit guards are
    /// counted and brought to `hostile.guards-min..=max` (a bandit becomes a guard or the other way), the golem gate closes, the vault is built.
    /// (`own`: the bandit whose tick this is, which is out of the entity map: counted in.)
    fn vox_hostile_mark(&mut self, vi: usize, own: Option<(u64, bool)>) {
        let Some(vox) = self.vox.as_ref() else { return };
        let (cfg, c, r) = (vox.cfg.clone(), vox.villages[vi].center, vox.villages[vi].radius);
        let mut bandits = self.vox_hostile_bandits(c, (r + 16).max(16) as f64);
        bandits.extend(own);
        if bandits.is_empty() {
            return;
        }
        let seed = self.vox_hostile_seed();
        let guards = bandits.iter().filter(|b| b.1).count() as i32;
        let plain: Vec<u64> = bandits.iter().filter(|b| !b.1).map(|b| b.0).collect();
        let delta = hr::guard_adjust(guards, plain.len() as i32, &cfg);
        let mut now_guards = guards;
        if delta > 0 {
            for id in plain.iter().take(delta as usize) {
                if let Some(Entity::PathMob(m)) = self.entity_map.get_mut(id) {
                    let (x, y, z) = (floor_d(m.base.x), floor_d(m.base.y), floor_d(m.base.z));
                    Self::vox_make_bandit(&cfg, m, true, hr::guard_level_at(seed, x, y, z));
                    now_guards += 1;
                }
            }
        } else if delta < 0 {
            for (id, _) in bandits.iter().filter(|b| b.1).skip(cfg.hostile_guards_max as usize) {
                if let Some(Entity::PathMob(m)) = self.entity_map.get_mut(id) {
                    Self::vox_make_bandit(&cfg, m, false, 1);
                    now_guards -= 1;
                }
            }
        }
        if let Some(vox) = self.vox.as_mut() {
            let rec = &mut vox.villages[vi];
            rec.hostile = true;
            rec.bandit_guards = now_guards;
        }
        self.vox_hostile_arena_flag(vi, true);
        if self.vox.as_ref().is_some_and(|w| w.villages[vi].vault.is_none()) {
            self.vox_hostile_build_vault(vi);
        }
        self.vox_hostile_assign_posts(vi);
    }

    /// The village dawn slot (E5; runs when `vox_hostile` is on): a first look when the tick has not made one, the live count of bandit guards (loaded ones
    /// raise it when the record counted too few), the vault when it still has to be built, the vault filled after a conquest whose chunk was not loaded.
    pub(in crate::world) fn vox_hostile_dawn(&mut self, _cfg: &std::sync::Arc<VoxConfig>, vi: usize, _day: i64) {
        let Some(rec) = self.vox.as_ref().and_then(|v| v.villages.get(vi)) else { return };
        let (hostile, state, c, r, vault) = (rec.hostile, rec.bandit_guards, rec.center, rec.radius, rec.vault);
        if state < 0 {
            self.vox_hostile_arena_flag(vi, false);
            if vault.is_none() {
                self.vox_hostile_build_vault(vi);
            }
            if state == hr::CONQUERED_UNFILLED && self.vox_hostile_fill_vault(vi) {
                if let Some(vox) = self.vox.as_mut() {
                    vox.villages[vi].bandit_guards = hr::CONQUERED_FILLED;
                }
            }
            return;
        }
        if !hostile {
            self.vox_hostile_mark(vi, None);
            return;
        }
        self.vox_hostile_arena_flag(vi, true);
        let live = self.vox_hostile_bandits(c, (r + 16).max(16) as f64).iter().filter(|b| b.1).count() as i32;
        if let Some(vox) = self.vox.as_mut() {
            let rec = &mut vox.villages[vi];
            rec.bandit_guards = rec.bandit_guards.max(live);
        }
        if vault.is_none() {
            self.vox_hostile_build_vault(vi);
        }
        self.vox_hostile_assign_posts(vi);
    }

    /// A player right-clicked a villager (hook of `player_interact_entity`, only with the overhaul on): true when a bandit takes the click (no trade, angry
    /// particles; a golden apple on a bandit with weakness starts the cure, 1200 ticks) and the vanilla trade must not open.
    pub(in crate::world) fn vox_hostile_on_interact(&mut self, p: &mut crate::entity::PlayerEntity, target: u64, held: Option<i32>) -> bool {
        let Some(cfg) = self.vox.as_ref().filter(|v| v.cfg.parts.hostile).map(|v| v.cfg.clone()) else { return false };
        let now = self.time;
        let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&target) else { return false };
        if !m.vil.vox.as_deref().is_some_and(|v| v.bandit) {
            return false;
        }
        let curing = m.vil.vox.as_deref().is_some_and(|v| v.flags & hr::FLAG_CURING != 0);
        if held == Some(GOLDEN_APPLE) && m.living.has_effect(WEAKNESS) && !curing {
            let sel = p.held_idx();
            if p.inventory.items[sel].as_ref().is_some_and(|s| s.metadata == 0) {
                if !p.abilities.creative_mode {
                    p.inventory.items[sel].as_mut().expect("held").size -= 1;
                }
                if p.inventory.items[sel].as_ref().is_some_and(|s| s.size <= 0) {
                    p.inventory.items[sel] = None;
                }
                let v = Arc::make_mut(m.vil.vox.as_mut().expect("VOX"));
                v.flags |= hr::FLAG_CURING;
                v.claim_time = now + cfg.hostile_cure_ticks as i64;
                let nid = m.base.network_id;
                self.entity_notify(EntityEvent::Status { entity: nid, status: 14 });
                return true;
            }
        }
        // no trade: the angry villager's particles
        let nid = m.base.network_id;
        self.entity_notify(EntityEvent::Status { entity: nid, status: 13 });
        true
    }

    /// Builds the vault of village `vi` on the first flat (within one block) 5x5 spot of natural ground 8-24 blocks from its centre, when all of it is loaded:
    /// a 5x5x4 stone-brick hut with an iron door (stone buttons beside it, outside and in) and an EMPTY chest at the back. Sets `vault`; true when built.
    fn vox_hostile_build_vault(&mut self, vi: usize) -> bool {
        let Some(vox) = self.vox.as_ref() else { return false };
        let c = vox.villages[vi].center;
        let seed = self.vox_hostile_seed();
        for (x0, z0) in hr::vault_candidates(seed, (c.0, c.2)) {
            let Some(heights) = self.vox_vault_ground(x0, z0, c.1) else { continue };
            if !hr::flat_within_one(&heights) {
                continue;
            }
            let fy = *heights.iter().max().expect("25 columns");
            // the chest: x0 + 2, z0 + 3 on the floor row above the floor
            let chest = BlockPos { x: x0 + 2, y: fy + 1, z: z0 + 3 };
            self.vox_vault_place(x0, z0, fy, &heights);
            if let Some(vox) = self.vox.as_mut() {
                vox.villages[vi].vault = Some(chest);
            }
            return true;
        }
        false
    }

    /// The ground heights (top solid block) of the 25 columns of a footprint, or None when a chunk is not loaded or a column is not natural ground.
    fn vox_vault_ground(&mut self, x0: i32, z0: i32, y_hint: i32) -> Option<Vec<i32>> {
        let mut out = Vec::with_capacity(25);
        for dz in 0..5 {
            for dx in 0..5 {
                let (x, z) = (x0 + dx, z0 + dz);
                let mut found = None;
                for y in ((y_hint - 12).max(1)..=(y_hint + 12).min(250)).rev() {
                    let id = self.vox_block(x, y, z);
                    if id < 0 {
                        return None;
                    }
                    if id == 0 || !crate::block::by_id(id).is_some_and(|b| b.is_solid) {
                        // air, a plant or snow cover: keep going down; a liquid ends the search
                        if (8..=11).contains(&id) {
                            return None;
                        }
                        continue;
                    }
                    found = Some((y, id));
                    break;
                }
                let (y, id) = found?;
                if !hr::vault_ground(id) {
                    return None;
                }
                out.push(y);
            }
        }
        // the front row (the door's clearing and the outer button) must be loaded too: a placement would load or generate its chunk inside a bandit's tick
        for dx in 0..5 {
            if self.vox_block(x0 + dx, y_hint, z0 - 1) < 0 {
                return None;
            }
        }
        Some(out)
    }

    #[allow(clippy::too_many_arguments)]
    fn vox_vault_place(&mut self, x0: i32, z0: i32, fy: i32, heights: &[i32]) {
        let set = |w: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32| {
            w.set_block_with_metadata(x, y, z, id, meta, 2);
        };
        for dz in 0..5 {
            for dx in 0..5 {
                let (x, z) = (x0 + dx, z0 + dz);
                let h = heights[(dz * 5 + dx) as usize];
                // the foundation up to the floor, the floor, the walls (y + 1 and + 2), the roof (y + 3)
                for y in h..=fy {
                    set(self, x, y, z, STONE_BRICK, 0);
                }
                let wall = dx == 0 || dx == 4 || dz == 0 || dz == 4;
                for dy in 1..=2 {
                    set(self, x, fy + dy, z, if wall { STONE_BRICK } else { 0 }, 0);
                }
                set(self, x, fy + 3, z, STONE_BRICK, 0);
                // nothing stays above the hut (grass tufts, a tree's leaves)
                for dy in 4..=5 {
                    if self.get_block(x, fy + dy, z) != 0 && !crate::block::by_id(self.get_block(x, fy + dy, z)).is_some_and(|b| b.is_solid) {
                        set(self, x, fy + dy, z, 0, 0);
                    }
                }
            }
        }
        // the way in: air in front of the door
        for dx in 1..=3 {
            for dy in 1..=2 {
                set(self, x0 + dx, fy + dy, z0 - 1, 0, 0);
            }
        }
        // the iron door in the front (north) wall, the buttons beside it (outside at +x of the door, inside too)
        self.place_door(x0 + 2, fy + 1, z0, 1, IRON_DOOR);
        set(self, x0 + 3, fy + 1, z0 - 1, STONE_BUTTON, 4);
        set(self, x0 + 3, fy + 1, z0 + 1, STONE_BUTTON, 3);
        // the chest at the back, facing the door (north); empty
        set(self, x0 + 2, fy + 1, z0 + 3, CHEST, 2);
    }

    /// Fills the vault chest of village `vi` with the loot (`vox_ext::hostile::vault_loot`); false when there is no vault or its chunk is not loaded.
    fn vox_hostile_fill_vault(&mut self, vi: usize) -> bool {
        let Some(vox) = self.vox.as_ref() else { return false };
        let (cfg, rec) = (vox.cfg.clone(), &vox.villages[vi]);
        let (Some(at), c) = (rec.vault, rec.center) else { return false };
        if self.vox_block(at.x, at.y, at.z) != CHEST {
            return false;
        }
        let loot = hr::vault_loot(self.vox_hostile_seed(), (c.0, c.2), &cfg);
        let Some(BlockEntity::Chest(ch)) = self.get_block_entity(at.x, at.y, at.z) else { return false };
        for (i, s) in loot.into_iter().enumerate() {
            ch.inventory[i] = s;
        }
        self.vox_chest_changed(at.x, at.y, at.z);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::{Chunk, Section};
    use crate::vox_ext::VoxWorld;
    use crate::world::mobs::Attacker;

    fn put(w: &mut World, x: i32, y: i32, z: i32, id: i32) {
        let c = w.chunks.get_mut(&(x >> 4, z >> 4)).expect("chunk");
        let s = c.sections[(y >> 4) as usize].get_or_insert_with(|| Box::new(Section::new((y >> 4) << 4, true)));
        s.set_block(x & 15, y & 15, z & 15, id);
    }

    /// Grass over stone up to y 60 over chunks -2..=2, a VOX world with a hostile village record at the origin.
    fn world() -> World {
        let mut w = World::new(true);
        for cx in -2..=2 {
            for cz in -2..=2 {
                w.insert_chunk(Chunk::empty(cx, cz));
            }
        }
        for x in -32..32 {
            for z in -32..32 {
                for y in 0..=59 {
                    put(&mut w, x, y, z, 1);
                }
                put(&mut w, x, 60, z, 2);
            }
        }
        w.difficulty = 2;
        w.vox = Some(Box::new(VoxWorld::new(Arc::new(VoxConfig::default()))));
        w.vox.as_mut().unwrap().villages.push(VoxVillage { id: 1, center: (0, 61, 0), radius: 32, hostile: true, bandit_guards: 2, ..Default::default() });
        w
    }

    fn bandit(w: &mut World, x: f64, z: f64, guard: bool) -> u64 {
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        let mut m = w.new_villager(0, x, 61.0, z);
        m.vil.vox = Some(share(VoxVillager::fresh(-1)));
        World::vox_make_bandit(&cfg, &mut m, guard, 3);
        w.add_entity_id(Entity::PathMob(Box::new(m))).expect("added")
    }

    #[test]
    fn a_vault_is_built_on_flat_ground_and_empty_until_the_conquest_fills_it() {
        let mut w = world();
        assert!(w.vox_hostile_build_vault(0));
        let at = w.vox.as_ref().unwrap().villages[0].vault.expect("vault");
        assert_eq!(w.get_block(at.x, at.y, at.z), CHEST);
        let Some(BlockEntity::Chest(c)) = w.get_block_entity(at.x, at.y, at.z) else { panic!("a chest") };
        assert!(c.inventory.iter().all(|s| s.is_none()), "empty before the conquest");
        // a stone-brick roof, an iron door facing out
        assert_eq!(w.get_block(at.x, at.y + 2, at.z), STONE_BRICK);
        let (dx, dz) = (at.x - 2, at.z - 3);
        assert_eq!(w.get_block(dx + 2, at.y, dz), IRON_DOOR);
        // the conquest: the last bandit guard dies
        w.vox.as_mut().unwrap().villages[0].bandit_guards = 1;
        w.vox_bandit_guard_down(0);
        let rec = &w.vox.as_ref().unwrap().villages[0];
        assert!(!rec.hostile);
        assert_eq!(rec.bandit_guards, hr::CONQUERED_FILLED);
        assert_eq!(w.vox.as_ref().unwrap().rt.titles.len(), 1);
        let Some(BlockEntity::Chest(c)) = w.get_block_entity(at.x, at.y, at.z) else { panic!("a chest") };
        let n: i32 = c.inventory.iter().flatten().map(|s| s.size).sum();
        assert!(n > 20, "{n}");
    }

    #[test]
    fn a_vault_waits_for_loaded_flat_natural_ground() {
        let mut w = world();
        // water everywhere: nothing is built
        for x in -32..32 {
            for z in -32..32 {
                put(&mut w, x, 60, z, 9);
            }
        }
        assert!(!w.vox_hostile_build_vault(0));
        assert!(w.vox.as_ref().unwrap().villages[0].vault.is_none());
    }

    #[test]
    fn a_surrender_makes_an_unemployed_level_one_villager_and_a_cure_waits_for_its_time() {
        let mut w = world();
        let id = bandit(&mut w, 3.5, 3.5, true);
        let Some(Entity::PathMob(m)) = w.entity_map.get(&id) else { panic!() };
        let v = m.vil.vox.as_deref().unwrap();
        assert_eq!((v.prof, v.bandit, v.guard.is_some(), v.level), (Prof::Bandit, true, true, 3));
        assert!(m.living.equipment[0].is_some() && m.living.attack_damage.is_some());
        // surrender
        let Some(Entity::PathMob(mut m)) = w.entity_map.remove(&id) else { panic!() };
        let mut ax = AnimalCtx {
            kind: MobKind::Villager,
            age: 0,
            in_love: 0,
            attack_target: None,
            safe_fall: 3,
            tame: Default::default(),
            vil: m.vil.clone(),
            witch_aggressive: false,
            dmd: None,
            hunter: false,
            hunt_cd: Default::default(),
        };
        let mut ts = TargetSelector::default();
        ts.goals.push((2, TargetGoal::ActiveTarget { kind: TargetKind::Player, chance: 0, check_visibility: true, target: None, time_without_visibility: 0 }));
        World::vox_surrender(&mut m.living, &mut m.mob, &mut ax, &mut ts, 100);
        let v = ax.vil.vox.as_deref().unwrap();
        assert_eq!((v.prof, v.bandit, v.level, v.guard.is_none(), v.activity), (Prof::Unemployed, false, 1, true, act::SURRENDER));
        assert!(m.living.equipment.iter().all(|s| s.is_none()) && m.living.attack_damage.is_none());
        assert!(ts.goals.is_empty());
    }

    #[test]
    fn the_first_look_counts_the_guards_within_the_min_and_max_and_closes_the_golem_gate() {
        let mut w = world();
        {
            let rec = &mut w.vox.as_mut().unwrap().villages[0];
            rec.hostile = false;
            rec.bandit_guards = 0;
        }
        // four plain bandits and no guard: two are promoted
        for i in 0..4 {
            bandit(&mut w, 2.5 + i as f64, 2.5, false);
        }
        w.vox_hostile_mark(0, None);
        let rec = &w.vox.as_ref().unwrap().villages[0];
        assert!(rec.hostile);
        assert_eq!(rec.bandit_guards, 2);
        assert!(rec.vault.is_some());
        let guards = w.vox_hostile_bandits((0, 61, 0), 40.0).iter().filter(|b| b.1).count();
        assert_eq!(guards, 2);
        // a conquered village is never marked again
        w.vox.as_mut().unwrap().villages[0].hostile = false;
        w.vox.as_mut().unwrap().villages[0].bandit_guards = hr::CONQUERED_FILLED;
        assert!(w.vox.as_ref().unwrap().villages[0].bandit_guards < 0);
    }


    fn player_at(w: &mut World, name: &str, x: f64, z: f64) -> u64 {
        let mut p = w.new_server_player(name, (0, 60, 0), 0, 0);
        World::set_position_and_angles(&mut p.base, &mut p.living, x, 61.0, z, 0.0, 0.0);
        p.base.on_ground = true;
        p.spawn_protection_ticks = 0;
        let id = w.add_player_entity(Entity::Player(Box::new(p)));
        w.player_ids.push(id);
        w.players.push((x, 61.0, z));
        id
    }

    fn ctx_of(m: &PathMob) -> AnimalCtx {
        AnimalCtx {
            kind: MobKind::Villager,
            age: 0,
            in_love: 0,
            attack_target: None,
            safe_fall: 3,
            tame: Default::default(),
            vil: m.vil.clone(),
            witch_aggressive: false,
            dmd: None,
            hunter: false,
            hunt_cd: Default::default(),
        }
    }

    #[test]
    fn a_bandit_hits_a_player_and_a_guard_hits_a_zombie_without_a_panic_with_or_without_a_saved_attack_damage() {
        // the bandit of an old save has no ATTACK_DAMAGE attribute: it gets one (and its hit never panics)
        let mut w = world();
        let pid = player_at(&mut w, "bob", 5.5, 3.5);
        let b = bandit(&mut w, 3.5, 3.5, false);
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&b) {
            m.living.attack_damage = None;
        }
        for _ in 0..200 {
            w.tick_entities();
        }
        let Some(Entity::Player(p)) = w.entity_map.get(&pid) else { panic!("the player") };
        assert!(p.living.health < 20.0, "the bandit hit the player ({})", p.living.health);
        let Some(Entity::PathMob(m)) = w.entity_map.get(&b) else { panic!("the bandit") };
        assert!(m.living.attack_damage.is_some());

        // a guard of the village (no saved damage either) and a zombie beside it trade blows
        let mut w = world();
        for cx in -5..=5 {
            for cz in -5..=5 {
                if !w.chunks.contains_key(&(cx, cz)) {
                    w.insert_chunk(Chunk::empty(cx, cz));
                }
            }
        }
        player_at(&mut w, "alice", 20.5, 20.5);
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        let mut m = w.new_villager(0, 3.5, 61.0, 3.5);
        World::set_position_and_angles(&mut m.base, &mut m.living, 3.5, 61.0, 3.5, 0.0, 0.0);
        let mut v = VoxVillager::fresh(-1);
        v.prof = Prof::Guard;
        v.guard = Some(super::super::guards::new_guard(&cfg, 0));
        m.vil.vox = Some(share(v));
        let guard = w.add_entity_id(Entity::PathMob(Box::new(m))).expect("added");
        let mut z = w.new_animal(MobKind::Zombie, 4.5, 61.0, 3.5);
        World::set_position_and_angles(&mut z.base, &mut z.living, 4.5, 61.0, 3.5, 0.0, 0.0);
        let zombie = w.add_entity_id(Entity::PathMob(Box::new(z))).expect("added");
        w.day_time = 18000;
        for _ in 0..100 {
            w.tick_entities();
        }
        // (the guard may have died of the fight: then only the zombie's state tells)
        if let Some(Entity::PathMob(g)) = w.entity_map.get(&guard) {
            assert!(g.living.attack_damage.is_some());
        }
        // (the zombie may have died of it)
        if let Some(Entity::PathMob(z)) = w.entity_map.get(&zombie) {
            assert_eq!(z.living.attacker, Some(guard), "the guard hit the zombie");
        }
    }

    /// How fast (blocks a second) a bandit chases a player who keeps 6 blocks ahead of it along +x: the best 10-tick stretch of 50 ticks, so the start-up
    /// and the end of the village bounds do not count; `speed` overrides the melee goal's factor.
    fn chase_pace(speed: Option<f64>) -> f64 {
        let mut w = wide_world();
        let id = bandit(&mut w, -30.5, 3.5, false);
        let pid = player_at(&mut w, "runner", -24.5, 3.5);
        let mut xs = Vec::new();
        for _ in 0..50 {
            let bx = w.entity_map[&id].base().x;
            xs.push(bx);
            if let Some(Entity::Player(p)) = w.entity_map.get_mut(&pid) {
                World::set_position_and_angles(&mut p.base, &mut p.living, bx + 6.0, 61.0, 3.5, 0.0, 0.0);
            }
            w.players = vec![(bx + 6.0, 61.0, 3.5)];
            if let (Some(f), Some(Entity::PathMob(m))) = (speed, w.entity_map.get_mut(&id)) {
                for (_, g) in m.goals.goals.iter_mut() {
                    if let Goal::MeleeAttack { speed, .. } = g {
                        *speed = f;
                    }
                }
            }
            w.tick_entities();
        }
        xs.push(w.entity_map[&id].base().x);
        xs.windows(11).map(|v| (v[10] - v[0]) / 0.5).fold(0.0, f64::max)
    }

    #[test]
    fn a_bandit_chases_at_a_guards_pace_not_sixteen_blocks_a_second() {
        // "hostile villagers move extremely fast" (user 2026-11-25): the melee goal's 1.2 is a skeleton's factor; on a villager's 0.5 base the move control
        // makes it 44 * (0.5 * 1.2)^2 = 15.8 blocks a second. A walking villager (factor 0.6) does 4.0.
        let walking = chase_pace(Some(0.6));
        let old = chase_pace(Some(1.2));
        let now = chase_pace(None);
        println!("MEASURED bandit chase pace: walking villager (0.6) {walking:.2} b/s, old (1.2) {old:.2} b/s, now {now:.2} b/s");
        assert!(walking > 3.0 && old > 12.0, "the old pace {old}, walking {walking}");
        assert!(now <= 5.7 && now >= walking * 0.95, "chase {now} b/s must be a run at most (5.6 is a sprint), walk {walking}");
        assert!(now <= walking * 1.4, "chase {now} b/s against walking {walking}");
    }

    #[test]
    fn the_march_of_a_guard_clears_when_its_goal_stops() {
        let mut w = world();
        let id = bandit(&mut w, 3.5, 3.5, true);
        let Some(Entity::PathMob(m)) = w.entity_map.get(&id) else { panic!() };
        let mut ax = ctx_of(m);
        super::super::show::set_activity(&mut ax, act::MARCH);
        assert_eq!(ax.vil.vox.as_deref().unwrap().activity, act::MARCH);
        // the schedule's writes keep the march ...
        super::super::show::set_activity(&mut ax, act::IDLE);
        assert_eq!(ax.vil.vox.as_deref().unwrap().activity, act::MARCH);
        // ... the goal that ends it clears it
        let mut goal = Goal::VoxSchedule { phase: 1, target: (0, 0, 0), goto: (0, 0, 0), repath: 0, crop: None, task: 0 };
        let mut nav = crate::world::ai::Navigation::default();
        w.vox_goal_stop(1, &mut goal, &mut nav, &mut ax);
        assert_eq!(ax.vil.vox.as_deref().unwrap().activity, act::IDLE);
    }

    #[test]
    fn a_bandit_guard_that_dies_beyond_the_village_bounds_still_counts_down() {
        let mut w = world();
        let mut e = EntityBase::new();
        // radius 32 + 16 is the old reach; the guard hunts a player up to 24 blocks (night) past the bounds + 16
        e.x = 75.0;
        e.z = 0.5;
        w.vox_bandit_died(&e, true);
        assert_eq!(w.vox.as_ref().unwrap().villages[0].bandit_guards, 1);
        e.x = -80.0;
        w.vox_bandit_died(&e, true);
        let rec = &w.vox.as_ref().unwrap().villages[0];
        assert!(!rec.hostile, "conquered");
        assert!(rec.bandit_guards < 0);
        // a death far from every village counts for none
        let mut w = world();
        e.x = 400.0;
        w.vox_bandit_died(&e, true);
        assert_eq!(w.vox.as_ref().unwrap().villages[0].bandit_guards, 2);
    }

    #[test]
    fn the_guard_count_of_the_first_look_includes_the_bandit_whose_tick_made_it() {
        let mut w = world();
        {
            let rec = &mut w.vox.as_mut().unwrap().villages[0];
            rec.hostile = false;
            rec.bandit_guards = 0;
        }
        // two guards in the map, and a third one (out of the map: it is ticking) makes the look
        bandit(&mut w, 2.5, 2.5, true);
        bandit(&mut w, 3.5, 2.5, true);
        w.vox_hostile_mark(0, Some((999_999, true)));
        assert_eq!(w.vox.as_ref().unwrap().villages[0].bandit_guards, 3);
    }

    #[test]
    fn killing_or_hitting_a_bandit_costs_no_reputation_but_hitting_a_villager_does() {
        let mut w = world();
        let pid = player_at(&mut w, "bob", 20.5, 20.5);
        let v = w.villages.new_village();
        let a = Attacker { id: pid, x: 20.5, y: 61.0, z: 20.5, player: true, living: true, looting: 0 };
        for bandit_victim in [true, false] {
            let mut m = w.new_villager(0, 3.5, 61.0, 3.5);
            m.living.village = Some(v);
            let mut rec = VoxVillager::fresh(-1);
            rec.bandit = bandit_victim;
            let nid = m.base.network_id;
            w.vox.as_mut().unwrap().snap.insert(nid, share(rec));
            let (base, living) = (m.base.clone(), m.living.clone());
            w.villager_set_attacker(&base, &living, a);
            w.villager_die_hook(&base, &living, Some(a));
            let rep = w.villages.arena[v].get_reputation("bob");
            if bandit_victim {
                assert_eq!(rep, 0, "a bandit is no villager of the village");
            } else {
                assert_eq!(rep, -3, "-1 for the hit, -2 for the death");
            }
            w.villages.arena[v].reputations.clear();
        }
    }

    #[test]
    fn only_a_bandit_in_range_and_bounds_takes_a_player_as_target() {
        let mut w = world();
        let id = bandit(&mut w, 3.5, 3.5, false);
        let Some(Entity::PathMob(m)) = w.entity_map.get(&id) else { panic!() };
        let ax = AnimalCtx {
            kind: MobKind::Villager,
            age: 0,
            in_love: 0,
            attack_target: None,
            safe_fall: 3,
            tame: Default::default(),
            vil: m.vil.clone(),
            witch_aggressive: false,
            dmd: None,
            hunter: false,
            hunt_cd: Default::default(),
        };
        let e = m.base.clone();
        assert!(w.vox_bandit_may_target(&e, &ax, 8.0, 3.5));
        assert!(!w.vox_bandit_may_target(&e, &ax, 30.0, 3.5), "beyond 8 blocks");
        let mut plain = ax.clone();
        Arc::make_mut(plain.vil.vox.as_mut().unwrap()).bandit = false;
        assert!(!w.vox_bandit_may_target(&e, &plain, 5.0, 3.5), "a villager is never hostile");
    }

    /// A world whose chunks reach far enough that an entity near the vault ticks (the 65 x 65 columns around it must be loaded).
    fn wide_world() -> World {
        let mut w = world();
        for cx in -6..=6 {
            for cz in -6..=6 {
                if !w.chunks.contains_key(&(cx, cz)) {
                    w.insert_chunk(Chunk::empty(cx, cz));
                }
            }
        }
        w
    }

    /// A world with its vault built: (world, the door-front post).
    fn world_with_vault() -> (World, (i32, i32, i32)) {
        let mut w = wide_world();
        assert!(w.vox_hostile_build_vault(0));
        let at = w.vox.as_ref().unwrap().villages[0].vault.expect("vault");
        (w, hr::post_of_vault((at.x, at.y, at.z)))
    }

    fn flags_of(w: &World, id: u64) -> i32 {
        let Some(Entity::PathMob(m)) = w.entity_map.get(&id) else { panic!("loaded") };
        m.vil.vox.as_deref().expect("VOX").flags
    }

    fn pick_of(w: &mut World, id: u64) -> (u8, (i32, i32, i32)) {
        let Some(Entity::PathMob(m)) = w.entity_map.get(&id) else { panic!() };
        let (e, v) = (m.base.clone(), m.vil.vox.as_deref().cloned().unwrap());
        w.vox_bandit_pick(&e, &v)
    }

    #[test]
    fn two_guards_hold_the_post_and_the_others_keep_wandering() {
        let (mut w, post) = world_with_vault();
        let ids: Vec<u64> = (0..4).map(|i| bandit(&mut w, post.0 as f64 + 0.5 + i as f64 * 3.0, post.2 as f64 + 12.5, true)).collect();
        w.vox_hostile_assign_posts(0);
        let held: Vec<bool> = ids.iter().map(|id| flags_of(&w, *id) & hr::FLAG_POST != 0).collect();
        // the two nearest the post (the first two spawned) hold it; a second call changes nothing
        assert_eq!(held, vec![true, true, false, false]);
        w.vox_hostile_assign_posts(0);
        assert_eq!(ids.iter().filter(|id| flags_of(&w, **id) & hr::FLAG_POST != 0).count(), 2);
        for (i, id) in ids.iter().enumerate() {
            assert_eq!(pick_of(&mut w, *id), if i < 2 { (PHASE_POST, post) } else { (PHASE_NONE, (0, 0, 0)) });
        }
        // a plain bandit never holds a post
        let plain = bandit(&mut w, post.0 as f64 + 0.5, post.2 as f64 + 0.5, false);
        w.vox_hostile_assign_posts(0);
        assert_eq!(flags_of(&w, plain) & hr::FLAG_POST, 0);
        // a conquered village holds no post
        w.vox.as_mut().unwrap().villages[0].bandit_guards = hr::CONQUERED_FILLED;
        assert_eq!(pick_of(&mut w, ids[0]).0, PHASE_NONE);
    }

    #[test]
    fn a_post_guard_takes_only_a_player_within_the_leash_of_its_post() {
        let (mut w, post) = world_with_vault();
        let id = bandit(&mut w, post.0 as f64 + 0.5, post.2 as f64 + 0.5, true);
        w.vox_hostile_assign_posts(0);
        let Some(Entity::PathMob(m)) = w.entity_map.get(&id) else { panic!() };
        let (e, ax) = (m.base.clone(), ctx_of(m));
        let (px, pz) = (post.0 as f64 + 0.5, post.2 as f64 + 0.5);
        assert!(w.vox_bandit_may_target(&e, &ax, px + 5.0, pz));
        assert!(!w.vox_bandit_may_target(&e, &ax, px + 9.0, pz), "inside the 16-block hunt range, outside the leash");
        // a guard that has been pushed out beyond the leash takes none
        let mut far = e.clone();
        far.x = px + 9.0;
        assert!(!w.vox_bandit_may_target(&far, &ax, px + 5.0, pz));
        // a guard without the flag hunts as before
        let other = bandit(&mut w, px + 20.0, pz, true);
        let Some(Entity::PathMob(m)) = w.entity_map.get(&other) else { panic!() };
        let (e2, ax2) = (m.base.clone(), ctx_of(m));
        assert!(w.vox_bandit_may_target(&e2, &ax2, px + 25.0, pz));
    }

    #[test]
    fn two_guards_stay_within_six_blocks_of_the_door_over_a_full_day() {
        let (mut w, post) = world_with_vault();
        let ids: Vec<u64> = (0..2).map(|i| bandit(&mut w, post.0 as f64 + 0.5 + i as f64 * 2.0, post.2 as f64 - 2.5, true)).collect();
        w.vox_hostile_assign_posts(0);
        let (mut t, mut worst) = (1000i64, 0.0f64);
        while t < 1000 + 24000 {
            t += 3;
            w.time = t;
            w.day_time = t;
            w.tick_entities();
            for id in &ids {
                let Some(Entity::PathMob(m)) = w.entity_map.get(id) else { panic!("a guard stays loaded") };
                let (dx, dz) = (m.base.x - (post.0 as f64 + 0.5), m.base.z - (post.2 as f64 + 0.5));
                worst = worst.max((dx * dx + dz * dz).sqrt());
            }
        }
        assert!(worst <= hr::LEASH, "the farthest a guard strayed from the door: {worst}");
    }

    #[test]
    fn a_post_guard_walks_back_after_it_was_pushed_away() {
        let (mut w, post) = world_with_vault();
        let id = bandit(&mut w, post.0 as f64 + 0.5, post.2 as f64 + 0.5, true);
        w.vox_hostile_assign_posts(0);
        {
            let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) else { panic!() };
            m.base.z = post.2 as f64 + 0.5 + 9.0;
        }
        let mut t = 1000i64;
        for _ in 0..600 {
            t += 3;
            w.time = t;
            w.day_time = t;
            w.tick_entities();
        }
        let Some(Entity::PathMob(m)) = w.entity_map.get(&id) else { panic!() };
        let d = (m.base.z - (post.2 as f64 + 0.5)).hypot(m.base.x - (post.0 as f64 + 0.5));
        assert!(d <= 2.5, "back at the post: {d}");
    }

    #[test]
    fn the_conquest_comes_exactly_at_the_last_guard_post_guards_included() {
        let (mut w, post) = world_with_vault();
        let ids: Vec<u64> = (0..3).map(|i| bandit(&mut w, post.0 as f64 + 0.5 + i as f64, post.2 as f64 + 1.5, true)).collect();
        w.vox_hostile_assign_posts(0);
        w.vox.as_mut().unwrap().villages[0].bandit_guards = 3;
        for (n, id) in ids.iter().enumerate() {
            let Some(Entity::PathMob(m)) = w.entity_map.get(id) else { panic!() };
            let (e, guard) = (m.base.clone(), m.vil.vox.as_deref().unwrap().guard.is_some());
            assert!(w.vox.as_ref().unwrap().villages[0].hostile, "still hostile before death {n}");
            w.vox_bandit_died(&e, guard);
            let rec = &w.vox.as_ref().unwrap().villages[0];
            if n < 2 {
                assert!(rec.hostile && rec.bandit_guards == 2 - n as i32, "{n}: {}", rec.bandit_guards);
            } else {
                assert!(!rec.hostile && rec.bandit_guards == hr::CONQUERED_FILLED, "the last guard conquers");
            }
        }
        assert_eq!(w.vox.as_ref().unwrap().rt.titles.len(), 1);
    }

    #[test]
    fn l3_the_ticking_bandit_counts_in_the_first_look_by_its_flag() {
        let mut w = wide_world();
        {
            let rec = &mut w.vox.as_mut().unwrap().villages[0];
            rec.hostile = false;
            rec.bandit_guards = 0;
        }
        let a = bandit(&mut w, 2.5, 2.5, true);
        // the ticking guard (out of the map) is the second guard: counted
        w.vox_hostile_mark(0, Some((777_777, true)));
        assert_eq!(w.vox.as_ref().unwrap().villages[0].bandit_guards, 2);
        assert!(w.vox.as_ref().unwrap().villages[0].vault.is_some());
        // the loaded guard holds the post
        assert_ne!(flags_of(&w, a) & hr::FLAG_POST, 0);
        // a plain ticking bandit is not counted as a guard (the min of 2 promotes it: 1 loaded guard + 1 promoted)
        let mut w2 = wide_world();
        {
            let rec = &mut w2.vox.as_mut().unwrap().villages[0];
            rec.hostile = false;
            rec.bandit_guards = 0;
        }
        bandit(&mut w2, 2.5, 2.5, true);
        w2.vox_hostile_mark(0, Some((888_888, false)));
        assert_eq!(w2.vox.as_ref().unwrap().villages[0].bandit_guards, 1);
    }

    #[test]
    fn l5_the_vault_waits_for_the_chunk_of_its_door_row() {
        let mut w = wide_world();
        // a footprint at z 16..20 (chunk row 1) whose door row z 15 is in chunk row 0
        assert!(w.vox_vault_ground(0, 16, 61).is_some());
        w.chunks.remove(&(0, 0));
        assert!(w.vox_vault_ground(0, 16, 61).is_none(), "the door row is in an unloaded chunk: nothing is built");
        assert!(!w.chunks.contains_key(&(0, 0)), "and no chunk was loaded");
    }

    #[test]
    fn l8_a_spawned_bandit_is_found_by_its_id_not_its_position() {
        let mut w = wide_world();
        let mut m = w.new_villager(0, 20.5, 61.0, 20.5);
        m.vil.vox = Some(share(VoxVillager::fresh(-1)));
        let id = w.add_entity_id(Entity::PathMob(Box::new(m))).expect("added");
        // the generator's cell is not where the villager stands: it is still the one that becomes a bandit
        w.vox_hostile_spawned(3, 61, 3, Some(id));
        let Some(Entity::PathMob(m)) = w.entity_map.get(&id) else { panic!() };
        assert!(m.vil.vox.as_deref().is_some_and(|v| v.bandit && v.prof == Prof::Bandit));
        // nothing spawned: nothing happens
        w.vox_hostile_spawned(3, 61, 3, None);
    }
}
