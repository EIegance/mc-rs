//! `PlayerEntity.interact(target)` and `PlayerEntity.attack(target)` on the client of the player who clicks.
//!
//! `ClientPlayerInteractionManager.interactEntity` / `attackEntity` send their packet and then run the same method on the client's own copy
//! of the target, in the client's own world (`isMultiplayer`): everything vanilla guards with `!world.isMultiplayer` is left to the server,
//! the rest happens twice - once here at once, once there. What shows (and what decides `Minecraft.handleMouseClick`, which skips the
//! held item's use in the air when `interact` answers true):
//!
//! - the answer itself: a lead, a feeding, a bucket on a cow, a villager, an item frame, a cart ... answer true on the client as well;
//! - the held stack (`size--`, the shears' wear, a milk bucket or a mushroom stew set in its place, the drop of what does not fit);
//! - the target's synced data written locally (`syncedData.update`: a sheep's colour, a saddle, a name, a collar, a wolf's health),
//!   which stays until a packet of the server's overwrites that entry;
//! - the target's own fields (`inLoveTimer`, the leash).
//!
//! `attack`: `LivingEntity.takeDamage` is false on a client, so nothing of a blow lands on a mob but the wear of the held tool
//! (`ItemStack.attack`) and a saddle used on a pig; a boat, a cart, a crystal and a fireball answer true to `takeDamage` and so get the
//! knockback (and a fireball is turned along the look), the player's sprint ends.

use super::entities::{byte, float, Entities};
use mc_core::entity::{Entity, MobKind, PlayerEntity};
use mc_core::item::ItemStack;
use mc_core::world::client_predict as cp;
use mc_core::world::client_ticks::ClientParticle;
use mc_core::world::World;
use mc_jvm::JString;
use mc_net::packets::{SyncedEntry, SyncedValue};

const BUCKET: i32 = 325;
const MILK_BUCKET: i32 = 335;
const BOWL: i32 = 281;
const MUSHROOM_STEW: i32 = 282;
const SHEARS: i32 = 359;
const COAL: i32 = 263;
const LEAD: i32 = 420;
const NAME_TAG: i32 = 421;
const SADDLE: i32 = 329;
const DYE: i32 = 351;
const BONE: i32 = 352;
const GOLDEN_APPLE: i32 = 322;
const SPAWN_EGG: i32 = 383;
/// `StatusEffect.WEAKNESS.id`.
const WEAKNESS: i32 = 18;

/// The player's hand during one `interact`: the selected slot (`var2` is whatever object stands in it) and whether the call put another
/// object there (`setItem`), after which `PlayerEntity.interact`'s `var2 == getItemInHand()` is false.
struct Hand<'a> {
    p: &'a mut PlayerEntity,
    sel: usize,
    creative: bool,
    replaced: bool,
}

impl Hand<'_> {
    fn held(&self) -> Option<&ItemStack> {
        self.p.inventory.items[self.sel].as_ref()
    }

    fn id(&self) -> Option<i32> {
        self.held().map(|s| s.id)
    }

    /// `var2.size--`.
    fn dec(&mut self) {
        if let Some(s) = self.p.inventory.items[self.sel].as_mut() {
            s.size -= 1;
        }
    }

    /// `if (var2.size <= 0) player.inventory.setItem(selectedSlot, null)`.
    fn clear_if_empty(&mut self) {
        if self.held().is_some_and(|s| s.size <= 0) {
            self.set_item(None);
        }
    }

    /// `player.inventory.setItem(selectedSlot, stack)`.
    fn set_item(&mut self, s: Option<ItemStack>) {
        self.p.inventory.items[self.sel] = s;
        self.replaced = true;
    }
}

pub(super) fn synced_type(v: &SyncedValue) -> i32 {
    match v {
        SyncedValue::Byte(_) => 0,
        SyncedValue::Short(_) => 1,
        SyncedValue::Int(_) => 2,
        SyncedValue::Float(_) => 3,
        SyncedValue::Str(_) => 4,
        SyncedValue::Item(_) => 5,
        SyncedValue::Vec3i(..) => 6,
    }
}

/// `ItemStack.attack` of a tool on a living target: `SwordItem.attack` wears the stack by 1, `ToolItem.attack` (shovel, pickaxe, axe) by 2;
/// every other item does nothing (a hoe included), a saddle uses itself on the target (`SaddleItem.attack`).
fn attack_wear(id: i32) -> Option<i32> {
    match id {
        267 | 268 | 272 | 276 | 283 => Some(1),
        256..=258 | 269..=271 | 273..=275 | 277..=279 | 284..=286 => Some(2),
        _ => None,
    }
}

impl Entities {
    /// `syncedData.update(index, value)` on the client's copy of an entity: the entry stays until a packet of the server's replaces it.
    fn write_data(&mut self, id: i32, entries: Vec<(i32, SyncedValue)>) {
        let list: Vec<Option<SyncedEntry>> =
            entries.into_iter().map(|(i, v)| Some(SyncedEntry { type_: synced_type(&v), id: i, value: Some(v), dirty: true })).collect();
        self.merge(id, &Some(list));
    }

    fn data_byte(&self, id: i32, idx: i32) -> i32 {
        self.map.get(&id).and_then(|r| byte(&r.data, idx)).unwrap_or(0)
    }

    /// `PassiveEntity.getBreedingAge()` (synced data 12).
    fn breeding_age(&self, id: i32) -> i32 {
        self.map.get(&id).and_then(|r| super::entities::int(&r.data, 12)).unwrap_or(0)
    }

    /// `PlayerEntity.interact(target)`: true when the click was taken (`Minecraft.handleMouseClick` then does not use the held item in the
    /// air). `p` is the client's body holding the inventory the player sees; `w` the client's world.
    pub fn predict_interact(&mut self, w: &mut World, p: &mut PlayerEntity, target: i32) -> bool {
        let sel = p.selected_slot as usize;
        let creative = p.abilities.creative_mode;
        // var2 is the stack standing in the slot, var3 a copy of it
        let orig = p.inventory.items[sel].clone();
        let mut h = Hand { p, sel, creative, replaced: false };
        if !self.target_interact(target, w, &mut h) {
            if h.held().is_some() && self.is_living(target) {
                // creative: `var2 = var3`, the copy takes the call, the stack in the hand stays whole
                let mut stack = if creative { orig.clone().expect("the held stack") } else { h.p.inventory.items[sel].take().expect("the held stack") };
                let used = self.item_interact(target, &mut stack);
                if !creative {
                    h.p.inventory.items[sel] = Some(stack.clone());
                }
                if used {
                    if stack.size <= 0 && !creative {
                        h.p.inventory.items[sel] = None;
                    }
                    return true;
                }
            }
            return false;
        }
        // `var2 != null && var2 == this.getItemInHand()`: the stack the call started with, still in the hand
        if let (Some(orig), false) = (orig.as_ref(), h.replaced) {
            let size = h.held().map(|s| s.size);
            if let Some(size) = size {
                if size <= 0 && !creative {
                    h.p.inventory.items[sel] = None;
                } else if size < orig.size && creative {
                    h.p.inventory.items[sel].as_mut().expect("the held stack").size = orig.size;
                }
            }
        }
        true
    }

    fn is_living(&self, id: i32) -> bool {
        self.map.get(&id).is_some_and(|r| matches!(r.entity, Entity::PathMob(_) | Entity::Bat(_) | Entity::Player(_)))
    }

    /// `Entity.interact(player)` of the target's class.
    fn target_interact(&mut self, id: i32, w: &mut World, h: &mut Hand) -> bool {
        let own = self.own_id;
        let Some(r) = self.map.get(&id) else { return false };
        // (`bp_cart_stacking`, DESYNC-6: a minecart in hand goes on the rail under the cart; the server uses it up, so does the prediction)
        if let Entity::Minecart(m) = &r.entity {
            if w.backports.is(mc_backports::Feature::CartStacking) && h.id().is_some_and(mc_core::bp_ext::building::is_minecart_item) {
                let (x, y, z) = (m.base.x.floor() as i32, m.base.y.floor() as i32, m.base.z.floor() as i32);
                if mc_core::world::is_rail(w.get_block(x, y, z)) || mc_core::world::is_rail(w.get_block(x, y - 1, z)) {
                    if !h.creative {
                        h.dec();
                        h.clear_if_empty();
                    }
                    return true;
                }
            }
        }
        match &r.entity {
            Entity::Minecart(m) => {
                let rider = m.base.rider;
                match m.variant {
                    // RideableMinecartEntity: a cart another player rides is taken; one with another rider is not; `startRiding` is the server's
                    0 => {
                        let mine = rider.is_some_and(|x| Some(x as i32) == own);
                        let other_player = rider.is_some_and(|x| !mine && self.map.get(&(x as i32)).is_some_and(|r| matches!(r.entity, Entity::Player(_))));
                        if other_player {
                            true
                        } else {
                            rider.is_none() || mine
                        }
                    }
                    // InventoryMinecartEntity / HopperMinecartEntity: the menu is the server's, the answer true
                    1 | 5 => true,
                    // FurnaceMinecartEntity: coal in hand adds 3600 ticks of fuel to the client's copy
                    2 => {
                        if h.id() == Some(COAL) {
                            if !h.creative {
                                h.dec();
                                if h.held().is_some_and(|s| s.size == 0) {
                                    h.set_item(None);
                                }
                            }
                            if let Some(Entity::Minecart(m)) = self.map.get_mut(&id).map(|r| &mut r.entity) {
                                m.fuel += 3600;
                            }
                        }
                        true
                    }
                    // the TNT and the spawner cart have no `interact`
                    _ => false,
                }
            }
            // BoatEntity: true whoever rides it (`startRiding` is the server's); `bp_leads`: a lead is tied to it (and used up) first, the holder's click
            // unties it
            Entity::Boat(b) => {
                if w.backports.is(mc_backports::Feature::Leads) {
                    let own_nid = own.unwrap_or(-1);
                    // (no own id yet: nothing is predicted, the server answers)
                    let (leashed, mine) = (b.leashed, own.is_some() && b.leash_holder_nid == own_nid);
                    let attach = own.is_some() && !leashed && h.id() == Some(LEAD);
                    if attach || (leashed && mine) {
                        if let Some(Entity::Boat(b)) = self.map.get_mut(&id).map(|r| &mut r.entity) {
                            if attach {
                                (b.leashed, b.leash_holder, b.leash_holder_nid) = (true, Some(own_nid as u64), own_nid);
                            } else {
                                (b.leashed, b.leash_holder, b.leash_holder_nid) = (false, None, -1);
                            }
                        }
                        if attach && !h.creative {
                            h.dec();
                            h.clear_if_empty();
                        }
                    }
                }
                true
            }
            // ItemFrameEntity / LeadKnotEntity: true; the painting has none
            Entity::Hanging(hg) => matches!(hg.kind, mc_core::entity::HangingKind::ItemFrame { .. } | mc_core::entity::HangingKind::LeashKnot),
            Entity::PathMob(_) | Entity::Bat(_) => self.mob_interact(id, w, h),
            _ => false,
        }
    }

    /// `MobEntity.interact(player)` (final): the lead, then the class' `interactMob`.
    fn mob_interact(&mut self, id: i32, w: &mut World, h: &mut Hand) -> bool {
        let Some(own) = self.own_id else { return false };
        let Some(r) = self.map.get(&id) else { return false };
        let (kind, living) = match &r.entity {
            Entity::PathMob(m) => (Some(m.kind), &m.living),
            Entity::Bat(b) => (None, &b.living),
            _ => return false,
        };
        // `isLeashed() && getLeashHolder() == player`: `detachLeash(true, !creative)` - the lead item is dropped by the server only
        if living.leashed && living.leash_holder_nid == own {
            if let Some(Entity::PathMob(m)) = self.map.get_mut(&id).map(|r| &mut r.entity) {
                (m.living.leashed, m.living.leash_holder, m.living.leash_holder_nid) = (false, None, -1);
            } else if let Some(Entity::Bat(b)) = self.map.get_mut(&id).map(|r| &mut r.entity) {
                (b.living.leashed, b.living.leash_holder, b.living.leash_holder_nid) = (false, None, -1);
            }
            return true;
        }
        if h.id() == Some(LEAD) {
            // isTameable(): not led, not a monster; a villager and a bat never, a horse not while angry
            let angry_horse = matches!(&r.entity, Entity::PathMob(m) if m.living.horse.as_ref().is_some_and(|x| x.flags & 64 != 0));
            let tameable = !living.leashed && kind.is_some_and(|k| !cp::mob_is_monster(k) && k != MobKind::Villager) && !angry_horse;
            if tameable {
                // TameableEntity: not tamed, or the owner's (equalsIgnoreCase)
                let owner = match r.data.get(&17) {
                    Some(SyncedValue::Str(s)) => s.to_string(),
                    _ => String::new(),
                };
                let allowed = match &r.entity {
                    Entity::PathMob(m) if matches!(m.kind, MobKind::Wolf | MobKind::Ocelot) => !m.tame.tamed || owner.eq_ignore_ascii_case(&h.p.name),
                    _ => true,
                };
                if allowed {
                    if let Some(Entity::PathMob(m)) = self.map.get_mut(&id).map(|r| &mut r.entity) {
                        (m.living.leashed, m.living.leash_holder, m.living.leash_holder_nid) = (true, Some(own as u64), own);
                    }
                    h.dec();
                    return true;
                }
            }
        }
        match kind {
            Some(k) => self.interact_mob(id, k, w, h),
            None => false,
        }
    }

    /// `AnimalEntity.interactMob` then `PassiveEntity.interactMob`: the breeding item at age 0 and out of love is used up (not in
    /// creative) and `lovePlayer()` starts the love timer; a spawn egg is taken by every passive mob (the child is the server's).
    fn animal_interact(&mut self, id: i32, kind: MobKind, h: &mut Hand) -> bool {
        if cp::mob_is_animal(kind) {
            let breeding = h.id().is_some_and(|i| match kind {
                MobKind::Pig => i == 391,
                MobKind::Chicken => matches!(i, 295 | 361 | 362 | 372),
                MobKind::Cow | MobKind::Sheep | MobKind::MushroomCow => i == 296,
                MobKind::Wolf => cp::wolf_food_points(i).is_some(),
                MobKind::Ocelot => i == 349,
                // HorseBaseEntity.isBreedingItem is false for the stack (golden foods go through its own interactMob)
                _ => false,
            });
            let in_love = match self.map.get(&id).map(|r| &r.entity) {
                Some(Entity::PathMob(m)) => m.in_love,
                _ => 0,
            };
            if breeding && self.breeding_age(id) == 0 && in_love <= 0 {
                if !h.creative {
                    h.dec();
                    h.clear_if_empty();
                }
                // lovePlayer(): 600 ticks, no walk target; the entity event is `World.doEntityEvent`, empty on a client
                if let Some(Entity::PathMob(m)) = self.map.get_mut(&id).map(|r| &mut r.entity) {
                    m.in_love = 600;
                }
                return true;
            }
        }
        // PassiveEntity.interactMob
        cp::mob_is_passive(kind) && h.id() == Some(SPAWN_EGG)
    }

    /// The class' `interactMob(player)` of a mob.
    fn interact_mob(&mut self, id: i32, kind: MobKind, w: &mut World, h: &mut Hand) -> bool {
        match kind {
            MobKind::Villager => {
                // VillagerEntity.interactMob: a living, adult villager without a customer (a client has none) opens the trades - the server's
                let alive = self.map.get(&id).is_some_and(|r| !r.entity.base().removed && matches!(&r.entity, Entity::PathMob(m) if m.living.health > 0.0));
                if h.id() != Some(SPAWN_EGG) && alive && self.breeding_age(id) >= 0 {
                    return true;
                }
                self.animal_interact(id, kind, h)
            }
            MobKind::MushroomCow => {
                if h.id() == Some(BOWL) && self.breeding_age(id) >= 0 {
                    if h.held().is_some_and(|s| s.size == 1) {
                        h.set_item(Some(ItemStack::new(MUSHROOM_STEW, 1, 0)));
                        return true;
                    }
                    let mut stew = ItemStack::new(MUSHROOM_STEW, 1, 0);
                    if h.p.inventory.add_item(&mut stew, h.creative) && !h.creative {
                        // inventory.removeItem(selectedSlot, 1): the bowls are more than one here
                        h.dec();
                        return true;
                    }
                }
                if h.id() == Some(SHEARS) && self.breeding_age(id) >= 0 {
                    // this.remove(); world.addParticle("largeexplode", x, y + height / 2.0F, z): the cow and the mushrooms are the server's
                    if let Some(r) = self.map.get(&id) {
                        let b = r.entity.base();
                        let (x, y, z, hh) = (b.x, b.y, b.z, b.height);
                        self.pending_particles.push(ClientParticle { name: "largeexplode".into(), pos: (x, y + (hh / 2.0f32) as f64, z), vel: (0.0, 0.0, 0.0) });
                    }
                    self.remove(id);
                    return true;
                }
                self.cow_interact(id, kind, w, h)
            }
            MobKind::Cow => self.cow_interact(id, kind, w, h),
            MobKind::Sheep => {
                // SheepEntity.interactMob: shears on a sheep with wool that is not a lamb wear by 1 (the shearing is the server's), then
                // AnimalEntity.interactMob
                let sheared = self.data_byte(id, 16) & 16 != 0;
                if h.id() == Some(SHEARS) && !sheared && self.breeding_age(id) >= 0 {
                    let sel = h.sel;
                    w.take_damage_and_break(h.p, sel, 1);
                }
                self.animal_interact(id, kind, h)
            }
            MobKind::Wolf => {
                let tamed = self.map.get(&id).is_some_and(|r| matches!(&r.entity, Entity::PathMob(m) if m.tame.tamed));
                let angry = self.data_byte(id, 16) & 2 != 0;
                if tamed {
                    if let Some(item) = h.id() {
                        if let Some(points) = cp::wolf_food_points(item) {
                            let hp = self.map.get(&id).and_then(|r| float(&r.data, 18)).unwrap_or(20.0);
                            if hp < 20.0 {
                                if !h.creative {
                                    h.dec();
                                }
                                // LivingEntity.heal: `setHealth(health + points)` on synced data 6
                                let max = self.map.get(&id).map_or(20.0, |r| match &r.entity {
                                    Entity::PathMob(m) => m.living.max_health,
                                    _ => 20.0,
                                });
                                let cur = self.map.get(&id).and_then(|r| float(&r.data, 6)).unwrap_or(0.0);
                                if cur > 0.0 {
                                    self.write_data(id, vec![(6, SyncedValue::Float((cur + points as f32).clamp(0.0, max)))]);
                                }
                                h.clear_if_empty();
                                return true;
                            }
                        } else if item == DYE {
                            let color = !h.held().map_or(0, |s| s.metadata) & 15;
                            let collar = self.data_byte(id, 20) & 15;
                            if color != collar {
                                self.write_data(id, vec![(20, SyncedValue::Byte((color & 15) as i8))]);
                                if !h.creative {
                                    h.dec();
                                    h.clear_if_empty();
                                }
                                return true;
                            }
                        }
                    }
                    // (the owner's click toggles the sitting - `!isMultiplayer`)
                } else if h.id() == Some(BONE) && !angry {
                    if !h.creative {
                        h.dec();
                    }
                    h.clear_if_empty();
                    // (the taming is the server's)
                    return true;
                }
                self.animal_interact(id, kind, h)
            }
            // OcelotEntity.interactMob: its tempt goal is never active on a client
            MobKind::Ocelot | MobKind::Pig | MobKind::Chicken => self.animal_interact(id, kind, h),
            MobKind::Zombie => {
                let villager = self.map.get(&id).is_some_and(|r| matches!(&r.entity, Entity::PathMob(m) if m.zombie_villager) || byte(&r.data, 13) == Some(1));
                let weak = self.map.get(&id).is_some_and(|r| matches!(&r.entity, Entity::PathMob(m) if m.living.has_effect(WEAKNESS)));
                if h.id() == Some(GOLDEN_APPLE) && h.held().is_some_and(|s| s.metadata == 0) && villager && weak {
                    if !h.creative {
                        h.dec();
                    }
                    h.clear_if_empty();
                    // (the cure's timer is the server's)
                    return true;
                }
                false
            }
            MobKind::Horse => self.horse_interact(id, kind, h),
            _ => false,
        }
    }

    /// `HorseBaseEntity.interactMob` on the client's copy: the answer (true for nearly every click on a tame or rideable adult: the inventory,
    /// the food, the armour, the saddle and the mount itself - `putPlayerOnBack` only calls `startRiding` on a server) and the stack a food or a
    /// chest uses up. The heal / grow-up / temper effects are the server's (synced data comes back); a client's horse has temper 0.
    fn horse_interact(&mut self, id: i32, kind: MobKind, h: &mut Hand) -> bool {
        let Some(r) = self.map.get(&id) else { return false };
        let Entity::PathMob(m) = &r.entity else { return false };
        let Some(hs) = m.living.horse.as_ref() else { return false };
        let (htype, tame, saddled, has_chest) = (hs.htype, hs.flags & 2 != 0, hs.flags & 4 != 0, hs.flags & 8 != 0);
        let angry_horse = htype == 3 || htype == 4;
        let ridden = m.base.rider.is_some();
        let (health, max_health) = (m.living.health, m.living.max_health);
        let age = self.breeding_age(id);
        let adult = age >= 0;
        if h.id() == Some(SPAWN_EGG) {
            return self.animal_interact(id, kind, h);
        }
        if !tame && angry_horse {
            return false;
        }
        if tame && adult && h.p.base.sneaking {
            return true;
        }
        if adult && ridden {
            return self.animal_interact(id, kind, h);
        }
        if let Some(held) = h.id() {
            let mut used = false;
            if htype == 0 && matches!(held, 417..=419) {
                return true;
            }
            if !angry_horse {
                // (food, heal points, grow-up ticks, temper points)
                let (heal, grow, temper) = match held {
                    296 => (2.0f32, 60, 3),
                    353 => (1.0, 30, 3),
                    297 => (7.0, 180, 3),
                    170 => (20.0, 180, 0),
                    260 => (3.0, 60, 3),
                    // GOLDEN_CARROT / GOLDEN_APPLE: also the love of a tame horse of age 0
                    396 | 322 => {
                        if tame && age == 0 {
                            used = true;
                            if let Some(Entity::PathMob(m)) = self.map.get_mut(&id).map(|r| &mut r.entity) {
                                m.in_love = 600;
                            }
                        }
                        if held == 396 { (4.0, 60, 5) } else { (10.0, 240, 10) }
                    }
                    _ => (0.0, 0, 0),
                };
                if health < max_health && heal > 0.0 {
                    used = true;
                }
                if !adult && grow > 0 {
                    used = true;
                }
                if temper > 0 && (used || !tame) && temper < 100 {
                    used = true;
                }
            }
            if !tame && !used {
                if let Some(s) = h.held().cloned() {
                    let mut s = s;
                    if self.item_interact(id, &mut s) {
                        return true;
                    }
                }
                return true;
            }
            if !used && matches!(htype, 1 | 2) && !has_chest && held == 54 {
                used = true;
            }
            if !used && adult && !saddled && held == SADDLE {
                return true;
            }
            if used {
                if !h.creative {
                    h.dec();
                    h.clear_if_empty();
                }
                return true;
            }
        }
        if !adult || ridden {
            return self.animal_interact(id, kind, h);
        }
        if let Some(mut s) = h.held().cloned() {
            if self.item_interact(id, &mut s) {
                return true;
            }
        }
        // putPlayerOnBack: the rider is the server's
        true
    }

    /// `CowEntity.interactMob`: an empty bucket (not in creative) becomes a milk bucket, or the milk is added to the inventory (dropped when
    /// it does not fit); then `AnimalEntity.interactMob`.
    fn cow_interact(&mut self, id: i32, kind: MobKind, w: &mut World, h: &mut Hand) -> bool {
        if h.id() == Some(BUCKET) && !h.creative {
            let was = h.held().map_or(0, |s| s.size);
            h.dec();
            if was == 1 {
                h.set_item(Some(ItemStack::new(MILK_BUCKET, 1, 0)));
            } else {
                let mut milk = ItemStack::new(MILK_BUCKET, 1, 0);
                if !h.p.inventory.add_item(&mut milk, h.creative) {
                    w.player_drop_item(h.p, ItemStack::new(MILK_BUCKET, 1, 0));
                }
            }
            return true;
        }
        self.animal_interact(id, kind, h)
    }

    /// `ItemStack.interact(player, living)` -> `Item.interact(stack, player, living)` of a dye, a name tag and a saddle (every other item
    /// answers false).
    fn item_interact(&mut self, id: i32, stack: &mut ItemStack) -> bool {
        let kind = self.map.get(&id).and_then(|r| match &r.entity {
            Entity::PathMob(m) => Some(m.kind),
            _ => None,
        });
        match stack.id {
            // DyeItem.interact: a sheep counts as used even when nothing changed
            DYE => {
                if kind != Some(MobKind::Sheep) {
                    return false;
                }
                let color = !stack.metadata & 15;
                let b = self.data_byte(id, 16);
                if b & 16 == 0 && b & 15 != color {
                    self.write_data(id, vec![(16, SyncedValue::Byte(((b & 240) | (color & 15)) as i8))]);
                    stack.size -= 1;
                }
                true
            }
            // NameTagItem.interact: a tag with a custom name names a MobEntity and makes it persistent
            NAME_TAG => {
                if !mc_core::anvil::has_custom_hover_name(stack) {
                    return false;
                }
                // (`instanceof MobEntity`: a bat is one too)
                if kind.is_none() && !self.map.get(&id).is_some_and(|r| matches!(r.entity, Entity::Bat(_))) {
                    return false;
                }
                self.name_mob(id, stack)
            }
            // SaddleItem.interact: any pig counts as used; a grown pig without a saddle gets one
            SADDLE => {
                if kind != Some(MobKind::Pig) {
                    return false;
                }
                if self.data_byte(id, 16) & 1 == 0 && self.breeding_age(id) >= 0 {
                    self.write_data(id, vec![(16, SyncedValue::Byte(1))]);
                    stack.size -= 1;
                }
                true
            }
            _ => false,
        }
    }

    fn name_mob(&mut self, id: i32, stack: &mut ItemStack) -> bool {
        let name: JString = stack.nbt.as_ref().and_then(|t| t.get_compound("display")).and_then(|d| d.get_string("Name")).cloned().expect("a custom name");
        self.write_data(id, vec![(10, SyncedValue::Str(name))]);
        // setPersistent()
        match self.map.get_mut(&id).map(|r| &mut r.entity) {
            Some(Entity::PathMob(m)) => m.living.persistent = true,
            Some(Entity::Bat(b)) => b.living.persistent = true,
            _ => {}
        }
        stack.size -= 1;
        true
    }

    /// `PlayerEntity.attack(target)` on the client. `p` is the body (its yaw and pitch the camera's), `w` the client's world.
    pub fn predict_attack(&mut self, w: &mut World, p: &mut PlayerEntity, target: i32) {
        let Some(r) = self.map.get(&target) else { return };
        // canBePunched: false for the eye of ender, an orb, a firework, an item and an arrow
        if matches!(r.entity, Entity::EnderEye(_) | Entity::XpOrb(_) | Entity::Firework(_) | Entity::Item(_) | Entity::Arrow(_)) {
            return;
        }
        // onPunched: a painting / frame / knot answers `takeDamage(.., 0.0F)`, true on a client - the blow ends there
        if matches!(r.entity, Entity::Hanging(_)) {
            return;
        }
        let sel = p.selected_slot as usize;
        let held = p.inventory.items[sel].clone();
        let living = matches!(r.entity, Entity::PathMob(_) | Entity::Bat(_) | Entity::Player(_));
        let kind = match &r.entity {
            Entity::PathMob(m) => Some(m.kind),
            _ => None,
        };
        let dmg = mc_core::entity::attribute_value(1.0, &p.attack_mods) as f32;
        let (extra, mut knockback) = if living {
            (cp::enchant_extra_damage(held.as_ref(), kind), cp::enchant_level(held.as_ref(), 19))
        } else {
            (0.0f32, 0)
        };
        if p.base.sprinting {
            knockback += 1;
        }
        if !(dmg > 0.0 || extra > 0.0) {
            return;
        }
        // (Fire Aspect: `setOnFireFor(1)` and, the blow never landing, `extinguish()` - nothing is left of it)
        // target.takeDamage(DamageSource.player(this), ..): false for a living entity on a client; true for the vehicles, the crystal and the
        // fireballs that hit back (a small fireball and a wither skull answer false)
        let hit = match &r.entity {
            Entity::Boat(_) | Entity::Minecart(_) | Entity::Crystal(_) => true,
            Entity::Fireball(f) => !f.small && !f.wither,
            _ => false,
        };
        if hit {
            // ProjectileEntity.takeDamage: markDamaged, the look of the attacker becomes the velocity and a tenth of it the acceleration,
            // the shooter is the attacker
            if let Some(Entity::Fireball(f)) = self.map.get_mut(&target).map(|r| &mut r.entity) {
                let (lx, ly, lz) = World::look_vector_of(p.base.yaw, p.living.pitch);
                f.base.velocity_x = lx;
                f.base.velocity_y = ly;
                f.base.velocity_z = lz;
                f.accel = (lx * 0.1, ly * 0.1, lz * 0.1);
            }
            if knockback > 0 {
                let pi = std::f32::consts::PI;
                let k = knockback as f32;
                let vx = (-mc_core::math_helper::sin(p.base.yaw * pi / 180.0f32) * k * 0.5f32) as f64;
                let vz = (mc_core::math_helper::cos(p.base.yaw * pi / 180.0f32) * k * 0.5f32) as f64;
                if let Some(r) = self.map.get_mut(&target) {
                    let b = r.entity.base_mut();
                    b.velocity_x += vx;
                    b.velocity_y += 0.1;
                    b.velocity_z += vz;
                }
                p.base.velocity_x *= 0.6;
                p.base.velocity_z *= 0.6;
                World::player_set_sprinting(p, false);
            }
        }
        // the held item's `attack` on a living target: a sword wears by 1, a shovel / pickaxe / axe by 2, a saddle is used on the target
        if let (Some(stack), true) = (held.as_ref(), living) {
            if let Some(wear) = attack_wear(stack.id) {
                w.take_damage_and_break(p, sel, wear);
                if p.inventory.items[sel].as_ref().is_some_and(|s| s.size <= 0) {
                    p.inventory.items[sel] = None;
                }
            } else if stack.id == SADDLE {
                let mut st = p.inventory.items[sel].take().expect("the saddle");
                self.item_interact(target, &mut st);
                p.inventory.items[sel] = if st.size <= 0 { None } else { Some(st) };
            }
        }
        // (stats, `addFatigue` is `!isMultiplayer`)
    }
}

/// A body with `held` in its selected slot clicks the entity `id` of the table (what the tests of the table call).
#[cfg(test)]
pub(super) fn click(e: &mut Entities, w: &mut World, held: Option<ItemStack>, id: i32) -> bool {
    let mut b = crate::survival::make_body(w, "Player", (8, 63, 8), false);
    b.inventory.items[0] = held;
    e.predict_interact(w, &mut b, id)
}
