//! Signs, the world's part: `SignItem.useOn`, the editor a placed sign is opened for (`ServerPlayerEntity.openSignEditor`
//! sets the block entity's player; the packet is the server's), and `ServerPlayNetworkHandler.handleSignBlockEntityUpdate`
//! with the text it accepts, bug-for-bug.

use super::*;
use crate::block_entity::BlockEntity;
use crate::entity::PlayerEntity;
use crate::item::ItemStack;
use crate::math_helper::floor_d;
use mc_jvm::JString;

/// `SharedConstants.VALID_CHAT_CHARACTERS`: `font.txt` without its `#` lines, concatenated (the apostrophe is in it
/// twice and the backtick not at all).
pub const VALID_CHAT_CHARACTERS: &str = " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_'abcdefghijklmnopqrstuvwxyz{|}~\u{2302}\u{c7}\u{fc}\u{e9}\u{e2}\u{e4}\u{e0}\u{e5}\u{e7}\u{ea}\u{eb}\u{e8}\u{ef}\u{ee}\u{ec}\u{c4}\u{c5}\u{c9}\u{e6}\u{c6}\u{f4}\u{f6}\u{f2}\u{fb}\u{f9}\u{ff}\u{d6}\u{dc}\u{f8}\u{a3}\u{d8}\u{d7}\u{192}\u{e1}\u{ed}\u{f3}\u{fa}\u{f1}\u{d1}\u{aa}\u{ba}\u{bf}\u{ae}\u{ac}\u{bd}\u{bc}\u{a1}\u{ab}\u{bb}";

/// `VALID_CHAT_CHARACTERS.indexOf(c) >= 0` for a UTF-16 unit (all of them are in the BMP).
pub fn is_valid_chat_character(c: u16) -> bool {
    VALID_CHAT_CHARACTERS.chars().any(|v| v as u32 == c as u32)
}

impl World {
    /// `SignItem.useOn(stack, player, world, x, y, z, face, ...)` on the server. Returns whether the item counted as used
    /// and, when a sign was placed, the position of its block entity: the player is its editor and the caller sends
    /// the `OpenSignEditorPacket` (`openSignEditor`).
    pub fn sign_item_use_on(&mut self, p: &PlayerEntity, stack: &mut ItemStack, mut x: i32, mut y: i32, mut z: i32, face: i32) -> (bool, Option<(i32, i32, i32)>) {
        if face == 0 {
            return (false, None);
        }
        if !self.get_material(x, y, z).props().solid {
            return (false, None);
        }
        if face == 1 {
            y += 1;
        }
        if face == 2 {
            z -= 1;
        }
        if face == 3 {
            z += 1;
        }
        if face == 4 {
            x -= 1;
        }
        if face == 5 {
            x += 1;
        }
        // canUseItemOn: the abilities allow building (else the stack's adventure-mode check)
        // canUseItemOn: true for a stack in hand in every game mode (Item.canUseOnBlockInAdventureMode)
        // Block.STANDING_SIGN.canBePlaced(world, x, y, z): air or a replaceable material
        let at = self.get_block(x, y, z);
        if !(at == 0 || block::by_id(at).expect("a registered block").material.props().replaceable) {
            return (false, None);
        }
        // world.isMultiplayer: the client's world takes the click (the block, the stack and the editor come from the server)
        if self.is_multiplayer {
            return (true, None);
        }
        if face == 1 {
            let metadata = floor_d(((p.base.yaw + 180.0f32) * 16.0f32 / 360.0f32) as f64 + 0.5) & 15;
            self.set_block_with_metadata(x, y, z, 63, metadata, 3);
        } else {
            self.set_block_with_metadata(x, y, z, 68, face, 3);
        }
        stack.size -= 1;
        // player.openSignEditor(blockEntity): the block entity's player
        let editing = match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Sign { player, .. }) => {
                *player = Some(p.base.id);
                Some((x, y, z))
            }
            Some(other) => panic!("ClassCastException: {other:?} is no sign"),
            None => None,
        };
        (true, editing)
    }

    /// `ServerPlayNetworkHandler.handleSignBlockEntityUpdate(packet)` for `editor` (the entity id of the player that
    /// sent it): a loaded chunk; a sign that is not editable or whose editor is another player stays as it is; each line
    /// that is longer than 15 or has a character outside [`VALID_CHAT_CHARACTERS`] becomes "!?" (checked before the
    /// block entity is known to be a sign); the lines are copied, the block entity marked dirty and the block's
    /// change announced. (The sign stays editable by its editor: vanilla never clears it.)
    pub fn sign_update(&mut self, editor: u64, x: i32, y: i32, z: i32, lines: &mut [JString]) {
        if !(self.bounds.contains_y(y) && self.is_chunk_loaded_at(x >> 4, z >> 4)) {
            return;
        }
        let is_sign = match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Sign { editable, player, .. }) => {
                if !*editable || *player != Some(editor) {
                    // (the server warns that the player tried to change a non-editable sign)
                    return;
                }
                true
            }
            _ => false,
        };
        for line in lines.iter_mut() {
            let valid = line.len() <= 15 && line.units().iter().all(|&c| is_valid_chat_character(c));
            if !valid {
                *line = JString::from("!?");
            }
        }
        if is_sign {
            if let Some(BlockEntity::Sign { lines: stored, .. }) = self.get_block_entity(x, y, z) {
                for (s, l) in stored.iter_mut().zip(lines.iter()) {
                    *s = l.clone();
                }
            }
            // BlockEntity.markDirty: the chunk is flagged for saving, the comparators around the block
            self.notify_block_entity_changed(x, z);
            let id = self.get_block(x, y, z);
            if block::by_id(id).is_some() {
                self.update_neighbor_comparators(x, y, z, id);
            }
            // World.notifyBlockChanged: the chunk map's listener
            self.notify_block_changed(x, y, z);
        }
    }

    /// `SignBlock.neighborChanged`: a standing sign breaks (drops, removed) when the block below is not solid; a wall sign
    /// when the block it hangs on (behind it, by its metadata 2 to 5) is not.
    pub(super) fn sign_neighbor_changed(&mut self, x: i32, y: i32, z: i32, id: i32) {
        let mut breaks = false;
        if id == 63 {
            if !self.get_material(x, y - 1, z).props().solid {
                breaks = true;
            }
        } else {
            let metadata = self.get_block_metadata(x, y, z);
            breaks = true;
            if metadata == 2 && self.get_material(x, y, z + 1).props().solid {
                breaks = false;
            }
            if metadata == 3 && self.get_material(x, y, z - 1).props().solid {
                breaks = false;
            }
            if metadata == 4 && self.get_material(x + 1, y, z).props().solid {
                breaks = false;
            }
            if metadata == 5 && self.get_material(x - 1, y, z).props().solid {
                breaks = false;
            }
        }
        if breaks {
            // dropItems(world, x, y, z, metadata, 0), removeBlock
            self.break_block(x, y, z);
        }
        // (super.neighborChanged: Block's, nothing)
    }

    /// `World.notifyBlockChanged(x, y, z)` for the server's listeners (the chunk map).
    pub fn notify_block_changed(&mut self, x: i32, y: i32, z: i32) {
        if self.log_changes {
            self.changed_blocks.push((x, y, z));
        }
    }
}
