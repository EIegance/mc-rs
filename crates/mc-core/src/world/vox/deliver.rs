//! VOX deliveries (alpha 5, A5-3; ALPHA5 1.3). A carrier holds the stack it takes in `VoxVillager::carry` and where it goes in `VoxVillager::to` (both saved, so a
//! reload loses nothing); the walk is the show, the store (`stores.rs`) is the truth: the stack leaves the station's store when the walk starts and arrives at the end,
//! whether or not a player watches.
//!
//! Who walks: a smith with a finished piece takes it to the guard post that lacks it (and brings a worn piece it swaps out back to its station, where the next work day
//! repairs it); a food role takes the surplus of its store to the larder chest; an unemployed villager the village chose as a porter (never a nitwit) does the same for
//! the stations whose smith did not, in the second half of the work window. H2: `walks_allowed` delivery walks per villager and work day (`VoxVillager::walks`, saved, cleared at the dawn
//! evaluation), a path through the A4-5 budget (`vox_walk_to`), nothing scanned per tick: the pick looks every 40 ticks (a 10-tick window of every fourth 10) and only when the store holds something.

use super::super::ai::Navigation;
use super::gear::{condition_pct, gear_of};
use super::rules::{self, Activity};
use super::schedule::{vox_mut, PHASE_DELIVER};
use super::stores::{choose_delivery, deliverable, post_accepts, smith_slots};
use super::*;
use crate::vox_ext::types::flag;
use crate::vox_ext::work::Store;

/// Food items a carrier takes to the larder at once.
const CARRY_FOOD: i32 = 32;
/// Food points a store must hold before its producer carries some to the larder.
const FOOD_MIN: i32 = 10;

/// H2: the delivery walks a food role or a porter may start per work day (user 2026-11-16: part of the overhaul, no setting).
const WALKS_FOOD: i32 = 3;

/// Squared horizontal distance within which a producer takes its goods out of its station's store for a walk.
const STATION_REACH2: f64 = 6.0 * 6.0;

/// Ticks a producer or porter whose pick found nothing to carry waits before it looks again.
const IDLE_RECHECK: i64 = 600;

/// H2 (F6): the delivery walks a villager may start per work day: a smith or fletcher one per piece it makes a day (`smith.pieces-*` by level), a food role or
/// a porter [`WALKS_FOOD`] (a fixed number, no setting).
pub fn walks_allowed(cfg: &VoxConfig, v: &VoxVillager) -> u8 {
    let n = match v.prof {
        Prof::Armorer | Prof::Weaponsmith | Prof::Fletcher => match v.level {
            ..=2 => cfg.smith_pieces_low,
            3 | 4 => cfg.smith_pieces_mid,
            _ => cfg.smith_pieces_high,
        },
        _ => WALKS_FOOD,
    };
    n.clamp(1, 200) as u8
}

/// A producer within reach of its station (the goods a fresh walk takes out of the store are there).
fn at_station(v: &VoxVillager, e: &EntityBase) -> bool {
    v.job.is_none_or(|j| (e.x - (j[0] as f64 + 0.5)).powi(2) + (e.z - (j[2] as f64 + 0.5)).powi(2) <= STATION_REACH2 && (e.y - j[1] as f64).abs() <= 3.0)
}

/// Today's walks are used up (or nothing was left to carry: `walks` is `u8::MAX`).
fn walks_done(cfg: &VoxConfig, v: &VoxVillager) -> bool {
    v.walks >= walks_allowed(cfg, v)
}

/// One planned walk: where it goes, and what it takes from which store first (a porter first goes to the station, `stack` none).
struct Plan {
    to: [i32; 3],
    from: Option<[i32; 3]>,
    stack: Option<ItemStack>,
}

fn is_chest(id: i32) -> bool {
    id == 54 || id == 146 || id == 207
}

fn food_stack(cfg: &VoxConfig, s: &Store) -> Option<ItemStack> {
    let st = s.items.iter().filter(|st| super::food::points_of(cfg, st.id) > 0).max_by_key(|st| (super::food::points_of(cfg, st.id), st.size))?;
    let mut one = st.copy();
    one.size = st.size.min(CARRY_FOOD);
    Some(one)
}

fn food_points(cfg: &VoxConfig, s: &Store) -> i32 {
    s.items.iter().map(|st| super::food::points_of(cfg, st.id) * st.size).sum()
}

impl World {
    /// The village chest the food of a station goes to (the bell's chest, cached for the day), when it has room.
    fn vox_larder_for(&mut self, bell: Option<[i32; 3]>) -> Option<[i32; 3]> {
        let b = bell?;
        let chest = self.vox_bell_chest((b[0], b[1], b[2]))?;
        self.vox_chest_room(chest).then_some(chest)
    }

    /// The walk a villager would make now (`None`: nothing to carry): a smith's piece to a post, a food role's surplus to the larder, a porter's walk to a station
    /// that has something to hand on.
    fn vox_deliver_plan(&mut self, cfg: &VoxConfig, v: &VoxVillager, porter: bool) -> Option<Plan> {
        if porter {
            return self.vox_porter_plan(cfg, v);
        }
        let job = v.job?;
        match v.prof {
            Prof::Armorer | Prof::Weaponsmith => {
                let armour = v.prof == Prof::Armorer;
                let vi = self.vox_rec_near(job)?;
                let vox = self.vox.as_ref()?;
                let cap = i32::from(if armour { vox.villages[vi].forge_armour } else { vox.villages[vi].forge_weapon });
                let own = vox.stores.get(&job)?;
                if !own.items.iter().any(|s| deliverable(cfg, s)) {
                    return None;
                }
                let (post, piece) = choose_delivery(cfg, own, &self.vox_post_stores(vi), armour, cap)?;
                Some(Plan { to: post, from: Some(job), stack: Some(piece) })
            }
            Prof::Fletcher => {
                let vi = self.vox_rec_near(job)?;
                let own = self.vox.as_ref()?.stores.get(&job)?;
                let (post, stack) = super::fletcher::choose_bow_delivery(cfg, own, &self.vox_archer_posts(vi))?;
                Some(Plan { to: post, from: Some(job), stack: Some(stack) })
            }
            Prof::Farmer | Prof::Fisherman | Prof::Butcher => {
                let own = self.vox.as_ref()?.stores.get(&job)?;
                if food_points(cfg, own) < FOOD_MIN {
                    return None;
                }
                let stack = food_stack(cfg, own)?;
                let to = self.vox_larder_for(v.bell)?;
                Some(Plan { to, from: Some(job), stack: Some(stack) })
            }
            _ => None,
        }
    }

    /// A porter looks over the stations of its village in position order for the first with something to carry; the station is the plan's target (it picks the stack up there).
    fn vox_porter_plan(&mut self, cfg: &VoxConfig, v: &VoxVillager) -> Option<Plan> {
        let bell = v.bell;
        let home = v.bell.or(v.job)?;
        let vi = self.vox_rec_near(home)?;
        let stations: Vec<([i32; 3], u8)> = {
            let vox = self.vox.as_ref()?;
            let mut s: Vec<_> = vox.stores.iter().filter(|(p, _)| self.vox_rec_near(**p) == Some(vi)).map(|(p, s)| (*p, s.prof)).collect();
            s.sort_unstable();
            s
        };
        for (pos, prof) in stations {
            let Some(p) = Prof::from_id(prof) else { continue };
            match p {
                Prof::Armorer | Prof::Weaponsmith => {
                    let armour = p == Prof::Armorer;
                    let (cap, own) = {
                        let vox = self.vox.as_ref()?;
                        (i32::from(if armour { vox.villages[vi].forge_armour } else { vox.villages[vi].forge_weapon }), vox.stores.get(&pos)?)
                    };
                    if own.items.iter().any(|s| deliverable(cfg, s)) && choose_delivery(cfg, own, &self.vox_post_stores(vi), armour, cap).is_some() {
                        return Some(Plan { to: pos, from: None, stack: None });
                    }
                }
                Prof::Fletcher => {
                    let own = self.vox.as_ref()?.stores.get(&pos)?;
                    if super::fletcher::choose_bow_delivery(cfg, own, &self.vox_archer_posts(vi)).is_some() {
                        return Some(Plan { to: pos, from: None, stack: None });
                    }
                }
                Prof::Farmer | Prof::Fisherman | Prof::Butcher => {
                    let enough = self.vox.as_ref()?.stores.get(&pos).is_some_and(|s| food_points(cfg, s) >= FOOD_MIN);
                    if enough && self.vox_larder_for(bell).is_some() {
                        return Some(Plan { to: pos, from: None, stack: None });
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// The schedule override of the delivery walks (called from `vox_override_pick`, after the events): `Some((PHASE_DELIVER, target))`. A carrier (`to` set) goes on
    /// where it was going, whenever it is not night; a fresh walk is looked for every 40 ticks of an idle producer in the work window (a porter in its second half).
    pub(in crate::world) fn vox_deliver_pick(&mut self, cfg: &VoxConfig, v: &VoxVillager, ax: &AnimalCtx, e: &EntityBase, tod: i32, running: u8) -> Option<(u8, (i32, i32, i32))> {
        if !cfg.parts.work || ax.age < 0 || tod < cfg.schedule_work_start || tod >= cfg.schedule_sleep_start {
            return None;
        }
        // (alpha 5 audit: the villager's own clock, as the schedule pick reads it: the offset and the profession's frame move the work window)
        let st = if cfg.parts.village_life { (tod + rules::offset_of(rules::vox_key(e), cfg.schedule_offset)).rem_euclid(24000) } else { tod };
        let st = self.vox_frame_st(cfg, v, st);
        let act = rules::activity(cfg, st);
        if let Some(to) = v.to {
            // a carrier goes on through the work window, the gathering and the start of the meal (AI-3: the stack in hand is handed over first), not through the night
            return matches!(act, Activity::Work | Activity::Gather | Activity::Meal).then_some((PHASE_DELIVER, (to[0], to[1], to[2])));
        }
        // a fresh walk starts only in the villager's own work time
        if walks_done(cfg, v) || act != Activity::Work {
            return None;
        }
        let producer = v.job.is_some() && v.flags & flag::WORKED != 0 && matches!(v.prof, Prof::Armorer | Prof::Weaponsmith | Prof::Fletcher | Prof::Farmer | Prof::Fisherman | Prof::Butcher);
        let porter = !producer && v.prof == Prof::Unemployed && v.job.is_none() && self.is_porter(v, e.uuid);
        if !producer && !porter {
            return None;
        }
        if porter && st < (cfg.schedule_work_start + cfg.schedule_gather_start) / 2 {
            return None;
        }
        // (H2: the next walk of the day starts at the station, where the goods are: a producer that handed over at the larder walks back first)
        if producer && !at_station(v, e) {
            return None;
        }
        if running != PHASE_DELIVER && (self.time / 10 + e.id as i64) % 4 != 0 {
            return None;
        }
        // (nothing to carry: not looked at again for `IDLE_RECHECK` ticks; a store fills at the work, not every few ticks)
        let now = self.time;
        if self.vox.as_ref().is_some_and(|w| w.rt.deliver_cd.get(&e.id).is_some_and(|t| *t > now)) {
            return None;
        }
        let Some(plan) = self.vox_deliver_plan(cfg, v, porter) else {
            if let Some(w) = self.vox.as_mut() {
                w.rt.deliver_cd.insert(e.id, now + IDLE_RECHECK);
            }
            return None;
        };
        Some((PHASE_DELIVER, (plan.to[0], plan.to[1], plan.to[2])))
    }

    /// Whether the village around `v` chose this villager as a porter at its last dawn.
    fn is_porter(&self, v: &VoxVillager, uuid: (i64, i64)) -> bool {
        let Some(home) = v.bell.or(v.job) else { return false };
        let Some(vi) = self.vox_rec_near(home) else { return false };
        let h = crate::vox_ext::beats::uuid_hash(uuid);
        self.vox.as_ref().is_some_and(|w| w.villages[vi].porters.binary_search(&h).is_ok())
    }

    /// The goal tick of `PHASE_DELIVER`: starts the walk (takes the stack out of the store), walks to the stand cell beside the target, and hands over there.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_deliver_tick(
        &mut self,
        cfg: &VoxConfig,
        e: &EntityBase,
        l: &mut LivingBase,
        nav: &mut Navigation,
        ax: &mut AnimalCtx,
        target: (i32, i32, i32),
        spot: &mut Option<(i32, i32, i32)>,
        timer: &mut i32,
    ) {
        *timer += 1;
        super::show::set_activity(ax, crate::vox_ext::types::act::IDLE);
        let Some(v) = ax.vil.vox.as_deref() else { return };
        // a fresh walk starts here: the stack leaves its store, the carrier remembers where it goes
        if v.to.is_none() {
            if walks_done(cfg, v) {
                // (today's walks are done: the goal ends at its next pick)
                return;
            }
            let porter = v.prof == Prof::Unemployed;
            if !porter && !at_station(v, e) {
                // (H2: not at the station: the goods stay in the store, the pick sends the villager back to work first)
                return;
            }
            let Some(plan) = self.vox_deliver_plan(cfg, v, porter) else {
                vox_mut(ax).walks = u8::MAX;
                return;
            };
            let mut carry = None;
            if let (Some(from), Some(st)) = (plan.from, plan.stack.as_ref()) {
                let got = self.vox.as_mut().map_or(0, |w| w.store_take(from, st.id, st.metadata, st.size));
                if got == 0 {
                    vox_mut(ax).walks = u8::MAX;
                    return;
                }
                let mut c = st.copy();
                c.size = got;
                carry = Some(c);
            }
            let v = vox_mut(ax);
            v.walks = v.walks.saturating_add(1);
            v.carry = carry;
            v.to = Some(plan.to);
            *timer = 0;
            *spot = None;
            return;
        }
        let Some(to) = v.to else { return };
        let dest = (to[0], to[1], to[2]);
        let _ = target;
        let d2 = (dest.0 as f64 + 0.5 - e.x).powi(2) + (dest.1 as f64 - e.y).powi(2) + (dest.2 as f64 + 0.5 - e.z).powi(2);
        if d2 > 3.5 * 3.5 {
            if *timer >= cfg.deliver_give_up {
                self.vox_deliver_abort(cfg, e, ax);
                return;
            }
            if spot.is_none() {
                // (VOX places P2: a seat beside the chest or the station; with them all taken the carrier waits where it stands until the delivery is given up)
                let bell = ax.vil.vox.as_deref().and_then(|v| v.bell);
                let at = [dest.0, dest.1, dest.2];
                let claim = if self.vox_block(dest.0, dest.1, dest.2) == 54 {
                    self.vox_chest_claim(e, bell, at, super::places::Prio::Social)
                } else {
                    let ask = super::places::Ask { near: Some((e.x, e.z)), heart: bell, ..Default::default() };
                    self.place_ask(bell.map_or(i32::MIN, super::plaza::plaza_key), e.id, super::places::AnchorKey { kind: super::places::Kind::Station, at }, super::places::Prio::Social, 0, 0, ask)
                };
                match claim {
                    super::places::Claim::Seat { cell, .. } | super::places::Claim::Queue { cell, .. } => *spot = Some((cell[0], cell[1], cell[2])),
                    _ => return,
                }
            }
            if nav.is_done() || *timer % 40 == 1 {
                let (x, y, z) = spot.unwrap_or(dest);
                // (P2-7: a walk that was given up ends the delivery now, the stack stays with the carrier; not 90 s of standing with it in hand)
                if !self.vox_walk_to(e, l, nav, (x as f64 + 0.5, y as f64, z as f64 + 0.5), self.vox_pace(e, ax), ax.safe_fall) && self.vox_walk_gave_up(e.id) {
                    self.vox_deliver_abort(cfg, e, ax);
                }
            }
            return;
        }
        nav.path = None;
        self.vox_deliver_arrive(cfg, e, ax, to);
        *timer = 0;
        *spot = None;
    }

    /// The carrier stands at its target: a porter picks up, a carrier hands over.
    fn vox_deliver_arrive(&mut self, cfg: &VoxConfig, e: &EntityBase, ax: &mut AnimalCtx, to: [i32; 3]) {
        let Some(v) = ax.vil.vox.as_deref() else { return };
        let Some(carry) = v.carry.clone() else {
            // a porter at a station: takes the piece (or the food) the station's producer left
            let plan = self.vox_porter_pickup(cfg, v, to);
            match plan {
                Some((st, dest)) => {
                    let got = self.vox.as_mut().map_or(0, |w| w.store_take(to, st.id, st.metadata, st.size));
                    let v = vox_mut(ax);
                    if got > 0 {
                        let mut c = st;
                        c.size = got;
                        v.carry = Some(c);
                        v.to = Some(dest);
                    } else {
                        v.to = None;
                    }
                }
                None => vox_mut(ax).to = None,
            }
            return;
        };
        let vox_prof = self.vox.as_ref().and_then(|w| w.stores.get(&to)).map(|s| s.prof);
        let mut left = carry.size;
        let mut back: Option<([i32; 3], ItemStack)> = None;
        if is_chest(self.get_block(to[0], to[1], to[2])) {
            let mut one = carry.copy();
            for _ in 0..carry.size {
                one.size = 1;
                if !self.vox_chest_put(to, one.copy()) {
                    break;
                }
                left -= 1;
            }
        } else if let Some(prof) = vox_prof {
            if prof == Prof::Guard.id() && super::fletcher::is_archery(carry.id) {
                // a fletcher's bow or arrows (a worn bow it replaces goes back to the fletcher's station)
                (left, back) = self.vox_post_archery(cfg, to, &carry);
            } else if prof == Prof::Guard.id() {
                // the post's store takes the piece; a worn one it replaces goes back to a smith for repair (a sound one is melted: stores never grow)
                let ok = self.vox.as_ref().and_then(|w| w.stores.get(&to)).is_some_and(|s| post_accepts(s, &carry));
                if ok {
                    let old = gear_of(carry.id).and_then(|(slot, _)| {
                        let w = self.vox.as_mut()?;
                        let s = w.stores.get_mut(&to)?;
                        let i = s.items.iter().enumerate().filter(|(_, st)| gear_of(st.id).is_some_and(|g| g.0 == slot)).max_by_key(|(_, st)| super::gear::gear_value(st)).map(|(i, _)| i)?;
                        Some(s.items.remove(i))
                    });
                    if self.vox.as_mut().map_or(carry.size, |w| w.store_put(to, prof, &carry)) == 0 {
                        left = 0;
                        if let Some(o) = old.filter(|o| condition_pct(o) < cfg.gear_repair_below) {
                            if let Some(st) = self.vox_repair_station(to, &o) {
                                back = Some((st, o));
                            }
                        }
                    } else if let Some(o) = old {
                        // (no room after all: the old piece goes back where it was)
                        if let Some(w) = self.vox.as_mut() {
                            w.store_put(to, prof, &o);
                        }
                    }
                }
            } else {
                // the return leg: into a smith's store
                left = self.vox.as_mut().map_or(left, |w| w.store_put(to, prof, &carry));
            }
        }
        if left > 0 {
            let mut rest = carry.copy();
            rest.size = left;
            self.vox_deliver_keep(cfg, e, ax, rest, Some(to));
        }
        self.entity_notify(EntityEvent::Sound { name: crate::villager_sound::tagged(crate::villager_sound::Kind::Work, "random.pop"), x: e.x, y: e.y, z: e.z, volume: 0.3, pitch: 1.0, except: None });
        let v = vox_mut(ax);
        match back {
            Some((st, o)) => (v.carry, v.to) = (Some(o), Some(st)),
            None => (v.carry, v.to) = (None, None),
        }
    }

    /// What a porter takes at the station `at` and where it goes: the smith's next delivery, or the food for the larder.
    fn vox_porter_pickup(&mut self, cfg: &VoxConfig, v: &VoxVillager, at: [i32; 3]) -> Option<(ItemStack, [i32; 3])> {
        let vi = self.vox_rec_near(at)?;
        let prof = Prof::from_id(self.vox.as_ref()?.stores.get(&at)?.prof)?;
        match prof {
            Prof::Armorer | Prof::Weaponsmith => {
                let armour = prof == Prof::Armorer;
                let vox = self.vox.as_ref()?;
                let cap = i32::from(if armour { vox.villages[vi].forge_armour } else { vox.villages[vi].forge_weapon });
                let (post, piece) = choose_delivery(cfg, vox.stores.get(&at)?, &self.vox_post_stores(vi), armour, cap)?;
                Some((piece, post))
            }
            Prof::Fletcher => {
                let vox = self.vox.as_ref()?;
                let (post, stack) = super::fletcher::choose_bow_delivery(cfg, vox.stores.get(&at)?, &self.vox_archer_posts(vi))?;
                Some((stack, post))
            }
            Prof::Farmer | Prof::Fisherman | Prof::Butcher => {
                let st = food_stack(cfg, self.vox.as_ref()?.stores.get(&at)?)?;
                let chest = self.vox_larder_for(v.bell)?;
                Some((st, chest))
            }
            _ => None,
        }
    }

    /// The station a worn piece goes back to: the nearest smith store of the right trade in the village of the post (position order, the first).
    fn vox_repair_station(&self, post: [i32; 3], piece: &ItemStack) -> Option<[i32; 3]> {
        let vi = self.vox_rec_near(post)?;
        let armour = gear_of(piece.id).is_some_and(|g| smith_slots(true).contains(&g.0));
        let want = if armour { Prof::Armorer } else { Prof::Weaponsmith }.id();
        let vox = self.vox.as_ref()?;
        vox.stores.iter().filter(|(p, s)| s.prof == want && self.vox_rec_near(**p) == Some(vi)).map(|(p, _)| *p).min()
    }

    /// What a carrier could not hand over goes back into its own store (a smith), else a smith's store of the right trade near `near`, else its pocket. Gear never goes
    /// into the pocket (nothing there ever uses it, and a full pocket drops the rest): what no store takes lies on the ground where the carrier stands.
    fn vox_deliver_keep(&mut self, cfg: &VoxConfig, e: &EntityBase, ax: &mut AnimalCtx, st: ItemStack, near: Option<[i32; 3]>) {
        let Some(v) = ax.vil.vox.as_deref() else { return };
        let (job, prof, bell) = (v.job, v.prof.id(), v.bell);
        let is_gear = gear_of(st.id).is_some();
        let mut left = match (job, self.vox.as_mut()) {
            (Some(j), Some(w)) if w.stores.contains_key(&j) => w.store_put(j, prof, &st),
            _ => st.size,
        };
        if left > 0 && is_gear {
            let mut rest = st.copy();
            rest.size = left;
            let station = near.or(bell).or(job).and_then(|at| self.vox_repair_station(at, &rest));
            if let (Some(s), Some(w)) = (station, self.vox.as_mut()) {
                let sprof = w.stores.get(&s).map_or(prof, |x| x.prof);
                left = w.store_put(s, sprof, &rest);
            }
        }
        if left > 0 {
            let mut rest = st;
            rest.size = left;
            if is_gear {
                self.add_entity(Entity::Item(crate::entity::ItemEntity::new(e.x, e.y + 0.5, e.z, rest)));
            } else {
                // H2 (#14): what the pocket cannot hold lies on the ground, it does not vanish
                let (id, meta) = (rest.id, rest.metadata);
                let over = super::schedule::add_item(cfg, &mut vox_mut(ax).inventory, rest);
                self.vox_drop_at(e, ItemStack::new(id, over, meta));
            }
        }
    }

    /// The walk did not get there in `deliver.give-up` ticks: the stack is kept, the walk is over for today.
    fn vox_deliver_abort(&mut self, cfg: &VoxConfig, e: &EntityBase, ax: &mut AnimalCtx) {
        let carry = ax.vil.vox.as_deref().and_then(|v| v.carry.clone());
        if let Some(c) = carry {
            self.vox_deliver_keep(cfg, e, ax, c, None);
        }
        let v = vox_mut(ax);
        (v.carry, v.to) = (None, None);
        v.walks = u8::MAX;
    }
}
