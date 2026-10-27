//! The block-entity packets of a server game: the text of a sign (130, `handleSignBlockEntityUpdate`) and the data of a spawner, command
//! block, beacon or skull (132, `handleBlockEntityUpdate`), written into the block entities of the client world's chunks. Chests, ender
//! chests, enchanting tables and end portals are never sent: the client makes them (`getBlockEntity`) when it draws the block.

use mc_core::block_entity::BlockEntity;
use mc_core::world::World;
use mc_net::packets::{BlockEntityUpdate, SignUpdate};

/// `World.isChunkLoaded(x, y, z)`: a height inside the world (its bounds: the core band, and the bands of a world that has them) and a
/// loaded chunk.
fn is_chunk_loaded(world: &World, x: i32, y: i32, z: i32) -> bool {
    world.bounds().contains_y(y) && world.is_chunk_loaded_at(x >> 4, z >> 4)
}

/// `handleSignBlockEntityUpdate`: the four lines go into the sign there (when it can be edited, as a new one can), the block entity
/// made if the block is a sign and had none. The text of the chat line when there is no sign (`Unable to locate sign at x, y, z`).
pub fn apply_sign(world: &mut World, p: &SignUpdate) -> Option<String> {
    let mut found = false;
    if is_chunk_loaded(world, p.x, p.y, p.z) {
        if let Some(BlockEntity::Sign { lines, editable, .. }) = world.get_block_entity(p.x, p.y, p.z) {
            if *editable {
                for (i, l) in lines.iter_mut().enumerate() {
                    // (a packet always has four lines; `packet.lines[var5]`)
                    *l = p.lines.as_ref().and_then(|v| v.get(i)).cloned().unwrap_or_default();
                }
            }
            found = true;
        }
    }
    (!found).then(|| format!("Unable to locate sign at {}, {}, {}", p.x, p.y, p.z))
}

/// `handleBlockEntityUpdate`: the data of type 1 (a spawner), 2 (a command block), 3 (a beacon) or 4 (a skull) is read into a block entity
/// of that kind at the place; anything else is ignored.
pub fn apply_update(world: &mut World, p: &BlockEntityUpdate) {
    if !is_chunk_loaded(world, p.x, p.y, p.z) {
        return;
    }
    let Some(be) = world.get_block_entity(p.x, p.y, p.z) else { return };
    let wanted = match p.type_ {
        1 => matches!(be, BlockEntity::MobSpawner(_)),
        2 => matches!(be, BlockEntity::Command { .. }),
        3 => matches!(be, BlockEntity::Beacon { .. }),
        4 => matches!(be, BlockEntity::Skull { .. }),
        _ => false,
    };
    if wanted {
        if let Some(n) = p.nbt.as_ref() {
            // (a tag of the wrong type for a key is the original's ClassCastException: the packet is dropped here)
            let _ = mc_core::chunk::block_entity_read_nbt(be, &n.compound);
        }
    }
}
