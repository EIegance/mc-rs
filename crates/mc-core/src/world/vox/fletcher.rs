//! VOX fletchers and guard archers (alpha 5, A5-9; ALPHA5 1.9). A fletcher makes bows and arrows over the days into its station's store (`stores.rs`) and hands them on like the
//! smiths do (`deliver.rs`: itself, or a porter): a guard post that holds no bow gets one, a post with a bow and few arrows gets a stack of arrows, a post whose bow is worn gets a
//! sounder one and the worn one goes back to the fletcher's station, where the next work day repairs it. Everything here is gated by `vox-village-work` (the producers and the
//! walks) and `vox-guards` (the archers); with either off no code of this file runs.
//!
//! H3 (review 2026-11-16 F1 / F4 and the user's decisions of that day): bows are situational (`archers.rs`): a guard with a bow kit in its post store keeps the sword
//! in hand and takes the bow out only for a target it cannot reach, one 3+ blocks below it, or one 8-20 blocks away with a clear line. The paragraph below is the
//! alpha-5 archer this replaced (the store, the wear and the swap of hand and goal are unchanged).
//!
//! The archer: a guard on duty whose post store holds a sound bow and an arrow is an archer. The bow stays in the store (its wear is real item damage there, the smiths' way); the
//! guard's hand shows a copy and its sword waits in the store meanwhile. The shot is the skeleton's ranged goal (`Goal::ProjectileAttack`, 20-60 tick interval, range 15, the vanilla
//! arrow entity) in place of the melee goal; one arrow leaves the store per shot (not picked up again) and the bow loses `bow.wear-shot` points of `gear.durability`. Out of arrows, a worn
//! out bow or off duty the guard puts the sword back in hand and fights in melee. The check runs every 10 ticks of a guard under the duty system, one hash lookup, and never while the
//! guard is fighting.

use super::gear::{condition_pct, wear_stack, worn_out};
use super::schedule::vox_mut;
use super::stores::{pos_hash, thin};
use super::*;
use crate::entity::{EntityBase, Goal, GoalSelector, LivingBase};
use crate::vox_ext::types::{duty, flag};
use crate::vox_ext::work::Store;

pub const BOW: i32 = 261;
pub const ARROW: i32 = 262;
/// A fletcher stops making bows with this many in its store, arrows with this many.
const STOCK_BOWS: i32 = 2;
const STOCK_ARROWS: i32 = 128;
/// A post wants arrows up to this many (a fletcher hands over at most `CARRY_ARROWS` at a time).
const POST_ARROWS: i32 = 32;
const CARRY_ARROWS: i32 = 32;

/// Whether an item id is something a fletcher hands to a guard post.
pub fn is_archery(id: i32) -> bool {
    id == BOW || id == ARROW
}

pub fn arrows_in(s: &Store) -> i32 {
    s.items.iter().filter(|st| st.id == ARROW).map(|st| st.size).sum()
}

pub fn bows_in(s: &Store) -> i32 {
    s.items.iter().filter(|st| st.id == BOW).map(|st| st.size).sum()
}

/// The soundest bow of a store (not used up), by condition.
fn best_bow(s: &Store) -> Option<&ItemStack> {
    s.items.iter().filter(|st| st.id == BOW && !worn_out(st)).min_by_key(|st| st.metadata)
}

/// The bow a guard of this store would shoot now: a sound bow and at least one arrow.
pub(super) fn archer_kit(s: &Store) -> Option<ItemStack> {
    if arrows_in(s) <= 0 {
        return None;
    }
    best_bow(s).map(ItemStack::copy)
}

/// The delivery a fletcher makes: a bow for the first post with none, else arrows for the post that holds a bow and the fewest arrows (below `POST_ARROWS`), else a sounder
/// bow for the first post whose own is worn (`gear.repair-below`). `posts` are the guard posts' stores in the order bows go out (H3, user 2026-11-16: the posts high on
/// walls and towers first, `World::vox_archer_posts`). Only sound bows are handed out.
pub fn choose_bow_delivery(cfg: &VoxConfig, own: &Store, posts: &[([i32; 3], &Store)]) -> Option<([i32; 3], ItemStack)> {
    let bow = best_bow(own).filter(|b| condition_pct(b) >= cfg.gear_repair_below);
    let have = arrows_in(own);
    if bow.is_none() && have <= 0 {
        return None;
    }
    let one = |b: &ItemStack| {
        let mut c = b.copy();
        c.size = 1;
        c
    };
    if let Some(b) = bow {
        if let Some((p, _)) = posts.iter().find(|(_, s)| bows_in(s) == 0) {
            return Some((*p, one(b)));
        }
    }
    if have > 0 {
        // (H3: the emptiest quiver first; ties go to the earlier post of the list)
        if let Some((p, _)) = posts.iter().filter(|(_, s)| bows_in(s) > 0 && arrows_in(s) < POST_ARROWS).min_by_key(|(_, s)| arrows_in(s)) {
            return Some((*p, ItemStack::new(ARROW, have.min(CARRY_ARROWS), 0)));
        }
    }
    if let Some(b) = bow {
        let worst = |s: &Store| s.items.iter().filter(|st| st.id == BOW).map(condition_pct).min();
        if let Some((p, _)) = posts.iter().find(|(_, s)| worst(s).is_some_and(|c| c < cfg.gear_repair_below && c < condition_pct(b))) {
            return Some((*p, one(b)));
        }
    }
    None
}

impl World {
    /// Whether the guard `ax` carries a bow kit now (the flag of the archer check: its post store holds a sound bow and an arrow). H3: carrying is not shooting;
    /// the bow comes out only in the situations of `archers.rs`.
    pub(in crate::world) fn vox_is_archer(ax: &AnimalCtx) -> bool {
        ax.vil.vox.as_deref().is_some_and(|v| v.flags & flag::ARCHER != 0)
    }

    /// The day's work of a fletcher at its station (called from `vox_work_produce`): the bows in its store are repaired a little, then up to `fletcher.bows` new bows and
    /// `fletcher.arrows` arrows are made while the store is below its stock. Thinned by the village's missing essential links like the smiths' work.
    pub(in crate::world) fn vox_fletcher_work(&mut self, cfg: &VoxConfig, ax: &mut AnimalCtx, job: [i32; 3], day: i64) {
        let Some(v) = ax.vil.vox.as_deref() else { return };
        if v.work_day == day {
            return;
        }
        let prof = v.prof.id();
        vox_mut(ax).work_day = day;
        let loss = self.vox_prod_loss(job);
        let h = pos_hash(job);
        let (bows, arrows) = (thin(cfg.fletcher_bows, loss, h ^ 2, day), thin(cfg.fletcher_arrows, loss, h ^ 3, day));
        let repair = thin(1, loss, h, day) == 1;
        let Some(vox) = self.vox.as_mut() else { return };
        if repair {
            if let Some(s) = vox.stores.get_mut(&job) {
                for st in s.items.iter_mut().filter(|st| st.id == BOW) {
                    super::gear::repair_stack(cfg, st);
                }
            }
        }
        let (have_bows, have_arrows) = vox.stores.get(&job).map_or((0, 0), |s| (bows_in(s), arrows_in(s)));
        for _ in 0..bows.min(STOCK_BOWS - have_bows).max(0) {
            if vox.store_put(job, prof, &ItemStack::new(BOW, 1, 0)) > 0 {
                break;
            }
        }
        let n = arrows.min(STOCK_ARROWS - have_arrows).max(0);
        if n > 0 {
            vox.store_put(job, prof, &ItemStack::new(ARROW, n, 0));
        }
    }

    /// The nearest fletcher station of the village of `post` (position order, the first): where a worn bow goes back to.
    fn vox_fletcher_station(&self, post: [i32; 3]) -> Option<[i32; 3]> {
        let vi = self.vox_rec_near(post)?;
        let vox = self.vox.as_ref()?;
        vox.stores.iter().filter(|(p, s)| s.prof == Prof::Fletcher.id() && self.vox_rec_near(**p) == Some(vi)).map(|(p, _)| *p).min()
    }

    /// A carrier hands a bow or arrows to the post store at `post` (the guard post branch of `vox_deliver_arrive`): returns how many of the stack did not go in and the worn
    /// bow it replaced with its station, to be walked back.
    pub(in crate::world) fn vox_post_archery(&mut self, cfg: &VoxConfig, post: [i32; 3], carry: &ItemStack) -> (i32, Option<([i32; 3], ItemStack)>) {
        let prof = Prof::Guard.id();
        if carry.id == ARROW {
            return (self.vox.as_mut().map_or(carry.size, |w| w.store_put(post, prof, carry)), None);
        }
        let station = self.vox_fletcher_station(post);
        let Some(vox) = self.vox.as_mut() else { return (carry.size, None) };
        let Some(s) = vox.stores.get_mut(&post) else { return (carry.size, None) };
        let worst = s.items.iter().enumerate().filter(|(_, st)| st.id == BOW).min_by_key(|(_, st)| condition_pct(st)).map(|(i, st)| (i, condition_pct(st)));
        let Some((i, c)) = worst else {
            return (vox.store_put(post, prof, carry), None);
        };
        if c >= cfg.gear_repair_below || c >= condition_pct(carry) {
            return (carry.size, None);
        }
        let Some(st) = station else { return (carry.size, None) };
        let old = s.items.remove(i);
        if vox.store_put(post, prof, carry) > 0 {
            // (no room after all: the old bow stays)
            vox.store_put(post, prof, &old);
            return (carry.size, None);
        }
        (0, Some((st, old)))
    }

    /// The archer check of a guard (called every tick from the villager's goal setup, after `vox_ensure_guard`). H3 (user 2026-11-16, situational bows): a guard on
    /// duty whose post store holds a sound bow and an arrow carries the bow, and the sword stays its main weapon. The bow comes out (the hand shows it, the sword
    /// waits in the store, the attack goal is the ranged one) only while `archers::use_bow` says so for its target: out of reach on foot, 3+ blocks below it, or
    /// 8-20 blocks away with a clear line and no ally in it. Close up, out of arrows or when the conditions end the sword is back. Every 10 ticks idle, every 5 with
    /// a target; the swap also happens in the middle of a fight (the running attack goal is taken off the active list and starts again through its `canStart`).
    pub(in crate::world) fn vox_archer_tick(&mut self, e: &EntityBase, l: &mut LivingBase, g: &mut GoalSelector, ax: &mut AnimalCtx) {
        let period = if ax.attack_target.is_some() { 5 } else { 10 };
        if (self.time + e.id as i64) % period != 0 {
            return;
        }
        let Some(vox) = self.vox.as_ref() else { return };
        let cfg = vox.cfg.clone();
        let Some(v) = ax.vil.vox.as_deref().filter(|v| super::duty::duty_applies(&cfg, v)) else { return };
        let Some(post) = v.job else { return };
        let hand_bow = l.equipment[0].as_ref().is_some_and(|s| s.id == BOW);
        let kit = if v.duty == duty::ON { vox.store_view(post).and_then(archer_kit) } else { None };
        let carries = kit.is_some();
        let Some(idx) = g.goals.iter().position(|(_, x)| matches!(x, Goal::MeleeAttack { .. } | Goal::ProjectileAttack { .. })) else { return };
        let ranged = matches!(g.goals[idx].1, Goal::ProjectileAttack { .. });
        // (the flag the shot goal reads: it ends when the ammunition does)
        if carries != (v.flags & flag::ARCHER != 0) {
            let v = vox_mut(ax);
            v.flags = if carries { v.flags | flag::ARCHER } else { v.flags & !flag::ARCHER };
        }
        let want = carries && ax.attack_target.is_some_and(|t| self.vox_bow_now(e, l, t, hand_bow));
        if (want, want) == (hand_bow, ranged) {
            return;
        }
        // G2: a guard that just swapped keeps its weapon for `WEAPON_HOLD` ticks (only a lost kit forces the sword at once): no draw restarts in a crowd
        // (P19-V2: a swap made without a target - the tick between two targets of a hand-over - holds nothing: the bow guard that left its zombie for a creeper had the sword
        // for the next 60 ticks while the creeper walked in)
        if carries && ax.attack_target.is_some() {
            let Some(vox) = self.vox.as_mut() else { return };
            if vox.rt.weapon_swap.get(&e.id).is_some_and(|t| (0..super::archers::WEAPON_HOLD).contains(&(self.time - *t))) {
                return;
            }
            if vox.rt.weapon_swap.len() > 256 {
                vox.rt.weapon_swap.clear();
            }
            vox.rt.weapon_swap.insert(e.id, self.time);
        }
        let village = ax.vil.village.and_then(|a| self.vox_rec_of_arena(a));
        if want {
            let Some(bow) = kit else { return };
            if !hand_bow {
                // the sword waits in the store (the bow stays there: its wear is the store's)
                if let Some(sw) = l.equipment[0].take() {
                    if self.vox.as_mut().map_or(1, |w| w.store_put(post, Prof::Guard.id(), &sw)) > 0 {
                        l.equipment[0] = Some(sw);
                        return;
                    }
                }
                l.equipment[0] = Some(bow);
            }
            g.goals[idx].1 = Goal::ProjectileAttack { target: None, ticks_until_next_attack: -1, speed: super::guards::COMBAT_SPEED, seen_target_ticks: 0, min_cooldown: 20, max_cooldown: 60, attack_range: super::archers::RANGE_MAX as f32 };
            Self::vox_gear_tiers(&cfg, l, vox_mut(ax));
            self.vox_post_worn(post, l);
        } else {
            if hand_bow {
                l.equipment[0] = None;
                self.vox_gear_up(&cfg, l, vox_mut(ax), post, village, false);
            }
            g.goals[idx].1 = Goal::MeleeAttack { target_type: None, speed: super::guards::COMBAT_SPEED, pause_when_idle: true, attack_cooldown: 0, update_countdown: 0, path: None };
        }
        // (a swap in the middle of a fight: the replaced goal no longer runs; the selector starts the new one through its `canStart` at its next pass)
        // TODO(builder): UNSURE. Check `GoalSelector` restarts a goal dropped from `active` this way (and that skipping the old goal's stop hook leaves no path
        // behind: the ranged goal's stop only clears its target in 1.6.4). If the selector keeps other state per active goal, call its stop routine here instead.
        g.active.retain(|i| *i != idx);
    }

    /// One arrow of a guard (the ranged goal's shot): an arrow leaves the post's store, the bow wears, then the arrow flies. No arrow left: no shot and the
    /// archer flag drops, which ends the ranged goal (the next check puts the sword back). H3 (F1): the arrow is a guard's, not a skeleton's: `archers::DAMAGE` plus
    /// `archers::DAMAGE_LEVEL` per level at any range (the skeleton's `power` is not used), scaled by rank and morale as the sword is, spread `archers::SPREAD`.
    pub(in crate::world) fn vox_guard_shoot(&mut self, e: &EntityBase, l: &mut LivingBase, ax: &mut AnimalCtx, target: u64, _power: f32) {
        let Some(vox) = self.vox.as_mut() else { return };
        let cfg = vox.cfg.clone();
        let post = ax.vil.vox.as_deref().and_then(|v| v.job);
        let Some(post) = post.filter(|p| vox.store_take(*p, ARROW, 0, 1) == 1) else {
            vox_mut(ax).flags &= !flag::ARCHER;
            return;
        };
        if let Some(st) = vox.stores.get_mut(&post).and_then(|s| s.items.iter_mut().filter(|st| st.id == BOW && !worn_out(st)).min_by_key(|st| st.metadata)) {
            wear_stack(&cfg, st, cfg.bow_wear_shot);
        }
        let (level, scale) = ax.vil.vox.as_deref().map_or((1, 1.0), |v| {
            // (rank bonus and morale, as the melee damage has them: the guard's damage over the same guard's at the starting morale without a rank)
            let scale = v.guard.as_ref().map_or(1.0, |g| {
                let base = super::guards::damage_of(&cfg, v.level, g.weapon_tier, cfg.morale_start);
                if base > 0.0 {
                    super::patrols::rank_damage(&cfg, v.level, g) / base
                } else {
                    1.0
                }
            });
            (v.level.max(1), scale)
        });
        let damage = super::archers::arrow_damage(level, scale);
        self.vox_guard_arrow(e, l, target, damage, super::archers::SPREAD);
    }
}
