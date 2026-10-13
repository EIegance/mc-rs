//! Hanging entities (D164): `DecorationItem` placing paintings and item frames, `DecorationEntity` (the wall check, the
//! 101st-tick revalidation, `takeDamage`), `PaintingEntity` (the motive chosen over the ones that fit) and `ItemFrameEntity`
//! (the item, its rotation, the drop), bug-for-bug.
//!
//! Not ported (panics): a map in an item frame (`FilledMapItem`).

use super::*;
use crate::entity::{Aabb, Entity, HangingEntity, HangingKind, PlayerEntity, MOTIVES};
use crate::item::ItemStack;
use crate::math_helper::floor_d;

const PAINTING_ITEM: i32 = 321;
const ITEM_FRAME_ITEM: i32 = 389;
const FILLED_MAP: i32 = 358;

impl World {
    /// `World.getMaterial(x, y, z).isSolid()`.
    fn hanging_solid(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.get_material(x, y, z).props().solid
    }

    /// `DecorationEntity.canSurvive()` for `h`, which is the world's entity `mover` (None: it is not in the world yet).
    pub(super) fn hanging_can_survive(&mut self, h: &HangingEntity, mover: Option<u64>) -> bool {
        if !self.get_collisions_as(mover, Some(0), &h.base.shape).is_empty() {
            return false;
        }
        let (w, ht) = (h.width_px(), h.height_px());
        let var1 = 1.max(w / 16);
        let var2 = 1.max(ht / 16);
        let (mut var3, mut var5) = (h.block_x, h.block_z);
        let half_w = w as f32 / 32.0f32;
        if h.dir == 2 {
            var3 = floor_d(h.base.x - half_w as f64);
        }
        if h.dir == 1 {
            var5 = floor_d(h.base.z - half_w as f64);
        }
        if h.dir == 0 {
            var3 = floor_d(h.base.x - half_w as f64);
        }
        if h.dir == 3 {
            var5 = floor_d(h.base.z - half_w as f64);
        }
        let var4 = floor_d(h.base.y - (ht as f32 / 32.0f32) as f64);
        for a in 0..var1 {
            for b in 0..var2 {
                let solid = if h.dir != 2 && h.dir != 0 {
                    self.hanging_solid(h.block_x, var4 + b, var5 + a)
                } else {
                    self.hanging_solid(var3 + a, var4 + b, h.block_z)
                };
                if !solid {
                    return false;
                }
            }
        }
        let shape = h.base.shape;
        for id in self.entities_in_box(mover, &shape) {
            if matches!(self.entity_map.get(&id), Some(Entity::Hanging(_))) {
                return false;
            }
        }
        true
    }

    /// `DecorationEntity.tick()`: every 101st tick the entity checks that it still has its wall.
    pub(super) fn hanging_tick(&mut self, h: &mut HangingEntity) {
        let t = h.ticks_since_validation;
        h.ticks_since_validation += 1;
        if t == 100 {
            h.ticks_since_validation = 0;
            let id = h.base.id;
            if !h.base.removed && !self.hanging_can_survive(h, Some(id)) {
                h.base.removed = true;
                self.hanging_on_attack(h, None);
            }
        }
    }

    /// `DecorationEntity.takeDamage(source, amount)` from `attacker` (`creative`: Some when it is a player, with its
    /// creative flag; None for any other source).
    pub(super) fn hanging_take_damage(&mut self, h: &mut HangingEntity, attacker_creative: Option<bool>) -> bool {
        if h.base.invulnerable {
            return false;
        }
        if !h.base.removed {
            h.base.removed = true;
            h.base.damaged = true;
            self.hanging_on_attack(h, attacker_creative);
        }
        true
    }

    /// `onAttack(entity)`: a creative player's blow drops nothing (an item frame gives its map up); else the item, and the
    /// frame's contents with the chance `setDropChance`.
    pub(super) fn hanging_on_attack(&mut self, h: &mut HangingEntity, attacker_creative: Option<bool>) {
        let base = h.base.clone();
        match &mut h.kind {
            HangingKind::Painting { .. } => {
                if attacker_creative == Some(true) {
                    return;
                }
                self.entity_drop_stack(&base, ItemStack::new(PAINTING_ITEM, 1, 0), 0.0);
            }
            HangingKind::ItemFrame { item, drop_chance, .. } => {
                if let Some(it) = item.as_ref() {
                    assert!(it.id != FILLED_MAP, "a map in an item frame is not ported");
                }
                if attacker_creative == Some(true) {
                    return;
                }
                self.entity_drop_stack(&base, ItemStack::new(ITEM_FRAME_ITEM, 1, 0), 0.0);
                if let Some(it) = item.as_ref() {
                    if h.random.next_float() < *drop_chance {
                        let stack = it.copy();
                        self.entity_drop_stack(&base, stack, 0.0);
                    }
                }
            }
        }
    }

    /// `PlayerEntity.attack(target)` on a hanging entity: `onPunched` is `takeDamage(DamageSource.player(player), 0)`, true.
    pub(super) fn player_attack_hanging(&mut self, p: &mut PlayerEntity, target: u64) {
        let Some(Entity::Hanging(mut h)) = self.entity_map.remove(&target) else { unreachable!("a hanging entity") };
        self.hanging_take_damage(&mut h, Some(p.abilities.creative_mode));
        self.entity_map.insert(target, Entity::Hanging(h));
    }

    /// `ItemFrameEntity.interact(player)` through `PlayerEntity.interact`: an empty frame takes the held item (one of it; a
    /// map is not ported), a full one turns by a quarter. True (a painting: false).
    pub(super) fn hanging_interact(&mut self, p: &mut PlayerEntity, target: u64) {
        let Some(Entity::Hanging(h)) = self.entity_map.get_mut(&target) else { unreachable!("a hanging entity") };
        let empty = match &h.kind {
            HangingKind::ItemFrame { item, .. } => item.is_none(),
            HangingKind::Painting { .. } => return,
        };
        let sel = p.selected_slot as usize;
        if empty {
            if let Some(held) = p.inventory.items[sel].as_mut() {
                assert!(held.id != FILLED_MAP, "a map in an item frame is not ported");
                let copy = held.clone();
                h.set_display_item(&copy);
                if !p.abilities.creative_mode {
                    held.size -= 1;
                    if held.size <= 0 {
                        p.inventory.items[sel] = None;
                    }
                }
            }
        } else if let HangingKind::ItemFrame { rotation, .. } = &mut h.kind {
            *rotation = (*rotation + 1) % 4;
        }
    }

    /// `DecorationItem.useOn(stack, player, world, x, y, z, face, ..)`: the entity is made first (a painting chooses its
    /// motive), then the player's right to build is asked, then it is added if it can survive.
    pub fn decoration_item_use_on(&mut self, p: &mut PlayerEntity, stack: &mut ItemStack, x: i32, y: i32, z: i32, face: i32) -> bool {
        if face == 0 || face == 1 {
            return false;
        }
        let dir = [-1, -1, 2, 0, 1, 3][face as usize];
        let painting = stack.id == PAINTING_ITEM;
        let mut h = HangingEntity::bare(painting, self.entity_randoms);
        h.block_x = x;
        h.block_y = y;
        h.block_z = z;
        if painting {
            // PaintingEntity(world, x, y, z, facing): every motive that fits here, one chosen with the entity's Random
            let mut fits = Vec::new();
            for m in 0..MOTIVES.len() {
                h.kind = HangingKind::Painting { motive: Some(m) };
                h.set_direction(dir);
                if self.hanging_can_survive(&h, None) {
                    fits.push(m);
                }
            }
            if !fits.is_empty() {
                let i = h.random.next_int_bounded(fits.len() as i32);
                h.kind = HangingKind::Painting { motive: Some(fits[i as usize]) };
            }
        }
        h.set_direction(dir);
        // canUseItemOn: the abilities allow building
        if !p.abilities.may_build {
            panic!("adventure-mode placement is not ported");
        }
        if self.hanging_can_survive(&h, None) {
            self.add_entity(Entity::Hanging(h));
            stack.size -= 1;
        } else {
            // (constructed all the same: a network id and a Random seed were taken)
            self.entity_constructed_unused();
        }
        true
    }

    /// The box of a hanging entity (tests).
    pub fn hanging_shape(h: &HangingEntity) -> Aabb {
        h.base.shape
    }
}
