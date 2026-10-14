//! `Item.useOn` for the items that place something without being a block item (D187): `DoorItem`, `SkullItem` and
//! `LeadItem`. (Every other item the dispatch in `mining.rs` reaches has the default `Item.useOn`: false.)

use super::*;
use crate::block_entity::BlockEntity;
use crate::entity::PlayerEntity;
use crate::item::ItemStack;
use crate::math_helper::floor_d;
use crate::nbt::Nbt;

impl World {
    /// `Block.canBePlaced(world, x, y, z)`: air or a replaceable material.
    fn base_can_be_placed(&mut self, x: i32, y: i32, z: i32) -> bool {
        let at = self.get_block(x, y, z);
        at == 0 || crate::block::by_id(at).is_some_and(|b| b.material.props().replaceable)
    }

    /// `DoorItem.useOn`: a door (wooden 324, iron 330) on the top face of a block, facing by the player's yaw, its hinge
    /// on the side with the other door or more solid blocks.
    pub(super) fn door_item_use_on(&mut self, p: &PlayerEntity, stack: &mut ItemStack, x: i32, y: i32, z: i32, face: i32) -> bool {
        if face != 1 {
            return false;
        }
        let y = y + 1;
        let block = if stack.id == 324 { 64 } else { 71 };
        // canUseItemOn x2: the abilities allow building
        if !p.abilities.may_build {
            panic!("adventure-mode placement is not ported");
        }
        // DoorBlock.canBePlaced: y < 255, a solid top below, and both halves' cells free
        if !(y < 255 && self.has_solid_top(x, y - 1, z) && self.base_can_be_placed(x, y, z) && self.base_can_be_placed(x, y + 1, z)) {
            return false;
        }
        let facing = floor_d(((p.base.yaw + 180.0f32) * 4.0f32 / 360.0f32) as f64 - 0.5) & 3;
        self.door_item_place(x, y, z, facing, block);
        stack.size -= 1;
        true
    }

    /// `DoorItem.place(world, x, y, z, metadata, block)`.
    fn door_item_place(&mut self, x: i32, y: i32, z: i32, metadata: i32, block: i32) {
        let (mut dx, mut dz) = (0, 0);
        if metadata == 0 {
            dz = 1;
        }
        if metadata == 1 {
            dx = -1;
        }
        if metadata == 2 {
            dz = -1;
        }
        if metadata == 3 {
            dx = 1;
        }
        let near = self.is_solid_block(x - dx, y, z - dz) as i32 + self.is_solid_block(x - dx, y + 1, z - dz) as i32;
        let far = self.is_solid_block(x + dx, y, z + dz) as i32 + self.is_solid_block(x + dx, y + 1, z + dz) as i32;
        let near_door = self.get_block(x - dx, y, z - dz) == block || self.get_block(x - dx, y + 1, z - dz) == block;
        let far_door = self.get_block(x + dx, y, z + dz) == block || self.get_block(x + dx, y + 1, z + dz) == block;
        // (vanilla's two branches, kept as one test: a door on the near side only, or more solid blocks on the far side)
        let hinge = near_door && !far_door || far > near;
        self.set_block_with_metadata(x, y, z, block, metadata, 2);
        self.set_block_with_metadata(x, y + 1, z, block, 8 | hinge as i32, 2);
        self.update_neighbors(x, y, z, block);
        self.update_neighbors(x, y + 1, z, block);
    }

    /// `SkullItem.useOn`: a skull of the stack's type on the side or top of a solid block (a floor skull faces by the
    /// player's yaw in sixteenths).
    pub(super) fn skull_item_use_on(&mut self, p: &PlayerEntity, stack: &mut ItemStack, mut x: i32, mut y: i32, mut z: i32, face: i32) -> bool {
        if face == 0 {
            return false;
        }
        if !self.get_material(x, y, z).props().solid {
            return false;
        }
        match face {
            1 => y += 1,
            2 => z -= 1,
            3 => z += 1,
            4 => x -= 1,
            5 => x += 1,
            _ => {}
        }
        if !p.abilities.may_build {
            panic!("adventure-mode placement is not ported");
        }
        // Block.SKULL.canBePlaced(world, x, y, z)
        if !self.base_can_be_placed(x, y, z) {
            return false;
        }
        self.set_block_with_metadata(x, y, z, 144, face, 2);
        let rotation = if face == 1 { floor_d((p.base.yaw * 16.0f32 / 360.0f32) as f64 + 0.5) & 15 } else { 0 };
        let owner = match stack.nbt.as_ref().and_then(|t| t.get("SkullOwner")) {
            Some(Nbt::String(s)) => s.clone(),
            None => mc_jvm::JString::new(),
            Some(other) => panic!("ClassCastException: SkullOwner is {other:?}"),
        };
        let skull_type = stack.metadata;
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Skull { skull_type: t, rotation: r, extra_type }) => {
                *t = skull_type;
                *extra_type = owner;
                *r = rotation;
            }
            Some(other) => panic!("ClassCastException: {other:?} is no skull"),
            None => {}
        }
        // SkullBlock.trySpawn: a wither skull (type 1) above y 2 with the world not peaceful checks for the wither pattern
        if skull_type == 1 && y >= 2 && self.difficulty > 0 {
            panic!("SkullBlock.trySpawn (building a wither) is not ported");
        }
        stack.size -= 1;
        true
    }

    /// `LeadItem.useOn`: on a fence (render type 11) `attachLead` looks for a knot (never makes one) and knots the leashed
    /// mobs held by the player within 7 blocks; leashes are not ported, so none is: true, nothing changes.
    pub(super) fn lead_item_use_on(&mut self, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        crate::block::by_id(id).is_some_and(|b| b.render_type == 11)
    }
}
