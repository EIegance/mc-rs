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
    /// `doubleChest`: `updateShape` has looked at the four neighbours (west, east, north, south) since the last
    /// `clearBlockCache`.
    pub shape_checked: bool,
    pub neighbors: [Option<(i32, i32, i32)>; 4],
    /// `viewerCount`, the lid (`animationProgress`, `lastAnimationProgress`), `ticks`.
    pub viewers: i32,
    pub progress: f32,
    pub last_progress: f32,
    pub ticks: i32,
    /// `chestType`: -1 until `getChestType()` reads it from the block (0 a chest, 1 a trapped chest); then kept.
    pub chest_type: i32,
}

impl Default for ChestBlockEntity {
    fn default() -> Self {
        Self { inventory: vec![None; 27], custom_name: None, shape_checked: false, neighbors: [None; 4], viewers: 0, progress: 0.0, last_progress: 0.0, ticks: 0, chest_type: -1 }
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

/// `EnderChestBlockEntity`: the lid (`animationProgress`, `lastAnimationProgress`), `viewerCount` and `ticks`.
#[derive(Clone, Debug, Default)]
pub struct EnderChestBlockEntity {
    pub progress: f32,
    pub last_progress: f32,
    pub viewers: i32,
    pub ticks: i32,
}

/// `MobSpawner.Entry`: a weighted spawn potential, or the next entry (`SpawnData`): the entity's NBT properties merged into
/// the new entity, and its type.
#[derive(Clone, Debug)]
pub struct SpawnEntry {
    pub weight: i32,
    pub properties: Option<NbtCompound>,
    pub kind: String,
}

impl SpawnEntry {
    /// `MobSpawner.Entry(nbt)`: from a `SpawnPotentials` element.
    pub fn from_potential(n: &NbtCompound) -> Self {
        let weight = n.get_int("Weight").unwrap_or(0);
        // (`getCompound` of a missing key is an empty compound: `Properties` is always written back)
        let properties = Some(n.get_compound("Properties").cloned().unwrap_or_default());
        let mut kind = n.get_string("Type").map_or(String::new(), |s| s.to_string());
        if kind == "Minecart" {
            kind = Self::minecart_kind(properties.as_ref());
        }
        Self { weight, properties, kind }
    }

    /// `MobSpawner.Entry(nbt, type)`: from `SpawnData`.
    pub fn from_data(n: &NbtCompound, kind: &str) -> Self {
        let mut kind = kind.to_string();
        if kind == "Minecart" {
            kind = Self::minecart_kind(Some(n));
        }
        Self { weight: 1, properties: Some(n.clone()), kind }
    }

    fn minecart_kind(properties: Option<&NbtCompound>) -> String {
        match properties {
            Some(p) => match p.get_int("Type").unwrap_or(0) {
                0 => "MinecartRideable".into(),
                1 => "MinecartChest".into(),
                2 => "MinecartFurnace".into(),
                _ => "Minecart".into(),
            },
            None => "MinecartRideable".into(),
        }
    }

    /// `Entry.toNbt()`.
    pub fn to_nbt(&self) -> NbtCompound {
        let mut n = NbtCompound::new();
        if let Some(p) = &self.properties {
            n.put("Properties", Nbt::Compound(p.clone()));
        }
        n.put("Type", Nbt::String(JString::from(self.kind.as_str())));
        n.put("Weight", Nbt::Int(self.weight));
        n
    }
}

/// `MobSpawner` (the spawner logic of `MobSpawnerBlockEntity`) with its defaults, spawn potentials and the next entry.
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
    /// `spawnPotentials` (None: null) and `nextEntry`.
    pub potentials: Option<Vec<SpawnEntry>>,
    pub next_entry: Option<SpawnEntry>,
    /// `rotation` / `lastRotation`: the client's spin of the display mob (`MobSpawner.tick` on a client).
    pub rotation: f64,
    pub last_rotation: f64,
    /// Counts `readNbt` calls: the client drops its display entity (`displayEntity = null`) on each one, the renderer's cache of it
    /// is keyed by this.
    pub display_serial: u32,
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
            potentials: None,
            next_entry: None,
            rotation: 0.0,
            last_rotation: 0.0,
            display_serial: 0,
        }
    }
}

impl MobSpawner {
    /// `MobSpawner.getType()`: the next entry's type, else the spawner's own ("Minecart" becomes "MinecartRideable", stored).
    pub fn get_type(&mut self) -> String {
        match &self.next_entry {
            None => {
                if self.entity_type == "Minecart" {
                    self.entity_type = "MinecartRideable".into();
                }
                self.entity_type.clone()
            }
            Some(e) => e.kind.clone(),
        }
    }
}

impl MobSpawner {
    /// `MobSpawner.writeNbt(nbt)`: the spawner's fields over the tag (the block entity's id and position come first).
    pub fn write_nbt_into(&mut self, nbt: &mut NbtCompound) {
        let s = self;
        // getType(): with no next entry, "Minecart" becomes "MinecartRideable" (stored back)
        let kind = s.get_type();
        nbt.put("EntityId", Nbt::String(JString::from(kind.as_str())));
        nbt.put("Delay", Nbt::Short(s.delay as i16));
        nbt.put("MinSpawnDelay", Nbt::Short(s.min_spawn_delay as i16));
        nbt.put("MaxSpawnDelay", Nbt::Short(s.max_spawn_delay as i16));
        nbt.put("SpawnCount", Nbt::Short(s.spawn_count as i16));
        nbt.put("MaxNearbyEntities", Nbt::Short(s.max_nearby_entities as i16));
        nbt.put("RequiredPlayerRange", Nbt::Short(s.required_player_range as i16));
        nbt.put("SpawnRange", Nbt::Short(s.spawn_range as i16));
        if let Some(e) = &s.next_entry {
            if let Some(p) = &e.properties {
                nbt.put("SpawnData", Nbt::Compound(p.copy()));
            }
        }
        let has_potentials = s.potentials.as_ref().is_some_and(|p| !p.is_empty());
        if s.next_entry.is_some() || has_potentials {
            let mut list = NbtList::new();
            match &s.potentials {
                Some(p) if !p.is_empty() => {
                    for e in p {
                        list.add(Nbt::Compound(e.to_nbt()));
                    }
                }
                _ => list.add(Nbt::Compound(s.next_entry.as_ref().expect("a next entry").to_nbt())),
            }
            nbt.put("SpawnPotentials", Nbt::List(list));
        }
    }
}

/// `DispenserBlockEntity`: 9 slots, max stack size 64.
#[derive(Clone, Debug)]
pub struct DispenserBlockEntity {
    pub inventory: Vec<Option<ItemStack>>,
    pub custom_name: Option<JString>,
    /// The block entity's own `new Random()` (unseeded in vanilla): None until the oracle pins it; firing refuses then.
    pub random: Option<mc_jvm::JavaRandom>,
}

impl Default for DispenserBlockEntity {
    fn default() -> Self {
        Self { inventory: vec![None; 9], custom_name: None, random: None }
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
    /// `totalFuelTime` (`currentItemBurnTime`): the burn time of the last fuel taken (not saved).
    pub total_fuel_time: i32,
    pub custom_name: Option<JString>,
}

impl Default for FurnaceBlockEntity {
    fn default() -> Self {
        Self { inventory: vec![None; 3], fuel_time: 0, cook_time: 0, total_fuel_time: 0, custom_name: None }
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

/// `HopperBlockEntity`: 5 slots and the transfer cooldown (-1 when new); the logic is in `world::hoppers`.
#[derive(Clone, Debug)]
pub struct HopperBlockEntity {
    pub inventory: Vec<Option<ItemStack>>,
    pub transfer_cooldown: i32,
    pub custom_name: Option<JString>,
}

impl Default for HopperBlockEntity {
    fn default() -> Self {
        Self { inventory: vec![None; 5], transfer_cooldown: -1, custom_name: None }
    }
}

/// `BrewingStandBlockEntity` ("Cauldron"): 4 slots and the brew timer.
#[derive(Clone, Debug)]
pub struct BrewingStandBlockEntity {
    pub inventory: Vec<Option<ItemStack>>,
    pub timer: i32,
    pub custom_name: Option<JString>,
    /// `ingredient`: the id of the ingredient the running brew started with (not saved).
    pub ingredient: i32,
    /// `hasPotion`: the potion slots' bits last written to the block's metadata (not saved: 0 after a load).
    pub has_potion: i32,
}

impl Default for BrewingStandBlockEntity {
    fn default() -> Self {
        Self { inventory: vec![None; 4], timer: 0, custom_name: None, ingredient: 0, has_potion: 0 }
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
    /// `DropperBlockEntity` ("Dropper"): a dispenser's data.
    Dropper(DispenserBlockEntity),
    /// `SignBlockEntity`: four lines (cut to 15 UTF-16 units when read), `editable` (true when created, false when read
    /// from NBT, set false by nothing else here: the vanilla server leaves it true after an edit) and the `player` (the
    /// entity id of the one who may edit it: set by `openSignEditor`).
    Sign { lines: [JString; 4], editable: bool, player: Option<u64> },
    /// `NoteBlockBlockEntity` ("Music"): the note 0..24.
    /// `NoteBlockBlockEntity`: the note (0..24) and `powered` (not saved).
    Note { note: i8, powered: bool },
    /// `SkullBlockEntity`.
    Skull { skull_type: i32, rotation: i32, extra_type: JString },
    /// `BeaconBlockEntity`: `levels` (-1 until the first `updateLevels`), the effects chosen, `active` (sky access and a
    /// pyramid), the one payment slot and the custom name (the last two are not saved).
    Beacon { levels: i32, primary: i32, secondary: i32, active: bool, inventory: Option<ItemStack>, custom_name: Option<String> },
    /// `CommandBlockBlockEntity` ("Control").
    Command { command: JString, success_count: i32, name: JString },
    /// `ComparatorBlockEntity`: the output signal.
    Comparator(i32),
    /// `EnchantingTableBlockEntity`.
    EnchantTable(Option<JString>),
    /// `EnderChestBlockEntity`: the lid and the viewers (the items are the players').
    EnderChest(EnderChestBlockEntity),
    /// `DaylightDetectorBlockEntity` ("DLDetector"), `EndPortalBlockEntity` ("Airportal").
    DaylightDetector,
    EndPortal,
    /// `JukeboxBlock.JukeboxBlockEntity` ("RecordPlayer").
    RecordPlayer(Option<ItemStack>),
    Hopper(HopperBlockEntity),
    /// `BrewingStandBlockEntity` ("Cauldron").
    BrewingStand(BrewingStandBlockEntity),
    /// SPAWN-SONAR: the Sonar's fuel (redstone dust) and its burn / re-ping counters ("Sonar").
    Sonar(crate::sonar::SonarBlockEntity),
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
            // a trapped chest holds a plain chest entity, and so does the VOX barrel (207)
            146 | 207 => Some(BlockEntity::Chest(ChestBlockEntity::default())),
            158 => Some(BlockEntity::Dropper(DispenserBlockEntity::default())),
            63 | 68 => Some(BlockEntity::Sign { lines: std::array::from_fn(|_| JString::new()), editable: true, player: None }),
            25 => Some(BlockEntity::Note { note: 0, powered: false }),
            144 => Some(BlockEntity::Skull { skull_type: 0, rotation: 0, extra_type: JString::new() }),
            138 => Some(BlockEntity::Beacon { levels: -1, primary: 0, secondary: 0, active: false, inventory: None, custom_name: None }),
            137 => Some(BlockEntity::Command { command: JString::new(), success_count: 0, name: JString::from("@") }),
            149 | 150 => Some(BlockEntity::Comparator(0)),
            116 => Some(BlockEntity::EnchantTable(None)),
            130 => Some(BlockEntity::EnderChest(EnderChestBlockEntity::default())),
            151 | 205 => Some(BlockEntity::DaylightDetector),
            119 => Some(BlockEntity::EndPortal),
            84 => Some(BlockEntity::RecordPlayer(None)),
            154 => Some(BlockEntity::Hopper(HopperBlockEntity::default())),
            117 => Some(BlockEntity::BrewingStand(BrewingStandBlockEntity::default())),
            crate::sonar::SONAR => Some(BlockEntity::Sonar(Default::default())),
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
            BlockEntity::Dropper(_) => "Dropper",
            BlockEntity::Sign { .. } => "Sign",
            BlockEntity::Note { .. } => "Music",
            BlockEntity::Skull { .. } => "Skull",
            BlockEntity::Beacon { .. } => "Beacon",
            BlockEntity::Command { .. } => "Control",
            BlockEntity::Comparator(_) => "Comparator",
            BlockEntity::EnchantTable(_) => "EnchantTable",
            BlockEntity::EnderChest(_) => "EnderChest",
            BlockEntity::DaylightDetector => "DLDetector",
            BlockEntity::EndPortal => "Airportal",
            BlockEntity::RecordPlayer(_) => "RecordPlayer",
            BlockEntity::Hopper(_) => "Hopper",
            BlockEntity::BrewingStand(_) => "Cauldron",
            BlockEntity::Sonar(_) => "Sonar",
        };
        nbt.put_key(crate::nbt_key!("id"), Nbt::String(JString::from(id)));
        nbt.put_key(crate::nbt_key!("x"), Nbt::Int(x));
        nbt.put_key(crate::nbt_key!("y"), Nbt::Int(y));
        nbt.put_key(crate::nbt_key!("z"), Nbt::Int(z));
        match self {
            BlockEntity::Chest(c) => write_inventory(&mut nbt, &c.inventory, &c.custom_name, false),
            BlockEntity::Dispenser(d) => write_inventory(&mut nbt, &d.inventory, &d.custom_name, true),
            BlockEntity::Furnace(f) => {
                nbt.put("BurnTime", Nbt::Short(f.fuel_time as i16));
                nbt.put("CookTime", Nbt::Short(f.cook_time as i16));
                write_inventory(&mut nbt, &f.inventory, &f.custom_name, false);
            }
            BlockEntity::Dropper(d) => write_inventory(&mut nbt, &d.inventory, &d.custom_name, true),
            BlockEntity::Sign { lines, .. } => {
                for (i, l) in lines.iter().enumerate() {
                    nbt.put(JString::from(format!("Text{}", i + 1).as_str()), Nbt::String(l.clone()));
                }
            }
            BlockEntity::Note { note, .. } => nbt.put("note", Nbt::Byte(*note)),
            BlockEntity::Skull { skull_type, rotation, extra_type } => {
                nbt.put("SkullType", Nbt::Byte((*skull_type & 0xFF) as u8 as i8));
                nbt.put("Rot", Nbt::Byte((*rotation & 0xFF) as u8 as i8));
                nbt.put("ExtraType", Nbt::String(extra_type.clone()));
            }
            BlockEntity::Beacon { levels, primary, secondary, .. } => {
                nbt.put("Primary", Nbt::Int(*primary));
                nbt.put("Secondary", Nbt::Int(*secondary));
                nbt.put("Levels", Nbt::Int(*levels));
            }
            BlockEntity::Command { command, success_count, name } => {
                nbt.put("Command", Nbt::String(command.clone()));
                nbt.put("SuccessCount", Nbt::Int(*success_count));
                nbt.put("CustomName", Nbt::String(name.clone()));
            }
            BlockEntity::Comparator(o) => nbt.put("OutputSignal", Nbt::Int(*o)),
            BlockEntity::EnchantTable(name) => {
                if let Some(n) = name {
                    if !n.0.is_empty() {
                        nbt.put("CustomName", Nbt::String(n.clone()));
                    }
                }
            }
            BlockEntity::EnderChest(_) | BlockEntity::DaylightDetector | BlockEntity::EndPortal => {}
            BlockEntity::RecordPlayer(record) => {
                if let Some(r) = record {
                    let mut item = NbtCompound::new();
                    r.write_nbt(&mut item);
                    nbt.put("RecordItem", Nbt::Compound(item));
                    nbt.put("Record", Nbt::Int(r.id));
                }
            }
            BlockEntity::Hopper(h) => {
                write_inventory(&mut nbt, &h.inventory, &h.custom_name, false);
                nbt.put("TransferCooldown", Nbt::Int(h.transfer_cooldown));
            }
            BlockEntity::BrewingStand(b) => {
                nbt.put("BrewTime", Nbt::Short(b.timer as i16));
                write_inventory(&mut nbt, &b.inventory, &b.custom_name, false);
            }
            BlockEntity::Sonar(s) => {
                nbt.put("BurnTime", Nbt::Short(s.burn as i16));
                nbt.put("RepingTime", Nbt::Short(s.reping as i16));
                write_inventory(&mut nbt, std::slice::from_ref(&s.fuel), &None, false);
            }
            BlockEntity::Piston(p) => {
                let p = p.lock().unwrap();
                nbt.put("blockId", Nbt::Int(p.moved_block));
                nbt.put("blockData", Nbt::Int(p.moved_metadata));
                nbt.put("facing", Nbt::Int(p.facing));
                nbt.put("progress", Nbt::Float(p.last_progress));
                nbt.put("extending", Nbt::Byte(p.extending as i8));
            }
            BlockEntity::MobSpawner(s) => s.write_nbt_into(&mut nbt),
        }
        nbt
    }
}
