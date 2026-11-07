//! DEEP-HUNT (server row `deep-hunt`, default on) and DEEP-NO-PORTALS (server row `deep-no-portals`, default on): the two rules that make the Deep
//! (the world below y 0, down to y -128, in a deep world) a place players do not drop into lightly.
//!
//! **Hunt.** A zombie, skeleton, creeper or spider whose feet are below y 0 in a world with a Deep (`bounds.min_y < 0`) hunts the players in the Deep:
//! - it picks the nearest player in the Deep within [`HUNT_RANGE`] blocks (3-D) as its target **without line of sight** (and a spider without the dark
//!   it needs elsewhere), where vanilla needs the player in view within the mob's follow range (16 for most kinds);
//! - it keeps that target while the player stays in the Deep within [`HUNT_KEEP`] blocks, seen or not (vanilla drops it after 60 ticks unseen), and a
//!   lit area changes nothing (a spider does not lose interest in the light);
//! - its path searches reach [`HUNT_PATH_RANGE`] around the target and stop after [`HUNT_BUDGET`] node expansions (then the node closest so far is
//!   the answer, as for any search that finds no way); a path round the walls to the player is what "through walls" means, never a noclip;
//! - a search for a target that is out of sight or farther than [`HUNT_NEAR`] blocks runs at most every [`HUNT_REPLAN`] ticks per mob (a target close
//!   and in view keeps vanilla's cadence), and the SRV-FARM path memo (now over the Deep's rows too) answers the repeats of a mob that stands still;
//! - `dormant-mobs` never puts it to sleep (lighting or walling in changes nothing for it), as a mob with a target of the DMD extension is not slept.
//!
//! Mobs spawn in the Deep only while a player is down there (DEEP-CAP, `spawner.rs`): a hunter has a target only while one is. The whole rule is
//! one early return when the row is off, the world has no Deep or the mob is above it; with it off nothing here runs (vanilla).
//!
//! **No portals.** With `deep-no-portals` no Nether portal is lit below y 0 (`portal_create`: flint and steel, a fire placed on obsidian), and the
//! portal forcer of the Overworld never finds, creates or picks a portal below y 0 (`portal_find`, `portal_generate`: their columns end at y 0). A
//! portal that already stands below y 0 keeps working for whoever steps into it (the way up to the Nether); the way back from the Nether ends at a
//! portal at y >= 0 (a new one is built when only the old Deep portal is near).
use super::*;
use super::ai::Navigation;
use super::mobs::AnimalCtx;
use crate::entity::{Entity, EntityBase, LivingBase, MobBase, MobKind, TargetGoal, TargetKind};

/// A hunter picks a target this close (blocks, 3-D).
pub const HUNT_RANGE: f64 = 32.0;
/// ... and keeps it while it stays this close.
pub const HUNT_KEEP: f64 = 40.0;
/// The `range` of a hunter's path search towards its target (vanilla: the follow range, 16 for most kinds, 40 for a zombie).
pub const HUNT_PATH_RANGE: f32 = 40.0;
/// The most nodes one search of a hunter expands.
pub const HUNT_BUDGET: u32 = 400;
/// Ticks between two searches of a hunter whose target is out of sight or far (plus 0..8 by its id, so a crowd does not search in one tick).
pub const HUNT_REPLAN: i32 = 20;
/// A target closer than this and in view is chased with vanilla's cadence.
pub const HUNT_NEAR: f64 = 16.0;
/// Target-selector checks (every 3rd tick) between two hunts for a target: one scan every 6 checks, 18 ticks.
const HUNT_SCAN: i32 = 6;

/// The two switches (the server rows `deep-hunt` and `deep-no-portals`). `OFF` (the `World::new` value) is vanilla.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeepRules {
    pub hunt: bool,
    pub no_portals: bool,
}

impl DeepRules {
    pub const OFF: DeepRules = DeepRules { hunt: false, no_portals: false };
    pub const ON: DeepRules = DeepRules { hunt: true, no_portals: true };
}

/// The kinds that hunt: the hostile ground mobs of the new AI and the spiders of the old one.
pub(super) fn hunter_kind(k: MobKind) -> bool {
    matches!(k, MobKind::Zombie | MobKind::Skeleton | MobKind::Creeper | MobKind::Spider | MobKind::CaveSpider)
}

/// What a hunter's search does this time.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum HuntGate {
    /// The target is close and in view: vanilla's own cadence.
    Vanilla,
    /// Out of sight or far, and the re-plan is due: search now.
    Replan,
    /// Out of sight or far, not due: keep the path it has.
    Hold,
}

impl World {
    /// Set the two rules on this world (the server calls it on the three dimensions).
    pub fn set_deep_rules(&mut self, r: DeepRules) {
        self.deep_rules = r;
    }

    /// Whether `e` of `kind` hunts: the row is on, the world has a Deep, its feet are below y 0, the kind hunts and its content variant (ST-5) is not
    /// a passive or neutral one.
    pub(super) fn deep_hunter(&self, e: &EntityBase, l: &LivingBase, kind: MobKind) -> bool {
        self.deep_rules.hunt
            && self.bounds.min_y < 0
            && e.shape.min_y < 0.0
            && hunter_kind(kind)
            && l.variant.as_ref().is_none_or(|t| !t.active || t.ai == mc_content::entities::Ai::Default)
    }

    /// Start of a hunter's AI tick: its searches get the node budget and the long range. Returns whether it hunts.
    pub(super) fn hunt_begin(&mut self, e: &EntityBase, l: &LivingBase, kind: MobKind) -> bool {
        let on = self.deep_hunter(e, l, kind);
        if on {
            self.hunting = true;
            self.path_budget = HUNT_BUDGET;
        }
        on
    }

    /// End of the AI tick `hunt_begin` started.
    pub(super) fn hunt_end(&mut self) {
        self.hunting = false;
        self.path_budget = 0;
    }

    /// The nearest player in the Deep within `range` blocks (3-D) of (x, y, z) that a mob may attack (alive, not creative or spectator).
    pub(super) fn deep_hunt_player(&self, x: f64, y: f64, z: f64, range: f64) -> Option<u64> {
        let mut best = f64::MAX;
        let mut found = None;
        for &id in &self.player_ids {
            let Some(Entity::Player(p)) = self.entity_map.get(&id) else { continue };
            if p.abilities.invulnerable || p.base.removed || p.living.health <= 0.0 || p.base.shape.min_y >= 0.0 {
                continue;
            }
            let (dx, dy, dz) = (p.base.x - x, p.base.y - y, p.base.z - z);
            let d = dx * dx + dy * dy + dz * dz;
            if d <= range * range && d < best {
                best = d;
                found = Some(id);
            }
        }
        found
    }

    /// `track_should_continue` for a hunter: its target is a player in the Deep within [`HUNT_KEEP`]: kept, seen or not.
    pub(super) fn deep_hunt_keeps(&self, e: &EntityBase, t: u64) -> bool {
        match self.entity_map.get(&t) {
            Some(Entity::Player(p)) if p.base.shape.min_y < 0.0 => {
                let (dx, dy, dz) = (p.base.x - e.x, p.base.y - e.y, p.base.z - e.z);
                dx * dx + dy * dy + dz * dz <= HUNT_KEEP * HUNT_KEEP
            }
            _ => false,
        }
    }

    /// The target selector's extra `canStart` for a hunter's player goal: on every 6th check the nearest player in the Deep within [`HUNT_RANGE`] that
    /// the mob may target, line of sight or not. Sets the goal's target. `check` counts the selector's checks (`ts.ticks / 3`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn deep_hunt_acquire(&mut self, e: &EntityBase, l: &mut LivingBase, m: &MobBase, nav: &Navigation, ax: &AnimalCtx, check: i32, goal: &mut TargetGoal) -> bool {
        let TargetGoal::ActiveTarget { kind: TargetKind::Player, target, .. } = goal else { return false };
        if check.wrapping_add((e.id & 7) as i32) % HUNT_SCAN != 0 {
            return false;
        }
        let Some(id) = self.deep_hunt_player(e.x, e.y, e.z, HUNT_RANGE) else { return false };
        if !self.track_can_target(e, l, m, nav, ax, Some(id), false, None) {
            return false;
        }
        *target = Some(id);
        // (the first search is due at once)
        ax.hunt_cd.set(0);
        true
    }

    /// Whether a hunter's search towards `t` is due now (see [`HuntGate`]); a `Replan` arms the next one in `hunt_cd`.
    pub(super) fn hunt_gate(&mut self, e: &EntityBase, l: &LivingBase, hunt_cd: &std::cell::Cell<i32>, t: u64) -> HuntGate {
        let mut cd = hunt_cd.get();
        let g = self.hunt_gate_cd(e, l, &mut cd, t);
        hunt_cd.set(cd);
        g
    }

    /// [`World::hunt_gate`] on a plain counter.
    pub(super) fn hunt_gate_cd(&mut self, e: &EntityBase, l: &LivingBase, hunt_cd: &mut i32, t: u64) -> HuntGate {
        let Some((tx, ty, tz, ..)) = self.target_body(t) else { return HuntGate::Vanilla };
        let (dx, dy, dz) = (tx - e.x, ty - e.y, tz - e.z);
        if dx * dx + dy * dy + dz * dz <= HUNT_NEAR * HUNT_NEAR && self.mob_can_see_cached(e, l, t) {
            return HuntGate::Vanilla;
        }
        if *hunt_cd > 0 {
            return HuntGate::Hold;
        }
        *hunt_cd = HUNT_REPLAN + (e.id & 7) as i32;
        HuntGate::Replan
    }
}
