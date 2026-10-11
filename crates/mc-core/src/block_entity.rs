//! Block entities as data, with their NBT (`BlockEntity.writeNbt` and subclasses), bug-for-bug. Ported so far:
//! chest and mob spawner (dungeons), dispenser (jungle temples). Their ticking (spawning mobs) is not ported.

use crate::item::ItemStack;
use crate::nbt::{Nbt, NbtCompound, NbtList};
use mc_jvm::JString;
use std::sync::{Arc, Mutex};

/// `ChestBlockEntity`: 27 slots, max stack size 64.
#[derive(Clone, Debug)]
pub struct ChestBlockEntity {
    pub inventory: Vec<Option<ItemStack>>,
    pub custom_name: Option<JString>,
}

impl Default for ChestBlockEntity {
    fn default() -> Self {
        Self { inventory: vec![None; 27], custom_name: None }
    }
}

impl ChestBlockEntity {
    pub const SIZE: i32 = 27;

    /// `setItem(slot, item)` without the `markDirty` (the world does that part, see `World::chest_set_item`).
    pub fn set_item(&mut self, slot: i32, mut item: ItemStack) {
        if item.size > 64 {
            item.size = 64;
        }
        self.inventory[slot as usize] = Some(item);
    }
}

/// `MobSpawner` (the spawner logic of `MobSpawnerBlockEntity`) with its defaults; spawn potentials and the next
/// entry are not ported (dungeons never set them).
#[derive(Clone, Debug)]
pub struct MobSpawner {
    pub delay: i32,
    pub entity_type: String,
    pub min_spawn_delay: i32,
    pub max_spawn_delay: i32,
    pub spawn_count: i32,
    pub max_nearby_entities: i32,
    pub required_player_range: i32,
    pub spawn_range: i32,
}

impl Default for MobSpawner {
    fn default() -> Self {
        Self {
            delay: 20,
            entity_type: "Pig".into(),
            min_spawn_delay: 200,
            max_spawn_delay: 800,
            spawn_count: 4,
            max_nearby_entities: 6,
            required_player_range: 16,
            spawn_range: 4,
        }
    }
}

/// `DispenserBlockEntity`: 9 slots, max stack size 64.
#[derive(Clone, Debug)]
pub struct DispenserBlockEntity {
    pub inventory: Vec<Option<ItemStack>>,
    pub custom_name: Option<JString>,
}

impl Default for DispenserBlockEntity {
    fn default() -> Self {
        Self { inventory: vec![None; 9], custom_name: None }
    }
}

impl DispenserBlockEntity {
    pub const SIZE: i32 = 9;

    /// `setItem(slot, item)` without the `markDirty`.
    pub fn set_item(&mut self, slot: i32, mut item: ItemStack) {
        if item.size > 64 {
            item.size = 64;
        }
        self.inventory[slot as usize] = Some(item);
    }
}

/// `FurnaceBlockEntity` (3 slots; generation leaves it empty and unlit).
#[derive(Clone, Debug)]
pub struct FurnaceBlockEntity {
    pub inventory: Vec<Option<ItemStack>>,
    pub fuel_time: i32,
    pub cook_time: i32,
    pub custom_name: Option<JString>,
}

impl Default for FurnaceBlockEntity {
    fn default() -> Self {
        Self { inventory: vec![None; 3], fuel_time: 0, cook_time: 0, custom_name: None }
    }
}

/// `MovingBlockEntity` (a block a piston is moving) with the `BlockEntity` base state it needs: position, the
/// removed flag (`markRemoved` / `cancelRemoval`) and whether it has a world (`setWorld`, done when a chunk stores it).
/// Shared by reference like the original's object: the chunk's map, the world's lists and the piston code see one.
#[derive(Clone, Debug, Default)]
pub struct MovingBlockEntity {
    pub moved_block: i32,
    pub moved_metadata: i32,
    pub facing: i32,
    pub extending: bool,
    pub source: bool,
    pub progress: f32,
    pub last_progress: f32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub removed: bool,
    pub has_world: bool,
}

pub type MovingRef = Arc<Mutex<MovingBlockEntity>>;

impl MovingBlockEntity {
    /// `MovingBlock.createMovingBlockEntity(movedBlock, movedMetadata, facing, extending, source)`.
    pub fn create(moved_block: i32, moved_metadata: i32, facing: i32, extending: bool, source: bool) -> MovingRef {
        Arc::new(Mutex::new(Self { moved_block, moved_metadata, facing, extending, source, ..Default::default() }))
    }

    /// `getProgress(tickDelta)`.
    pub fn get_progress(&self, mut tick_delta: f32) -> f32 {
        if tick_delta > 1.0 {
            tick_delta = 1.0;
        }
        self.last_progress + (self.progress - self.last_progress) * tick_delta
    }
}

#[derive(Clone, Debug)]
pub enum BlockEntity {
    Chest(ChestBlockEntity),
    MobSpawner(MobSpawner),
    Dispenser(DispenserBlockEntity),
    Furnace(FurnaceBlockEntity),
    /// `MovingBlockEntity` ("Piston").
    Piston(MovingRef),
}

/// The `Items` list (slot byte + stack) and the custom name, as chests and dispensers write them.
/// `allow_empty`: whether an empty custom name is still written (the dispenser tests only for null).
fn write_inventory(nbt: &mut NbtCompound, inventory: &[Option<ItemStack>], custom_name: &Option<JString>, allow_empty: bool) {
    let mut list = NbtList::new();
    for (slot, item) in inventory.iter().enumerate() {
        if let Some(item) = item {
            let mut e = NbtCompound::new();
            e.put("Slot", Nbt::Byte(slot as i8));
            item.write_nbt(&mut e);
            list.add(Nbt::Compound(e));
        }
    }
    nbt.put("Items", Nbt::List(list));
    if let Some(name) = custom_name {
        if allow_empty || !name.0.is_empty() {
            nbt.put("CustomName", Nbt::String(name.clone()));
        }
    }
}

impl BlockEntity {
    /// `BlockEntityProvider.createBlockEntity` for a block id (None: the block has no block entity ported).
    pub fn create(block: i32) -> Option<Self> {
        match block {
            54 => Some(BlockEntity::Chest(ChestBlockEntity::default())),
            52 => Some(BlockEntity::MobSpawner(MobSpawner::default())),
            23 => Some(BlockEntity::Dispenser(DispenserBlockEntity::default())),
            61 | 62 => Some(BlockEntity::Furnace(FurnaceBlockEntity::default())),
            _ => None,
        }
    }

    /// `writeNbt(nbt)`: `BlockEntity.writeNbt` (id from `TYPE_TO_ID`, x, y, z), then the subclass's fields.
    pub fn write_nbt(&mut self, x: i32, y: i32, z: i32) -> NbtCompound {
        let mut nbt = NbtCompound::new();
        let id = match self {
            BlockEntity::Chest(_) => "Chest",
            BlockEntity::MobSpawner(_) => "MobSpawner",
            BlockEntity::Dispenser(_) => "Trap",
            BlockEntity::Furnace(_) => "Furnace",
            BlockEntity::Piston(_) => "Piston",
        };
        nbt.put("id", Nbt::String(JString::from(id)));
        nbt.put("x", Nbt::Int(x));
        nbt.put("y", Nbt::Int(y));
        nbt.put("z", Nbt::Int(z));
        match self {
            BlockEntity::Chest(c) => write_inventory(&mut nbt, &c.inventory, &c.custom_name, false),
            BlockEntity::Dispenser(d) => write_inventory(&mut nbt, &d.inventory, &d.custom_name, true),
            BlockEntity::Furnace(f) => {
                nbt.put("BurnTime", Nbt::Short(f.fuel_time as i16));
                nbt.put("CookTime", Nbt::Short(f.cook_time as i16));
                write_inventory(&mut nbt, &f.inventory, &f.custom_name, false);
            }
            BlockEntity::Piston(p) => {
                let p = p.lock().unwrap();
                nbt.put("blockId", Nbt::Int(p.moved_block));
                nbt.put("blockData", Nbt::Int(p.moved_metadata));
                nbt.put("facing", Nbt::Int(p.facing));
                nbt.put("progress", Nbt::Float(p.last_progress));
                nbt.put("extending", Nbt::Byte(p.extending as i8));
            }
            BlockEntity::MobSpawner(s) => {
                // getType(): with no next entry, "Minecart" becomes "MinecartRideable" (stored back)
                if s.entity_type == "Minecart" {
                    s.entity_type = "MinecartRideable".into();
                }
                nbt.put("EntityId", Nbt::String(JString::from(s.entity_type.as_str())));
                nbt.put("Delay", Nbt::Short(s.delay as i16));
                nbt.put("MinSpawnDelay", Nbt::Short(s.min_spawn_delay as i16));
                nbt.put("MaxSpawnDelay", Nbt::Short(s.max_spawn_delay as i16));
                nbt.put("SpawnCount", Nbt::Short(s.spawn_count as i16));
                nbt.put("MaxNearbyEntities", Nbt::Short(s.max_nearby_entities as i16));
                nbt.put("RequiredPlayerRange", Nbt::Short(s.required_player_range as i16));
                nbt.put("SpawnRange", Nbt::Short(s.spawn_range as i16));
            }
        }
        nbt
    }
}
