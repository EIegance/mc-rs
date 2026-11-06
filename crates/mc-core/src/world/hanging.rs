//! Hanging entities (D164): `DecorationItem` placing paintings and item frames, `DecorationEntity` (the wall check, the
//! 101st-tick revalidation, `takeDamage`), `PaintingEntity` (the motive chosen over the ones that fit) and `ItemFrameEntity`
//! (the item, its rotation, the drop), bug-for-bug.

use super::*;
use crate::entity::{Aabb, Entity, HangingEntity, HangingKind, PlayerEntity, MOTIVES};
use crate::item::ItemStack;
use crate::math_helper::floor_d;

const PAINTING_ITEM: i32 = 321;
const ITEM_FRAME_ITEM: i32 = 389;

impl World {
    /// `World.getMaterial(x, y, z).isSolid()`.
    fn hanging_solid(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.get_material(x, y, z).props().solid
    }

    /// `DecorationEntity.canSurvive()` for `h`, which is the world's entity `mover` (None: it is not in the world yet).
    pub(super) fn hanging_can_survive(&mut self, h: &HangingEntity, mover: Option<u64>) -> bool {
        self.hanging_can_survive_among(h, mover, &[])
    }

    /// [`World::hanging_can_survive`] with the hanging entities (`others`: their boxes) that a client world keeps outside its own table.
    pub(super) fn hanging_can_survive_among(&mut self, h: &HangingEntity, mover: Option<u64>, others: &[Aabb]) -> bool {
        // LeadKnotEntity.canSurvive: a fence (render type 11) on its block
        if matches!(h.kind, HangingKind::LeashKnot) {
            return matches!(self.get_block(h.block_x, h.block_y, h.block_z), 85 | 113);
        }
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
        // (`getEntities(this, box)` of a client world: the hanging entities the server told about)
        !others.iter().any(|o| o.intersects(&shape))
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
            // LeadKnotEntity.onAttack: nothing
            HangingKind::LeashKnot => {}
            HangingKind::Painting { .. } => {
                if attacker_creative == Some(true) {
                    return;
                }
                self.entity_drop_stack(&base, ItemStack::new(PAINTING_ITEM, 1, 0), 0.0);
            }
            HangingKind::CustomPainting { art } => {
                // CUSTOM-ART: the Custom Painting item comes back with its art (title, author, size)
                if attacker_creative == Some(true) {
                    return;
                }
                self.entity_drop_stack(&base, art.to_stack(), 0.0);
            }
            HangingKind::ItemFrame { item, drop_chance, .. } => {
                if attacker_creative == Some(true) {
                    // removeItem(item): a map's decoration of the frame goes
                    if let Some(it) = item.as_ref() {
                        self.map_frame_remove_item(it, base.network_id);
                    }
                    return;
                }
                self.entity_drop_stack(&base, ItemStack::new(ITEM_FRAME_ITEM, 1, 0), 0.0);
                if let Some(it) = item.as_ref() {
                    if h.random.next_float() < *drop_chance {
                        let stack = it.copy();
                        // removeItem(copy), dropItem(copy)
                        self.map_frame_remove_item(&stack, base.network_id);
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

    /// `ItemFrameEntity.interact(player)` through `PlayerEntity.interact`: an empty frame takes the held item (one of it), a full one turns by a quarter. True (a painting: false).
    pub(super) fn hanging_interact(&mut self, p: &mut PlayerEntity, target: u64) {
        if matches!(self.entity_map.get(&target), Some(Entity::Hanging(h)) if matches!(h.kind, HangingKind::LeashKnot)) {
            self.knot_interact(p, target);
            return;
        }
        let Some(Entity::Hanging(h)) = self.entity_map.get_mut(&target) else { unreachable!("a hanging entity") };
        let empty = match &h.kind {
            HangingKind::LeashKnot => unreachable!("a knot"),
            HangingKind::ItemFrame { item, .. } => item.is_none(),
            HangingKind::Painting { .. } | HangingKind::CustomPainting { .. } => return,
        };
        let sel = p.selected_slot as usize;
        if empty {
            if let Some(held) = p.inventory.items[sel].as_mut() {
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
        self.decoration_item_use_on_among(p, stack, x, y, z, face, &[])
    }

    /// [`World::decoration_item_use_on`] on a client world (`others`: the boxes of the hanging entities outside its table): the entity is
    /// made and asked, and `if (!world.isMultiplayer) world.addEntity(..)` leaves it out; the stack is used all the same.
    #[allow(clippy::too_many_arguments)]
    pub fn decoration_item_use_on_among(&mut self, _p: &mut PlayerEntity, stack: &mut ItemStack, x: i32, y: i32, z: i32, face: i32, others: &[Aabb]) -> bool {
        if face == 0 || face == 1 {
            return false;
        }
        let dir = [-1, -1, 2, 0, 1, 3][face as usize];
        // CUSTOM-ART: a Custom Painting hangs exactly its art (no motive is chosen, no Random is drawn); one that does not fit is not placed
        if stack.id == crate::custom_art::CUSTOM_PAINTING {
            return self.custom_painting_use_on_among(stack, x, y, z, face, others);
        }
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
                if self.hanging_can_survive_among(&h, None, others) {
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
        // canUseItemOn: true for a stack in hand in every game mode (Item.canUseOnBlockInAdventureMode)
        if self.hanging_can_survive_among(&h, None, others) {
            if !self.is_multiplayer {
                self.add_entity(Entity::Hanging(h));
            }
            stack.size -= 1;
        } else {
            // (constructed all the same: a network id and a Random seed were taken)
            self.entity_constructed_unused();
        }
        true
    }

    /// CUSTOM-ART: the Custom Painting item's `useOn`: the entity of the stack's art on the wall face (side faces only), added if it can survive (the same
    /// wall and space checks as a vanilla painting). A stack without a readable tag does nothing; a painting that does not fit leaves the stack alone.
    fn custom_painting_use_on_among(&mut self, stack: &mut ItemStack, x: i32, y: i32, z: i32, face: i32, others: &[Aabb]) -> bool {
        let Some(art) = crate::custom_art::tag::PaintingTag::from_stack(stack) else { return false };
        let dir = [-1, -1, 2, 0, 1, 3][face as usize];
        let mut h = HangingEntity::bare(true, self.entity_randoms);
        h.block_x = x;
        h.block_y = y;
        h.block_z = z;
        h.kind = HangingKind::CustomPainting { art };
        h.set_direction(dir);
        if !self.hanging_can_survive_among(&h, None, others) || self.hanging_overlaps(&h, others) {
            return true;
        }
        if !self.is_multiplayer {
            self.add_entity(Entity::Hanging(h));
        }
        stack.size -= 1;
        true
    }

    /// CUSTOM-ART (EASEL-SHAPES): whether another hanging entity (a painting, a frame, a Custom Painting; in the world or among a client's `others`) covers any of the
    /// wall area `h` would. 1.6.4's own overlap test (`canSurvive`) never fires for two hangings on the same wall - the thin axis of their boxes is inverted
    /// (min above max), so `intersectsWith` is always false - and vanilla paintings may overlap; a Custom Painting, which can be 3 x 3 or a cutout laid over
    /// another, is refused instead, by the same boxes turned the right way round. The vanilla placement path does not call this.
    fn hanging_overlaps(&self, h: &HangingEntity, others: &[Aabb]) -> bool {
        let proper = |b: &Aabb| Aabb {
            min_x: b.min_x.min(b.max_x),
            min_y: b.min_y.min(b.max_y),
            min_z: b.min_z.min(b.max_z),
            max_x: b.min_x.max(b.max_x),
            max_y: b.min_y.max(b.max_y),
            max_z: b.min_z.max(b.max_z),
        };
        let mine = proper(&h.base.shape);
        let in_world = self.entity_map.values().any(|e| matches!(e, Entity::Hanging(o) if !matches!(o.kind, HangingKind::LeashKnot) && proper(&o.base.shape).intersects(&mine)));
        in_world || others.iter().any(|o| proper(o).intersects(&mine))
    }

    /// The box of a hanging entity (tests).
    pub fn hanging_shape(h: &HangingEntity) -> Aabb {
        h.base.shape
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nbt::{Nbt, NbtCompound, NbtList};
    use mc_jvm::JString;

    fn entity(id: &str, x: f64, y: f64, z: f64) -> NbtCompound {
        let doubles = |v: &[f64]| {
            let mut l = NbtList::new();
            for &d in v {
                l.add(Nbt::Double(d));
            }
            Nbt::List(l)
        };
        let mut n = NbtCompound::new();
        n.put("id", Nbt::String(JString::from(id)));
        n.put("Pos", doubles(&[x, y, z]));
        n.put("Motion", doubles(&[0.0, 0.0, 0.0]));
        let mut rot = NbtList::new();
        rot.add(Nbt::Float(0.0));
        rot.add(Nbt::Float(0.0));
        n.put("Rotation", Nbt::List(rot));
        n.put("FallDistance", Nbt::Float(0.0));
        n.put("Fire", Nbt::Short(-1));
        n.put("Air", Nbt::Short(300));
        n.put("OnGround", Nbt::Byte(0));
        n.put("Dimension", Nbt::Int(0));
        n.put("Invulnerable", Nbt::Byte(0));
        n.put("PortalCooldown", Nbt::Int(0));
        n
    }

    #[test]
    fn a_painting_with_the_old_dir_tag_and_an_unknown_motive_is_read() {
        let mut w = World::new(true);
        let mut n = entity("Painting", 10.0, 70.0, 10.0);
        // an old save: "Dir" only (0 = Direction 2), no known motive name
        n.put("Dir", Nbt::Byte(0));
        n.put("Motive", Nbt::String(JString::from("NoSuchPainting")));
        n.put("TileX", Nbt::Int(10));
        n.put("TileY", Nbt::Int(70));
        n.put("TileZ", Nbt::Int(11));
        let Some(Entity::Hanging(h)) = w.read_entity(&n) else { panic!("a hanging entity") };
        assert_eq!(h.dir, 2);
        assert!(matches!(h.kind, HangingKind::Painting { motive: Some(0) }), "Kebab by default");
        // the position is set from the wall block, not from Pos
        assert_eq!(h.base.z, (11.5f32 - 0.5625f32) as f64);
        let back = crate::entity_nbt::write_entity(&Entity::Hanging(h)).expect("saved");
        assert_eq!(back.get("Direction").map(|n| format!("{n:?}")), Some("Byte(2)".to_string()));
        assert_eq!(back.get("Dir").map(|n| format!("{n:?}")), Some("Byte(0)".to_string()));
    }

    #[test]
    fn an_item_frame_keeps_its_item_rotation_and_drop_chance() {
        let mut w = World::new(true);
        let mut n = entity("ItemFrame", 5.0, 64.0, 5.0);
        n.put("Direction", Nbt::Byte(1));
        n.put("TileX", Nbt::Int(6));
        n.put("TileY", Nbt::Int(64));
        n.put("TileZ", Nbt::Int(5));
        let mut item = NbtCompound::new();
        ItemStack::new(280, 1, 0).write_nbt(&mut item);
        n.put("Item", Nbt::Compound(item));
        n.put("ItemRotation", Nbt::Byte(3));
        n.put("ItemDropChance", Nbt::Float(0.25));
        let Some(Entity::Hanging(h)) = w.read_entity(&n) else { panic!("a hanging entity") };
        match &h.kind {
            HangingKind::ItemFrame { item: Some(i), rotation, drop_chance, .. } => {
                assert_eq!((i.id, i.size, *rotation, *drop_chance), (280, 1, 3, 0.25));
            }
            other => panic!("{other:?}"),
        }
        let back = crate::entity_nbt::write_entity(&Entity::Hanging(h)).expect("saved");
        assert!(back.contains("Item") && back.contains("ItemRotation") && back.contains("ItemDropChance"));
    }
}
