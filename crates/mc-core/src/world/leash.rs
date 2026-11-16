//! Leads and leashes (D184), bug-for-bug: `MobEntity.interact` (a lead in hand ties a mob to the player; an empty-handed
//! click on a mob led by the player lets it go), `attachLeash` / `detachLeash` (the `AttachEntityPacket(1, ..)` to the
//! trackers, the lead dropped), `updateLeashStatus` (a holder that is gone frees the mob; for a `PathFinderMobEntity` the
//! pull: the walk to the holder from 4 blocks, the push from 6, the break at 10), `LeadItem.attachLead` and the fence's
//! `use`, `LeadKnotEntity` (the knot on a fence: `getOrCreate`, `attatch`, `interact`, `canSurvive`) and the leash
//! tag of a loaded mob (`readLeashNbt`).
//!
//! Not ported (panics): a leashed horse eating hay (`updateForLeashLength` ends it). A tag with a zero UUID (one an older save of
//! ours wrote for a player) is a UUID nobody has: the holder is not found, as for any absent holder.

use super::*;
use crate::bp_ext::leads;
use crate::entity::{Aabb, BatEntity, BoatEntity, Entity, EntityBase, HangingEntity, HangingKind, LeashTag, LivingBase, LookClass, MobKind, PathMob, PlayerEntity};
use crate::item::ItemStack;
use crate::math_helper::sqrt_f;

const LEAD: i32 = 420;
const SHEARS: i32 = 359;

/// Who a mob is led by: the entity id, its network id (the packets) and the tag the mob's NBT keeps of it.
#[derive(Clone, Copy, Debug)]
struct Holder {
    id: u64,
    nid: i32,
    tag: LeashTag,
}

/// `instanceof Monster` (`MonsterEntity`s, slimes, ghasts, the dragon): never `isTameable()`.
pub(crate) fn is_monster(kind: MobKind) -> bool {
    !matches!(
        kind,
        MobKind::Chicken
            | MobKind::Pig
            | MobKind::Cow
            | MobKind::Sheep
            | MobKind::MushroomCow
            | MobKind::Wolf
            | MobKind::Horse
            | MobKind::Villager
            | MobKind::IronGolem
            | MobKind::SnowGolem
            | MobKind::Ocelot
            | MobKind::Squid
    )
}

/// `PathFinderMobEntity` (everything but the slimes, the ghast and the dragon, which are `MobEntity`s).
fn is_path_finder_mob(kind: MobKind) -> bool {
    !matches!(kind, MobKind::Slime | MobKind::MagmaCube | MobKind::Ghast | MobKind::EnderDragon)
}

impl World {
    /// Runs `f` on a mob of the world (a `PathMob` or a bat) taken out of the map for the call.
    fn with_mob<R>(&mut self, id: u64, f: impl FnOnce(&mut World, &mut EntityBase, &mut LivingBase) -> R) -> Option<R> {
        match self.entity_map.remove(&id)? {
            Entity::PathMob(mut m) => {
                let r = f(self, &mut m.base, &mut m.living);
                self.entity_map.insert(id, Entity::PathMob(m));
                Some(r)
            }
            Entity::Bat(mut b) => {
                let r = f(self, &mut b.base, &mut b.living);
                self.entity_map.insert(id, Entity::Bat(b));
                Some(r)
            }
            other => {
                self.entity_map.insert(id, other);
                None
            }
        }
    }

    fn player_holder(p: &PlayerEntity) -> Holder {
        Holder { id: p.base.id, nid: p.base.network_id, tag: LeashTag::Living(p.base.uuid.0, p.base.uuid.1) }
    }

    fn knot_holder(&self, id: u64) -> Holder {
        match self.entity_map.get(&id) {
            Some(Entity::Hanging(h)) => Holder { id, nid: h.base.network_id, tag: LeashTag::Knot(h.block_x, h.block_y, h.block_z) },
            _ => unreachable!("a knot"),
        }
    }

    /// `MobEntity.attachLeash(holder, sync)`.
    fn attach_leash(&mut self, b: &EntityBase, l: &mut LivingBase, holder: Holder, sync: bool) {
        l.leashed = true;
        l.leash_holder = Some(holder.id);
        l.leash_holder_nid = holder.nid;
        l.leash_tag = Some(holder.tag);
        if sync {
            self.entity_notify(EntityEvent::Leash { entity: b.network_id, holder: Some(holder.nid) });
            self.lead_sound("bp.lead.tied", b.x, b.y, b.z);
        }
    }

    /// `bp_leads`: the lead's own sounds (`item.lead.tied` / `untied` / `break`, in 1.21.7's files); silent with the switch off.
    fn lead_sound(&mut self, name: &'static str, x: f64, y: f64, z: f64) {
        if leads::on(self.backports) {
            self.entity_notify(EntityEvent::Sound { name, x, y, z, volume: 1.0, pitch: 1.0, except: None });
        }
    }

    /// `MobEntity.detachLeash(sync, dropItem)`: the lead drops at the mob; the trackers are told it is free.
    fn detach_leash(&mut self, b: &EntityBase, l: &mut LivingBase, sync: bool, drop_item: bool) {
        if l.leashed {
            l.leashed = false;
            l.leash_holder = None;
            l.leash_tag = None;
            if drop_item {
                self.entity_drop_stack_id(b, ItemStack::new(LEAD, 1, 0), 0.0);
            }
            if sync {
                self.entity_notify(EntityEvent::Leash { entity: b.network_id, holder: None });
            }
        }
    }

    /// `MobEntity.interact(player)` up to `interactMob`: a mob led by the player is let go (the lead drops unless creative);
    /// a lead in hand ties a mob that is not a monster and not led (a tamed wolf or ocelot only for its owner) and uses the
    /// lead up. True when it took the click. (`PlayerEntity.interact` then clears an emptied stack, or gives a creative
    /// player's stack its size back.)
    pub(super) fn mob_interact_leash(&mut self, p: &mut PlayerEntity, target: u64) -> bool {
        let creative = p.abilities.creative_mode;
        let sel = p.held_idx();
        let (leashed, holder, kind) = match self.entity_map.get(&target) {
            Some(Entity::PathMob(m)) => (m.living.leashed, m.living.leash_holder, Some(m.kind)),
            Some(Entity::Bat(b)) => (b.living.leashed, b.living.leash_holder, None),
            _ => return false,
        };
        if leashed && holder == Some(p.base.id) {
            self.with_mob(target, |w, b, l| {
                w.detach_leash(b, l, true, !creative);
                w.lead_sound("bp.lead.untied", b.x, b.y, b.z);
            });
            return true;
        }
        // `bp_leads`: shears cut a lead somebody else (or a fence) holds - not on a sheep they would shear
        if leashed && leads::on(self.backports) && p.inventory.items[sel].as_ref().is_some_and(|s| s.id == SHEARS) && !matches!(kind, Some(MobKind::Sheep | MobKind::MushroomCow)) {
            self.with_mob(target, |w, b, l| {
                w.detach_leash(b, l, true, true);
                w.lead_sound("bp.lead.untied", b.x, b.y, b.z);
            });
            if self.take_damage_and_break(p, sel, 1) {
                self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 16973824 + SHEARS, amount: 1 });
            }
            return true;
        }
        let held = p.inventory.items[sel].as_ref().map(|s| (s.id, s.size));
        let Some((LEAD, size_before)) = held else { return false };
        // isTameable(): not led, not a monster; a villager and a bat (an AmbientMobEntity) never, a horse not while undead (isAngryHorse: type 3 or 4, not the rearing flag)
        let angry_horse = matches!(self.entity_map.get(&target), Some(Entity::PathMob(m)) if m.living.horse.as_ref().is_some_and(|h| matches!(h.htype, 3 | 4)));
        if leashed || kind.is_none_or(|k| is_monster(k) || k == MobKind::Villager) || angry_horse {
            return false;
        }
        // TameableEntity: not tamed, or the owner's (equalsIgnoreCase)
        let allowed = match self.entity_map.get(&target) {
            Some(Entity::PathMob(m)) if matches!(m.kind, MobKind::Wolf | MobKind::Ocelot) => !m.tame.tamed || m.tame.owner.eq_ignore_ascii_case(&p.name),
            _ => true,
        };
        if !allowed {
            return false;
        }
        let holder = Self::player_holder(p);
        self.with_mob(target, |w, b, l| w.attach_leash(b, l, holder, true));
        p.inventory.items[sel].as_mut().expect("the lead").size -= 1;
        // PlayerEntity.interact: an emptied stack leaves the hand; a creative player's stack is whole again
        let st = p.inventory.items[sel].as_mut().expect("the lead");
        if st.size <= 0 && !creative {
            p.inventory.items[sel] = None;
        } else if st.size < size_before && creative {
            st.size = size_before;
        }
        true
    }

    /// The mobs (ids) whose box meets the 7-block cube around a point, in `getEntitiesOfType(MobEntity.class, ..)` order.
    fn mobs_within_7(&self, x: f64, y: f64, z: f64) -> Vec<u64> {
        let d = 7.0;
        let area = Aabb::new(x - d, y - d, z - d, x + d, y + d, z + d);
        let mut ids = self.entities_of_class(LookClass::Mob, &area);
        // `bp_leads`: the boats led as well (after the mobs)
        if leads::on(self.backports) {
            ids.extend(self.entities_in_box(None, &area).into_iter().filter(|id| matches!(self.entity_map.get(id), Some(Entity::Boat(_)))));
        }
        ids
    }

    pub(super) fn mob_led_by(&self, id: u64, holder: u64) -> bool {
        match self.entity_map.get(&id) {
            Some(Entity::PathMob(m)) => m.living.leashed && m.living.leash_holder == Some(holder),
            Some(Entity::Bat(b)) => b.living.leashed && b.living.leash_holder == Some(holder),
            Some(Entity::Boat(b)) => b.leashed && b.leash_holder == Some(holder),
            _ => false,
        }
    }

    /// `attachLeash(holder, true)` on whatever the id is (a mob, a bat or a boat).
    fn attach_leash_to(&mut self, id: u64, holder: Holder) {
        if self.with_mob(id, |w, b, l| w.attach_leash(b, l, holder, true)).is_none() {
            self.with_boat(id, |w, b| w.boat_attach_leash(b, holder, true));
        }
    }

    /// `detachLeash(sync, dropItem)` on whatever the id is.
    fn detach_leash_from(&mut self, id: u64, sync: bool, drop_item: bool) {
        if self.with_mob(id, |w, b, l| w.detach_leash(b, l, sync, drop_item)).is_none() {
            self.with_boat(id, |w, b| w.boat_detach_leash(b, sync, drop_item));
        }
    }

    /// `LeadKnotEntity.getOrCreate(world, x, y, z)`: the knot already on that block, if any (it does not make one).
    pub(super) fn knot_get_or_create(&self, x: i32, y: i32, z: i32) -> Option<u64> {
        let b = Aabb::new(x as f64 - 1.0, y as f64 - 1.0, z as f64 - 1.0, x as f64 + 1.0, y as f64 + 1.0, z as f64 + 1.0);
        for id in self.entities_in_box(None, &b) {
            if let Some(Entity::Hanging(h)) = self.entity_map.get(&id) {
                if matches!(h.kind, HangingKind::LeashKnot) && h.block_x == x && h.block_y == y && h.block_z == z {
                    return Some(id);
                }
            }
        }
        None
    }

    /// `LeadKnotEntity.attatch(world, x, y, z)`: a new knot (added even where its chunk is not loaded).
    fn knot_attach(&mut self, x: i32, y: i32, z: i32) -> u64 {
        let mut h = HangingEntity::leash_knot(x, y, z, self.entity_randoms);
        h.base.teleporting = true;
        self.add_entity_id(Entity::Hanging(h)).expect("the knot is added")
    }

    /// `LeadItem.attachLead(player, world, x, y, z)`: the mobs within 7 blocks that the player leads are tied to the knot
    /// on that fence (made for the first one). True if there was one.
    pub fn lead_attach(&mut self, p: &PlayerEntity, x: i32, y: i32, z: i32) -> bool {
        let mut knot = self.knot_get_or_create(x, y, z);
        let mut any = false;
        for id in self.mobs_within_7(x as f64, y as f64, z as f64) {
            if self.mob_led_by(id, p.base.id) {
                let k = *knot.get_or_insert_with(|| self.knot_attach(x, y, z));
                let holder = self.knot_holder(k);
                self.attach_leash_to(id, holder);
                any = true;
            }
        }
        any
    }

    /// `LeadItem.useOn`: only a fence (render type 11) takes it; the click always counts as used.
    pub fn lead_item_use_on(&mut self, p: &PlayerEntity, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        if !matches!(id, 85 | 113) {
            return false;
        }
        if self.is_multiplayer {
            return true;
        }
        self.lead_attach(p, x, y, z);
        true
    }

    /// `LeadKnotEntity.interact(player)` (through `PlayerEntity.interact`): with a lead in hand the mobs the player leads
    /// within 7 blocks are tied to this knot; if none was, the knot is removed (and in creative the mobs on it are freed at
    /// once, dropping nothing; otherwise they notice in their next tick). True.
    pub(super) fn knot_interact(&mut self, p: &PlayerEntity, knot: u64) -> bool {
        let sel = p.held_idx();
        let (kx, ky, kz) = match self.entity_map.get(&knot) {
            Some(Entity::Hanging(h)) => (h.base.x, h.base.y, h.base.z),
            _ => unreachable!("a knot"),
        };
        let mut attached = false;
        if p.inventory.items[sel].as_ref().is_some_and(|s| s.id == LEAD) {
            let holder = self.knot_holder(knot);
            for id in self.mobs_within_7(kx, ky, kz) {
                if self.mob_led_by(id, p.base.id) {
                    self.attach_leash_to(id, holder);
                    attached = true;
                }
            }
        }
        if !attached {
            if let Some(Entity::Hanging(h)) = self.entity_map.get_mut(&knot) {
                h.base.removed = true;
            }
            if p.abilities.creative_mode {
                for id in self.mobs_within_7(kx, ky, kz) {
                    if self.mob_led_by(id, knot) {
                        self.detach_leash_from(id, true, false);
                    }
                }
            }
        }
        true
    }

    /// The leash holder when it is in this world (`holder.world == this.world`): a player who went to another dimension and came back has
    /// another entity id here (its network id is the same), which the mob takes over; a holder in another dimension gives None.
    fn leash_holder_here(&self, holder: &mut Option<u64>) -> Option<u64> {
        let h = (*holder)?;
        if self.entity_map.contains_key(&h) {
            return Some(h);
        }
        if let Some(Entity::Player(g)) = self.ghosts.get(&h) {
            let nid = g.base.network_id;
            let back = self.entity_map.iter().find_map(|(id, e)| matches!(e, Entity::Player(p) if p.base.network_id == nid).then_some(*id));
            if let Some(id) = back {
                *holder = Some(id);
                return Some(id);
            }
        }
        None
    }

    /// `entity.removed` of the holder, or true when it left the world.
    fn holder_gone(&self, id: u64) -> bool {
        // (a player that went on in another dimension is the same Java object, not removed: `entity_or_ghost`)
        self.entity_or_ghost(id).is_none_or(|e| e.base().removed)
    }

    /// `MobEntity.readLeashNbt`: the holder of a loaded mob. A living holder is looked for by UUID among the living
    /// entities within 10 blocks; a knot at the saved block is found or made.
    fn read_leash_nbt(&mut self, b: &EntityBase, l: &mut LivingBase) {
        if l.leashed {
            if let Some(tag) = l.leash_nbt.clone() {
                if tag.contains("UUIDMost") && tag.contains("UUIDLeast") {
                    let uuid = (tag.get_long("UUIDMost").unwrap_or(0), tag.get_long("UUIDLeast").unwrap_or(0));
                    let area = b.shape.grown(10.0, 10.0, 10.0);
                    for id in self.entities_in_box(None, &area) {
                        let found = match self.entity_map.get(&id) {
                            Some(Entity::Player(o)) => Some((o.base.uuid, o.base.network_id)),
                            Some(Entity::PathMob(o)) => Some((o.base.uuid, o.base.network_id)),
                            Some(Entity::Bat(o)) => Some((o.base.uuid, o.base.network_id)),
                            _ => None,
                        };
                        if let Some((u, nid)) = found {
                            if u == uuid {
                                l.leash_holder = Some(id);
                                l.leash_holder_nid = nid;
                                l.leash_tag = Some(LeashTag::Living(uuid.0, uuid.1));
                                break;
                            }
                        }
                    }
                } else if tag.contains("X") && tag.contains("Y") && tag.contains("Z") {
                    let (x, y, z) = (tag.get_int("X").unwrap_or(0), tag.get_int("Y").unwrap_or(0), tag.get_int("Z").unwrap_or(0));
                    let k = match self.knot_get_or_create(x, y, z) {
                        Some(k) => k,
                        None => self.knot_attach(x, y, z),
                    };
                    let h = self.knot_holder(k);
                    l.leash_holder = Some(h.id);
                    l.leash_holder_nid = h.nid;
                    l.leash_tag = Some(h.tag);
                } else {
                    self.detach_leash(b, l, false, true);
                }
            }
        }
        l.leash_nbt = None;
    }

    /// `MobEntity.updateLeashStatus()` (the end of `MobEntity.tick`).
    fn mob_update_leash_status(&mut self, b: &EntityBase, l: &mut LivingBase) {
        if l.leash_nbt.is_some() {
            self.read_leash_nbt(b, l);
        }
        if l.leashed && l.leash_holder.is_none_or(|h| self.holder_gone(h)) {
            self.detach_leash(b, l, true, true);
        }
    }

    /// `MobEntity.updateLeashStatus()` of a bat.
    pub(super) fn bat_update_leash_status(&mut self, bat: &mut BatEntity) {
        if bat.living.leashed || bat.living.leash_nbt.is_some() {
            let (b, l) = (&bat.base, &mut bat.living);
            self.mob_update_leash_status(b, l);
        }
    }

    /// `PathFinderMobEntity.updateLeashStatus()` (and `MobEntity`'s before it): a mob led by something in the world walks
    /// towards it from 4 blocks away, is pulled from 6 and breaks free from 10 (a sitting pet from 10 only); the first
    /// tick it is led it takes the "go to the walk target" goal, the village restriction and a navigation that stays out of
    /// the water, all undone when it is let go.
    pub(super) fn path_mob_update_leash_status(&mut self, c: &mut PathMob) {
        if !c.living.leashed && c.living.leash_nbt.is_none() && !c.living.leeched_navigation {
            return;
        }
        {
            let (b, l) = (&c.base, &mut c.living);
            self.mob_update_leash_status(b, l);
        }
        if !is_path_finder_mob(c.kind) {
            return;
        }
        let holder = if c.living.leashed { self.leash_holder_here(&mut c.living.leash_holder) } else { None };
        let holder_elsewhere = c.living.leashed && holder.is_none();
        if let Some(h) = holder {
            // (`holder.world == this.world`)
            let hb = self.entity_map.get(&h).expect("the holder of a leash").base();
            let (hx, hy, hz, hmin) = (hb.x, hb.y, hb.z, hb.shape.min_y);
            c.vil.home = (hx as i32, self.path_trunc(hy), hz as i32);
            c.vil.home_radius = 5.0;
            let (dx, dy, dz) = ((c.base.x - hx) as f32, (c.base.y - hy) as f32, (c.base.z - hz) as f32);
            let d = sqrt_f(dx * dx + dy * dy + dz * dz);
            let modern = leads::on(self.backports);
            if matches!(c.kind, MobKind::Wolf | MobKind::Ocelot) && c.tame.sitting {
                if d > if modern { leads::SNAP_DISTANCE as f32 } else { leads::VANILLA_BREAK } {
                    let (b, l) = (&c.base, &mut c.living);
                    self.detach_leash(b, l, true, true);
                }
                return;
            }
            if !c.living.leeched_navigation {
                c.goals.goals.push((2, crate::entity::Goal::WanderThroughVillage { speed: 1.0, target: (0.0, 0.0, 0.0) }));
                c.nav.can_float = false;
                c.living.leeched_navigation = true;
            }
            // updateForLeashLength: a horse stops eating hay beyond 6 blocks
            if c.kind == MobKind::Horse && d > 6.0f32 {
                // HorseBaseEntity.updateForLeashLength: setEatingHay(false) = setHorseFlag(32, false)
                let h = c.living.horse.as_mut().expect("a horse");
                if h.flag(32) {
                    h.set_flag(32, false);
                }
            }
            if modern {
                // modern's `tickLeash`: free inside the elastic range, pulled by the rope past it, broken beyond 12
                let hb = self.entity_map.get(&h).expect("the holder of a leash").base();
                let step = Self::lead_step(&c.base, (c.base.velocity_x, c.base.velocity_y, c.base.velocity_z), hb);
                match step {
                    leads::Tick::Slack => {}
                    leads::Tick::Pull { force } => {
                        c.base.velocity_x += force.0;
                        c.base.velocity_y += force.1;
                        c.base.velocity_z += force.2;
                        // `onElasticLeashPull`: the pull ends the walk, and the yank is no fall (`checkFallDistanceAccumulation`)
                        c.nav.path = None;
                        if c.base.velocity_y > -0.5 || c.base.fall_distance < 1.0 {
                            c.base.fall_distance = 1.0;
                        }
                    }
                    leads::Tick::Break => {
                        self.lead_sound("bp.lead.break", hx, hy, hz);
                        let (b, l) = (&c.base, &mut c.living);
                        self.detach_leash(b, l, true, true);
                    }
                }
                return;
            }
            if d > 4.0f32 {
                let safe_fall = self.mob_safe_fall(&c.living, c.mob.attack_target);
                let PathMob { base, living, nav, .. } = &mut *c;
                self.nav_move_to_entity(base, living, nav, (hx, hmin, hz), 1.0, safe_fall);
            }
            if d > 6.0f32 {
                let (vx, vy, vz) = ((hx - c.base.x) / d as f64, (hy - c.base.y) / d as f64, (hz - c.base.z) / d as f64);
                c.base.velocity_x += vx * vx.abs() * 0.4;
                c.base.velocity_y += vy * vy.abs() * 0.4;
                c.base.velocity_z += vz * vz.abs() * 0.4;
            }
            if d > 10.0f32 {
                let (b, l) = (&c.base, &mut c.living);
                self.detach_leash(b, l, true, true);
            }
        } else if !holder_elsewhere && !c.living.leashed && c.living.leeched_navigation {
            c.living.leeched_navigation = false;
            // GoalSelector.removeGoal(the leash goal): the active goal is stopped (its stop() does nothing), the rest shift
            if let Some(i) = c.goals.goals.iter().position(|(prio, g)| *prio == 2 && matches!(g, crate::entity::Goal::WanderThroughVillage { .. })) {
                c.goals.goals.remove(i);
                c.goals.active.retain(|&a| a != i);
                for a in c.goals.active.iter_mut() {
                    if *a > i {
                        *a -= 1;
                    }
                }
            }
            c.nav.can_float = true;
            c.vil.home_radius = -1.0;
        }
    }
}

/// `bp_leads` on boats: modern boats can be leashed and towed (`AbstractBoat implements Leashable`).
impl World {
    /// Runs `f` on a boat of the world taken out of the map for the call.
    fn with_boat<R>(&mut self, id: u64, f: impl FnOnce(&mut World, &mut BoatEntity) -> R) -> Option<R> {
        match self.entity_map.remove(&id)? {
            Entity::Boat(mut b) => {
                let r = f(self, &mut b);
                self.entity_map.insert(id, Entity::Boat(b));
                Some(r)
            }
            other => {
                self.entity_map.insert(id, other);
                None
            }
        }
    }

    /// Where the rope is tied on an entity: over the middle of its body, at 70 % of its height (the renderer's `eye * 0.7`).
    fn lead_point(b: &EntityBase) -> leads::V3 {
        (b.x, b.shape.min_y + b.height as f64 * 0.7, b.z)
    }

    /// One tick of the modern rope between `b` (moving with `velocity`) and its holder `h`.
    fn lead_step(b: &EntityBase, velocity: leads::V3, h: &EntityBase) -> leads::Tick {
        let centre = |s: &Aabb| ((s.min_x + s.max_x) / 2.0, (s.min_y + s.max_y) / 2.0, (s.min_z + s.max_z) / 2.0);
        leads::tick(centre(&b.shape), b.width as f64, Self::lead_point(b), velocity, centre(&h.shape), h.width as f64, Self::lead_point(h))
    }

    /// `attachLeash` for a boat.
    fn boat_attach_leash(&mut self, b: &mut BoatEntity, holder: Holder, sync: bool) {
        b.leashed = true;
        b.leash_holder = Some(holder.id);
        b.leash_holder_nid = holder.nid;
        b.leash_tag = Some(holder.tag);
        if sync {
            self.entity_notify(EntityEvent::Leash { entity: b.base.network_id, holder: Some(holder.nid) });
            self.lead_sound("bp.lead.tied", b.base.x, b.base.y, b.base.z);
        }
    }

    /// `detachLeash(sync, dropItem)` for a boat.
    pub(super) fn boat_detach_leash(&mut self, b: &mut BoatEntity, sync: bool, drop_item: bool) {
        if b.leashed {
            b.leashed = false;
            b.leash_holder = None;
            b.leash_holder_nid = -1;
            b.leash_tag = None;
            b.leash_nbt = None;
            if drop_item {
                let base = b.base.clone();
                self.entity_drop_stack_id(&base, ItemStack::new(LEAD, 1, 0), 0.0);
            }
            if sync {
                self.entity_notify(EntityEvent::Leash { entity: b.base.network_id, holder: None });
            }
        }
    }

    /// A player's click on a boat while `bp_leads` is on: the holder lets it go, shears cut a lead somebody else holds, a lead in hand ties an unled
    /// boat to the player (as for a mob, the lead is used up; a creative player keeps it). True when it took the click; otherwise the boat is boarded.
    pub(super) fn boat_interact_leash(&mut self, p: &mut PlayerEntity, boat: u64) -> bool {
        if !leads::on(self.backports) {
            return false;
        }
        let Some(Entity::Boat(b)) = self.entity_map.get(&boat) else { return false };
        let (leashed, holder) = (b.leashed, b.leash_holder);
        let creative = p.abilities.creative_mode;
        let sel = p.held_idx();
        let held = p.inventory.items[sel].as_ref().map(|s| (s.id, s.size));
        if leashed && holder == Some(p.base.id) {
            self.with_boat(boat, |w, b| {
                w.boat_detach_leash(b, true, !creative);
                w.lead_sound("bp.lead.untied", b.base.x, b.base.y, b.base.z);
            });
            return true;
        }
        if leashed && held.is_some_and(|(id, _)| id == SHEARS) {
            self.with_boat(boat, |w, b| {
                w.boat_detach_leash(b, true, true);
                w.lead_sound("bp.lead.untied", b.base.x, b.base.y, b.base.z);
            });
            if self.take_damage_and_break(p, sel, 1) {
                self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 16973824 + SHEARS, amount: 1 });
            }
            return true;
        }
        let Some((LEAD, size_before)) = held else { return false };
        if leashed {
            return false;
        }
        let holder = Self::player_holder(p);
        self.with_boat(boat, |w, b| w.boat_attach_leash(b, holder, true));
        p.inventory.items[sel].as_mut().expect("the lead").size -= 1;
        let st = p.inventory.items[sel].as_mut().expect("the lead");
        if st.size <= 0 && !creative {
            p.inventory.items[sel] = None;
        } else if st.size < size_before && creative {
            st.size = size_before;
        }
        true
    }

    /// The holder of a boat's `Leash` tag (as `read_leash_nbt` for a mob): a living holder by UUID among the living entities within 10 blocks, a
    /// knot at the saved block (found or made).
    fn boat_read_leash_nbt(&mut self, b: &mut BoatEntity) {
        if let Some(tag) = b.leash_nbt.take() {
            if tag.contains("UUIDMost") && tag.contains("UUIDLeast") {
                let uuid = (tag.get_long("UUIDMost").unwrap_or(0), tag.get_long("UUIDLeast").unwrap_or(0));
                let area = b.base.shape.grown(10.0, 10.0, 10.0);
                for id in self.entities_in_box(None, &area) {
                    let found = match self.entity_map.get(&id) {
                        Some(Entity::Player(o)) => Some((o.base.uuid, o.base.network_id)),
                        Some(Entity::PathMob(o)) => Some((o.base.uuid, o.base.network_id)),
                        Some(Entity::Bat(o)) => Some((o.base.uuid, o.base.network_id)),
                        _ => None,
                    };
                    if let Some((u, nid)) = found {
                        if u == uuid {
                            b.leash_holder = Some(id);
                            b.leash_holder_nid = nid;
                            b.leash_tag = Some(LeashTag::Living(uuid.0, uuid.1));
                            break;
                        }
                    }
                }
            } else if tag.contains("X") && tag.contains("Y") && tag.contains("Z") {
                let (x, y, z) = (tag.get_int("X").unwrap_or(0), tag.get_int("Y").unwrap_or(0), tag.get_int("Z").unwrap_or(0));
                let k = match self.knot_get_or_create(x, y, z) {
                    Some(k) => k,
                    None => self.knot_attach(x, y, z),
                };
                let h = self.knot_holder(k);
                b.leash_holder = Some(h.id);
                b.leash_holder_nid = h.nid;
                b.leash_tag = Some(h.tag);
            } else {
                self.boat_detach_leash(b, false, true);
            }
        }
    }

    /// A led boat's tick (before it moves): a holder that is gone frees it (the lead drops); the modern rope tows it - free inside the elastic range,
    /// a pull on its velocity past it, a break beyond 12. With the switch off a boat that still carries a lead (the setting was turned off) drops it.
    pub(super) fn boat_update_leash(&mut self, b: &mut BoatEntity) {
        if !b.leashed && b.leash_nbt.is_none() {
            return;
        }
        if !leads::on(self.backports) {
            b.leash_nbt = None;
            self.boat_detach_leash(b, true, true);
            return;
        }
        if b.leash_nbt.is_some() {
            self.boat_read_leash_nbt(b);
        }
        if b.leashed && b.leash_holder.is_none_or(|h| self.holder_gone(h)) {
            self.boat_detach_leash(b, true, true);
        }
        if !b.leashed {
            return;
        }
        let Some(h) = self.leash_holder_here(&mut b.leash_holder) else { return };
        let hb = self.entity_map.get(&h).expect("the holder of a leash").base();
        let (hx, hy, hz) = (hb.x, hb.y, hb.z);
        let rider = b.base.rider.is_some();
        match Self::lead_step(&b.base, (b.base.velocity_x, b.base.velocity_y, b.base.velocity_z), hb) {
            leads::Tick::Slack => {}
            leads::Tick::Pull { force } => {
                b.base.velocity_x += force.0;
                b.base.velocity_y += force.1;
                b.base.velocity_z += force.2;
            }
            leads::Tick::Break => {
                self.lead_sound("bp.lead.break", hx, hy, hz);
                self.boat_detach_leash(b, true, true);
                return;
            }
        }
        // A led boat that nobody steers drifts to a stop like a modern boat (water friction 0.9 a tick; 1.6.4's boat keeps 0.99 and would coast past its
        // holder at full speed after every tug).
        // (modern boats have that friction in their own physics)
        if !rider && !crate::bp_ext::boats::on(self.backports) {
            b.base.velocity_x *= leads::EMPTY_BOAT_DRAG;
            b.base.velocity_z *= leads::EMPTY_BOAT_DRAG;
        }
    }
}
