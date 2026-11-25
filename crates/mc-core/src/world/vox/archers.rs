//! VOX H3: situational bows and the guards' friends (review 2026-11-16 F1 / F4; the user's decisions of 2026-11-16). Behind `vox-guards` and `vox-village-work` like
//! `fletcher.rs`; with the overhaul off nothing here is reached. NOT COMPILED when written: see the TODO(builder) notes.
//!
//! Tuning (user 2026-11-16: no settings, every number is a named constant below).
//!
//! Who carries a bow: any guard on duty whose post store holds a sound bow and an arrow (`fletcher::archer_kit`). The sword stays its main weapon.
//! When it shoots ([`use_bow`]): the target cannot be reached on foot (the chase stalled for `STALL_TICKS`), or the guard stands `HEIGHT`+ blocks above
//! it (a wall, a tower), or the target is `RANGE_MIN`..`RANGE_MAX` blocks away; always with a clear line of sight (villagers and golems in the line do not matter: the arrows fly through them).
//! Back to the sword: the target within `MELEE_RANGE`, no arrows, or the conditions end. Patrol members follow the same rules (no archer rows).
//! Supply ([`World::vox_archer_posts`]): bows go to the posts high on walls and towers first, then to the post with the fewest bows; arrows to the fewest arrows.
//!
//! Friends: a villager that is no bandit never targets a villager of its side or a golem, and a guard's arrow passes through them. A player becomes a guard's
//! target only when it attacked and is not on the village's Ledger (King or member); the grudge ends with the player's death, as the golem's does in 1.6.4.
//! Readability: the only tell is the bow in the hand and the skeleton's aimed-bow pose (client `entity_model::aimed_bow_arms`); no text, no extra state sent.

use super::fletcher::bows_in;
use super::*;
use crate::entity::{EntityBase, LivingBase};
use crate::vox_ext::ledger::{role_of, Role};
use crate::vox_ext::work::Store;

/// Within this many blocks of its target a guard fights with the sword.
pub const MELEE_RANGE: f64 = 3.5;
/// A guard with a bow shoots a target it could walk to only from this distance.
pub const RANGE_MIN: f64 = 8.0;
/// The farthest a guard shoots.
pub const RANGE_MAX: f64 = 20.0;
/// A guard standing this many blocks above its target (a wall, a tower) shoots instead of climbing down.
pub const HEIGHT: f64 = 3.0;
/// Ticks without getting closer to its target after which the target counts as out of reach on foot.
pub const STALL_TICKS: i64 = 60;
/// Damage of a level-1 guard's arrow at any range, and the gain per level above 1.
pub const DAMAGE: f64 = 3.0;
pub const DAMAGE_LEVEL: f64 = 0.5;
/// Spread of a guard's arrow (the skeleton's is 6 to 14).
pub const SPREAD: f32 = 4.0;
/// The hit of an arrow is `ceil(speed * damage)`: the arrow's `damage` is the hit over this speed, a little above the launch speed (1.6 plus the spread's noise), so
/// that the flight's loss of speed never takes a point off the hit and the noise never adds one.
pub const ARROW_SPEED_CAP: f64 = 1.7;

/// What the archer check knows about a guard and its target.
#[derive(Clone, Copy, Debug)]
pub struct BowSituation {
    /// Distance guard to target (feet to feet).
    pub dist: f64,
    /// Guard's feet above the target's feet.
    pub dy: f64,
    /// The chase stalled: the target cannot be reached on foot.
    pub unreachable: bool,
    /// The guard sees the target (blocks).
    pub sees: bool,
    /// The bow is in hand now (the far band then reaches down to the melee range: no flicker at its inner edge).
    pub using: bool,
}

/// Whether a guard that carries a bow kit shoots now (else: the sword).
pub fn use_bow(s: &BowSituation) -> bool {
    if s.dist <= MELEE_RANGE || s.dist > RANGE_MAX {
        return false;
    }
    // (G2: an ally in the line no longer vetoes the bow; a guard's arrows fly through villagers and golems, `vox_arrow_passes`)
    if !s.sees {
        return false;
    }
    let far_from = if s.using { MELEE_RANGE } else { RANGE_MIN };
    s.unreachable || s.dy >= HEIGHT || s.dist >= far_from
}

/// Whether a guard that carries a kit (`flag::ARCHER`) can shoot at a target `dist` blocks away, `dy` below it, if it chooses to: the tactics' question (`tactics.rs`,
/// which stances need a bow). The same rule as [`use_bow`] with the bow taken as in hand, a clear line and no ally assumed (the tactics and the weapon swap
/// each look at those themselves).
pub fn can_shoot_now(kit: bool, dist: f64, dy: f64) -> bool {
    kit && use_bow(&BowSituation { dist, dy, unreachable: false, sees: true, using: true })
}

/// The `damage` field of the arrow of a guard of this `level`; `scale` is its rank and morale factor over a plain guard's blow (1.0: none).
pub fn arrow_damage(level: i32, scale: f64) -> f64 {
    (DAMAGE + DAMAGE_LEVEL * f64::from((level - 1).max(0))) * scale / ARROW_SPEED_CAP
}

/// Squared distance of the point `p` from the segment `a`-`b`.
pub fn point_segment_d2(a: (f64, f64, f64), b: (f64, f64, f64), p: (f64, f64, f64)) -> f64 {
    let (dx, dy, dz) = (b.0 - a.0, b.1 - a.1, b.2 - a.2);
    let len2 = dx * dx + dy * dy + dz * dz;
    let t = if len2 <= 1.0e-9 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy + (p.2 - a.2) * dz) / len2).clamp(0.0, 1.0) };
    let (qx, qy, qz) = (a.0 + dx * t - p.0, a.1 + dy * t - p.1, a.2 + dz * t - p.2);
    qx * qx + qy * qy + qz * qz
}

/// The stall clock of a chase: the new record for the guard and whether the target counts as out of reach. A new target starts the clock; getting half a block
/// closer than ever restarts it; `stall` ticks without that is a stall.
pub fn stall_step(prev: Option<(u64, f64, i64)>, target: u64, dist: f64, now: i64, stall: i64) -> ((u64, f64, i64), bool) {
    match prev {
        Some((t, best, since)) if t == target => {
            if dist < best - 0.5 {
                ((target, dist, now), false)
            } else {
                ((target, best, since), now - since >= stall)
            }
        }
        _ => ((target, dist, now), false),
    }
}

/// User 2026-11-18: a guard forgives a player this many ticks (15 s, as a vanilla golem) after its last hit on a villager of the village; death ends the grudge too.
pub const AGGRESSOR_FORGIVE: i64 = 300;
/// G2 (audit 2026-11-18): a guard that swapped between bow and sword keeps the new weapon at least this many ticks (the draw takes 20-60 ticks).
pub const WEAPON_HOLD: i64 = 60;
/// How many blocks around a post are looked down from it for the ground (its height above the ground around it).
const HEIGHT_SCAN: i32 = 12;

impl World {
    /// The bow decision of a guard that carries a kit, for its target `t` (called from `vox_archer_tick`, every 5 ticks of a guard with a target).
    pub(in crate::world) fn vox_bow_now(&mut self, e: &EntityBase, l: &LivingBase, t: u64, using: bool) -> bool {
        let Some((tx, _, tz, _, min_y, _)) = self.target_body(t) else { return false };
        let dist = ((e.x - tx).powi(2) + (e.y - min_y).powi(2) + (e.z - tz).powi(2)).sqrt();
        let now = self.time;
        let unreachable = {
            let Some(w) = self.vox.as_mut() else { return false };
            if w.rt.bow_stall.len() > 256 {
                // (dead guards leave entries: start over, the clocks refill within `STALL_TICKS`)
                w.rt.bow_stall.clear();
            }
            let (rec, stalled) = stall_step(w.rt.bow_stall.get(&e.id).copied(), t, dist, now, STALL_TICKS);
            w.rt.bow_stall.insert(e.id, rec);
            stalled
        };
        let sees = self.mob_can_see_cached(e, l, t);
        // VOX-GUARD-DEFEND-2: a creeper is shot at any range, never fought with the sword
        if matches!(self.entity_map.get(&t), Some(Entity::PathMob(o)) if o.kind == MobKind::Creeper) && self.vox_menace_on() {
            return sees && dist <= RANGE_MAX;
        }
        // VOX-GUARD-TACTICS: a target only an archer can shoot (no path for a swordsman) is shot at any range of the bow, never fought with the sword
        if self.vox_vantage_marked(e.id, t) {
            return sees && dist <= RANGE_MAX && dist > MELEE_RANGE;
        }
        use_bow(&BowSituation { dist, dy: e.y - min_y, unreachable, sees, using })
    }

    /// How high a guard post stands above the ground around it: the deepest drop to a solid block, 3 blocks out on its four sides (at most `HEIGHT_SCAN`).
    /// A post on a wall or a tower has open air beside it on at least one side. Reads only loaded chunks (`&self`): an unloaded column counts as ground (no drop).
    pub(in crate::world) fn vox_post_height(&self, p: [i32; 3]) -> i32 {
        let mut best = 0;
        for (dx, dz) in [(3, 0), (-3, 0), (0, 3), (0, -3)] {
            let (x, z) = (p[0] + dx, p[2] + dz);
            let Some(c) = self.chunks.get(&(x >> 4, z >> 4)) else { continue };
            let mut drop = 0;
            while drop < HEIGHT_SCAN && (0..256).contains(&(p[1] - 1 - drop)) && c.get_block(x & 15, p[1] - 1 - drop, z & 15) == 0 {
                drop += 1;
            }
            best = best.max(drop);
        }
        best
    }

    /// The guard posts' stores of the village `vi` in the order a fletcher's bows go out (user 2026-11-16): the posts `HEIGHT`+ above the ground around them
    /// first (walls and towers), then the fewest bows, then the position. `fletcher::choose_bow_delivery` gives a bow to the first post with none.
    pub(in crate::world) fn vox_archer_posts(&self, vi: usize) -> Vec<([i32; 3], &Store)> {
        let high = HEIGHT as i32;
        let mut v = self.vox_post_stores(vi);
        v.sort_by_cached_key(|(p, s)| (self.vox_post_height(*p) < high, bows_in(s), *p));
        v
    }

    /// F4: whether the villager `ax` may take `t` as a target as far as friends go: a villager that is no bandit never targets a golem or a villager that is no
    /// bandit. (Players: `vox_guard_defends`.) Anything else, and everything for a bandit, is left to the checks that follow.
    pub(in crate::world) fn vox_may_target_ally(&self, ax: &AnimalCtx, t: u64) -> bool {
        let Some(v) = ax.vil.vox.as_deref() else { return true };
        if v.bandit {
            return true;
        }
        match self.entity_map.get(&t) {
            Some(Entity::PathMob(o)) if o.kind == MobKind::IronGolem => false,
            Some(Entity::PathMob(o)) if o.kind == MobKind::Villager => o.vil.vox.as_deref().is_some_and(|x| x.bandit),
            _ => true,
        }
    }

    /// User 2026-11-16: "Guards only defend villagers from players not listed on the ledger, and forgive after a player dies like normal." Whether the guard `ax`
    /// may take the player `t` as its target: the player attacked it, or attacked another villager of the village (the village aggressor list, `vox_note_aggressor`),
    /// and is neither King nor member of the guard's village (no Ledger: everyone is a stranger).
    /// The grudge ends with the player's death: a dead target fails `entity_alive` in `track_can_target`, and a respawned player is a new entity (a new id), so the
    /// old list entry never matches it again.
    pub(in crate::world) fn vox_guard_defends(&self, l: &LivingBase, ax: &AnimalCtx, t: u64) -> bool {
        let Some(v) = ax.vil.vox.as_deref() else { return false };
        if v.bandit || v.guard.is_none() {
            return false;
        }
        let Some(Entity::Player(p)) = self.entity_map.get(&t) else { return false };
        let rec = ax.vil.village.and_then(|a| self.vox_rec_of_arena(a));
        let centre = rec.and_then(|i| self.vox.as_ref().and_then(|w| w.villages.get(i))).map(|r| r.center);
        let aggressor = centre.is_some_and(|c| self.vox_aggressor_active(t, c));
        if l.attacker != Some(t) && !aggressor {
            return false;
        }
        match (rec, self.vox.as_ref()) {
            (Some(i), Some(w)) => w.villages.get(i).is_none_or(|r| matches!(role_of(r, &p.name.to_string()), Role::Stranger)),
            _ => true,
        }
    }

    /// The village aggressor list (H3, user 2026-11-16): a player that hits a villager of a village is listed for that village until it dies (a respawn is a new
    /// entity id: the entry is dead weight and is pruned). Ledger members are never listed. Called from `villager_set_attacker` with the village (arena index).
    pub(in crate::world) fn vox_note_aggressor(&mut self, arena: usize, player: u64) {
        let Some(rec) = self.vox_rec_of_arena(arena) else { return };
        let Some(Entity::Player(p)) = self.entity_map.get(&player) else { return };
        let name = p.name.to_string();
        let Some(vox) = self.vox.as_ref() else { return };
        let Some(r) = vox.villages.get(rec) else { return };
        if !matches!(role_of(r, &name), Role::Stranger) {
            return;
        }
        let key = (player, r.center);
        let entity_map = &self.entity_map;
        let now = self.time;
        let Some(vox) = self.vox.as_mut() else { return };
        if vox.rt.aggressors.len() >= 32 {
            vox.rt.aggressors.retain(|(id, _), since| entity_map.contains_key(id) && (0..AGGRESSOR_FORGIVE).contains(&(now - *since)));
        }
        // (the grudge is renewed by every hit; `AGGRESSOR_FORGIVE` ticks after the last one it ends)
        vox.rt.aggressors.insert(key, self.time);
    }

    /// Whether the player `t` is on the aggressor list of the village with this centre and its last hit is less than `AGGRESSOR_FORGIVE` ticks old.
    pub(in crate::world) fn vox_aggressor_active(&self, t: u64, centre: (i32, i32, i32)) -> bool {
        self.vox.as_ref().and_then(|w| w.rt.aggressors.get(&(t, centre))).is_some_and(|since| (0..AGGRESSOR_FORGIVE).contains(&(self.time - since)))
    }

    /// The nearest listed aggressor (alive, in the guard's village list) of the guard `e`, for its `TrackIronGolem` goal; `None` when the list is empty (one set check).
    pub(in crate::world) fn vox_nearest_aggressor(&self, e: &EntityBase, ax: &AnimalCtx) -> Option<u64> {
        let vox = self.vox.as_ref()?;
        if vox.rt.aggressors.is_empty() {
            return None;
        }
        let rec = ax.vil.village.and_then(|a| self.vox_rec_of_arena(a))?;
        let centre = vox.villages.get(rec)?.center;
        let mut best: Option<(f64, u64)> = None;
        for (id, c) in vox.rt.aggressors.keys() {
            if *c != centre || !self.entity_alive(*id) || !self.vox_aggressor_active(*id, centre) {
                continue;
            }
            let Some((x, y, z, ..)) = self.target_body(*id) else { continue };
            let d = (e.x - x).powi(2) + (e.y - y).powi(2) + (e.z - z).powi(2);
            if best.is_none_or(|(bd, bid)| d < bd || (d == bd && *id < bid)) {
                best = Some((d, *id));
            }
        }
        best.map(|b| b.1)
    }

    /// F4: whether the arrow of `shooter` flies through the entity `hit`: a guard's arrow passes the golems and villagers of its side and the Kings and members of
    /// its village's Ledger (user 2026-11-18: a stranger player may be hit). Any other shooter: never (one map lookup per candidate, only with the overhaul on).
    pub(in crate::world) fn vox_arrow_passes(&self, shooter: Option<u64>, hit: u64) -> bool {
        let Some(Entity::PathMob(s)) = shooter.and_then(|s| self.entity_map.get(&s)) else { return false };
        if s.living.minion {
            // VOX-CLERIC-SUMMON: a minion's arrow flies through villagers, golems, other minions and every player but the one it is shooting at
            // (audit 1124 S5: and every animal or pet in its line: only its target and the hostile mobs stop it)
            return match self.entity_map.get(&hit) {
                Some(Entity::PathMob(o)) => s.mob.attack_target != Some(hit) && (o.living.minion || !super::minions::is_enemy(o)),
                Some(Entity::Player(_)) => s.mob.attack_target != Some(hit),
                _ => false,
            };
        }
        if s.kind != MobKind::Villager {
            return false;
        }
        let Some(sv) = s.vil.vox.as_deref().filter(|v| !v.bandit && v.guard.is_some()) else { return false };
        match self.entity_map.get(&hit) {
            Some(Entity::PathMob(o)) if o.kind == MobKind::IronGolem => true,
            Some(Entity::PathMob(o)) if o.kind == MobKind::Villager => !o.vil.vox.as_deref().is_some_and(|x| x.bandit),
            Some(Entity::Player(p)) => {
                let rec = sv.bell.or(sv.job).and_then(|b| self.vox_rec_near(b));
                let vox = self.vox.as_ref();
                rec.and_then(|i| vox.and_then(|w| w.villages.get(i))).is_some_and(|r| !matches!(role_of(r, &p.name.to_string()), Role::Stranger))
            }
            _ => false,
        }
    }
}
