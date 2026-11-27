//! `net.minecraft.world.World` core: block access across chunks, `setBlockWithMetadata` (with
//! `WorldChunk.setBlockWithMetadataAt` and its height-map bookkeeping) and the light engine (`checkLight`,
//! `updateLight`, `findLight`), bug-for-bug.
//!
//! Block callbacks (`beforeRemoved`, `onRemoved`, `onAdded`, `neighborChanged`) are ported per block; blocks whose
//! callbacks are not ported yet, block entities and the tick-time gap re-check (`lightGaps`) are refused (panic), so
//! nothing silently diverges. Neighbour updates and liquids: [`liquid`]. Unloaded chunks: the server's chunk cache loads or generates them on any
//! access (`ServerChunkCache.forceLoad` is always true), which is not modelled yet, so such accesses panic.

use crate::nbt::NbtCompound;
use std::collections::HashMap;

use crate::biome::Biome;
use crate::block::{self, Material};
use crate::chunk::{Chunk, Section, TickEntry};
use mc_worldgen_config::WorldBounds;
use crate::overworld::OverworldGenerator;
use crate::tree::LargeOakTreeFeature;
use mc_jvm::JavaRandom;

mod rules;
mod block_entities;
mod liquid;
mod redstone;
mod redstone_io;
mod block_use;
mod item_use;
mod village_blocks;
mod villagers;
pub mod vox;
mod trade;
pub mod vox_view;
mod tick;
mod light_engine;
mod relight_ext;
mod siege;
mod golems;
mod zombies;
mod drops;
mod entities;
pub use entities::{class_table, section_class, EntityColumn, SectionEntry, ENTITY_CLASS, SHAPE_CLASS};
mod chunk_cache;
mod band_load;
mod band_biomes;
mod beta_pop;
pub mod biome_mobs;
mod band_light;
pub use band_load::{BandLoad, BandLoadConfig, BandStatus, DeepFill};
mod chunk_lookup;
mod deep_hunt;
pub use deep_hunt::DeepRules;
mod dormant;
pub use dormant::{MobPerf, MobPerfStats};
mod players;
mod spectator;
mod bp_stats;
mod client_player;
mod walk;
pub use walk::{PlayerTravel, WalkClient, WalkInput, WalkKeys};
mod beds;
mod hazards;
/// `Entity.getName()` of a mob kind (`entity.<key>.name`): what a name tag shows when a mob has no custom name.
pub use hazards::mob_name as mob_display_name;
mod sb;
pub mod storage;
mod prefetch;
pub mod mining;
pub mod chests;
mod explosion;
mod bedrock_tnt;
mod vec3_pool;
mod ray_shapes;
pub(crate) mod leash;
pub mod client_predict;
mod mob_items;
mod tools;
mod hoppers;
mod dispense;
mod fireworks;
mod spawn_eggs;
pub mod summon;
mod locate;
mod egg_baby;
pub mod signs;
mod projectiles;
mod fishing;
mod fishing_modern;
mod bp_sponge;
mod bp_blocks;
mod vox_barrel;
mod bp_dust;
mod bp_observer;
mod jukebox_auto;
pub mod client_ticks;
pub mod client_mobs;
pub mod net_smooth;
mod potions;
mod brewing;
mod mobs;
pub mod variants;
mod loot_sites;
pub mod ai;
pub use explosion::{stairs_ray_shape, RayHit};
pub use vec3_pool::Vec3Pool;
mod items;
mod orbs;
mod spawner;
mod monsters;
mod enchanting;
mod old_ai;
pub mod dmd;
mod dmd_parkour;
mod dmd_pursuit;
mod combat;
mod protection;
mod targets;
mod pets;
mod horses;
mod fire;
mod lightning;
mod portal;
mod nether_mobs;
mod the_end;
mod dragon;
mod wither;
pub use portal::PortalSubject;
pub use dragon::{dragon_part_id, dragon_part_of, part_shape as dragon_part_shape, DragonDamage};
pub mod dimension;
pub mod effects;
pub mod pistons;
mod random_ticks;
pub use tick::Weather;
mod rails;
mod vehicles;
mod boats;
mod boats_modern;
pub use boats_modern::DriveMove;
mod hanging;
mod anvil;
mod reinforce;
mod silverfish;
mod mob_spawner;
mod witch;
mod ocelot;
mod beacon;
mod pig_ride;
mod horse_ride;
mod horse_inv;
pub mod maps;
pub use maps::{FILLED_MAP, MapData, MapDecoration, MapFrame, MapHolder};
pub use horse_inv::is_horse_armor;
pub use orbs::OrbPlayer;
pub use vehicles::is_rail;

/// `LightType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightType {
    Sky,
    Block,
}

impl LightType {
    /// `defaultValue`: 15 for sky, 0 for block light.
    pub fn default_value(self) -> i32 {
        match self {
            LightType::Sky => 15,
            LightType::Block => 0,
        }
    }
}

/// Vanilla's chunk radius around a player that gets random ticks (`World.purgeTickingChunks`: `int var5 = 7`; the mob spawner's
/// `NaturalSpawner.tick` uses one more, `var9 = 8`). The default of [`World::simulation_distance`].
pub const VANILLA_SIMULATION_DISTANCE: i32 = 7;
/// Band-row relights a client keeps to light again after the server's light snapshot (DESYNC-3), and how long they stay in it (6 seconds).
const BAND_EDITS_KEPT: usize = 64;
const BAND_EDITS_TICKS: i64 = 120;
/// The extension setting's accepted values (a bigger one generates chunks far outside the view distance).
pub const SIMULATION_DISTANCE_RANGE: std::ops::RangeInclusive<i32> = 1..=15;
/// The block-light limit of the extension `monster-spawn-max-light` (the block light only, not the sky's): vanilla's check compares the
/// combined, sky-darkened brightness with `nextInt(8)`, which is at most 7, so a block light of 7 or more never matters. 7 is vanilla.
/// The default of [`World::monster_spawn_block_light_limit`].
pub const VANILLA_MONSTER_SPAWN_BLOCK_LIGHT_LIMIT: i32 = 7;
/// The extension `monster-spawn-max-light` accepts 0..=15 (above 7 changes nothing: vanilla's threshold never exceeds 7).
pub const MONSTER_SPAWN_BLOCK_LIGHT_LIMIT_RANGE: std::ops::RangeInclusive<i32> = 0..=15;

/// The extension mob caps (`mob-cap-*` of server.properties; not vanilla properties). Vanilla's `MobCategory` caps are 70 monsters, 10
/// creatures, 15 ambient and 5 water creatures; `NaturalSpawner.tick` skips a category whose count of (non-persistent) mobs is above
/// `cap * chunks / 256` (integer division; `chunks` = the chunks of every player's spawning square, the edge ring included: 289 for one
/// player at the default simulation distance). [`MobCaps::VANILLA`] (the `Default`) is byte-identical to vanilla.
///
/// The optional split (`split_monsters`, default off) replaces the monster cap by two pools: monsters whose feet block has sky light
/// above 0 count against `monster_surface`, the others (sky light exactly 0: [`World::is_underground`]) against `monster_underground`;
/// a spawn spot is judged by the same test at its own position, so a full pool stops only its own spots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MobCaps {
    /// `MobCategory.monster`: 70 in vanilla.
    pub monster: i32,
    /// `MobCategory.creature` (animals): 10 in vanilla.
    pub creature: i32,
    /// `MobCategory.ambient` (bats): 15 in vanilla.
    pub ambient: i32,
    /// `MobCategory.waterCreature` (squid): 5 in vanilla.
    pub water: i32,
    /// Split the monster cap in two pools by sky exposure. False (vanilla): `monster` alone.
    pub split_monsters: bool,
    /// The pool of monsters (and spawn spots) that can see the sky; only with `split_monsters`. Default 70 (as `monster`).
    pub monster_surface: i32,
    /// The pool of monsters (and spawn spots) under blocks; only with `split_monsters`. Default 70 (as `monster`).
    pub monster_underground: i32,
    /// The third cap, for the Deep (`deep-mob-cap`; only in a world whose bounds reach below y 0): the Deep (y < 0) has its own caps below, counted
    /// from the mobs standing in it and scaled by the chunks of the players in it; the part above is capped and scaled by the players above. False
    /// (or a world without a Deep): the one pool of vanilla, deep band attempts for every player.
    pub deep_cap: bool,
    /// `monster` for the Deep; only with `deep_cap`. Default 70.
    pub deep_monster: i32,
    /// `creature` for the Deep. Default 10.
    pub deep_creature: i32,
    /// `ambient` for the Deep. Default 15.
    pub deep_ambient: i32,
    /// `water` for the Deep. Default 5.
    pub deep_water: i32,
}

impl MobCaps {
    /// Vanilla 1.6.4's caps, no split (the Deep cap is on but acts only in a world that has a Deep).
    pub const VANILLA: MobCaps = MobCaps { monster: 70, creature: 10, ambient: 15, water: 5, split_monsters: false, monster_surface: 70, monster_underground: 70, deep_cap: true, deep_monster: 70, deep_creature: 10, deep_ambient: 15, deep_water: 5 };
    /// The values the extension keys accept (0 = that kind never spawns naturally; the top keeps `cap * chunks` far from overflow).
    pub const RANGE: std::ops::RangeInclusive<i32> = 0..=1000;

    /// `NaturalSpawner.tick`'s test, `count > cap * chunks / 256` (integer division): the pool is full and spawns nothing this tick.
    /// `chunks` is the size of the spawner's chunk map (289 for one player at the default simulation distance, so vanilla's 70 monsters
    /// allow 79). A cap of 0 (extension values only) switches the pool off: vanilla's test would still let the first group through.
    pub fn exceeded(cap: i32, chunks: i32, count: i32) -> bool {
        cap <= 0 || count > cap * chunks / 256
    }
}

impl Default for MobCaps {
    fn default() -> Self {
        Self::VANILLA
    }
}

/// `Directions.X_OFFSET` / `Y_OFFSET` / `Z_OFFSET` (down, up, north, south, west, east).
const DX: [i32; 6] = [0, 0, 0, 0, -1, 1];
const DY: [i32; 6] = [-1, 1, 0, 0, 0, 0];
const DZ: [i32; 6] = [0, 0, -1, 1, 0, 0];

/// Blocks whose removal callbacks (`beforeRemoved`, `onRemoved`) are no-ops or ported, and which have no block
/// entity: the blocks `set_block_with_metadata` may replace. Checked class by class: Block (incl. bedrock), StoneBlock, DirtBlock,
/// GrassBlock, TransparentBlock, OreBlock, RedstoneOreBlock, ClayBlock, PlantBlock, TallPlantBlock, DeadBushBlock,
/// MushroomPlantBlock, CactusBlock, SugarCaneBlock, LilyPadBlock, SnowLayerBlock, FallingBlock, PumpkinBlock,
/// VineBlock, CocoaBlock (+ HorizontalFacingBlock), SaplingBlock, MushroomBlock (huge mushroom), MyceliumBlock,
/// SandstoneBlock, StoneSlabBlock (+ SlabBlock), InfestedBlock, emerald OreBlock, the liquids (only `onAdded`); ported: leaves and logs (`onRemoved`, see [`World::leaves_on_removed`] /
/// [`World::log_on_removed`]); chest and mob spawner (`World::block_entity_on_removed`). Strongholds: double slab,
/// bookshelf, doors, ladder, iron bars, stone bricks, end portal frame (no callbacks); stairs (`StairsBlock.onRemoved`
/// is the base block's: cobblestone, stone bricks); the stone button unpowered (a pressed one panics).
/// Soul sand, melon, stems, nether wart: no `onRemoved` (Block's no-op).
const REMOVABLE: [i32; 164] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30,
    31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61,
    62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93,
    94, 95, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124, 125,
    126, 127, 128, 129, 130, 131, 132, 133, 134, 135, 136, 137, 138, 139, 140, 141, 142, 143, 144, 145, 146, 147, 148, 149, 150, 151, 152, 153, 154, 155, 156, 157,
    158, 159, 170, 171, 172, 173,
];

/// Blocks whose `onAdded` is a no-op or ported (all block entities: `BlockWithBlockEntity.onAdded` is a no-op;
/// the end portal's `onAdded` removes the block only outside the overworld, the only dimension the port has): the blocks
/// `set_block_with_metadata` may place. Ported: falling blocks (schedule a tick), pumpkin (golem checks), the
/// liquids (`LiquidBlock.onAdded` incl. lava hardening; flowing liquids schedule a tick, run at once with
/// `doTicksImmediately`). Cobblestone, mossy cobblestone, obsidian, netherrack: no callbacks. Mob spawner and chest:
/// their block entity is created by `get_block_entity` (`ChestBlock.onAdded` is ported).
/// Strongholds: double slab, bookshelf, doors, ladder, iron bars, stone bricks, end portal frame, stone button (no
/// `onAdded`); stairs (`StairsBlock.onAdded`: its own `neighborChanged`, not overridden, then the base block's).
/// Soul sand, melon, stems, nether wart: no `onAdded` (Block's no-op).
const PLACEABLE: [i32; 164] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30,
    31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61,
    62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93,
    94, 95, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124, 125,
    126, 127, 128, 129, 130, 131, 132, 133, 134, 135, 136, 137, 138, 139, 140, 141, 142, 143, 144, 145, 146, 147, 148, 149, 150, 151, 152, 153, 154, 155, 156, 157,
    158, 159, 170, 171, 172, 173,
];

/// WG-PERF-1: `ids.contains(&id)` for the two lists above as a bitmap lookup (the list scan cost up to 164 compares for
/// every block written, twice). Ids outside 0..4096 are in neither list.
const fn id_bitmap(ids: &[i32]) -> [u64; 64] {
    let mut m = [0u64; 64];
    let mut i = 0;
    while i < ids.len() {
        m[(ids[i] >> 6) as usize] |= 1u64 << (ids[i] & 63);
        i += 1;
    }
    m
}
static REMOVABLE_MAP: [u64; 64] = id_bitmap(&REMOVABLE);
static PLACEABLE_MAP: [u64; 64] = id_bitmap(&PLACEABLE);

/// The blocks `set_block_in_chunk` runs an `onRemoved` for when they are replaced (besides those with a block entity):
/// every branch of the chain there. Any other old block takes no callback.
static REMOVED_CALLBACK_MAP: [u64; 64] =
    id_bitmap(&[18, 17, 76, 66, 27, 28, 157, 55, 132, 131, 69, 70, 72, 147, 148, 93, 94, 149, 150, 34, 36, 77, 143, 203]);
/// The blocks `set_block_in_chunk` runs an `onAdded` chain for (the arms of that chain; the block entity and the pumpkin
/// follow it separately).
static ADDED_CALLBACK_MAP: [u64; 64] = id_bitmap(&[
    12, 13, 145, 122, 8, 9, 10, 11, 54, 146, 119, 50, 75, 76, 66, 27, 28, 157, 55, 132, 29, 33, 93, 94, 149, 150, 23, 158, 61, 62, 46,
    51, 123, 124, 154,
]);

#[inline(always)]
fn in_bitmap(m: &[u64; 64], id: i32) -> bool {
    (id as u32) < 4096 && m[(id >> 6) as usize] >> (id & 63) & 1 != 0
}

/// `Block.LEAVES` (LeavesBlock: `onRemoved` flags nearby leaves for a decay check).
const LEAVES: i32 = 18;
/// `Block.LOG` (LogBlock: `onRemoved` flags unflagged leaves within 4 for a decay check).
const LOG: i32 = 17;

/// `FallingBlock` (sand, gravel; the anvil has its own class).
fn is_falling_block(id: i32) -> bool {
    id == 12 || id == 13 || id == 145
}

/// `Block.areEqual(a, b)`: `a == b`, or both registered and `BY_ID[a].is(b)`. Only redstone torches (75/76),
/// repeaters (93/94) and comparators (149/150) override `is`, counting their lit/unlit forms as one block.
pub fn blocks_equal(a: i32, b: i32) -> bool {
    if a == b {
        return true;
    }
    if a == 0 || b == 0 {
        return false;
    }
    // BY_ID[a], BY_ID[b]: ArrayIndexOutOfBoundsException outside 0..4095 (crafted save data only)
    if block::by_id(a).is_none() || block::by_id(b).is_none() {
        return false;
    }
    let pair = |id: i32| match id {
        75 | 76 => Some(75),
        93 | 94 => Some(93),
        149 | 150 => Some(149),
        _ => None,
    };
    match pair(a) {
        Some(p) => pair(b) == Some(p),
        None => false,
    }
}

fn in_world(x: i32, z: i32) -> bool {
    (-30000000..30000000).contains(&x) && (-30000000..30000000).contains(&z)
}

/// What `ServerWorld`'s listeners saw, in order: `notifyEntityAdded` / `notifyEntityRemoved` (the entity tracker's
/// input), `playSound`, and a living entity's `sendPickup`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EntityEvent {
    Added(u64),
    Removed(u64),
    /// `playSound(name, x, y, z, volume, pitch)`; a player's own sounds (`playSound(PlayerEntity, ...)`) are not sent to
    /// that player (`except`: its network id).
    Sound { name: &'static str, x: f64, y: f64, z: f64, volume: f32, pitch: f32, except: Option<i32> },
    /// `sendPickup(item, count)` by the player with entity id `player` (`item`: the item's network id).
    Pickup { item: i32, player: u64, count: i32 },
    /// `LivingEntity.tick`: an equipment slot changed (`EntityEquipmentPacket` to the trackers; id -1: empty).
    /// `tag`: the stack has a tag, the oldest entry of [`World::equipment_tags`].
    Equipment { entity: i32, slot: i32, id: i32, size: i32, meta: i32, tag: bool },
    /// `ServerWorld.doBlockEvents`: an event that happened (`BlockEventPacket` to the players within 64).
    BlockEvent { x: i32, y: i32, z: i32, block: i32, kind: i32, data: i32 },
    /// `World.doEntityEvent(entity, status)`: `EntityStatusPacket` to the trackers and, for a player, itself.
    Status { entity: i32, status: i8 },
    /// `ServerPlayerEntity.incrementStat` of a statistic that is not local (the player's entity id).
    Stat { player: u64, stat: i32, amount: i32 },
    /// `announceSleep` (gamerule, ours): after `trySleep` succeeded, `sleeping` of the `total` players of the overworld are
    /// asleep (`player`: the sleeper's entity id). The server puts the chat lines in every player's log.
    SleepAnnounce { player: u64, sleeping: i32, total: i32 },
    /// `PlayerManager.sendSystemMessage(text)`: a player's death message (`death.attack.<source>` with its name).
    DeathMessage { key: &'static str, player: u64, attacker: Option<&'static str>, item: Option<&'static str> },
    /// `bp_pet_death` (a backport, not 1.6.4): a named tamed pet's death message to its owner (a player's name, any case), the pet's name first.
    PetDeath { owner: &'static str, key: &'static str, name: &'static str, attacker: Option<&'static str> },
    /// A `GameEventPacket(event, 0)` to the player itself only (`ArrowEntity`: event 6, the shooter hit a player).
    GameEventTo { player: u64, event: i32 },
    /// An `EntityEventPacket` to the player itself only (the network handler's `sendPacket`).
    SelfStatus { player: u64, status: i8 },
    /// `bp_fishing` (modern `ServerLevel.sendParticles`, a `ParticleS2CPacket` to the players within 32 blocks): count 0 is one particle at the place with the
    /// offsets times `speed` as its velocity; above 0 that many, scattered by the offsets, with a speed of `speed`.
    Particle { name: &'static str, x: f64, y: f64, z: f64, ox: f32, oy: f32, oz: f32, speed: f32, count: i32 },
    /// `ServerWorld.tickWeather`: `isRaining()` changed - a `GameEventPacket` to every player (`begin`: it started, event
    /// 1; else it stopped, event 2).
    RainChanged { begin: bool },
    /// `EntityMap.sendPacketToAll(entity, EntityAnimationPacket)`: the trackers and the player itself.
    Animation { entity: i32, action: i32 },
    /// `LivingEntity.swingArm()`: `EntityMap.sendPacket(entity, EntityAnimationPacket(entity, 1))`, to the trackers only
    /// (not to the player itself).
    Swing { entity: i32 },
    /// `ServerPlayerEntity.addCritParticles(target)` (animation 6) or `addEnchantedCritParticles` (7) of the target, to
    /// the player's trackers and itself.
    CritAnimation { player: u64, target: i32, action: i32 },
    /// `World.doEvent(source, event, x, y, z, data)`: to the players within 64 but the source player (`except`: its
    /// network id).
    WorldEvent { event: i32, x: i32, y: i32, z: i32, data: i32, except: Option<i32> },
    /// `ServerWorld.explode`: an `ExplosionPacket` to every player within 64 blocks, with the destroyed blocks and that
    /// player's own velocity change (the oldest entry of [`World::explosions`]).
    Explosion,
    /// `World.doGlobalEvent(event, x, y, z, data)`: a `WorldEventPacket` (global) to every player of the server.
    GlobalEvent { event: i32, x: i32, y: i32, z: i32, data: i32 },
    /// `ServerPlayerEntity.openTraderMenu(villager, name)` after `villager.setCustomer(player)`: the server opens the trade
    /// menu (the player's entity id, the villager's).
    OpenTrader { player: u64, villager: u64 },
    /// `InventoryMinecartEntity.interact(player)`: `openChestMenu(cart)`, or `openHopperMinecartMenu(cart)` for a hopper cart.
    OpenCartMenu { player: u64, cart: u64, hopper: bool },
    /// `ServerPlayerEntity.openHorseMenu(horse, inventory)`: the server opens the horse menu (the player's entity id, the
    /// horse's).
    OpenHorseMenu { player: u64, horse: u64 },
    /// `ServerPlayerEntity.addMessage(key)`: a chat packet with the translated key, to the player.
    Message { player: u64, key: &'static str },
    /// `ServerPlayNetworkHandler.teleport(x, y, z, yaw, pitch)`, its network part (the entity was already moved).
    Teleport { player: u64, x: f64, y: f64, z: f64, yaw: f32, pitch: f32 },
    /// `ServerPlayerEntity.teleport(x, y, z)` of a player object that has left this world's entity map (an ender pearl's thrower: a
    /// player that quit or died and respawned): the handler it had moves the player object it serves now with the old object's
    /// angles, or does nothing when the connection is closed (`ghost`: the old object's entity id).
    GhostTeleport { ghost: u64, x: f64, y: f64, z: f64, yaw: f32, pitch: f32 },
    /// `ServerPlayerEntity.trySleep` succeeded: the `PlayerSleepPacket` to the trackers, the teleport, the packet again
    /// to the player.
    Sleep { player: u64, x: i32, y: i32, z: i32, px: f64, py: f64, pz: f64, yaw: f32, pitch: f32 },
    /// `ServerPlayerEntity.onStatusEffectApplied / Upgraded`: an `EntityStatusEffectPacket` (41) to the player itself.
    SelfEffect { player: u64, effect: i8, amplifier: i8, duration: i16 },
    /// `ServerPlayerEntity.onStatusEffectRemoved`: an `EntityRemoveStatusEffectPacket` (42) to the player itself.
    SelfEffectRemoved { player: u64, effect: i8 },
    /// `World.updateBlockMiningProgress(id, x, y, z, progress)`: a `BlockMiningProgressPacket` to the players within 32.
    MiningProgress { id: i32, x: i32, y: i32, z: i32, progress: i32 },
    /// `ServerPlayerEntity.startRiding`: an `AttachEntityPacket(0, player, vehicle)` to the player itself (`vehicle`: the
    /// vehicle's network id, none: -1).
    Attach { player: u64, vehicle: Option<i32> },
    /// `MobEntity.attachLeash / detachLeash`: an `AttachEntityPacket(1, mob, holder)` to the mob's trackers (`holder`: the
    /// holder's network id; none: let go).
    Leash { entity: i32, holder: Option<i32> },
    /// `ServerPlayerEntity.setMenu(playerMenu)` (a cauldron filling a bottle): the player's own menu is sent as it was
    /// (the oldest entry of [`World::menu_snapshots`]).
    PlayerMenuContents { player: u64 },
    /// `ServerWorld.addGlobalEntity(lightning)`: an `AddGlobalEntityPacket` (type 1) to the players of the dimension
    /// within 512 blocks.
    GlobalEntity { network_id: i32, x: f64, y: f64, z: f64 },
    /// `ServerScoreboard`: the oldest packet of [`World::scoreboard_packets`] goes to every player (D226).
    Scoreboard,
    /// `bp_dust_dots`: the redstone dust at the cell was switched to a cross (or back to a dot); `MCRS|Dust` to the players that have the chunk.
    DustCross { x: i32, y: i32, z: i32, cross: bool },
}

/// What an `ExplosionPacket` carries: the position, the power, the destroyed blocks and the velocity change of each
/// player hurt (player entity id, vector).
#[derive(Clone, Debug)]
pub struct ExplosionRecord {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub power: f32,
    pub blocks: Vec<(i32, i32, i32)>,
    pub velocities: Vec<(u64, (f64, f64, f64))>,
}

/// The server-side behaviour that hangs off entities the world ticks. A player's `ServerPlayerEntity.tick()` (the
/// menu, the chunk packets) runs inside `World.tickEntities`, so the server's state (which owns the packets) is
/// reached from there.
pub trait ServerHooks: std::any::Any {
    /// `notifyEntityAdded` / `notifyEntityRemoved` (the entity tracker), at the moment they happen.
    fn entity_event(&mut self, world: &mut World, event: EntityEvent);
    /// `ServerPlayerEntity.tick()`. `p` is the player being ticked (the world's own copy is stale until it is stored).
    fn player_tick(&mut self, world: &mut World, p: &mut crate::entity::PlayerEntity);
    /// `ServerWorld.tick()`'s `chunkMap.tick()`.
    fn chunk_map_tick(&mut self, world: &mut World);
    /// `CommandBlockBlockEntity.run(world)` of the command block at (x, y, z) on the server: `CommandHandler.run(blockEntity, command)`
    /// when command blocks are enabled, else 0. Returns the number of times the command ran (the block's success count).
    fn command_block_run(&mut self, world: &mut World, x: i32, y: i32, z: i32) -> i32;
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any;
}

/// `ChunkPos.toLong(x, z)`.
pub fn chunk_pos_to_long(x: i32, z: i32) -> i64 {
    (x as i64 & 0xffffffff) | ((z as i64 & 0xffffffff) << 32)
}

/// A player in another dimension as the fishing bobber of this world reads its thrower (`getItemInHand`, `removed`, `isAlive`,
/// `squaredDistanceTo`): the position, whether it lives, whether a fishing rod is in its hand.
#[derive(Clone, Debug)]
pub struct ForeignThrower {
    pub id: u64,
    pub pos: (f64, f64, f64),
    pub alive: bool,
    pub holds_rod: bool,
}

/// A cart taking a blast's damage: its entity id, its body and the pushes the blasts inside gave it.
pub type CartInFlight = (u64, crate::entity::EntityBase, Vec<(f64, f64, f64)>);

/// The bounds the shared `Block` objects hold (`Block.minX .. maxZ`, written by `setShape` / `updateShape` and read by `getCollisionShape`): per block
/// id, missing = the constructor's. A handle: the clones share the map, as every world of a JVM shares the block objects - an integrated game's
/// client and server worlds are given one ([`World::share_block_bounds`]), so a client thread's ray trace and a server thread's collision query
/// overwrite each other's leftovers as they do in vanilla. A world of its own gets a map of its own.
#[derive(Clone, Default)]
pub struct BlockBounds(std::sync::Arc<std::sync::Mutex<HashMap<i32, [f64; 6]>>>);

impl BlockBounds {
    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<i32, [f64; 6]>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn get(&self, id: &i32) -> Option<[f64; 6]> {
        self.map().get(id).copied()
    }

    pub fn insert(&self, id: i32, bounds: [f64; 6]) {
        self.map().insert(id, bounds);
    }
}

impl std::fmt::Debug for BlockBounds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "BlockBounds({:?})", *self.map())
    }
}

/// A server player's body that went this tick: its entity id, place and size ([`World::player_finish_removal`]).
pub type PendingPuffs = (u64, (f64, f64, f64), f32, f32);
/// A block position, and the (cook, fuel, total fuel) times of a furnace that left the world there ([`World::gone_furnaces`]).
pub(crate) type GoneFurnace = ((i32, i32, i32), (i32, i32, i32));

pub struct World {
    chunks: chunk_lookup::ChunkLookup,
    /// `ServerChunkCache.chunks`: the loaded chunks in the order they were added (`unloadAllChunks` walks it).
    chunk_list: Vec<(i32, i32)>,
    /// `!dimension.noSky`.
    pub has_sky_light: bool,
    /// (WG-PRESETS-A) A cave-floor feature rule is placing plants: they need no light (a cave has none while it is populated). Set by the rule's
    /// attempt for its duration only; false in every other path.
    pub plants_ignore_light: bool,
    /// `lightPropagation`: the shared 32768-entry queue (entries past the current count are stale, never read).
    queue: Vec<i32>,
    /// `WorldData.time`.
    pub time: i64,
    /// `scheduledTicksInOrder` and `scheduledTicks` (the hash set `scheduleTick` asks first; its lookups are exact in
    /// the original - `ScheduledTick` implements the raw `Comparable`, so JDK 8 tree bins search the whole bin - and
    /// nothing iterates it, so its layout is unobservable, D28), with the chunk lists a chunk save takes its ticks
    /// from ([`crate::pending_ticks`]).
    ticks: crate::pending_ticks::PendingTicks,
    /// `scheduledTicksThisTick`: the ticks `doScheduledTicks` has taken out and not yet run.
    ticks_this_tick: std::collections::VecDeque<TickEntry>,
    /// `ScheduledTick.idCounter` (global in the original; only the relative order within a world matters).
    next_tick_id: u64,
    /// `World.doTicksImmediately` (set by the liquid-fall / liquid-pocket features around their direct tick).
    pub do_ticks_immediately: bool,
    /// `dimension.yeetsWater` (the nether): lava spreads 1 per block instead of 2.
    pub yeets_water: bool,
    /// `dimension.id` (0 the overworld, -1 the Nether, 1 the End).
    pub dimension: i32,
    /// `world.getData().getGeneratorType() == FLAT`: the level data is shared by the three dimensions (the slimes' spawn rule, the
    /// minimum spawn height of villages and temples, the spawn point of a dimension without one).
    pub generator_flat: bool,
    /// Set by the network layer when it ran a player's portal step (and `changeDimension`) ahead of `tickPlayer`: the
    /// base tick skips its own.
    pub portal_step_done: bool,
    /// A player's base tick found `changeDimension` due without the caller having hoisted the step (see `player_base_tick`): the caller
    /// carries the change out after the tick.
    pub portal_change_pending: bool,
    /// The sleeping check of `PlayerEntity.tick` (the bed is still there, the night goes on) was made in the world the player left, before the
    /// portal step of his base tick changed his dimension: the first part of the tick in the destination skips it.
    pub sleep_checked: bool,
    /// `World.isMultiplayer`: the client's world of a server (the portal step of `Entity.baseTick` is the server's).
    pub is_multiplayer: bool,
    /// A remote mob's tick runs (`client_mobs`): what the original's client does with an entity the server runs - the physics, the
    /// sounds and particles of `Entity.move` / `checkWaterCollisions` and the class' own `mobTick`, but no damage (`takeDamage` is
    /// false when `isMultiplayer`) and no block changes. The sounds and particles go to [`World::remote_sounds`] /
    /// [`World::remote_particles`] (the caller plays them) instead of the server's events.
    pub remote_mob_move: bool,
    /// MOB-WALL-SNAP (`entity_net_smooth`, a client's switch; false is vanilla): a remote body is not carried into blocks (see `net_smooth`).
    pub remote_net_smooth: bool,
    pub remote_sounds: Vec<client_mobs::ClientSound>,
    pub remote_particles: Vec<client_ticks::ClientParticle>,
    /// A client's copy of a block event or a block entity tick runs: the blocks around are not told of the change (most of what they
    /// would do is guarded by `isMultiplayer` in the original; the server's block changes arrive as packets).
    pub quiet_neighbors: bool,
    /// `ServerWorld.portalForcer`.
    pub portal_forcer: portal::PortalForcer,
    /// Which paths the portal forcer took (statistics for the tests): "cached", "found", "built" (a site with room for
    /// the whole portal), "built-narrow" (room for the frame only), "built-platform" (no site: a platform at the entity).
    pub portal_log: Vec<&'static str>,
    /// `FallingBlock.fallImmediately` (static; true while a chunk is populated).
    pub fall_immediately: bool,
    /// Falling-block entities spawned by `FallingBlock.tryFall` (x, y, z, block, metadata). Entities are not
    /// ported; vanilla removes the block on the entity's first tick.
    pub spawned_falling_blocks: Vec<(i32, i32, i32, i32, i32)>,
    /// Chest minecarts placed by mineshaft corridors (x, y, z of the rail). Entities are not ported; their loot is
    /// drawn from the population Random all the same.
    pub spawned_chest_minecarts: Vec<(i32, i32, i32)>,
    /// Villagers placed by village houses (block x, y, z, profession), logged whether or not their entities are made
    /// (`populate_entities`).
    pub spawned_villagers: Vec<(i32, i32, i32, i32)>,
    /// `World.villages` (`SavedVillageData`).
    pub villages: crate::village::VillageSet,
    /// The `Random` behind `Collections.shuffle(list)` (a static, unseeded in vanilla; the oracle pins it).
    pub shuffle_random: mc_jvm::JavaRandom,
    /// The source of entity UUIDs (`UUID.randomUUID()` in `Entity.<init>`): `None` in the oracle and test worlds (a zero UUID, as
    /// the probes zero theirs), set by [`World::seed_unpinned`] in live play.
    pub uuid_random: Option<mc_jvm::JavaRandom>,
    /// Animals added by `NaturalSpawner.populateChunk` in spawn order (entities are not ported, D47): registry name,
    /// position, yaw, and the sheep colour (else -1).
    pub spawned_animals: Vec<(&'static str, f64, f64, f64, f32, i32)>,
    /// The ticking entities: `World.entities` as an order of ids plus the entities by id (only the kinds ported so
    /// far - see `world::entities`).
    pub entity_order: Vec<u64>,
    /// The network id of each entity in `entity_order` -> its id (`ServerWorld.entityIdMap.lookup`, O(1): a packet naming a network id used to scan the list;
    /// audit 1115 #3). Kept by `index_entity` / `unindex_entity` where the order changes; read through `entity_by_network_id`.
    pub(crate) network_index: std::collections::HashMap<i32, u64>,
    /// (the fast deterministic hasher: with std's RandomState the iteration order was already random per run, so
    /// nothing observable can depend on it; the order lives in `entity_order`. PERF.md 10.3)
    pub entity_map: crate::pos_hash::PosMap<u64, crate::entity::Entity>,
    /// The chunks' entity lists (`WorldChunk.entities`, one per section) as ids.
    pub entity_sections: crate::pos_hash::ChunkMap<EntityColumn>,
    /// The players in `entity_sections`' lists, as (id, chunk x, section, chunk z) of the list each is in: the `PLAYER` class group
    /// of every section, so a query for players only (a mob's target selector) visits these few instead of every chunk of its box.
    pub player_slots: Vec<(u64, i32, i32, i32)>,
    pub next_entity_id: u64,
    /// Items added so far (the oracle pins each one's motion by this serial) and the spawns not yet taken by a test.
    pub item_serial: i64,
    /// Primed TNT added so far (the oracle pins each one's motion by this serial).
    pub tnt_serial: i64,
    pub item_spawns: Vec<(i32, i32, i32)>,
    /// Block bounds that vanilla mutates on the shared block object while computing collisions (fences, slabs: their
    /// `setShape` / `updateShape` calls), read back by `getCollisionShape`; missing = the initial bounds.
    pub block_bounds: BlockBounds,
    /// The player menus [`EntityEvent::PlayerMenuContents`] sends: the slots 0.. and the cursor.
    pub menu_snapshots: std::collections::VecDeque<(Vec<Option<crate::item::ItemStack>>, Option<crate::item::ItemStack>)>,
    /// SPAWN-SONAR: the Sonars that were asked for a ping (their position); the server drains it after the world's tick and runs the scan. Empty while `sonar` is off.
    pub sonar_requests: Vec<(i32, i32, i32)>,
    /// `SavedMapData` of `map_<id>` (`world.savedDataStorage`) and the `idcounts.dat` entry "map" (the last id handed out).
    pub maps: std::collections::BTreeMap<i32, MapData>,
    pub map_count: Option<i16>,
    /// `data/idcounts.dat` of the world folder (the dimensions share one `SavedDataStorage`): `getNextCount` writes the counters
    /// there at once. None while the world has no folder (tests, the offline generators).
    pub id_counts_file: Option<std::path::PathBuf>,
    /// `ServerWorld.idleTimeout`: with no players, entities stop ticking after 1200 calls.
    pub idle_timeout: i32,
    /// A boat or a minecart was added at some time: entities' collision boxes count in `getCollisions`.
    pub has_vehicles: bool,
    /// The entities `tick_entity_with` has replaced in `entity_map`, kept as the next ticks' working copies (their buffers are reused).
    // (boxed on purpose: an `Entity` is 3.7 KB and taking one from the list and putting it back must move a pointer, not the entity)
    #[allow(clippy::vec_box)]
    entity_scratch: Vec<Box<crate::entity::Entity>>,
    /// Whether entities have been ticked (container drops are refused from then on).
    pub entities_ticked: bool,
    /// A log of the positions whose block or metadata changed, kept only while `track_dirty` is set (the client uses
    /// it to rebuild the meshes of the changed sections; nothing in the port reads it).
    pub dirty: Vec<(i32, i32, i32)>,
    pub track_dirty: bool,
    /// The positions whose light changed (`World.setLight`'s `notifyLightChanged`, and the height map's
    /// `notifyRegionChanged` columns), kept while `track_dirty` is set: the client's render chunks follow them
    /// (`WorldRenderer.notifyLightChanged` marks the 3 x 3 x 3 box). Drained by the client like [`World::dirty`].
    pub light_dirty: Vec<(i32, i32, i32)>,
    /// Whether the listeners' notifications are logged (`notifyBlockChanged` with flag 2, `notifyEntityAdded` /
    /// `Removed`): the server drains [`World::changed_blocks`] and [`World::entity_events`] (the chunk map and the
    /// entity tracker are `ServerWorld`'s event listeners).
    pub log_changes: bool,
    /// A client that only listens: the audible events (`Sound`, `WorldEvent`, `GlobalEvent`) are kept in [`World::heard`]
    /// (when `log_changes` is off; the server's tracker takes them otherwise).
    pub log_sounds: bool,
    /// The client-side effects of the server's own tick (an arrow's trail: `world.spawnParticle` is a no-op on a server): kept in
    /// [`World::client_particles`] only while a game shows this world itself (the sandbox sets this; a server's world never does).
    pub log_client_particles: bool,
    /// `entity.hasLiquidCollision()` is false for the player whose water check is running (`PlayerEntity`: flying): `applyLiquidDrag` does not push it.
    pub(crate) liquid_push_off: bool,
    pub client_particles: Vec<crate::world::client_ticks::ClientParticle>,
    /// A client's `World.playerEntities` positions (the own player and the others it was told about), set before
    /// [`World::client_tick_block_entities`]: what `getNearestPlayer` looks at for a spawner's `isNearPlayer`.
    pub client_players: Vec<(f64, f64, f64)>,
    pub heard: Vec<EntityEvent>,
    pub changed_blocks: Vec<(i32, i32, i32)>,
    pub entity_events: Vec<EntityEvent>,
    /// Entities added while their Added event waits in [`World::entity_events`]: the oracle's pin (after the server's
    /// listener) is applied when the event has been handled (entity id, unpinned item velocity, the pinner's serial taken when it was added).
    pub pending_pins: Vec<(u64, bool, Option<i64>)>,
    /// A mob added while a packet handler runs (its `Added` event waits) and initialized at once: the entity as it was when it
    /// was added, which is what the tracker sees when the event is handled (vanilla's tracker handles it inside `addEntity`).
    pub add_snapshots: std::collections::HashMap<u64, crate::entity::Entity>,
    /// Velocity added to an item right after `addEntity`, waiting for its pin (item id, dx, dy, dz).
    pub pending_item_deltas: Vec<(u64, f64, f64, f64)>,
    /// The network id the next added entity keeps instead of its constructor's (`PlayerManager.respawn`).
    pub preset_network_id: Option<i32>,
    /// The internal key the next `add_entity` takes instead of a fresh one (reserved by the caller from `next_entity_id`, e.g.
    /// a respawned player whose key is known before the chunks around it load their entities).
    pub preset_entity_key: Option<u64>,
    /// A spider whose jockey (a skeleton riding it) was initialized before the spider was added (`SpiderEntity.initialize` runs
    /// before `addEntity` for a spawn egg and a spawner): the skeleton's key, and the spider's network id, reserved when the
    /// jockey was made; the spider's add takes that id and links the riding (see `World::add_entity_id`).
    pub jockey_pending: Option<(u64, i32)>,
    /// An ocelot whose kittens were made by its `initialize` before it was added (a spawn egg, a spawner): the network id its constructor took,
    /// reserved before the kittens' (see `World::ocelot_initialize`); the ocelot's add takes it back.
    pub ocelot_pending: Option<i32>,
    /// The container blocks' own Randoms (`ChestBlock.random` ...) by block id, and the seed base they start from.
    pub container_randoms: HashMap<i32, mc_jvm::JavaRandom>,
    pub container_seed: i64,
    /// (network id, kind) of every entity added while `log_changes` (a debugging aid for the tests; it keeps the newest 65536:
    /// a server never drains it).
    pub entity_add_log: Vec<(i32, &'static str)>,
    /// The entities removed since the last drain of [`World::entity_events`] (while `log_changes`).
    pub removed_entities: HashMap<u64, crate::entity::Entity>,
    /// The network ids of the entities removed during this tick's entity pass: a rider that boarded a vehicle which was removed
    /// before the rider's turn still names it (vanilla keeps the reference) when the tracker looks at the rider.
    pub removed_network_ids: HashMap<u64, i32>,
    /// The vehicle a destroyed vehicle's rider is put back on (`rider.startRiding(this)`) while the vehicle is being ticked and is not in the map:
    /// its world id and network id, for the attach packet.
    pub vehicle_nid_hint: Option<(u64, i32)>,
    /// The server's side of the entities that need one (players: their connection): see [`ServerHooks`].
    pub hooks: Option<Box<dyn ServerHooks>>,
    /// `Entity.nextNetworkId` (the static counter): the next constructed entity's network id.
    pub next_network_id: i32,
    /// `WorldData`'s spawn point (x, y, z).
    pub spawn_point: (i32, i32, i32),
    /// S4: `DedicatedServer.isSpawnProtected` for the player whose packet is being handled: `Some(radius)` when that player may not modify
    /// the blocks within `radius` (Chebyshev distance) of [`World::spawn_point`] (a non-operator on a server with operators, in the
    /// overworld, with a positive `spawn-protection`); set by the packet handler around the item uses that ask `World.canModify`.
    pub spawn_prot: Option<i32>,
    /// `server.properties` `spawn-npcs` (`MinecraftServer.shouldSpawnNpcs`): when false, `ServerWorld.tickEntity` removes villagers.
    pub spawn_npcs: bool,
    /// `server.properties` `allow-nether` (`MinecraftServer.isNetherAllowed`): when false, `Entity.baseTick` never takes an entity
    /// through a portal (`inPortal` stays set) and the server ticks only the overworld.
    pub nether_allowed: bool,
    /// Whether the chunk population makes its animals real entities (they are only logged otherwise).
    pub populate_entities: bool,
    /// The UUID of a leader zombie's "Leader zombie bonus" max health modifier (`UUID.randomUUID`, sent in packet 44),
    /// by network id, as an oracle run had it (the probe's `leaderuuid` records); (0, 0) for the others.
    pub leader_uuids: HashMap<i32, (i64, i64)>,
    /// The data a group of horses shares while it is initialized (`HorseBaseEntity.Data`: type, variant).
    pub horse_group: Option<(i32, i32)>,
    /// Unit tests of the natural spawner: every spawn attempt's category (as its enum index) and spot, in order.
    #[cfg(test)]
    pub(crate) spawn_trace: Vec<(usize, i32, i32, i32)>,
    /// `server.properties` `spawn-animals`: when false, `ServerWorld.tickEntity` removes animals and water mobs.
    pub spawn_animals: bool,
    /// The extension `simulation-distance` (D1; vanilla has no such setting): the chunk radius around each player whose chunks get
    /// random ticks (`World.purgeTickingChunks`: the literal 7), and one less than the radius of `NaturalSpawner.tick` (the literal 8:
    /// the same square plus its edge ring). [`VANILLA_SIMULATION_DISTANCE`] (7) is vanilla; the multiplayer client's own ticking set
    /// (`ClientWorld.tickChunks`) keeps 7.
    pub simulation_distance: i32,
    /// The server's view distance, set by the host ([`World::held_view`]): the random ticks and the spawner never reach past the chunks a
    /// player holds, so no unheld chunk is generated for them (such a chunk has no holder and never unloads). `None` (tests, the
    /// oracle, the client's world) leaves the radii as they are.
    pub held_view: Option<i32>,
    /// LOD-FLY-LEAK, the extension `drop-unloaded-ticks` (not vanilla; off = vanilla): a chunk that unloads takes its pending ticks out of the
    /// set (they are in its save and come back when it loads). Vanilla leaves them in (`getPendingBlockUpdates(chunk, false)`) and drops at most
    /// 1000 a tick, so a fast flight over new land, whose population schedules hundreds of ticks a chunk, grew the set by millions (GBs) an hour.
    pub drop_unloaded_ticks: bool,
    /// The extension `monster-spawn-max-light` (PT3; not a vanilla property): a hostile mob spawns only where the BLOCK light (torches,
    /// lava, glowstone; the sky excluded) is at most this, as well as under vanilla's rule, which keeps its two draws and compares the
    /// combined, sky-darkened brightness with `nextInt(8)`. So the sky at night (brightness 4 on the surface) no longer blocks the
    /// spawn, as in 1.18+. Every draw of the vanilla check is still made, so the value 7 (and anything above it) is vanilla.
    pub monster_spawn_block_light_limit: i32,
    /// The extension mob caps (see [`MobCaps`]); [`MobCaps::VANILLA`] is vanilla.
    pub mob_caps: MobCaps,
    /// ST-5: the entity variants and spawn rules of the world's content packs (`None` = vanilla: no code path of it runs).
    pub variants: Option<std::sync::Arc<crate::variants::VariantTable>>,
    /// ST-6: the loot tables of the world's content packs (`None` = vanilla: every loot site keeps its 1.6.4 path).
    pub loot: Option<std::sync::Arc<crate::loot::LootRegistry>>,
    /// The extension `mob-difficulty` (DMD-1; not a vanilla property): the Dynamic Mob Difficulty runtime. `None` (the default) is vanilla:
    /// no field is read, no Random is drawn, no packet changes. Inert in DMD-1 (nothing reads it yet).
    pub dmd: Option<Box<crate::dmd_ext::DmdWorld>>,
    /// The backports in force (`bp_ext`, BP-1). None (the default) is vanilla 1.6.4: every hook tests it first and changes nothing. A server sets it
    /// from its settings; a client's world takes the set its server announced (`MCRS|Ext` v2), so it predicts only what its server does.
    pub backports: mc_backports::Backports,
    /// The backport blocks (ids 200..=231) this world stored since it was created: bit n = id 200 + n. The server writes them to the world stamp
    /// `<world>/mcrs/backports.json` when it saves (`mc_backports::stamp`).
    pub bp_blocks_used: u32,
    /// `bp_observer` (BP-13): the chunks (server, loaded) that hold an observer. Empty in a world without observers, which is all the change hook below
    /// then costs (one test); filled when an observer is placed or a chunk with one is loaded, emptied by the chunk's unload.
    pub(crate) bp_observer_chunks: std::collections::HashSet<(i32, i32)>,
    /// `bp_jukebox_automation`: the jukeboxes with a song running and the world time each ends at (empty with the switch off; see `jukebox_auto.rs`).
    pub(crate) jukebox_play: std::collections::BTreeMap<(i32, i32, i32), i64>,
    /// `bp_sponge`: a sponge is soaking up water right now (its removals tell the sponge's neighbours; the nested change is ignored).
    pub(crate) sponge_busy: bool,
    /// `bp_floor_buttons` / `bp_post_mounts`: a floor or ceiling button, or a lever or button on a post, was placed in this world (kept in the world stamp,
    /// `mc_backports::stamp::Stamp::mounts`). Such blocks keep working and standing with the switches off; a world without one is 1.6.4's.
    pub bp_mounts_used: bool,
    /// `bp_sponge`: the dry sponges that heard of a removal while another sponge was busy; each takes its turn when that one is done (modern lets the second
    /// sponge run inside the first one's loop).
    pub(crate) sponge_pending: Vec<(i32, i32, i32)>,
    /// `bp_pet_death`: named pets that died since the last entity tick, told to their owners then ([`crate::bp_ext::pets`]).
    pub pet_deaths: Vec<crate::bp_ext::pets::PetDeathNote>,
    /// `bp_wither_rose`: the entities that stood in a wither rose this tick, given Wither at the next entity tick (`bp_blocks.rs`).
    pub(crate) wither_rose_touches: Vec<u64>,
    /// The extension `server-relight` (P7-14; not a vanilla property): the server repairs the light vanilla leaves stale and resends it.
    /// False (the default) is vanilla: no hook runs, nothing is queued, no extra packet is sent.
    pub server_relight: bool,
    /// WG-D5b (a world with bands, not a vanilla property): the server wants to know which band sections had their light written, so it can
    /// send them again to the players that have them (`proto2_net`). False (the default; the client, the tools) records nothing.
    pub band_light_track: bool,
    /// The band sections (cx, cz, signed sy) whose light changed since the server last took them, in the order they were first marked.
    band_light_dirty: Vec<(i32, i32, i32)>,
    band_light_seen: std::collections::HashSet<(i32, i32, i32)>,
    /// A client of a world with bands (DESYNC-3): the band-edge rows its own light engine relit lately, `(x, y, z, world time)`, the last 64. The server's
    /// `BandLight` snapshot is older than a block the client placed after it was made; [`World::relight_recent_band_edits`] lights those again.
    band_edits: Vec<(i32, i32, i32, i64)>,
    /// The extension `modern-trapdoors` (not a vanilla property): trapdoors place on floors and ceilings (the top face gives a bottom-half
    /// trapdoor, the bottom face a top-half one, the hinge toward the player) and need no supporting block. False (the default) is vanilla.
    pub modern_trapdoors: bool,
    /// The extension `craft-shift-into-grid` (server side): a window click in mode 1 with button 2 puts a stack into the crafting grid first
    /// (`menu::CRAFT_SHIFT_BUTTON`). False (the default here) is vanilla: that button does nothing. A menu without a world (the client's) always allows it.
    pub craft_shift_grid: bool,
    /// The extension `dry-nether-end` (not a vanilla property): the Nether and the End made at start-up stay dry although the overworld
    /// rains at that moment. False (the default here) is vanilla: they take the overworld's rain (`World.initWeather` reads the shared
    /// `DerivedWorldData`) and keep it until the server stops. Read by `World::new_nether_of` / `new_end_of` on the overworld.
    pub dry_nether_end: bool,
    /// The extension `enderman-griefing` (not a vanilla property): endermen pick up and put down blocks only while this and `mob_griefing`
    /// are on. True (the default) is vanilla.
    pub enderman_griefing: bool,
    /// The extension `announce-sleep`: the `announceSleep` rule exists and the chat lines are sent ([`World::set_announce_sleep`]). Off is vanilla.
    pub announce_sleep: bool,
    /// A server player's body went this tick: its entity id, place and size, for the puffs [`World::player_finish_removal`] draws.
    pub pending_player_puffs: Option<PendingPuffs>,
    /// The extension `snow-golem-damage` (not a vanilla property): the damage a snow golem's snowball does to a mob it hits (blazes take
    /// at least 3). 0 (the default) is vanilla; a player's snowball never gets it.
    pub snow_golem_damage: i32,
    /// The corrector's suspect queue (`server-relight`); empty and untouched while the option is off.
    pub(crate) relight_ext: relight_ext::RelightExt,
    /// `World.spawnMonsters` (the port's default is off: monsters' natural spawning is not ported) and the gamerule
    /// `doMobSpawning`.
    pub spawn_monsters: bool,
    pub do_mob_spawning: bool,
    /// `ServerWorld.savingDisabled` (`save-off`): `ServerChunkCache.tick` unloads nothing while it is set (the server copies its flag in before each tick).
    pub saving_disabled: bool,
    /// The cook / fuel / total fuel times a furnace block entity had when it left the world (the last 16, newest last): an open furnace menu
    /// holds the removed object, whose fields it keeps comparing with its own copies at the viewer's next tick ([`World::gone_furnace`]).
    pub(crate) gone_furnaces: Vec<GoneFurnace>,
    /// The same for a brewing stand block entity: its brew time ([`World::gone_brewing`]).
    pub(crate) gone_stands: Vec<((i32, i32, i32), i32)>,
    /// The gamerule `mobGriefing` (default true): creeper explosions destroy blocks.
    pub mob_griefing: bool,
    /// The exploder of the explosion being made is a charged wither skull (`WitherSkullEntity.getBlastResistance`).
    pub explosion_charged_skull: bool,
    /// bp_explosion_drops: set by the three sources that drop every block (primed TNT, a TNT minecart, a creeper) just before they explode; the next
    /// [`World::explode_full`] takes it (so a blast they set off inside, or any other source, drops as in 1.6.4).
    pub explosion_drop_all_next: bool,
    /// The extension `breakable-bedrock` (BEDROCK-TNT; not a vanilla property): the bedrock damage runtime. `None` (the default) is vanilla.
    pub bedrock_tnt: Option<Box<crate::bedrock_ext::BedrockTnt>>,
    /// The extension `villager-overhaul` (VOX; not a vanilla property): the Balanced Villager Overhaul's runtime. `None` (the default) is vanilla.
    pub vox: Option<Box<crate::vox_ext::VoxWorld>>,
    /// BEDROCK-TNT: set by primed TNT and a TNT minecart just before they explode (only while `bedrock_tnt` is on); the next
    /// [`World::explode_full`] takes it and counts the blast.
    pub bedrock_blast_next: bool,
    /// `World.getVec3dPool()`, as a counter (see [`Vec3Pool`]): the original's `Vec3dPool.create` hands out a cached vector
    /// (`setComponents`: a -0.0 component stays) while the tick has used fewer vectors than the pool's largest tick so far, and a
    /// new one (the constructor turns -0.0 into 0.0) beyond that; the player velocities of an explosion packet show which.
    pub vec3_pool: Vec3Pool,
    /// The path search's buffers and memo, kept between searches (SERVER_PERF SP12; taken out around `find_path`).
    path_search: Option<Box<ai::Search>>,
    /// SRV-FARM: finished path searches, reused while their inputs and the sections they read are unchanged (`world/ai/path_memo.rs`).
    pub path_memo: ai::PathMemo,
    /// DEEP-HUNT: the node budget of the path searches a hunter makes (0 = unlimited, vanilla); set around them by `nav_find_path_entity`.
    pub(crate) path_budget: u32,
    /// DMD-AI: the path searches made now use the approach-point mode (`dmd_approach` in `ai.rs`); `None` = vanilla. Set around them by `dmd_pursuit.rs`.
    pub(crate) path_dmd: Option<ai::DmdSearch>,
    /// DEEP-HUNT: the mob whose AI tick is running hunts (its path searches reach further, see `deep_hunt.rs`).
    pub(crate) hunting: bool,
    /// DEEP-HUNT, DEEP-NO-PORTALS (server rows `deep-hunt`, `deep-no-portals`): [`DeepRules::OFF`] is vanilla; set through [`World::set_deep_rules`].
    pub deep_rules: deep_hunt::DeepRules,
    /// ENT-COLLIDE: `push_away_colliding` visits the entities of the box once (scan and push fused) instead of collecting the ids and
    /// looking each up again. Lossless (see `World::push_away_fused`); false is the A/B switch (probe flag `--no-push-fused`).
    pub push_fused: bool,
    /// DORMANT-MOBS (server rows `dormant-mobs`, `crowd-push-cap`): [`MobPerf::OFF`] is vanilla; set through [`World::set_mob_perf`].
    pub mob_perf: dormant::MobPerf,
    /// Entity ticks a mob sleeps before the safety re-check (tests turn it up to watch the other wake triggers alone).
    pub dormant_recheck: i32,
    /// What the two switches did (counters).
    pub mob_perf_stats: dormant::MobPerfStats,
    /// The push context of the mob `animal_tick` is ticking (`world/dormant.rs`); None for everything else.
    push_ctx: Option<dormant::PushCtx>,
    /// A minecart was put in a section list at some time (every route goes through `section_add`; never reset): the push of a minecart is
    /// not part of the fused push.
    minecart_listed: bool,
    /// Each mob's `MobVisibilityCache` (entity id -> (target id, seen)), cleared at the start of the mob's `serverTickAi`.
    pub mob_visibility: crate::pos_hash::PosMap<u64, Vec<(u64, bool)>>,
    /// `getGameRules()` (D208: `/gamerule`; the rules the port acts on are mirrored into `do_mob_spawning`, `mob_griefing`, ...).
    pub game_rules: crate::game_rules::GameRules,
    /// The explosions whose `EntityEvent::Explosion` the server has not sent yet.
    pub explosions: std::collections::VecDeque<ExplosionRecord>,
    /// `World.scoreboard` (every dimension's world shares it: see `SharedStatics`) and the packets of it that the server
    /// has not sent yet (`EntityEvent::Scoreboard`).
    pub scoreboard: crate::scoreboard::Scoreboard,
    pub scoreboard_packets: std::collections::VecDeque<crate::scoreboard::SbPacket>,
    /// The tags of the equipment stacks whose `EntityEvent::Equipment` the server has not sent yet.
    pub equipment_tags: std::collections::VecDeque<NbtCompound>,
    /// `ServerWorld.allPlayersSleeping`.
    pub all_players_sleeping: bool,
    /// The date `World.getCalendar()` gives (month 1-12, day): bats spawn more easily around Halloween.
    pub calendar: (i32, i32),
    /// The clock `World.getCalendar()` rereads (`calendar.setTimeInMillis(System.currentTimeMillis())`) when it is asked on a tick with
    /// `getTime() % 600 == 0`: today's (month, day), set by the host (a test or an oracle run leaves it unset and keeps `calendar`).
    pub calendar_clock: Option<fn() -> (i32, i32)>,
    /// `NaturalSpawner.mobSpawningChunks` (its table outlives `clear()`), identity hashes for its new keys (or the
    /// original's, by position, from a test).
    pub(crate) spawn_chunks: mc_jvm::JavaHashMap<bool, tick::ChunkPos>,
    pub(crate) spawn_identities: tick::IdentityHashes,
    pub spawn_identity_override: Option<HashMap<(i32, i32), i32>>,
    /// `ServerChunkCache.chunksToUnload` (a `HashSet<Long>` of `ChunkPos.toLong`).
    pub chunks_to_unload: mc_jvm::JavaHashMap<(), i64>,
    /// Chunks that were unloaded: their saved data (`AnvilChunkStorage`), a `Level` compound; a load reads it back.
    pub saved_chunks: crate::pos_hash::ChunkMap<NbtCompound>,
    /// A world directory: chunks are read from and written to its region files (else they stay in memory).
    pub storage: Option<storage::RegionStorage>,
    /// The `Entities` lists of the saved chunks (`AnvilChunkStorage.saveEntities`).
    pub saved_entities: crate::pos_hash::ChunkMap<Vec<NbtCompound>>,
    /// The entities of each chunk whose id the port cannot make (`read_entity` gives None: villagers, item frames,
    /// paintings, minecarts, ...), as stored, in their list order. Inert: never ticked, tracked or sent; written back
    /// unchanged after the port's own entities whenever the chunk is saved (see `chunk_root_banded`). Kept by position, so a
    /// chunk that unloads and loads again keeps them.
    pub foreign_entities: crate::pos_hash::ChunkMap<Vec<NbtCompound>>,
    /// `World.entitiesToRemove`.
    pub entities_to_remove: Vec<u64>,
    /// How many chunks were unloaded (statistics for the tests).
    pub chunks_unloaded_total: u64,
    /// `ServerWorld.blockEvents` (two queues) and `nextBlockEventQueueIndex`.
    pub block_events: [Vec<pistons::BlockEvent>; 2],
    pub block_event_index: usize,
    /// `World.isTickingBlockEntities`, and the moving block entities of `World.blockEntities` (the ticking list; the
    /// other kinds do nothing when ticked, see `check_block_entity_ticks`) and `pendingBlockEntities`.
    pub ticking_block_entities: bool,
    pub moving_list: Vec<crate::block_entity::MovingRef>,
    pub moving_pending: Vec<crate::block_entity::MovingRef>,
    /// The positions of the (non-moving) block entities `setBlockEntity` put on `pendingBlockEntities` while the block entities ticked: the
    /// loop's end calls `notifyBlockChanged` for each one that is still there.
    pub be_pending_notify: Vec<(i32, i32, i32)>,
    /// Where the lightning bolts added since the last `tick_entities` struck (a log; the tests of the no-entity ticks
    /// read it).
    pub lightning_strikes: Vec<(i32, i32, i32)>,
    /// `World.globalEntities`: the lightning bolts, ticked before the other entities.
    pub global_entities: Vec<crate::entity::LightningBolt>,
    /// `World.lightningCooldown`: set to 2 by a bolt of a client world while it strikes (`LightningBoltEntity.tick`), counted down by
    /// `Minecraft.tick`; the sky and the light map flash while it is above 0.
    pub lightning_cooldown: i32,
    /// Witches placed by witch huts (x, y, z). Entities are not ported.
    pub spawned_witches: Vec<(i32, i32, i32)>,
    /// `RedstoneWireBlock.shouldSignal` (a field of the block object, cleared while a wire measures its input).
    wire_should_signal: bool,
    /// `RedstoneWireBlock.neighborsToUpdate`: a `HashSet<BlockPos>` of the block object (its table outlives
    /// `clear()`, so it is kept with the world).
    wire_neighbors: mc_jvm::JavaHashMap<(), crate::chunk::BlockPos>,
    /// Item stacks dropped as item entities by removed chests (x, y, z, stack). Entities are not ported; vanilla
    /// splits each stack into entities with random counts, positions and motion (the block's unseeded Random).
    pub dropped_items: Vec<(i32, i32, i32, crate::item::ItemStack)>,
    /// The server's chunk source (`ServerChunkCache` + `OverworldChunkGenerator`): with it, accessing a missing chunk
    /// generates it, like the server's `forceLoad`. None: missing chunks panic.
    pub source: Option<Box<ChunkSource>>,
    /// `World.random`: reseeded by structure start checks (`setRandomSeed`); drawn by weather, scheduled block
    /// ticks, fizz sounds and dropped items. Its state after generation also depends on entity spawning at
    /// population, which is not ported (the tick oracle sets a known seed first).
    pub random: std::rc::Rc<JavaRandom>,
    /// `RedstoneTorchBlock.RECENT_TOGGLES` for this world: (x, y, z, world time) of recent burn-out candidates.
    pub torch_toggles: Vec<(i32, i32, i32, i64)>,
    /// How many times a lit redstone torch burnt out (statistics for the tests).
    pub torch_burnouts: u32,
    /// The Random behind `Math.random()` (JVM-wide in the original), drawn at every call site: item entities (4),
    /// primed TNT (1), living entities, lava fizz particles (16). The tick oracle reseeds it (D73).
    pub math_random: JavaRandom,
    /// `Explosion.random` (`new Random()`, unseeded in vanilla: the fire an explosion starts is not reproducible; the oracle
    /// scenarios keep explosions away from solid ground so that it never rolls).
    pub explosion_random: JavaRandom,
    /// The source of the explosion being made is a TNT minecart: whether it is primed (`isPrimed()`).
    pub cart_blast: Option<bool>,
    /// How many explosions are being made inside one another (a TNT minecart or an end crystal hit by a blast goes off from inside
    /// `damageEntities`): every few levels the blast continues on a fresh thread stack (see [`World::explode_full`]).
    pub explosion_depth: u32,
    /// TNT minecarts a blast is taking damage (and so the next blasts inside it): the cart is out of `entity_map` meanwhile, its body
    /// is kept here, with the knockbacks the nested blasts gave it (see [`World::explosion_damage_entities`]).
    pub carts_in_flight: Vec<CartInFlight>,
    /// Mobs and items whose `Entity.baseTick` called `changeDimension` this tick: the entity as it was then (its destination as
    /// `dimension`), to be carried over by the server between the worlds' ticks.
    pub pending_transfers: Vec<(crate::entity::Entity, i32)>,
    /// What `Entities.createSilently` took at the moment a queued transfer's entity touched the portal (`Entity.changeDimension` makes its copy
    /// right there, not when the server carries the entity over): by the entity's world id, the Random seed, the network id and the
    /// `Math.random()` state the copy is constructed with (see [`World::push_transfer`]).
    pub portal_copies: HashMap<u64, (i64, i32, JavaRandom)>,
    /// A piston's moving block is moving entities (`MovingBlockEntity.moveEntities`): an entity that touches an end portal block then is only
    /// moved on in the destination, its own tick is not run there (`EntityBase::move_only_tail`).
    pub piston_moving_entity: bool,
    /// Set while the rest of a transferred entity's tick runs (see [`World::resume_after_portal`]): its tick goes on after
    /// the portal step, without repeating what came before it.
    pub portal_resume: bool,
    /// A mob's body and living state at the moment its move touched an end portal block (`Entity.changeDimension(1)` copies the
    /// entity there, in the middle of the move; the port carries it over when the mob's tick ends).
    pub end_portal_snapshot: Option<(crate::entity::EntityBase, crate::entity::LivingBase)>,
    /// The fire timer an entity had when its move touched an end portal block (`Entity.move`: the block collisions come before the fire
    /// step, so the copy `changeDimension(1)` makes has the timer from before it); set by `move_tail`, taken by the transfer.
    pub move_fire_before: Option<i32>,
    /// SRV-MOB-MOVE: the box list of the last `move_collide` / `can_move`, kept between calls so a move does not allocate (taken out while in use).
    pub(crate) collide_buf: Vec<crate::entity::Aabb>,
    /// `EndPortalBlock.forcePlace` (static): set while the dragon's death makes the exit portal.
    pub end_portal_force_place: bool,
    /// A player's `Entity.move` touched an end portal block: `changeDimension(1)` is due (the server carries it out right after
    /// the move, as vanilla's call happens in the middle of it).
    pub end_portal_hit: bool,
    /// How many times a projectile hit an entity (statistics for the tests).
    pub projectile_entity_hits: u32,
    /// How many times a sheep ate grass (statistics for the tests).
    pub grass_eaten: u32,
    /// `FurnaceBlock.ignoreBlockRemoval`: set while a furnace swaps between its lit and unlit block.
    pub ignore_furnace_removal: bool,
    /// `World.blockEntities` for the non-moving block entities: their positions in insertion order (the tick order).
    pub be_list: Vec<(i32, i32, i32)>,
    /// The static `Item.random` (`new Random()`, unseeded): None until the oracle pins it.
    pub item_random: Option<JavaRandom>,
    /// The static `EnchantmentHelper.RANDOM` (`new Random()`, unseeded; D197): drawn on every damage a living entity takes
    /// (`modifyProtection`). None until the oracle pins it; a draw that cannot be seen (no protection enchantment worn) is
    /// then skipped, one that can panics.
    pub enchant_random: Option<JavaRandom>,
    /// The display names of entities taken out of the entity map while they act (a mob in thorns armour that is being hurt;
    /// D197): the death message and the damage records look the attacker up by id.
    pub acting_names: Vec<(u64, &'static str)>,
    /// The raw names of the players that are out of the entity map while they attack (the scoreboard's kill counts).
    pub acting_player_names: Vec<(u64, String)>,
    /// The flint-and-steel dispense behaviour's `ignited` and the dye behaviour's `dyed` (fields of the registry's single
    /// instances: a failure clears them for good).
    pub dispense_ignited: bool,
    /// Spawn-egg mobs whose ambient sound waits for the server to handle their `Added` event (see `spawn_egg_entity`).
    pub pending_ambient: Vec<u64>,
    /// Firework rockets whose shared stack changed before the server handled their `Added` event.
    pub pending_rocket_items: Vec<(u64, crate::item::ItemStack)>,
    pub dispense_dyed: bool,
    /// Outside the oracle (a live server or the client), the seed source of vanilla's unseeded `new Random()`s that
    /// are made lazily here (a dispenser's): set by [`World::seed_unpinned`]. None under the oracle, which pins them.
    pub live_seed: Option<i64>,
    /// The End's entities made by population (ender crystals, the dragon): name, position, yaw. Entities are not ported.
    pub end_entities: Vec<(String, f64, f64, f64, f32)>,
    /// Entities constructed so far (the oracle's `Random.oracleEntityRandoms`, D69): the next entity's own Random seed.
    pub entity_randoms: i64,
    /// Where they burnt out (statistics for the tests).
    pub torch_burnout_log: Vec<(i32, i32, i32)>,
    /// `Feature.notifyNeighbors` of the tree feature placing right now (true only while a sapling grows a tree).
    pub feature_notify: bool,
    /// `WorldData.timeOfDay` (the day cycle; `time` is the total).
    pub day_time: i64,
    /// The F3 day counter (overworld, server): the ticks the world ran with a player online, a skipped night included (`/time` never changes it).
    /// Saved in `data/mcrs_played.dat` by the host; a world without the file starts from its age.
    pub played_ticks: i64,
    /// The server sets it each tick: a player is online (in any dimension), so the world's played time runs.
    pub played_active: bool,
    /// RAGDOLL V2 (not vanilla; empty = vanilla): living entities whose dead body stays (no removal at the 20th death tick) while a ragdoll
    /// shows it: a player who died limp (until the respawn), a mob corpse (until it rested). The server and the client keep their own.
    pub ragdoll_hold: std::collections::BTreeSet<u64>,
    /// RAGDOLL V2 (not vanilla; empty = vanilla): the players that are limp now. Their standing box at the body's lowest point is not their body, so the
    /// eyes in a block (a body under a low ceiling) do not suffocate them. The server fills it each tick.
    pub ragdoll_limp: std::collections::BTreeSet<u64>,
    /// RAGDOLL V2 easter egg (server): a mob a player kills dies as a ragdoll with odds 1 in this (0 = never, vanilla).
    pub ragdoll_mob_odds: u32,
    /// The mobs that just died as ragdolls (the server takes them each tick).
    pub ragdoll_corpses_new: Vec<u64>,
    /// Client: the played time the server sent (`MCRS|Day`); None on a server without the channel (F3 then counts the world age).
    pub played_net: Option<i64>,
    /// Weather (`WorldData` rain / thunder times and flags, `World.rain` / `thunder` gradients).
    pub weather: Weather,
    /// `World.ambientDarkness` (`skylightSubtracted`).
    pub ambient_darkness: i32,
    /// `World.difficulty` (the server's: 1, easy, unless server.properties says otherwise). Fire spread uses it.
    pub difficulty: i32,
    /// Experience dropped by ores and the like (`Block.dropXp`, as orbs): the total is kept for the tests' coverage.
    pub xp_dropped: i64,
    /// Players (their x, y, z): only their positions are modelled (`tickChunks`, the light check, the cave sound).
    pub players: Vec<(f64, f64, f64)>,
    /// The players' entity ids, in the same order (`World.players`: `getNearestPlayer`).
    pub player_ids: Vec<u64>,
    /// Players whose `world` is this one but that no entity list holds (they left the End by a nether portal block: B4); the entity
    /// is in `entity_map` only. They are players for what their own entity does (a sound excludes them), but not `playerEntities`.
    pub limbo_player_ids: Vec<u64>,
    /// The players that are in another dimension, as a fishing bobber sees its thrower (the server refreshes them whenever it puts
    /// a world in the slot, and before every tick).
    pub foreign_throwers: Vec<ForeignThrower>,
    /// The players that are in other dimensions, as the maps' holders see them (`SavedMapData.Holder.player` is a Java object that lives where
    /// its player is): kept by the server while a map exists.
    pub foreign_map_players: Vec<maps::MapPlayerView>,
    /// The players in other dimensions whose `fishingBobber` a bobber of this world cleared (`remove()`): the server does it.
    pub foreign_hook_clears: Vec<u64>,
    /// The fishing bobbers whose chunk unloaded (they leave the entity list, nobody ticks them, `thrower.fishingBobber` still names them),
    /// by entity id: `retrieve()` runs on them when the thrower reels in.
    pub stranded_bobbers: std::collections::HashMap<u64, crate::entity::BobberEntity>,
    /// Set by the server for one `player_use_fishing_rod`: the bobber was reeled in in another dimension; (the rod's wear, whether the bobber was a modern one).
    pub foreign_reel: Option<(i32, bool)>,
    /// While `Some`, a reel in `retrieve()` collects the experience orb (`thrower.world.addEntity`) here instead of adding it to this world.
    pub foreign_spawns: Option<Vec<crate::entity::Entity>>,
    /// The player as it was at each `sendPickup` still queued (its `updateListeners` runs at once in vanilla: a later
    /// pickup in the same tick is not in it yet).
    pub pickup_snapshots: Vec<Box<crate::entity::PlayerEntity>>,
    /// The death message (translation key, attacker's name) of the last player that died in this world, for a client that
    /// shows it (the server sends it as a chat message through `EntityEvent::DeathMessage`).
    pub last_player_death: Option<(&'static str, Option<&'static str>)>,
    /// `server.properties` `pvp` (default true): `MinecraftServer.isPvpEnabled()`, `ServerPlayerEntity.canAttack`.
    pub pvp: bool,
    /// `MinecraftServer.isDedicated()` (an integrated server is not): `ServerPlayerEntity.takeDamage` lets a fall hurt a player in
    /// its first 60 ticks only on a dedicated server with pvp on.
    pub dedicated: bool,
    /// `World.randomTickLCG` (unseeded in vanilla: `new Random().nextInt()`).
    pub random_tick_lcg: i32,
    /// `World.ambientSoundCooldown` (unseeded in vanilla: `random.nextInt(12000)` at construction).
    pub ambient_sound_cooldown: i32,
    /// `World.tickingChunks`: a `HashSet<ChunkPos>` rebuilt every tick (its table outlives `clear()`).
    ticking_chunks: mc_jvm::JavaHashMap<(), tick::ChunkPos>,
    /// Identity hashes for the ticking set's new `ChunkPos` objects (see [`tick::IdentityHashes`]), unless a test
    /// supplies the original's for the next tick (by position).
    identities: tick::IdentityHashes,
    /// `ClientWorld.lastTickingChunks`: the chunks `tickAmbienceAndLight` already ran for in this round.
    last_ticking_chunks: std::collections::HashSet<(i32, i32)>,
    pub identity_override: Option<HashMap<(i32, i32), i32>>,
    /// The centre cell of `LeavesBlock.decayRegion` (32^3, the block object's, kept between calls, even when stale): the only cell a call reads that an
    /// earlier call may have written (SRV-RANDOM-TICK; the array itself is not kept).
    decay_center: i32,
    /// `VillageSiege`.
    pub siege: siege::Siege,
    /// The names of the players by entity id (refreshed every tick: a player out of the map while its packet is handled).
    pub player_names: HashMap<u64, String>,
    /// The Random of the zombie that is killing something, lent to the world for `ZombieEntity.onKill`.
    killer_random: Option<mc_jvm::JavaRandom>,
    /// Where the entities that left the world were (a goal keeps its target after it is removed: `squaredDistanceTo` still
    /// reads the dead object's position).
    pub(super) removed_positions: HashMap<u64, (f64, f64, f64)>,
    /// The ids in `removed_positions`, oldest first (it, `removed_names` and `removed_eyes` are bounded: `REMOVED_LIMIT`).
    pub(super) removed_order: std::collections::VecDeque<u64>,
    /// The last state of the players and mobs that left the world (the Java object a goal / a village / a fireball still
    /// holds: `removed` as `setDead` left it, health, box and eye height intact, the position of its last tick).
    /// Bounded: when it outgrows [`GHOST_LIMIT`] the oldest quarter is forgotten.
    pub(super) ghosts: HashMap<u64, crate::entity::Entity>,
    pub(super) ghost_order: std::collections::VecDeque<u64>,
    /// The display names of the mobs that left the world (the damage source of an arrow they shot names them; D222).
    pub(super) removed_names: HashMap<u64, &'static str>,
    /// `getEyeHeight()` of the entities that left the world (0 for what is not a living entity).
    pub(super) removed_eyes: HashMap<u64, f32>,
    /// The removed mobs that were a `MonsterEntity` (kept as long as `removed_positions` keeps them): what a villager killed by an
    /// attacker whose ghost is gone still needs to know of it.
    pub(super) removed_monster: std::collections::HashSet<u64>,
    /// Chunks treated as loaded although their data is absent (see [`World::assume_loaded`]).
    assumed_loaded: crate::pos_hash::PosSet<(i32, i32)>,
    /// A client world (`ClientChunkCache.getChunk` answers its `EmptyChunk` for a chunk that has not arrived): the block, its
    /// metadata, the height and the sky access of a missing chunk read as the `EmptyChunk`'s 0 / false instead of panicking.
    pub empty_for_missing: bool,
    /// The `EmptyChunk` a client world answers for a chunk that has not arrived (reset before every mutable use: it stores nothing).
    empty_chunk: Chunk,
    /// Not vanilla (extension `worldgen`, WG-D2): the world's vertical bounds. Vanilla (`0..256`) by default: then no chunk has bands and every
    /// accessor takes its old path. Set with [`World::set_bounds`] before chunks load.
    bounds: WorldBounds,
    /// Extension `worldgen` (WG-D4): the vertical loading of the bands. Idle in a vanilla-bounds world.
    pub band_load: band_load::BandLoad,
    /// A client world's `Dimension.biomeSource` (no chunk source): `new BiomeSource(world)` over the settings' seed, which the client makes
    /// 0 (`new WorldSettings(0L, ..)`); made on first use.
    client_biome_source: Option<Box<crate::biome_source::BiomeSource>>,
    /// The client's one shared `EmptyChunk(world, 0, 0)`: its biome bytes (255 = not computed yet) answer `getBiome` for every chunk that
    /// has not arrived, each computed once from the biome source at the chunk-0 column of the same local coordinates.
    empty_biomes: Box<[u8; 256]>,
    /// The shared state of the `FlowingLiquidBlock` objects (water 0, lava 1): `adjacentSources`, `spread`,
    /// `distanceToGap`. Fields of the static block objects in vanilla, so recursive ticks share them.
    liquid_adjacent_sources: [i32; 2],
    liquid_spread: [[bool; 4]; 2],
    liquid_distance: [[i32; 4]; 2],
}

/// `World.hasSolidTop` on a block's id and metadata (the cell's own, no world): a solid cube, an upside-down stair or slab, a hopper, a full snow layer.
/// The client's light overlay asks it of the cells it reads from the chunks.
pub fn block_has_solid_top(id: i32, meta: i32) -> bool {
    let Some(b) = block::by_id(id) else { return false };
    if b.material.props().solid_blocking && b.is_cube {
        true
    } else if b.class == "StairsBlock" {
        meta & 4 == 4
    } else if b.class == "StoneSlabBlock" || b.class == "WoodenSlabBlock" {
        meta & 8 == 8
    } else if b.class == "HopperBlock" {
        true
    } else if b.class == "SnowLayerBlock" {
        meta & 7 == 7
    } else {
        false
    }
}

impl World {
    /// ST-4: the custom structures of the world's content packs (see [`ChunkSource::set_custom_structures`]); a world without a chunk source ignores it.
    pub fn set_custom_structures(&mut self, cs: Option<std::sync::Arc<crate::structure::custom::CustomStructures>>) {
        if let Some(s) = self.source.as_mut() {
            s.set_custom_structures(cs);
        }
    }

    /// For live play (not the oracle): vanilla's unseeded Randoms - the static `Item.random` (seeded once at class
    /// load) and each dispenser's `new Random()` - seeded from `seed` (a time value, as `new Random()` uses
    /// `seedUniquifier ^ nanoTime`); the oracle pins them instead and never calls this.
    pub fn seed_unpinned(&mut self, seed: i64) {
        if self.item_random.is_none() {
            self.item_random = Some(JavaRandom::new(seed ^ 0x0005_DEEC_E66D));
        }
        if self.enchant_random.is_none() {
            self.enchant_random = Some(JavaRandom::new(seed ^ 0x0005_DEEC_E66D ^ 0xE4C4));
        }
        self.live_seed = Some(seed);
        // every entity's own `Random` is `new Random()` (clock-seeded): the oracle numbers them (`entity_randoms` counts from 0), a live world starts
        // the count at a time value so that two sessions' mobs do not walk the same way
        self.entity_randoms = seed ^ 0x0005_DEEC_E66D ^ 0x3C04;
        // `World.random`, `Math.random()` and `Explosion`'s own Random are `new Random()` / the JDK's: clock-seeded in vanilla (a TNT blast's
        // rays and drops, its fuse's hop, the fire a fireball starts); the oracle pins them and never gets here
        self.random.set_seed(seed ^ 0x0005_DEEC_E66D ^ 0x3C01);
        self.math_random = JavaRandom::new(seed ^ 0x0005_DEEC_E66D ^ 0x3C02);
        self.explosion_random = JavaRandom::new(seed ^ 0x0005_DEEC_E66D ^ 0x3C03);
        // the static Random behind Collections.shuffle(list) (the villagers' offers): clock-seeded in vanilla
        self.shuffle_random = JavaRandom::new(seed ^ 0x0005_DEEC_E66D ^ 0x7A11);
        // entity UUIDs (`UUID.randomUUID()`: the JDK's SecureRandom, no pinned Random); one stream for all dimensions (a shared static, see `SharedStatics`)
        self.uuid_random = Some(JavaRandom::new(seed ^ 0x0005_DEEC_E66D ^ 0x3C05));
    }

    /// `Entity.<init>`'s `UUID.randomUUID()` (an RFC 4122 version 4 id) for an entity that has none: a zero UUID is a fresh entity or one
    /// from an older save of ours, which wrote zeros. Does nothing in a world without a live seed (the oracle's).
    pub(crate) fn assign_uuid(&mut self, b: &mut crate::entity::EntityBase) {
        if b.uuid != (0, 0) {
            return;
        }
        if let Some(r) = self.uuid_random.as_mut() {
            let most = (r.next_long() & !0xF000) | 0x4000;
            let least = (r.next_long() & 0x3FFF_FFFF_FFFF_FFFF) | i64::MIN;
            b.uuid = (most, least);
        }
    }

    /// The next seed for a lazily made unseeded Random (live play only).
    pub(crate) fn next_live_seed(&mut self) -> Option<i64> {
        let s = self.live_seed?;
        let n = s.wrapping_mul(181783497276652981).wrapping_add(1);
        self.live_seed = Some(n);
        Some(n)
    }
}

impl World {
    pub fn new(has_sky_light: bool) -> Self {
        Self {
            chunks: Default::default(),
            chunk_list: Vec::new(),
            has_sky_light,
            plants_ignore_light: false,
            queue: vec![0; 32768],
            time: 0,
            ticks: Default::default(),
            ticks_this_tick: Default::default(),
            next_tick_id: 0,
            do_ticks_immediately: false,
            yeets_water: false,
            dimension: 0,
            generator_flat: false,
            portal_step_done: false,
            portal_change_pending: false,
            sleep_checked: false,
            is_multiplayer: false,
            remote_mob_move: false,
            remote_net_smooth: false,
            remote_sounds: Vec::new(),
            remote_particles: Vec::new(),
            quiet_neighbors: false,
            portal_forcer: portal::PortalForcer::with_world_seed(),
            portal_log: Vec::new(),
            fall_immediately: false,
            spawned_falling_blocks: Vec::new(),
            spawned_chest_minecarts: Vec::new(),
            spawned_witches: Vec::new(),
            spawned_villagers: Vec::new(),
            villages: crate::village::VillageSet::default(),
            shuffle_random: mc_jvm::JavaRandom::new(0),
            uuid_random: None,
            spawned_animals: Vec::new(),
            entity_order: Vec::new(),
            network_index: Default::default(),
            entity_map: Default::default(),
            entity_sections: Default::default(),
            player_slots: Vec::new(),
            next_entity_id: 0,
            item_serial: 0,
            tnt_serial: 0,
            item_spawns: Vec::new(),
            block_bounds: BlockBounds::default(),
            menu_snapshots: std::collections::VecDeque::new(),
            sonar_requests: Vec::new(),
            maps: std::collections::BTreeMap::new(),
            map_count: None,
            id_counts_file: None,
            idle_timeout: 0,
            has_vehicles: false,
            entity_scratch: Vec::new(),
            entities_ticked: false,
            dirty: Vec::new(),
            track_dirty: false,
            light_dirty: Vec::new(),
            log_changes: false,
            log_sounds: false,
            log_client_particles: false,
            liquid_push_off: false,
            client_particles: Vec::new(),
            client_players: Vec::new(),
            heard: Vec::new(),
            changed_blocks: Vec::new(),
            entity_events: Vec::new(),
            pending_pins: Vec::new(),
            add_snapshots: std::collections::HashMap::new(),
            pending_item_deltas: Vec::new(),
            preset_network_id: None,
            preset_entity_key: None,
            jockey_pending: None,
            ocelot_pending: None,
            container_randoms: HashMap::new(),
            container_seed: 6000,
            entity_add_log: Vec::new(),
            removed_entities: HashMap::new(),
            removed_network_ids: HashMap::new(),
            vehicle_nid_hint: None,
            hooks: None,
            next_network_id: 0,
            leader_uuids: HashMap::new(),
            #[cfg(test)]
            spawn_trace: Vec::new(),
            spawn_point: (0, 64, 0),
            spawn_prot: None,
            spawn_npcs: true,
            nether_allowed: true,
            populate_entities: false,
            horse_group: None,
            spawn_animals: true,
            simulation_distance: VANILLA_SIMULATION_DISTANCE,
            held_view: None,
            drop_unloaded_ticks: false,
            monster_spawn_block_light_limit: VANILLA_MONSTER_SPAWN_BLOCK_LIGHT_LIMIT,
            mob_caps: MobCaps::VANILLA,
            variants: None,
            loot: None,
            dmd: None,
            backports: mc_backports::Backports::none(),
            bp_blocks_used: 0,
            bp_observer_chunks: std::collections::HashSet::new(),
            jukebox_play: std::collections::BTreeMap::new(),
            sponge_busy: false,
            bp_mounts_used: false,
            sponge_pending: Vec::new(),
            pet_deaths: Vec::new(),
            wither_rose_touches: Vec::new(),
            server_relight: false,
            band_light_track: false,
            band_light_dirty: Vec::new(),
            band_light_seen: Default::default(),
            band_edits: Vec::new(),
            modern_trapdoors: false,
            craft_shift_grid: false,
            dry_nether_end: false,
            enderman_griefing: true,
            announce_sleep: false,
            pending_player_puffs: None,
            snow_golem_damage: 0,
            bedrock_tnt: None,
            vox: None,
            bedrock_blast_next: false,
            relight_ext: Default::default(),
            spawn_monsters: false,
            do_mob_spawning: true,
            saving_disabled: false,
            gone_furnaces: Vec::new(),
            gone_stands: Vec::new(),
            mob_griefing: true,
            explosion_charged_skull: false,
            explosion_drop_all_next: false,
            vec3_pool: Vec3Pool::default(),
            path_search: None,
            path_memo: Default::default(),
            path_budget: 0,
            path_dmd: None,
            hunting: false,
            deep_rules: deep_hunt::DeepRules::OFF,
            push_fused: true,
            mob_perf: dormant::MobPerf::OFF,
            mob_perf_stats: Default::default(),
            dormant_recheck: dormant::RECHECK_TICKS,
            push_ctx: None,
            minecart_listed: false,
            mob_visibility: Default::default(),
            game_rules: {
                // (the rule belongs to the extension `announce-sleep`, off here: vanilla has no such rule)
                let mut r = crate::game_rules::GameRules::new();
                r.hide("announceSleep");
                // (`doWeatherCycle` belongs to the `modern_commands` extension, off here: see `World::set_weather_rule`)
                r.hide("doWeatherCycle");
                r
            },
            explosions: std::collections::VecDeque::new(),
            scoreboard: crate::scoreboard::Scoreboard::new(),
            scoreboard_packets: std::collections::VecDeque::new(),
            equipment_tags: std::collections::VecDeque::new(),
            all_players_sleeping: false,
            calendar: (1, 1),
            calendar_clock: None,
            spawn_chunks: mc_jvm::JavaHashMap::new(),
            spawn_identities: Default::default(),
            spawn_identity_override: None,
            chunks_to_unload: mc_jvm::JavaHashMap::new(),
            saved_chunks: Default::default(),
            storage: None,
            saved_entities: Default::default(),
            foreign_entities: Default::default(),
            entities_to_remove: Vec::new(),
            chunks_unloaded_total: 0,
            block_events: [Vec::new(), Vec::new()],
            block_event_index: 0,
            ticking_block_entities: false,
            moving_list: Vec::new(),
            moving_pending: Vec::new(),
            be_pending_notify: Vec::new(),
            lightning_strikes: Vec::new(),
            global_entities: Vec::new(),
            lightning_cooldown: 0,
            wire_should_signal: true,
            wire_neighbors: mc_jvm::JavaHashMap::new(),
            dropped_items: Vec::new(),
            assumed_loaded: Default::default(),
            empty_for_missing: false,
            empty_chunk: Chunk::empty(0, 0),
            bounds: WorldBounds::VANILLA,
            band_load: Default::default(),
            client_biome_source: None,
            empty_biomes: Box::new([255; 256]),
            source: None,
            random: std::rc::Rc::new(JavaRandom::new(0)),
            torch_toggles: Vec::new(),
            torch_burnouts: 0,
            math_random: JavaRandom::new(0),
            explosion_random: JavaRandom::new(0x5DEECE66D),
            cart_blast: None,
            explosion_depth: 0,
            carts_in_flight: Vec::new(),
            pending_transfers: Vec::new(),
            portal_copies: HashMap::new(),
            piston_moving_entity: false,
            portal_resume: false,
            end_portal_snapshot: None,
            move_fire_before: None,
            collide_buf: Vec::new(),
            end_portal_force_place: false,
            end_portal_hit: false,
            projectile_entity_hits: 0,
            grass_eaten: 0,
            ignore_furnace_removal: false,
            be_list: Vec::new(),
            item_random: None,
            enchant_random: None,
            acting_names: Vec::new(),
            acting_player_names: Vec::new(),
            dispense_ignited: true,
            pending_ambient: Vec::new(),
            pending_rocket_items: Vec::new(),
            dispense_dyed: true,
            live_seed: None,
            end_entities: Vec::new(),
            entity_randoms: 0,
            torch_burnout_log: Vec::new(),
            feature_notify: false,
            day_time: 0,
            played_ticks: 0,
            played_active: false,
            ragdoll_hold: Default::default(),
            ragdoll_limp: Default::default(),
            ragdoll_mob_odds: 0,
            ragdoll_corpses_new: Vec::new(),
            played_net: None,
            weather: Weather::default(),
            ambient_darkness: 0,
            siege: siege::Siege::default(),
            player_names: HashMap::new(),
            killer_random: None,
            removed_positions: HashMap::new(),
            removed_order: std::collections::VecDeque::new(),
            ghosts: HashMap::new(),
            ghost_order: std::collections::VecDeque::new(),
            removed_names: HashMap::new(),
            removed_eyes: HashMap::new(),
            removed_monster: std::collections::HashSet::new(),
            decay_center: 0,
            xp_dropped: 0,
            players: Vec::new(),
            player_ids: Vec::new(),
            limbo_player_ids: Vec::new(),
            foreign_throwers: Vec::new(),
            foreign_map_players: Vec::new(),
            foreign_hook_clears: Vec::new(),
            stranded_bobbers: std::collections::HashMap::new(),
            foreign_reel: None,
            foreign_spawns: None,
            pickup_snapshots: Vec::new(),
            last_player_death: None,
            pvp: true,
            dedicated: true,
            random_tick_lcg: 0,
            ambient_sound_cooldown: 0,
            ticking_chunks: mc_jvm::JavaHashMap::new(),
            identities: Default::default(),
            last_ticking_chunks: Default::default(),
            identity_override: None,
            difficulty: 1,
            liquid_adjacent_sources: [0; 2],
            liquid_spread: [[false; 4]; 2],
            liquid_distance: [[0; 4]; 2],
        }
    }

    /// The pending ticks in the order the server iterates them.
    pub fn scheduled_ticks(&self) -> impl Iterator<Item = &TickEntry> {
        self.ticks.iter()
    }

    /// Re-inserts a pending tick as a fresh `scheduledTicks.add(t)` + `scheduledTicksInOrder.add(t)` would (no
    /// `contains` check first): the hash set may find an equal tick on its insertion path and keep that one, the
    /// tree set always takes it. Used to rebuild tick sets from an ordered list (the feature oracle does the same).
    pub fn restore_scheduled_tick(&mut self, t: TickEntry) {
        let id = self.next_tick_id;
        self.next_tick_id += 1;
        self.ticks.insert(t, id, false);
    }

    /// Adds an existing pending tick (e.g. from a save) behind all current ones with equal time and priority, as a
    /// newly created `ScheduledTick` would be; de-duplicated like `ScheduledTick.equals`.
    pub fn add_scheduled_tick(&mut self, t: TickEntry) {
        let id = self.next_tick_id;
        self.next_tick_id += 1;
        self.insert_tick(t, id);
    }

    /// `ServerWorld.loadScheduledTick(x, y, z, block, delay, priority)` (ticks from a chunk's `TileTicks`): priority
    /// always set, time `delay + worldTime` only when block > 0, no loaded-area check.
    pub fn load_scheduled_tick(&mut self, t: &crate::chunk::StoredTick) {
        let id = self.next_tick_id;
        self.next_tick_id += 1;
        let time = t.world_time(self.time);
        self.insert_tick(TickEntry { block: t.block, x: t.x, y: t.y, z: t.z, time, priority: t.priority }, id);
    }

    /// `if (!scheduledTicks.contains(t)) { scheduledTicks.add(t); scheduledTicksInOrder.add(t); }` where `contains`
    /// is `t.equals(existing)`: same position and `Block.areEqual(t.block, existing.block)`.
    fn insert_tick(&mut self, t: TickEntry, id: u64) {
        self.ticks.insert(t, id, true);
    }

    /// `ServerWorld.scheduleTick(x, y, z, block, delay, priority)` (`doTicksImmediately` false: it is only set by
    /// the liquid-fall and liquid-pocket features and nether fortresses, which are not ported yet).
    pub fn schedule_tick(&mut self, x: i32, y: i32, z: i32, id: i32, mut delay: i32, priority: i32) {
        let tick_id = self.next_tick_id; // new ScheduledTick(...) takes an id even if it is not added
        self.next_tick_id += 1;
        let mut margin = 0;
        if self.do_ticks_immediately && id > 0 {
            if block::by_id(id).expect("NullPointerException: unregistered block").accepts_immediate_ticks {
                // run the tick now (with World.random) if the 17x17x17 area is loaded; never scheduled
                margin = 8;
                if self.is_area_loaded_box(x - margin, y - margin, z - margin, x + margin, y + margin, z + margin) {
                    let b = self.get_block(x, y, z);
                    if b == id && b > 0 {
                        self.tick_block(b, x, y, z, None);
                    }
                }
                return;
            }
            delay = 1;
        }
        if self.is_area_loaded_box(x - margin, y - margin, z - margin, x + margin, y + margin, z + margin) {
            let mut t = TickEntry { block: id, x, y, z, time: 0, priority: 0 };
            if id > 0 {
                t.time = (delay as i64).wrapping_add(self.time);
                t.priority = priority;
            }
            // (WG-D4: a tick for a band that is not awake is kept with the band)
            if (y as u32) >= 256 && self.dormant_tick_for(&t) {
                return;
            }
            self.insert_tick(t, tick_id);
        }
    }

    /// `isAir(x, y, z)`.
    /// `ServerWorld.canModify(player, x, y, z)` = `!server.isSpawnProtected(world, x, y, z, player)` (the player is the one
    /// [`World::spawn_prot`] was set for).
    pub fn can_modify(&self, x: i32, z: i32) -> bool {
        match self.spawn_prot {
            Some(radius) => {
                let (sx, _, sz) = self.spawn_point;
                (x.wrapping_sub(sx)).wrapping_abs().max((z.wrapping_sub(sz)).wrapping_abs()) > radius
            }
            None => true,
        }
    }

    pub fn is_air(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.get_block(x, y, z) == 0
    }

    /// `getActualLight(x, y, z)`: `WorldChunk.getActualLightAt(x, y, z, 0)` = max(sky, block); a missing section
    /// counts as full sky light (15) in a world with sky.
    pub fn get_actual_light(&mut self, x: i32, y: i32, z: i32) -> i32 {
        if !self.bounds.is_vanilla() && !(0..256).contains(&y) {
            // a row of a band (the light of an unparsed band is its approximation, see `band_light.rs`)
            if !self.bounds.contains_y(y) || !in_world(x, z) {
                return 0;
            }
            self.chunk_at(x >> 4, z >> 4);
            let sky = self.bl_get(LightType::Sky, x, y, z);
            return i32::from(sky.max(self.bl_get(LightType::Block, x, y, z)));
        }
        if y < 0 {
            return 0;
        }
        let y = y.min(255);
        let has_sky_light = self.has_sky_light;
        let c = self.chunk_at(x >> 4, z >> 4);
        match &c.sections[(y >> 4) as usize] {
            None => {
                if has_sky_light {
                    15
                } else {
                    0
                }
            }
            Some(s) => {
                let sky = if has_sky_light { s.get_sky_light(x & 15, y & 15, z & 15) } else { 0 };
                sky.max(s.get_block_light(x & 15, y & 15, z & 15))
            }
        }
    }

    /// `hasSolidTop(x, y, z)`: solid-blocking full cubes, upside-down stairs, top slabs, hoppers, full snow layers.
    pub fn has_solid_top(&mut self, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        if block::by_id(id).is_none() {
            return false;
        }
        let meta = self.get_block_metadata(x, y, z);
        block_has_solid_top(id, meta)
    }

    /// `getBiome(x, z)`: the loaded chunk's biome byte (`WorldChunk.getBiomeAt`; unregistered ids give PLAINS; a byte
    /// of 255 is computed by the biome source and stored), else the dimension's biome source (no chunk is loaded).
    pub fn get_biome(&mut self, x: i32, z: i32) -> &'static Biome {
        // isChunkLoaded(x, 0, z): y 0 is in range
        if in_world(x, z) && self.is_chunk_loaded_at(x >> 4, z >> 4) {
            let col = ((z & 15) << 4 | (x & 15)) as usize;
            let mut id = self.loaded(x >> 4, z >> 4).biomes[col] as i32;
            if id == 255 {
                let (cx, cz) = (x >> 4, z >> 4);
                let b = self.biome_from_source((cx << 4) + (x & 15), (cz << 4) + (z & 15));
                id = b.id;
                self.loaded_mut(cx, cz).biomes[col] = (id & 0xFF) as u8;
            }
            return self.biome_for_id(id);
        }
        if self.empty_for_missing {
            // `ClientChunkCache.hasChunk` is always true and `getChunk` answers the shared `EmptyChunk(world, 0, 0)`: its `getBiomeAt` asks the
            // source for the column of chunk 0 and keeps the answer for every missing chunk after
            let col = ((z & 15) << 4 | (x & 15)) as usize;
            let mut id = self.empty_biomes[col] as i32;
            if id == 255 {
                id = self.biome_from_source(x & 15, z & 15).id;
                self.empty_biomes[col] = (id & 0xFF) as u8;
            }
            return self.biome_for_id(id);
        }
        self.biome_from_source(x, z)
    }

    /// `world.dimension.biomeSource.getBiome(x, z)`: the Nether's and the End's are `FixedBiomeSource`s (Hell, Sky); the overworld's is the
    /// layered `BiomeSource`, the chunk source's on a server and the client's own (seed 0) without one.
    fn biome_from_source(&mut self, x: i32, z: i32) -> &'static Biome {
        match self.dimension {
            -1 => Biome::get(crate::biome_layer::biome::HELL),
            1 => Biome::get(crate::biome_layer::biome::THE_END),
            _ => match self.source.as_mut() {
                Some(s) => s.generator.biome_source.get_biome(x, z),
                None => self
                    .client_biome_source
                    .get_or_insert_with(|| Box::new(crate::biome_source::BiomeSource::new(0, crate::biome_layer::WorldGeneratorType::Default)))
                    .get_biome(x, z),
            },
        }
    }

    /// `getPrecipitationHeight(x, z)` -> `WorldChunk.getPrecipitationHeightAt`: computed lazily (cached until a
    /// block change at or above it resets it to -999): one above the highest block whose material blocks movement
    /// or is liquid, scanning down from the top of the highest section to y 1; -1 if none.
    pub fn get_precipitation_height(&mut self, x: i32, z: i32) -> i32 {
        if self.empty_for_missing && !self.chunks.contains_key(&(x >> 4, z >> 4)) {
            // the client's `EmptyChunk`: nothing blocks, nothing is liquid -> -1 (its map is only ever computed that way)
            return -1;
        }
        let has_sky = self.has_sky_light;
        let c = self.loaded_mut(x >> 4, z >> 4);
        let (lx, lz) = (x & 15, z & 15);
        let col = (lx | lz << 4) as usize;
        let mut h = c.precipitation_height[col];
        if h == -999 {
            // (an extended chunk walks down from its highest band section to the world's bottom, WG-D3)
            let (mut y, lo) = if c.ext.is_some() {
                let _ = c.ensure_all_bands(has_sky);
                (c.highest_offset_all() + 15, c.bounds().min_y)
            } else {
                (c.highest_section_offset() + 15, 0)
            };
            h = -1;
            // (DEEP-BEACON-HANG: "found" is its own flag, not `h == -1`: a block at y -2 is one above -1 too, and the loop, which stops moving down once it
            // has found one, read that as "nothing yet" and went round for ever - the server's weather tick and the client's rain, with a beacon, a floor
            // or any block that blocks movement at y -2 as the highest in a column open to the sky. For y >= 0 the answers are the same.)
            let mut found = false;
            while y > lo && !found {
                let id = c.get_block(lx, y, lz);
                let m = if id == 0 { Material::Air } else { block::by_id(id).expect("registered").material };
                if !m.props().blocks_movement && !m.props().liquid {
                    y -= 1;
                } else {
                    h = y + 1;
                    found = true;
                }
            }
            c.precipitation_height[col] = h;
        }
        h
    }

    /// `canFreeze(x, y, z, needsAdjacentNonWaterBlock)`: cold biome (temperature <= 0.15), block light < 10, and
    /// still or flowing water with metadata 0 (with the flag: also a non-water block next to it).
    pub fn can_freeze(&mut self, x: i32, y: i32, z: i32, needs_adjacent_non_water: bool) -> bool {
        let temperature = self.biome_at(x, y, z).temperature;
        if temperature > 0.15 {
            return false;
        }
        if self.bounds.contains_y(y) && self.block_light_at(x, y, z) < 10 {
            let id = self.get_block(x, y, z);
            if (id == 9 || id == 8) && self.get_block_metadata(x, y, z) == 0 {
                if !needs_adjacent_non_water {
                    return true;
                }
                let mut surrounded = true;
                if surrounded && self.get_material(x - 1, y, z) != Material::Water {
                    surrounded = false;
                }
                if surrounded && self.get_material(x + 1, y, z) != Material::Water {
                    surrounded = false;
                }
                if surrounded && self.get_material(x, y, z - 1) != Material::Water {
                    surrounded = false;
                }
                if surrounded && self.get_material(x, y, z + 1) != Material::Water {
                    surrounded = false;
                }
                if !surrounded {
                    return true;
                }
            }
        }
        false
    }

    /// `canSnowFall(x, y, z)`: cold biome (temperature <= 0.15), block light < 10, air here, a snow layer could be
    /// placed, and the block below is neither air nor ice and blocks movement.
    pub fn can_snow_fall(&mut self, x: i32, y: i32, z: i32) -> bool {
        if self.biome_at(x, y, z).temperature > 0.15 {
            return false;
        }
        if self.bounds.contains_y(y) && self.block_light_at(x, y, z) < 10 {
            let below = self.get_block(x, y - 1, z);
            let here = self.get_block(x, y, z);
            if here == 0
                && crate::block_logic::can_be_placed(self, 78, x, y, z)
                && below != 0
                && below != 79
                && block::by_id(below).expect("registered").material.props().blocks_movement
            {
                return true;
            }
        }
        false
    }

    /// `getMaterial(x, y, z)`.
    pub fn get_material(&mut self, x: i32, y: i32, z: i32) -> Material {
        let id = self.get_block(x, y, z);
        if id == 0 { Material::Air } else { block::by_id(id).expect("registered").material }
    }

    /// `getSurfaceHeight(x, z)`: one above the highest block that blocks movement and is not leaves, scanning down
    /// from the top of the highest section (of the high bands too in a tall world: `highest_offset_all`, equal to the core
    /// band's top in a vanilla-height world); -1 if none.
    pub fn get_surface_height(&mut self, x: i32, z: i32) -> i32 {
        let c = self.chunk_at(x >> 4, z >> 4);
        let mut y = c.highest_offset_all() + 15;
        while y > 0 {
            let id = c.get_block(x & 15, y, z & 15);
            if id != 0 {
                let m = block::by_id(id).expect("registered").material;
                if m.props().blocks_movement && m != Material::Leaves {
                    return y + 1;
                }
            }
            y -= 1;
        }
        -1
    }

    pub fn insert_chunk(&mut self, mut chunk: Chunk) {
        chunk.adopt_bounds(self.bounds);
        self.backfill_deep_cells(&mut chunk);
        // WorldChunk.load -> World.loadBlockEntities: the chunk's block entities join World.blockEntities in the chunk map's (HashMap)
        // order, the moving blocks among them (a moving block joins the pending list while block entities tick)
        let (cx, cz) = (chunk.x, chunk.z);
        for (p, be) in chunk.block_entities.iter() {
            match be {
                crate::block_entity::BlockEntity::Piston(m) => {
                    if self.ticking_block_entities {
                        self.moving_pending.push(m.clone());
                    } else {
                        self.moving_list_push(m.clone());
                    }
                }
                _ => self.be_list.push((cx * 16 + p.x, p.y, cz * 16 + p.z)),
            }
        }
        self.chunk_list.push((chunk.x, chunk.z));
        // (an entity listed for this chunk before it was in the map - made while its neighbour was populated - was added to it by
        // `WorldChunk.addEntity`, which flags the chunk)
        if self.entity_sections.get(&(cx, cz)).is_some_and(|s| s.iter().any(|l| !l.is_empty())) {
            chunk.last_save_had_entities = true;
        }
        // `bp_observer`: a loaded chunk with observers joins the index
        if !self.is_multiplayer && Self::chunk_has_observer(&chunk) {
            self.bp_observer_chunks.insert((cx, cz));
        }
        self.chunks.insert((chunk.x, chunk.z), chunk);
        self.jukebox_chunk_loaded(cx, cz);
        self.watch_chunk(cx, cz);
    }

    /// Every chunk in memory, by chunk position.
    pub fn chunk_map(&self) -> &crate::pos_hash::ChunkMap<Chunk> {
        self.chunks.map()
    }

    /// RD80-1: whether the chunk map holds the column, from the loaded bitmap (the client's whole-window scans; see `ChunkLookup::column_loaded`).
    #[inline]
    pub fn column_loaded(&self, cx: i32, cz: i32) -> bool {
        self.chunks.column_loaded(cx, cz)
    }

    /// RD80-1: changes whenever a chunk is inserted or removed (see `ChunkLookup::generation`).
    pub fn chunk_set_generation(&self) -> u64 {
        self.chunks.generation()
    }

    /// RD80-1: the chunks removed from the map so far.
    pub fn chunk_removals(&self) -> u64 {
        self.chunks.removals()
    }

    /// Whether `set_block_with_metadata` can place this block id (its callbacks are ported or verified no-ops).
    pub fn can_place_id(id: i32) -> bool {
        in_bitmap(&PLACEABLE_MAP, id) || crate::bp_ext::blocks::is_block(id)
    }

    pub fn chunk(&self, cx: i32, cz: i32) -> Option<&Chunk> {
        self.chunks.get(&(cx, cz))
    }

    /// `isChunkLoadedAt`.
    pub fn chunk_mut(&mut self, cx: i32, cz: i32) -> Option<&mut Chunk> {
        self.chunks.get_mut(&(cx, cz))
    }

    pub fn is_chunk_loaded_at(&self, cx: i32, cz: i32) -> bool {
        self.chunks.contains_key(&(cx, cz)) || self.assumed_loaded.contains(&(cx, cz))
    }

    /// Marks a chunk as loaded without its data (differential tests: the original had it loaded, but it was not
    /// captured). Loaded-area checks see it; reading it panics, so nothing silently diverges.
    pub fn assume_loaded(&mut self, cx: i32, cz: i32) {
        self.assumed_loaded.insert((cx, cz));
        self.chunks.invalidate_area_memo();
    }

    /// `getChunkAt` for a chunk that must be loaded (see the module docs).
    fn missing_chunk(&self, cx: i32, cz: i32) -> ! {
        Self::missing_chunk_in(&self.assumed_loaded, cx, cz)
    }

    fn missing_chunk_in(assumed_loaded: &crate::pos_hash::PosSet<(i32, i32)>, cx: i32, cz: i32) -> ! {
        if assumed_loaded.contains(&(cx, cz)) {
            panic!("chunk {cx},{cz} is loaded in the original but its data was not captured");
        }
        panic!("chunk {cx},{cz} not loaded (would be loaded/generated)")
    }

    /// `getChunkAt` / `ServerChunkCache.getChunk`: the chunk, loaded or generated if missing (the server's
    /// `forceLoad` is always true). Without a chunk source, a missing chunk panics.
    pub(crate) fn chunk_at(&mut self, cx: i32, cz: i32) -> &mut Chunk {
        if self.source.is_some() && !self.chunks.contains_key(&(cx, cz)) {
            self.load_chunk(cx, cz);
        }
        self.loaded_mut(cx, cz)
    }

    /// `ServerChunkCache.hasChunk(x, z)`.
    pub fn has_chunk(&self, cx: i32, cz: i32) -> bool {
        self.chunks.contains_key(&(cx, cz))
    }

    /// `ServerChunkCache.loadChunk(x, z)` for a world without saved chunks: generate (`getChunk`: terrain, surface,
    /// caves, ravines, biome bytes, `populateHeightMap`), store, then `WorldChunk.populate` (which may populate this
    /// chunk and up to three neighbours, and so generate more chunks).
    pub fn load_chunk(&mut self, cx: i32, cz: i32) {
        // ServerChunkCache.loadChunk: a chunk queued for unloading is kept
        self.chunks_to_unload.remove(&chunk_pos_to_long(cx, cz));
        if self.chunks.contains_key(&(cx, cz)) {
            return;
        }
        if let Some(saved) = self.saved_chunks.get(&(cx, cz)).cloned() {
            #[cfg(feature = "perf-layer")]
            self.prefetch_discard(cx, cz);
            self.reload_saved_chunk(cx, cz, saved);
            return;
        }
        if let Some(level) = self.chunk_from_storage(cx, cz) {
            #[cfg(feature = "perf-layer")]
            self.prefetch_discard(cx, cz);
            self.reload_saved_chunk(cx, cz, level);
            self.saved_entities.remove(&(cx, cz));
            return;
        }
        let has_sky = self.has_sky_light;
        let world_random = &self.random;
        let source = self.source.as_mut().expect("no chunk source");
        // (the generator serves the world's top; a source set after the bounds learns it here)
        source.set_top(self.bounds.max_y);
        let nether = source.nether.is_some();
        // the performance layer: the same chunk (terrain, blocks, biomes, height map and sky light) made by a worker,
        // with the generator Random's state after its terrain (overworld only)
        #[cfg(feature = "perf-layer")]
        let made = if nether || source.end.is_some() || source.beta.is_some() { None } else { source.terrain.as_mut().and_then(|t| t.take(cx, cz)) };
        #[cfg(not(feature = "perf-layer"))]
        let made: Option<(Chunk, JavaRandom)> = None;
        let made = made.map(|(c, r)| {
            source.generator.random.copy_state_from(&r);
            c
        });
        // FlatChunkGenerator.getChunk: the layers' sections, populateHeightMap, the fixed biome's id in every column (the
        // structure scan below comes between the two height map passes, and touches nothing of the chunk)
        let made = match (made, source.flat.as_ref()) {
            (None, Some(f)) => {
                let mut c = Chunk::from_flat_layers(&f.blocks, &f.metadata, cx, cz, has_sky);
                c.populate_height_map(has_sky);
                let ids = source.generator.biome_source.get_biomes(cx.wrapping_mul(16), cz.wrapping_mul(16), 16, 16);
                c.biomes = ids.iter().map(|&b| b as u8).collect();
                c.populate_height_map(has_sky);
                Some(c)
            }
            (made, _) => made,
        };
        let mut blended = false;
        let raw = if made.is_some() {
            None
        } else if let Some(n) = source.nether.as_mut() {
            // NetherChunkGenerator.getChunk: every biome is HELL; no height map pass (only the border light checks reset)
            Some(crate::overworld::RawChunk { blocks: n.generate(cx, cz), biomes: [crate::nether::HELL; 256], random_after: None, bands: None, meta: None })
        } else if let Some(e) = source.end.as_mut() {
            // TheEndChunkGenerator.getChunk: every biome is THE_END; populateHeightMap as the overworld
            Some(crate::overworld::RawChunk { blocks: e.generate(cx, cz), biomes: [crate::end::SKY; 256], random_after: None, bands: None, meta: None })
        } else if let Some(b) = source.beta.as_ref() {
            // the Beta 1.7.3 generator (128 high; its 11 biomes are the config's `beta_*` band biomes, ids 40..=50)
            let raw = b.generate(cx, cz);
            let mut biomes = [0u8; 256];
            for x in 0..16 {
                for z in 0..16 {
                    biomes[z << 4 | x] = 40 + raw.biomes[x * 16 + z] as u8;
                }
            }
            Some(crate::overworld::RawChunk { blocks: raw.blocks, biomes, random_after: None, bands: None, meta: None })
        } else if let Some(raw) = source.raw_cache.as_ref().and_then(|c| c.get(&(cx, cz))) {
            // generating leaves the shared generator Random in a state population goes on with (a chunk generated in the middle
            // of a population is the vanilla cascade): a cached chunk puts the same state back
            if let Some(s) = raw.random_after {
                source.generator.random.set_state(s);
            }
            Some(raw.clone())
        } else {
            let raw = source.generator.generate(cx, cz);
            blended = source.generator.last_blended();
            Some(raw)
        };
        if source.place_structures {
            // getChunk: mineshaft, village, stronghold, temple scans (their starts are created here)
            Self::scan_structures(source, world_random, cx, cz);
        }
        source.load_order.push((cx, cz));
        if source.populating > 0 {
            source.cascades.push((cx, cz));
        }
        let c = match (made, raw) {
            (Some(c), _) => c,
            (None, Some(raw)) => Self::chunk_from_raw(&raw, cx, cz, has_sky, nether),
            (None, None) => unreachable!(),
        };
        let mut c = c;
        c.gen_stamp = self.source.as_ref().and_then(|s| s.gen_stamp.clone());
        c.gen_blended = (c.gen_blended || blended) && c.gen_stamp.is_some();
        self.chunk_list.push((cx, cz));
        c.adopt_bounds(self.bounds);
        self.chunks.insert((cx, cz), c);
        self.watch_chunk(cx, cz);
        // chunk.load(): adds its entities / block entities to the world (none when generated)
        // population's features are their own instances with notifyNeighbors = false, even when this chunk is
        // generated in the middle of a sapling's (notifying) tree
        let notify = std::mem::replace(&mut self.feature_notify, false);
        self.populate_neighbors(cx, cz);
        self.feature_notify = notify;
    }

    /// The starts of the stronghold generator in its map's order: (chunk x, chunk z, valid, `getCenterPos()` of the first piece, every
    /// piece's id and bounds (min x y z, max x y z)); for the tests.
    #[allow(clippy::type_complexity)]
    pub fn stronghold_start_pieces(&self) -> Vec<(i32, i32, bool, (i32, i32, i32), Vec<(String, [i32; 6])>)> {
        let Some(source) = self.source.as_ref() else { return Vec::new() };
        let Some(f) = source.structures.iter().flatten().find(|f| f.kind == crate::structure::StartKind::Stronghold) else { return Vec::new() };
        f.in_map_order()
            .into_iter()
            .map(|i| {
                let s = &f.starts[i];
                let c = s.pieces.first().map_or((0, 0, 0), |p| p.center_pos());
                let pieces = s
                    .pieces
                    .iter()
                    .map(|p| {
                        let b = &p.base().bounds;
                        let id = p.to_nbt().get_string("id").map(|j| j.to_string()).unwrap_or_default();
                        (id, [b.min_x, b.min_y, b.min_z, b.max_x, b.max_y, b.max_z])
                    })
                    .collect();
                (s.chunk_x, s.chunk_z, s.is_valid(), c, pieces)
            })
            .collect()
    }

    /// `World.findNearestStructure("Stronghold", x, y, z)`: the overworld generator's stronghold generator
    /// (`findNearestPosition`); the Nether's and the End's generators know none.
    pub fn find_nearest_stronghold(&mut self, x: i32, y: i32, z: i32) -> Option<(i32, i32, i32)> {
        let source = self.source.as_mut()?;
        if source.nether.is_some() || source.end.is_some() {
            return None;
        }
        let seed = source.seed;
        let ChunkSource { structures, generator, .. } = &mut **source;
        let f = structures.iter_mut().flatten().find(|f| f.kind == crate::structure::StartKind::Stronghold)?;
        let mut ctx = crate::structure::StartContext { seed, biome_source: &mut generator.biome_source, world_random: &self.random };
        f.find_nearest_position(&mut ctx, x, y, z)
    }

    /// The structure generators' scan for a chunk (`getChunk` / `placeStructures`): their starts are created.
    fn scan_structures(source: &mut ChunkSource, world_random: &JavaRandom, cx: i32, cz: i32) {
        let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Structures);
        let seed = source.seed;
        for f in source.structures.iter_mut() {
            let f = f.as_mut().expect("the structure feature");
            let mut ctx = crate::structure::StartContext { seed, biome_source: &mut source.generator.biome_source, world_random };
            f.generate(seed, cx, cz, &mut ctx);
        }
    }

    /// `ServerChunkCache.loadChunk` for a chunk in storage: read back (its scheduled ticks reach the world as it is
    /// read), the structure scan (`placeStructures`), `WorldChunk.load()` (block entities), `populate`.
    fn reload_saved_chunk(&mut self, cx: i32, cz: i32, level: NbtCompound) {
        let mut ticks = Vec::new();
        // (`load_nbt` of {Level: level}, the compound handed over instead of copied)
        let chunk = Chunk::load_level(level, cx, cz, self.has_sky_light, &mut ticks)
            .expect("a saved chunk reads back")
            .expect("a saved chunk has a Level and Sections");
        // (WG-D4: a tick of this column in a band, from a list written before the bands kept their own, is dormant until the band wakes)
        let mut band_ticks: Vec<crate::chunk::StoredTick> = Vec::new();
        for t in &ticks {
            if !self.bounds.is_vanilla() && crate::chunk_bands::Band::of_y(t.y).is_some() && self.bounds.contains_y(t.y) && t.x >> 4 == cx && t.z >> 4 == cz {
                band_ticks.push(*t);
                continue;
            }
            self.load_scheduled_tick(t);
        }
        if let Some(source) = self.source.as_mut() {
            if source.place_structures {
                Self::scan_structures(source, &self.random, cx, cz);
            }
        }
        self.insert_chunk(chunk);
        // (`ServerChunkCache.loadChunkFromStorage`: `lastSaveTime = world.getTime()`)
        let now = self.time;
        if let Some(c) = self.chunks.get_mut(&(cx, cz)) {
            c.last_save_time = now;
        }
        if !self.bounds.is_vanilla() {
            // WG-D9 (found by the fuzzer): an empty high band has no blob (it is "loaded" at once, no parse will light it), but the light the core
            // band's sources throw up into it is not stored (empty sections are not), so after a reload its lowest rows read dark. Pull it in now.
            let empty_high = self
                .chunks
                .get(&(cx, cz))
                .and_then(|c| c.ext.as_deref())
                .is_some_and(|e| matches!(e.state(crate::chunk_bands::Band::High), crate::chunk_bands::BandState::Loaded) && !e.has_sections(crate::chunk_bands::Band::High));
            if empty_high && self.bounds.max_y > 256 {
                self.band_light_load(cx, cz, crate::chunk_bands::Band::High);
            }
        }
        if !band_ticks.is_empty() {
            self.divert_band_ticks(cx, cz, band_ticks);
        }
        if self.server_relight {
            // (the extension: its lit neighbours' border light is checked when it is lit)
            self.loaded_mut(cx, cz).light_edge_check = true;
        }
        // AnvilChunkStorage.loadChunk: the saved entities are made (in list order) and put into the chunk's lists; then
        // WorldChunk.load() hands them to the world
        let saved = self.saved_entities.get(&(cx, cz)).cloned().unwrap_or_default();
        // (WG-D4: the ones standing in a band of a world with bands wait for the band)
        let saved = self.divert_band_entities(cx, cz, saved);
        self.spawn_saved_entities(cx, cz, saved);
        self.populate_neighbors(cx, cz);
        if self.server_relight {
            // the extension: a populated chunk from storage may complete its own and its +x / +z neighbours' readiness
            self.light_queue_around(cx, cz);
            self.light_flush();
        }
    }

    /// `WorldChunk.populate(source, source, x, z)`: this chunk and its -x / -z / -x-z neighbours are populated once
    /// their +x, +z and +x+z neighbours are loaded. Vanilla's second and third conditions each test one chunk twice;
    /// the chunk they leave out is this one, which is loaded, so the slips are harmless (kept literally).
    fn populate_neighbors(&mut self, cx: i32, cz: i32) {
        let has = |w: &World, x: i32, z: i32| w.has_chunk(x, z);
        let populated = |w: &World, x: i32, z: i32| w.chunks[&(x, z)].terrain_populated;
        if !populated(self, cx, cz) && has(self, cx + 1, cz + 1) && has(self, cx, cz + 1) && has(self, cx + 1, cz) {
            self.populate_chunk_at(cx, cz);
        }
        if has(self, cx - 1, cz)
            && !populated(self, cx - 1, cz)
            && has(self, cx - 1, cz + 1)
            && has(self, cx, cz + 1)
            && has(self, cx - 1, cz + 1)
        {
            self.populate_chunk_at(cx - 1, cz);
        }
        if has(self, cx, cz - 1)
            && !populated(self, cx, cz - 1)
            && has(self, cx + 1, cz - 1)
            && has(self, cx + 1, cz - 1)
            && has(self, cx + 1, cz)
        {
            self.populate_chunk_at(cx, cz - 1);
        }
        if has(self, cx - 1, cz - 1) && !populated(self, cx - 1, cz - 1) && has(self, cx, cz - 1) && has(self, cx - 1, cz) {
            self.populate_chunk_at(cx - 1, cz - 1);
        }
    }

    /// `ServerChunkCache.populateChunk(source, x, z)`: get the chunk (loading it if needed); unless already
    /// populated, mark it and run the generator's `populateChunk`.
    pub fn populate_chunk_at(&mut self, cx: i32, cz: i32) {
        let c = self.chunk_at(cx, cz);
        if !c.terrain_populated {
            c.terrain_populated = true;
            if let Some(s) = self.source.as_mut() {
                s.populating += 1;
            }
            if self.source.as_ref().is_some_and(|s| s.nether.is_some()) {
                crate::populate::populate_nether(self, cx, cz);
            } else if self.source.as_ref().is_some_and(|s| s.flat.is_some()) {
                crate::populate::populate_flat(self, cx, cz);
            } else if self.source.as_ref().is_some_and(|s| s.end.is_some()) {
                crate::populate::populate_end(self, cx, cz);
            } else if self.source.as_ref().is_some_and(|s| s.beta.is_some()) {
                self.populate_beta(cx, cz);
            } else if let Some((gen, shift, structures)) = self.source.as_mut().and_then(|s| s.generator.beta_populator(cx, cz)) {
                // (WG-BETA-2) the population centre is in the core of a Beta region: the b1.7.3 populator, one block lower
                if structures {
                    crate::populate::place_structures_only(self, cx, cz);
                }
                self.populate_beta_shifted(&gen, cx, cz, shift);
            } else {
                crate::populate::populate_chunk(self, cx, cz);
            }
            if let Some(s) = self.source.as_mut() {
                s.populating -= 1;
            }
            // (`ServerChunkCache.populateChunk`: `markDirty()` after the generator's populate)
            if let Some(c) = self.chunks.get_mut(&(cx, cz)) {
                c.mark_dirty();
            }
            if self.server_relight {
                // the extension: the chunks this population may have made final are lit (at the end of the outermost one)
                self.light_queue_around(cx, cz);
                self.light_flush();
            }
        }
    }

    /// The end of `getChunk`: the chunk from the generated block array, its biome ids, and (except in the Nether)
    /// `populateHeightMap` (height map and sky light). A pure function of its arguments.
    pub(crate) fn chunk_from_raw(raw: &crate::overworld::RawChunk, cx: i32, cz: i32, has_sky: bool, nether: bool) -> Chunk {
        let _t = crate::gen_timing::scope(crate::gen_timing::Stage::HeightMap);
        // (a tall raw chunk, WG-D7, has its own layout; the vanilla 128-high one is the old path)
        let mut c = if raw.blocks.len() > crate::overworld::CHUNK_BLOCKS {
            Chunk::from_tall_blocks(&raw.blocks, cx, cz, has_sky)
        } else {
            Chunk::from_blocks(&raw.blocks, cx, cz, has_sky)
        };
        c.biomes = raw.biomes.to_vec();
        c.biome3d = raw.bands.clone();
        // (WG-SURF2) block metadata of the surface rules / strata; carved-away blocks and fluids keep none
        if let Some(plane) = &raw.meta {
            c.apply_gen_meta(&raw.blocks, plane);
        }
        if !nether {
            c.populate_height_map(has_sky);
        } else {
            // NetherChunkGenerator.getChunk ends with resetBorderLightChecks()
            c.next_border_light_check = 0;
        }
        c
    }

    fn loaded(&self, cx: i32, cz: i32) -> &Chunk {
        match self.chunks.get(&(cx, cz)) {
            Some(c) => c,
            // (`ClientChunkCache.getChunk` answers the shared `EmptyChunk`)
            None if self.empty_for_missing => &self.empty_chunk,
            None => self.missing_chunk(cx, cz),
        }
    }

    fn loaded_mut(&mut self, cx: i32, cz: i32) -> &mut Chunk {
        if self.empty_for_missing && !self.chunks.contains_key(&(cx, cz)) {
            // (the `EmptyChunk` ignores what is written to it: a fresh one for every use)
            self.empty_chunk = Chunk::empty(0, 0);
            return &mut self.empty_chunk;
        }
        match self.chunks.get_mut(&(cx, cz)) {
            Some(c) => c,
            None => Self::missing_chunk_in(&self.assumed_loaded, cx, cz),
        }
    }

    /// `isAreaLoaded(x, y, z, range)`.
    pub fn is_area_loaded(&self, x: i32, y: i32, z: i32, range: i32) -> bool {
        self.is_area_loaded_box(
            x.wrapping_sub(range),
            y.wrapping_sub(range),
            z.wrapping_sub(range),
            x.wrapping_add(range),
            y.wrapping_add(range),
            z.wrapping_add(range),
        )
    }

    /// `isAreaLoaded(minX, minY, minZ, maxX, maxY, maxZ)`.
    pub fn is_area_loaded_box(&self, min_x: i32, min_y: i32, min_z: i32, max_x: i32, max_y: i32, max_z: i32) -> bool {
        if max_y >= self.bounds.min_y && min_y < self.bounds.max_y {
            // (the scan over the chunk range, memoised per range and loaded-set generation: `ChunkLookup::area_loaded`)
            self.chunks.area_loaded(min_x >> 4, min_z >> 4, max_x >> 4, max_z >> 4, &self.assumed_loaded)
        } else {
            false
        }
    }

    /// The world's vertical bounds (vanilla `0..256` unless the world opted in).
    #[inline]
    pub fn bounds(&self) -> WorldBounds {
        self.bounds
    }

    /// The lowest block row of the world (`0` for vanilla bounds; WG-D3 game logic reads this instead of a literal 0).
    #[inline]
    pub fn min_y(&self) -> i32 {
        self.bounds.min_y
    }

    /// One past the highest block row (`256` for vanilla bounds).
    #[inline]
    pub fn max_y(&self) -> i32 {
        self.bounds.max_y
    }

    /// Below this y an entity is "out of the world" (`-64` in vanilla; `min_y - 64` in a deep world, WG-D3).
    #[inline]
    pub fn void_y(&self) -> f64 {
        (self.bounds.min_y - 64) as f64
    }

    /// Set the world's bounds (a world is opened with them: the server reads `worldgen/bounds.txt`). Chunks loaded afterwards get bands; the
    /// ones already loaded are widened. Vanilla bounds change nothing.
    pub fn set_bounds(&mut self, b: WorldBounds) {
        self.bounds = b;
        // (the overworld generator makes terrain up to the top of the world when its config asks for it, WG-D7)
        if let Some(source) = self.source.as_mut() {
            source.set_top(b.max_y);
        }
        if !b.is_vanilla() {
            for k in self.chunk_list.clone() {
                if let Some(c) = self.chunks.get_mut(&k) {
                    c.adopt_bounds(b);
                }
            }
        }
    }

    /// `y` is a block row of this world: the core band, or inside the bands of an extended world.
    #[inline]
    pub fn y_in_world(&self, y: i32) -> bool {
        self.bounds.contains_y(y)
    }

    /// The chunk of a block outside the core band, loaded or generated as `getChunkAt` does (None for a client's missing chunk), with the
    /// band that holds `y` parsed. A band that cannot be read stays air (the error is not a vanilla outcome: the chunk keeps its stored blob).
    #[inline(never)]
    fn band_chunk(&mut self, cx: i32, cz: i32, y: i32) -> Option<&mut Chunk> {
        if !self.chunks.contains_key(&(cx, cz)) {
            if self.empty_for_missing {
                return None;
            }
            self.chunk_at(cx, cz);
        }
        // (WG-D4: the band is parsed, its pristine deep sections made and its light computed; its content is not woken by this)
        if let Some(band) = crate::chunk_bands::Band::of_y(y) {
            self.band_ready(cx, cz, band);
        }
        self.chunks.get_mut(&(cx, cz))
    }

    /// `getBlock(x, y, z)`. (SP10: a small inlinable body for the common case, a chunk found in the slot cache; the rest
    /// is `get_block_slow`, so callers do not pay the slow path's register saves.)
    #[inline]
    pub fn get_block(&mut self, x: i32, y: i32, z: i32) -> i32 {
        if in_world(x, z) && (0..256).contains(&y) {
            if let Some(c) = self.chunks.get_cached(&(x >> 4, z >> 4)) {
                return c.get_block(x & 15, y, z & 15);
            }
        }
        self.get_block_slow(x, y, z)
    }

    #[inline(never)]
    fn get_block_slow(&mut self, x: i32, y: i32, z: i32) -> i32 {
        if !in_world(x, z) || !self.bounds.contains_y(y) {
            return 0;
        }
        if (y as u32) >= 256 {
            return self.band_chunk(x >> 4, z >> 4, y).map_or(0, |c| c.get_block(x & 15, y, z & 15));
        }
        // a loaded chunk in one lookup; otherwise getChunkAt loads or generates it
        if let Some(c) = self.chunks.get(&(x >> 4, z >> 4)) {
            return c.get_block(x & 15, y, z & 15);
        }
        if self.empty_for_missing {
            return 0;
        }
        self.chunk_at(x >> 4, z >> 4).get_block(x & 15, y, z & 15)
    }

    /// `getBlockMetadata(x, y, z)` (the same split as `get_block`).
    #[inline]
    pub fn get_block_metadata(&mut self, x: i32, y: i32, z: i32) -> i32 {
        if in_world(x, z) && (0..256).contains(&y) {
            if let Some(c) = self.chunks.get_cached(&(x >> 4, z >> 4)) {
                return c.get_metadata(x & 15, y, z & 15);
            }
        }
        self.get_block_metadata_slow(x, y, z)
    }

    #[inline(never)]
    fn get_block_metadata_slow(&mut self, x: i32, y: i32, z: i32) -> i32 {
        if !in_world(x, z) || !self.bounds.contains_y(y) {
            return 0;
        }
        if (y as u32) >= 256 {
            return self.band_chunk(x >> 4, z >> 4, y).map_or(0, |c| c.get_metadata(x & 15, y, z & 15));
        }
        if let Some(c) = self.chunks.get(&(x >> 4, z >> 4)) {
            return c.get_metadata(x & 15, y, z & 15);
        }
        if self.empty_for_missing {
            return 0;
        }
        self.chunk_at(x >> 4, z >> 4).get_metadata(x & 15, y, z & 15)
    }

    /// `getHeight(x, z)`: 0 outside the world or for unloaded chunks.
    pub fn get_height(&self, x: i32, z: i32) -> i32 {
        if !in_world(x, z) {
            return 0;
        }
        match self.chunks.get(&(x >> 4, z >> 4)) {
            Some(c) => c.get_height(x & 15, z & 15),
            None if self.assumed_loaded.contains(&(x >> 4, z >> 4)) => self.missing_chunk(x >> 4, z >> 4),
            None => 0,
        }
    }

    /// `hasSkyAccess(x, y, z)` (an `EmptyChunk` would answer false; unloaded chunks are not modelled).
    pub fn has_sky_access(&mut self, x: i32, y: i32, z: i32) -> bool {
        if let Some(c) = self.chunks.get(&(x >> 4, z >> 4)) {
            return c.has_sky_access_at(x & 15, y, z & 15);
        }
        if self.empty_for_missing {
            return false;
        }
        self.chunk_at(x >> 4, z >> 4).has_sky_access_at(x & 15, y, z & 15)
    }

    /// `getLight(type, x, y, z)`: y is clamped to 0..255 (unlike `setLight`), unloaded chunks give the default.
    #[inline]
    pub fn get_light(&self, t: LightType, x: i32, y: i32, z: i32) -> i32 {
        if (y as u32) >= 256 {
            return self.get_light_outside(t, x, y, z);
        }
        if in_world(x, z) {
            if let Some(c) = self.chunks.get_cached(&(x >> 4, z >> 4)) {
                return Self::light_in(c, self.has_sky_light, t, x & 15, y, z & 15);
            }
        }
        self.get_light_slow(t, x, y, z)
    }

    /// `getLight` for a row outside the core band: clamped to it in a vanilla-bounds world, the band's light (or its approximation, see
    /// `band_light.rs`) in a world with bands.
    #[inline(never)]
    fn get_light_outside(&self, t: LightType, x: i32, y: i32, z: i32) -> i32 {
        if self.bounds.is_vanilla() {
            return self.get_light(t, x, y.clamp(0, 255), z);
        }
        if !in_world(x, z) || !(self.chunks.contains_key(&(x >> 4, z >> 4)) || self.assumed_loaded.contains(&(x >> 4, z >> 4))) {
            return t.default_value();
        }
        i32::from(self.bl_get(t, x, y, z))
    }

    #[inline(never)]
    fn get_light_slow(&self, t: LightType, x: i32, y: i32, z: i32) -> i32 {
        if !in_world(x, z) {
            return t.default_value();
        }
        // one lookup: a chunk only assumed loaded (no data) panics as `loaded` does
        let c = match self.chunks.get(&(x >> 4, z >> 4)) {
            Some(c) => c,
            None if self.assumed_loaded.contains(&(x >> 4, z >> 4)) => self.missing_chunk(x >> 4, z >> 4),
            None => return t.default_value(),
        };
        Self::light_in(c, self.has_sky_light, t, x & 15, y, z & 15)
    }

    /// `getLight` once the chunk is found: `y` already clamped to 0..255, `lx` / `lz` local.
    #[inline(always)]
    fn light_in(c: &Chunk, has_sky_light: bool, t: LightType, lx: i32, y: i32, lz: i32) -> i32 {
        match &c.sections[(y >> 4) as usize] {
            None => {
                if c.has_sky_access_at(lx, y, lz) {
                    t.default_value()
                } else {
                    0
                }
            }
            Some(s) => match t {
                LightType::Sky => {
                    if has_sky_light {
                        s.get_sky_light(lx, y & 15, lz)
                    } else {
                        0
                    }
                }
                LightType::Block => s.get_block_light(lx, y & 15, lz),
            },
        }
    }

    /// `setLight(type, x, y, z, light)` -> `WorldChunk.setLightAt`, which creates a missing section and then
    /// re-runs `populateHeightMap` for the whole chunk (vanilla).
    pub fn set_light(&mut self, t: LightType, x: i32, y: i32, z: i32, light: i32) {
        if !in_world(x, z) || !(0..256).contains(&y) {
            if !self.bounds.is_vanilla() && self.bounds.contains_y(y) && in_world(x, z) {
                self.bl_set(t, x, y, z, light.clamp(0, 15) as u8);
            }
            return;
        }
        let has_sky = self.has_sky_light;
        let c = match self.chunks.get_mut(&(x >> 4, z >> 4)) {
            Some(c) => c,
            None if self.assumed_loaded.contains(&(x >> 4, z >> 4)) => Self::missing_chunk_in(&self.assumed_loaded, x >> 4, z >> 4),
            None => return,
        };
        let created = c.sections[(y >> 4) as usize].is_none();
        if created {
            c.sections[(y >> 4) as usize] = Some(Box::new(Section::new((y >> 4) << 4, has_sky)));
            c.populate_height_map(has_sky);
        }
        // (`WorldChunk.setLightAt`: `dirty = true` whether the value changes or not)
        c.dirty = true;
        let s = c.sections[(y >> 4) as usize].as_mut().unwrap();
        let mut changed = false;
        match t {
            LightType::Sky => {
                if has_sky {
                    changed = s.get_sky_light(x & 15, y & 15, z & 15) != light;
                    s.set_sky_light(x & 15, y & 15, z & 15, light);
                }
            }
            LightType::Block => {
                changed = s.get_block_light(x & 15, y & 15, z & 15) != light;
                s.set_block_light(x & 15, y & 15, z & 15, light)
            }
        }
        if self.server_relight {
            // the extension `server-relight`: the sections whose light the clients must get again
            if created {
                self.light_mark_chunk(x >> 4, z >> 4);
            } else if changed {
                self.light_mark(x >> 4, z >> 4, y >> 4);
            }
        }
        if self.track_dirty {
            if created {
                // populateHeightMap's notifyLightChanged over the whole column: the chunk's sections and, through the
                // 3 x 3 x 3 boxes of the edge columns, its neighbours
                let (ox, oz) = ((x >> 4) << 4, (z >> 4) << 4);
                for sy in 0..16 {
                    for (dx, dz) in [(0, 0), (15, 0), (0, 15), (15, 15)] {
                        self.light_dirty.push((ox + dx, sy * 16 + 8, oz + dz));
                    }
                }
            }
            self.light_dirty.push((x, y, z));
        }
    }

    /// `setBlockWithMetadata(x, y, z, block, metadata, flags)`: flag 1 updates the neighbours (with the old block
    /// id), flag 2 notifies listeners (none here). Blocks with unported callbacks panic.
    pub fn set_block_with_metadata(&mut self, x: i32, y: i32, z: i32, id: i32, metadata: i32, flags: i32) -> bool {
        if !in_world(x, z) || !self.bounds.contains_y(y) {
            return false;
        }
        if (y as u32) >= 256 {
            let old = if flags & 1 != 0 { self.get_block(x, y, z) } else { 0 };
            let changed = self.set_block_band(x, y, z, id, metadata);
            // (WG-D5: the chunk map sends a band row's change with the protocol v2 packets)
            if changed && flags & 2 != 0 && self.log_changes {
                self.changed_blocks.push((x, y, z));
            }
            // (WG-D3: the neighbours of a band row hear of the change like those of a core row)
            if changed && flags & 1 != 0 && !self.is_multiplayer {
                self.update_neighbors(x, y, z, old);
                if block::by_id(id).is_some_and(|b| b.is_analog_signal_source) {
                    self.update_neighbor_comparators(x, y, z, id);
                }
            }
            if changed {
                self.observers_saw(x, y, z);
            }
            return changed;
        }
        // (`getChunkAt`: a chunk that is not loaded is loaded or generated)
        self.chunk_at(x >> 4, z >> 4);
        // vanilla reads the old block only with flag 1, and passes it (not the new one) to the neighbours
        let old = if flags & 1 != 0 { self.loaded(x >> 4, z >> 4).get_block(x & 15, y, z & 15) } else { 0 };
        let changed = self.set_block_in_chunk(x >> 4, z >> 4, x & 15, y, z & 15, id, metadata);
        self.check_light(x, y, z);
        // flag 2: notifyBlockChanged (the server's chunk map), before the neighbours are told
        if changed && flags & 2 != 0 && self.log_changes {
            self.changed_blocks.push((x, y, z));
        }
        // (`!this.isMultiplayer && (flags & 1) != 0`: a client's world never tells the neighbours - the server does)
        if changed && flags & 1 != 0 && !self.is_multiplayer {
            self.update_neighbors(x, y, z, old);
            if block::by_id(id).is_some_and(|b| b.is_analog_signal_source) {
                self.update_neighbor_comparators(x, y, z, id);
            }
        }
        // `bp_observer`: an observer that watches this cell sees the change (whatever the flags)
        if changed {
            self.observers_saw(x, y, z);
        }
        changed
    }

    /// `setBlockWithMetadata` for a block row outside the core band (WG-D2, callbacks WG-D3, light WG-D4): the block and its metadata go into
    /// the band's section (created when the block is not air), the section's counters, the column's height and the chunk's block entity map
    /// follow, the removed / added callbacks of the blocks run as for a core row (`WorldChunk.setBlockWithMetadataAt`), and the sky / block
    /// light of the cell and of the columns whose height changed is updated. NOT done here: the neighbour updates (the caller's, once) and the
    /// block-change packet (D5: the caller logs `changed_blocks`). Returns whether a block changed.
    fn set_block_band(&mut self, x: i32, y: i32, z: i32, id: i32, metadata: i32) -> bool {
        let has_sky = self.has_sky_light;
        let (lx, lz) = (x & 15, z & 15);
        let Some(c) = self.band_chunk(x >> 4, z >> 4, y) else { return false };
        let col = (lz << 4 | lx) as usize;
        if y >= c.precipitation_height[col] - 1 {
            c.precipitation_height[col] = -999;
        }
        let old = c.get_block(lx, y, lz);
        let old_meta = c.get_metadata(lx, y, lz);
        if old == id && old_meta == metadata {
            return false;
        }
        assert!(
            (in_bitmap(&REMOVABLE_MAP, old) || crate::bp_ext::blocks::is_block(old) || crate::custom_art::is_block(old) || crate::sonar::is_block(old) || crate::fallback::is_placeholder_block(old))
                && (in_bitmap(&PLACEABLE_MAP, id) || crate::bp_ext::blocks::is_block(id) || crate::custom_art::is_block(id) || crate::sonar::is_block(id) || crate::fallback::is_placeholder_block(id)),
            "block callbacks not ported yet (replacing {old} with {id})"
        );
        // (a section made by this write starts with the sky light its columns have, not with a full 15: the heights are the old ones)
        let made = id != 0 && c.section_at(y).is_none();
        let old_height = c.height_map[(lz << 4 | lx) as usize];
        // (as the core row: the new block id goes in first, the old metadata stays until the callbacks have run)
        if !c.set_block(lx, y, lz, id, old_meta, has_sky) {
            return false;
        }
        if made && has_sky {
            let heights = c.height_map.clone();
            if let Some(s) = c.section_at_light_mut(y) {
                relight_ext::init_section_sky(s, &heights);
            }
        }
        self.run_removed_callbacks(x, y, z, id, old, old_meta);
        let c = self.loaded_mut(x >> 4, z >> 4);
        let Some(s) = c.section_at_mut(y) else { return false };
        if s.get_block(lx, y & 15, lz) != id {
            return false;
        }
        s.set_metadata(lx, y & 15, lz, metadata);
        c.update_column_height_after_write(lx, y, lz, id);
        let new_height = c.height_map[(lz << 4 | lx) as usize];
        // light: the heights changed the sky access of the cells between, then the cell itself (vanilla's `checkLight` after the write)
        if self.server_relight {
            // the extension: the engine's column change and cell run (a chunk it has not lit yet is lit from scratch later)
            if new_height != old_height && has_sky {
                self.light_column_changed(x, z, old_height);
            }
            self.check_light_core(x, y, z);
        } else {
            if new_height != old_height {
                self.band_height_changed(x, z, old_height, new_height);
            }
            self.band_relight_cell(x, y, z);
        }
        self.run_added_callbacks(x, y, z, id, old);
        true
    }

    /// The `onRemoved` / `beforeRemoved` chain of `WorldChunk.setBlockWithMetadataAt` (the block `old` was replaced by `id` at the world
    /// position; the cell already holds `id`). Shared by the core band and, since WG-D3, the band rows.
    #[inline(always)]
    fn run_removed_callbacks(&mut self, wx: i32, y: i32, wz: i32, id: i32, old: i32, old_meta: i32) {
        if self.is_multiplayer {
            // `isMultiplayer`: no `beforeRemoved` / `onRemoved` (the server's work, which the client sees as block changes); an old block that
            // has a block entity and is not the new block loses it
            self.client_block_entity_removed(wx, y, wz, old, id);
        } else if !in_bitmap(&REMOVED_CALLBACK_MAP, old) && !block::has_block_entity(old) {
            // (no `onRemoved` for this block: the chain below would match nothing)
        } else if old == LEAVES {
            self.leaves_on_removed(wx, y, wz);
        } else if old == LOG {
            self.log_on_removed(wx, y, wz);
        } else if old == 76 {
            // RedstoneTorchBlock.onRemoved (lit): the six neighbours are updated
            for (dx, dy, dz) in [(0, -1, 0), (0, 1, 0), (-1, 0, 0), (1, 0, 0), (0, 0, -1), (0, 0, 1)] {
                self.update_neighbors(wx + dx, y + dy, wz + dz, 76);
            }
        } else if matches!(old, 66 | 27 | 28 | 157) {
            self.rail_on_removed(wx, y, wz, old, old_meta);
        } else if old == 55 {
            // (`bp_dust_dots`: a cross cell goes with its dust; nothing is looked at while no cell is marked)
            if id != 55 {
                self.dust_forget(wx, y, wz);
            }
            self.wire_on_removed(wx, y, wz);
        } else if old == 132 {
            self.tripwire_on_removed(wx, y, wz, old_meta);
        } else if old == 131 {
            self.hook_on_removed(wx, y, wz, old_meta);
        } else if old == 69 {
            self.lever_on_removed(wx, y, wz, old_meta);
        } else if matches!(old, 70 | 72 | 147 | 148) {
            self.plate_on_removed(wx, y, wz, old, old_meta);
        } else if old == 93 || old == 94 {
            self.repeater_on_removed(wx, y, wz, old);
        } else if old == 149 || old == 150 {
            self.comparator_on_removed(old, wx, y, wz);
        } else if old == 34 {
            self.piston_head_on_removed(wx, y, wz, old_meta);
        } else if old == 36 {
            self.moving_block_on_removed(wx, y, wz);
        } else if old == 77 || old == 143 {
            self.button_on_removed(old, wx, y, wz, old_meta);
        } else if old == 203 {
            // ObserverBlock.affectNeighborsAfterRemoval (`bp_observer`): a powered observer that goes (broken, or moved by a piston) tells its output
            // side that it is off, so what it powered through the block behind it does not stay on
            if old_meta & 8 != 0 && id != 203 {
                self.observer_update_back(wx, y, wz, crate::bp_ext::blocks::observer_facing(old_meta));
            }
        } else if block::has_block_entity(old) {
            // every other provider: its onRemoved (if any) then BlockWithBlockEntity.onRemoved, the block entity goes
            // (36, 149 and 150 are handled above)
            self.block_entity_on_removed(wx, y, wz, old, old_meta);
        }
    }

    /// The `onAdded` chain and what follows it in `WorldChunk.setBlockWithMetadataAt` (block entity, client bookkeeping, dirty log, golems).
    #[inline(always)]
    fn run_added_callbacks(&mut self, wx: i32, y: i32, wz: i32, id: i32, old: i32) {
        // a backport block (`bp_ext::blocks`) goes into the world stamp
        if crate::bp_ext::blocks::in_range(id) {
            self.bp_blocks_used |= 1u32 << (id - crate::bp_ext::blocks::FIRST);
            if id == crate::bp_ext::blocks::OBSERVER && !self.is_multiplayer {
                self.observer_on_added(wx, y, wz);
            }
        }
        // `bp_sponge` (`SpongeBlock.onPlace`, `WetSpongeBlock.onPlace`): a sponge that replaces another block soaks up water, a wet one dries in the Nether
        if id == 19 && old != 19 && !self.is_multiplayer && self.backports.is(mc_backports::Feature::Sponge) {
            self.sponge_on_added(wx, y, wz);
        }
        // (`Chunk.setBlockWithMetadataAt`: `if (!this.world.isMultiplayer) block.onAdded(...)`)
        if !self.is_multiplayer && in_bitmap(&ADDED_CALLBACK_MAP, id) {
            if id != 0 && is_falling_block(id) {
                // FallingBlock.onAdded: world.scheduleTick(x, y, z, id, getTickRate() = 2)
                self.schedule_tick(wx, y, wz, id, 2, 0);
            }
            if id == 122 {
                // DragonEggBlock.onAdded: scheduleTick(getTickRate() = 5)
                self.schedule_tick(wx, y, wz, id, 5, 0);
            }
            if (8..=11).contains(&id) {
                self.liquid_on_added(wx, y, wz, id);
            }
            if id == 54 || id == 146 {
                self.chest_on_added(id, wx, y, wz);
            }
            if id == 119 && !self.end_portal_force_place && self.dimension != 0 {
                // EndPortalBlock.onAdded: outside the overworld the block removes itself (`world.removeBlock`; only the dragon's
                // exit portal, `forcePlace`, stays)
                self.set_block_with_metadata(wx, y, wz, 0, 0, 3);
            }
            if id == 50 {
                self.torch_on_added(50, wx, y, wz);
            }
            if id == 75 || id == 76 {
                self.rstorch_on_added(id, wx, y, wz);
            }
            if matches!(id, 66 | 27 | 28 | 157) {
                self.rail_on_added(wx, y, wz, id);
            }
            match id {
                // RedstoneWireBlock, TripwireBlock, PistonBaseBlock (no block entity at a piston), DiodeBlock,
                // DispenserBlock (BlockWithBlockEntity.onAdded is a no-op), TntBlock
                55 => self.wire_on_added(wx, y, wz),
                132 => self.tripwire_on_added(wx, y, wz),
                29 | 33 => self.piston_on_added(wx, y, wz),
                93 | 94 => self.repeater_on_added(wx, y, wz, id),
                149 | 150 => self.comparator_on_added(id, wx, y, wz),
                23 | 158 => self.dispenser_on_added(wx, y, wz),
                // FurnaceBlock.onAdded: the same facing rule as the dispenser
                61 | 62 => self.dispenser_on_added(wx, y, wz),
                46 => self.tnt_check(wx, y, wz),
                51 => self.fire_on_added(wx, y, wz),
                123 | 124 => self.lamp_update(id, wx, y, wz),
                154 => self.hopper_update_enabled(wx, y, wz),
                _ => {}
            }
        }
        if id > 0 && block::has_block_entity(id) {
            // getBlockEntityAt: create the block entity if missing (clearBlockCache: not modelled)
            self.get_block_entity(wx, y, wz);
        }
        if self.is_multiplayer {
            self.client_block_entity_placed(wx, y, wz, old, id);
        }
        if self.track_dirty {
            self.dirty.push((wx, y, wz));
        }
        if (id == 86 || id == 91) && !self.is_multiplayer {
            // PumpkinBlock.onAdded: the golems
            self.pumpkin_on_added(wx, y, wz);
        }
    }

    /// `LeavesBlock.onRemoved`: every leaves block in the 3x3x3 around gets the decay-check flag (metadata | 8),
    /// via `setBlockMetadata(..., 4)`, if the 5x5x5 area is loaded.
    fn leaves_on_removed(&mut self, x: i32, y: i32, z: i32) {
        if !self.is_area_loaded_box(x - 2, y - 2, z - 2, x + 2, y + 2, z + 2) {
            return;
        }
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if self.get_block(x + dx, y + dy, z + dz) == LEAVES {
                        let meta = self.get_block_metadata(x + dx, y + dy, z + dz);
                        self.set_block_metadata(x + dx, y + dy, z + dz, meta | 8, 4);
                    }
                }
            }
        }
    }

    /// `LogBlock.onRemoved`: leaves within 4 (9x9x9) without the decay flag get it, if the 11x11x11 area is loaded.
    fn log_on_removed(&mut self, x: i32, y: i32, z: i32) {
        if !self.is_area_loaded_box(x - 5, y - 5, z - 5, x + 5, y + 5, z + 5) {
            return;
        }
        for dx in -4..=4 {
            for dy in -4..=4 {
                for dz in -4..=4 {
                    if self.get_block(x + dx, y + dy, z + dz) == LEAVES {
                        let meta = self.get_block_metadata(x + dx, y + dy, z + dz);
                        if meta & 8 == 0 {
                            self.set_block_metadata(x + dx, y + dy, z + dz, meta | 8, 4);
                        }
                    }
                }
            }
        }
    }

    /// `World.setBlockMetadata(x, y, z, metadata, flags)` -> `WorldChunk.setBlockMetadataAt`; flag 1 updates the
    /// neighbours. Blocks with block entities are not ported yet and panic.
    pub fn set_block_metadata(&mut self, x: i32, y: i32, z: i32, metadata: i32, flags: i32) -> bool {
        if !in_world(x, z) || !self.bounds.contains_y(y) {
            return false;
        }
        if (y as u32) >= 256 {
            let Some(c) = self.band_chunk(x >> 4, z >> 4, y) else { return false };
            let (lx, lz) = (x & 15, z & 15);
            if c.section_at(y).is_none() || c.get_metadata(lx, y, lz) == metadata {
                return false;
            }
            c.section_at_mut(y).expect("checked above").set_metadata(lx, y & 15, lz, metadata);
            c.mark_dirty();
            let id = c.get_block(lx, y, lz);
            // (flag 1: the neighbours are told; flag 2: the change reaches v2 clients through the chunk map, WG-D5)
            if self.track_dirty {
                self.dirty.push((x, y, z));
            }
            if id > 0 && block::has_block_entity(id) {
                self.get_block_entity(x, y, z);
            }
            if flags & 2 != 0 && self.log_changes {
                self.changed_blocks.push((x, y, z));
            }
            if flags & 1 != 0 && !self.is_multiplayer {
                self.update_neighbors(x, y, z, id);
                if block::by_id(id).is_some_and(|b| b.is_analog_signal_source) {
                    self.update_neighbor_comparators(x, y, z, id);
                }
            }
            self.observers_saw(x, y, z);
            return true;
        }
        let c = self.loaded_mut(x >> 4, z >> 4);
        let Some(s) = c.sections[(y >> 4) as usize].as_mut() else { return false };
        let (lx, lz) = (x & 15, z & 15);
        if s.get_metadata(lx, y & 15, lz) == metadata {
            return false;
        }
        s.set_metadata(lx, y & 15, lz, metadata);
        let id = s.get_block(lx, y & 15, lz);
        // (`WorldChunk.setBlockMetadataAt`: `dirty = true` once the metadata differs)
        c.dirty = true;
        if self.track_dirty {
            self.dirty.push((x, y, z));
        }
        if id > 0 && block::has_block_entity(id) {
            // getBlockEntityAt creates a missing block entity; clearBlockCache / the cached metadata are not modelled
            self.get_block_entity(x, y, z);
        }
        if flags & 2 != 0 && self.log_changes {
            self.changed_blocks.push((x, y, z));
        }
        if flags & 1 != 0 && !self.is_multiplayer {
            self.update_neighbors(x, y, z, id);
            if block::by_id(id).is_some_and(|b| b.is_analog_signal_source) {
                self.update_neighbor_comparators(x, y, z, id);
            }
        }
        self.observers_saw(x, y, z);
        true
    }

    /// `WorldChunk.setBlockWithMetadataAt(localX, y, localZ, block, metadata)`.
    #[allow(clippy::too_many_arguments)]
    fn set_block_in_chunk(&mut self, cx: i32, cz: i32, lx: i32, y: i32, lz: i32, id: i32, metadata: i32) -> bool {
        let has_sky = self.has_sky_light;
        let on = self.server_relight;
        let c = self.loaded_mut(cx, cz);
        // (the extension `server-relight` owns this chunk's light)
        let lit = on && c.light_lit;
        let col = (lz << 4 | lx) as usize;
        if y >= c.precipitation_height[col] - 1 {
            c.precipitation_height[col] = -999;
        }
        let old_height = c.height_map[col];
        let old = c.get_block(lx, y, lz);
        let old_meta = c.get_metadata(lx, y, lz);
        if old == id && old_meta == metadata {
            return false;
        }
        assert!(
            (in_bitmap(&REMOVABLE_MAP, old) || crate::bp_ext::blocks::is_block(old) || crate::custom_art::is_block(old) || crate::sonar::is_block(old) || crate::fallback::is_placeholder_block(old))
                && (in_bitmap(&PLACEABLE_MAP, id) || crate::bp_ext::blocks::is_block(id) || crate::custom_art::is_block(id) || crate::sonar::is_block(id) || crate::fallback::is_placeholder_block(id)),
            "block callbacks not ported yet (replacing {old} with {id})"
        );
        let mut created = false;
        if c.sections[(y >> 4) as usize].is_none() {
            if id == 0 {
                return false;
            }
            let mut s = Section::new((y >> 4) << 4, has_sky);
            if lit && has_sky {
                // (the extension: the new section holds the light the missing one had implicitly)
                relight_ext::init_section_sky(&mut s, &c.height_map);
            }
            c.sections[(y >> 4) as usize] = Some(Box::new(s));
            created = y >= old_height;
        }
        let (wx, wz) = (cx.wrapping_mul(16).wrapping_add(lx), cz.wrapping_mul(16).wrapping_add(lz));
        c.sections[(y >> 4) as usize].as_mut().unwrap().set_block(lx, y & 15, lz, id);
        self.run_removed_callbacks(wx, y, wz, id, old, old_meta);
        let c = self.loaded_mut(cx, cz);
        let s = c.sections[(y >> 4) as usize].as_mut().unwrap();
        if s.get_block(lx, y & 15, lz) != id {
            return false;
        }
        s.set_metadata(lx, y & 15, lz, metadata);
        // (`WorldChunk.setBlockWithMetadataAt` ends with `dirty = true`; nothing saves in between)
        c.dirty = true;
        if created && lit {
            // the extension: vanilla's heights, and the engine relights the columns whose height changed
            let before = c.height_map.clone();
            c.populate_heights_only();
            let changed: Vec<(i32, i32, i32)> = (0..256)
                .filter(|&i| c.height_map[i] != before[i])
                .map(|i| (cx * 16 + (i as i32 & 15), cz * 16 + (i as i32 >> 4), before[i]))
                .collect();
            if has_sky {
                for (x, z, old) in changed {
                    self.light_column_changed(x, z, old);
                }
            }
        } else if created {
            c.populate_height_map(has_sky);
            if on {
                self.light_mark_chunk(cx, cz);
            }
        } else {
            if block::opacity(id & 4095) > 0 {
                if y >= old_height {
                    self.update_height_map(cx, cz, lx, y + 1, lz);
                }
            } else if y == old_height - 1 {
                self.update_height_map(cx, cz, lx, y, lz);
            }
            // recheckGap(localX, localZ)
            let c = self.loaded_mut(cx, cz);
            c.recheck_gap[(lx + lz * 16) as usize] = true;
            c.recheck_gaps = true;
        }
        self.run_added_callbacks(wx, y, wz, id, old);
        true
    }

    /// `WorldChunk.updateHeightMap(localX, y, localZ)`.
    pub fn update_height_map(&mut self, cx: i32, cz: i32, lx: i32, y: i32, lz: i32) {
        let has_sky = self.has_sky_light;
        let col = (lz << 4 | lx) as usize;
        let c = self.loaded(cx, cz);
        // (`& 0xFF` is vanilla's; a world with bands has real heights above 255)
        let old = if self.bounds.is_vanilla() { c.height_map[col] & 0xFF } else { c.height_map[col] };
        let mut h = if y > old { y } else { old };
        // (a world with a Deep: the walk goes on below 0 to the floor, where "nothing opaque" is 0 as in `update_column_height_after_write`)
        let lo = self.bounds.min_y;
        while h > 0 && block::opacity(c.get_block(lx, h - 1, lz)) == 0 {
            h -= 1;
        }
        if h == 0 && lo < 0 {
            // (DEEP-ENTITIES: a column open down to the core band's floor goes on into the Deep, whose rows may still be the stored blob of a chunk that
            // was loaded from disk - unparsed they read as air, the walk ran to the bottom and left 0: a beacon in the Deep under a hole through the
            // bedrock lost the sky when a block over it was taken away. The band is made readable first, as any read of its rows does)
            self.band_ready(cx, cz, crate::chunk_bands::Band::Deep);
        }
        let c = self.loaded(cx, cz);
        while h > lo && block::opacity(c.get_block(lx, h - 1, lz)) == 0 {
            h -= 1;
        }
        if h == lo {
            h = 0;
        }
        if h == old {
            return;
        }
        let wx = lx.wrapping_add(cx.wrapping_mul(16));
        let wz = lz.wrapping_add(cz.wrapping_mul(16));
        // (`WorldChunk.updateHeightMap` ends with `dirty = true` once the height changed)
        self.loaded_mut(cx, cz).dirty = true;
        if self.server_relight {
            // the extension: vanilla's heights; the sky light of the column is the engine's (with the block's `checkLight`)
            let c = self.loaded_mut(cx, cz);
            c.height_map[col] = h;
            if h < c.lowest_height {
                c.lowest_height = h;
            }
            if has_sky && c.light_lit {
                self.light_column_changed(wx, wz, old);
            }
            return;
        }
        self.on_height_map_changed(wx, wz, h, old);
        let c = self.loaded_mut(cx, cz);
        c.height_map[col] = h;
        if has_sky {
            if h < old {
                for yy in h.max(0)..old.min(256) {
                    if let Some(s) = &mut c.sections[(yy >> 4) as usize] {
                        s.set_sky_light(lx, yy & 15, lz, 15);
                    }
                }
            } else {
                // (a world with a Deep: a column open from the sky down into the Deep, a hole through the bedrock, has a height under 0; the core
                // band's sections start at 0, the Deep's light is the band engine's)
                for yy in old.max(0)..h {
                    if let Some(s) = &mut c.sections[(yy >> 4) as usize] {
                        s.set_sky_light(lx, yy & 15, lz, 0);
                    }
                }
            }
            let mut light = 15;
            let mut yy = h;
            while yy > 0 && light > 0 {
                yy -= 1;
                let mut op = block::opacity(c.get_block(lx, yy, lz));
                if op == 0 {
                    op = 1;
                }
                light -= op;
                if light < 0 {
                    light = 0;
                }
                if let Some(s) = &mut c.sections[(yy >> 4) as usize] {
                    s.set_sky_light(lx, yy & 15, lz, light);
                }
            }
        }
        let new_height = c.height_map[col];
        let (mut lo, mut hi) = (old, new_height);
        if hi < lo {
            std::mem::swap(&mut lo, &mut hi);
        }
        if new_height < c.lowest_height {
            c.lowest_height = new_height;
        }
        if has_sky {
            self.chunk_update_sky_light(wx - 1, wz, lo, hi);
            self.chunk_update_sky_light(wx + 1, wz, lo, hi);
            self.chunk_update_sky_light(wx, wz - 1, lo, hi);
            self.chunk_update_sky_light(wx, wz + 1, lo, hi);
            self.chunk_update_sky_light(wx, wz, lo, hi);
        }
    }

    /// `WorldChunk.updateSkyLight(x, z, minY, maxY)` (private, world coordinates).
    fn chunk_update_sky_light(&mut self, x: i32, z: i32, min_y: i32, max_y: i32) {
        if max_y > min_y && self.is_area_loaded(x, 0, z, 16) {
            for y in min_y..max_y {
                self.update_light(LightType::Sky, x, y, z);
            }
        }
    }

    /// `onHeightMapChanged(x, z, newHeight, oldHeight)`.
    fn on_height_map_changed(&mut self, x: i32, z: i32, new_height: i32, old_height: i32) {
        let (lo, hi) = if new_height > old_height { (old_height, new_height) } else { (new_height, old_height) };
        if self.has_sky_light {
            for y in lo..=hi {
                self.update_light(LightType::Sky, x, y, z);
            }
        }
        if self.track_dirty {
            // notifyRegionChanged(x, lo, z, x, hi, z)
            for y in lo..=hi {
                self.light_dirty.push((x, y, z));
            }
        }
    }

    /// DESYNC-3 (a client of a world with bands): the server's `BandLight` just replaced the light of some sections, a snapshot from before the client's
    /// own latest block changes (a torch placed one round trip ago). The rows relit in the last [`BAND_EDITS_TICKS`] ticks are relit again, so the new
    /// torch's light does not go out for a round trip.
    pub fn relight_recent_band_edits(&mut self) {
        let now = self.time;
        let again: Vec<(i32, i32, i32)> = self.band_edits.iter().filter(|e| now.wrapping_sub(e.3) <= BAND_EDITS_TICKS).map(|e| (e.0, e.1, e.2)).collect();
        for (x, y, z) in again {
            self.band_relight_cell(x, y, z);
        }
    }

    /// `checkLight(x, y, z)`.
    pub fn check_light(&mut self, x: i32, y: i32, z: i32) {
        // (the extension `server-relight`: its engine covers the world's real rows, bands included, see `light_engine.rs`)
        if self.bounds.is_vanilla() || self.server_relight {
            return self.check_light_core(x, y, z);
        }
        // a world with bands (WG-D4): a row of a band, and a core row whose light can reach across a band edge, are relit by the band engine
        // (vanilla's rules over the whole height, see `band_light.rs`); the rest of the core band by vanilla's code
        if !(band_light::EDGE_REACH..256 - band_light::EDGE_REACH).contains(&y) {
            if self.is_multiplayer {
                if self.band_edits.len() >= BAND_EDITS_KEPT {
                    self.band_edits.remove(0);
                }
                self.band_edits.push((x, y, z, self.time));
            }
            self.band_relight_cell(x, y, z);
            return;
        }
        self.check_light_core(x, y, z);
    }

    /// `checkLight` for the core band: vanilla's rules.
    fn check_light_core(&mut self, x: i32, y: i32, z: i32) {
        if self.server_relight {
            // the extension: the engine relights the cell and the column changes the height map recorded
            let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Light);
            self.light_block_changed(x, y, z);
            return;
        }
        if self.has_sky_light {
            self.update_light(LightType::Sky, x, y, z);
        }
        self.update_light(LightType::Block, x, y, z);
    }

    /// `findLight(x, y, z, type)` (private in the original).
    fn find_light(&mut self, x: i32, y: i32, z: i32, t: LightType) -> i32 {
        // SP10: a cell in the world away from its chunk's x / z edges has all six neighbours in the same, loaded chunk: one lookup
        // for the sky test, the block and the six lights (the same reads, the same order, through `light_in`)
        let (lx, lz) = (x & 15, z & 15);
        if (1..15).contains(&lx) && (1..15).contains(&lz) && in_world(x, z) && (self.bounds.is_vanilla() || (1..255).contains(&y)) {
            if let Some(c) = self.chunks.get(&(x >> 4, z >> 4)) {
                let fast = Self::find_light_in(c, self.has_sky_light, t, lx, y, lz);
                #[cfg(debug_assertions)]
                debug_assert_eq!(fast, self.find_light_generic(x, y, z, t), "find_light {x},{y},{z}");
                return fast;
            }
        }
        self.find_light_generic(x, y, z, t)
    }

    /// The interior fast path of `findLight` and the generic one, for the equivalence test.
    #[doc(hidden)]
    pub fn find_light_both(&mut self, x: i32, y: i32, z: i32, t: LightType) -> (i32, i32) {
        (self.find_light(x, y, z, t), self.find_light_generic(x, y, z, t))
    }

    /// `findLight` through the world's accessors (any cell).
    fn find_light_generic(&mut self, x: i32, y: i32, z: i32, t: LightType) -> i32 {
        if t == LightType::Sky && self.has_sky_access(x, y, z) {
            return 15;
        }
        let id = self.get_block(x, y, z);
        let mut light = if t == LightType::Sky { 0 } else { block::light(id) };
        let mut opacity = block::opacity(id);
        if opacity >= 15 && block::light(id) > 0 {
            opacity = 1;
        }
        if opacity < 1 {
            opacity = 1;
        }
        if opacity >= 15 {
            return 0;
        }
        if light >= 14 {
            return light;
        }
        for k in 0..6 {
            let v = self.get_light(t, x + DX[k], y + DY[k], z + DZ[k]) - opacity;
            if v > light {
                light = v;
            }
            if light >= 14 {
                return light;
            }
        }
        light
    }

    /// `findLight` for a cell whose six neighbours are in chunk `c` (local `lx`, `lz` in 1..15).
    fn find_light_in(c: &Chunk, has_sky_light: bool, t: LightType, lx: i32, y: i32, lz: i32) -> i32 {
        if t == LightType::Sky && c.has_sky_access_at(lx, y, lz) {
            return 15;
        }
        let id = if (0..256).contains(&y) { c.get_block(lx, y, lz) } else { 0 };
        let mut light = if t == LightType::Sky { 0 } else { block::light(id) };
        let mut opacity = block::opacity(id);
        if opacity >= 15 && block::light(id) > 0 {
            opacity = 1;
        }
        if opacity < 1 {
            opacity = 1;
        }
        if opacity >= 15 {
            return 0;
        }
        if light >= 14 {
            return light;
        }
        for k in 0..6 {
            let v = Self::light_in(c, has_sky_light, t, lx + DX[k], (y + DY[k]).clamp(0, 255), lz + DZ[k]) - opacity;
            if v > light {
                light = v;
            }
            if light >= 14 {
                return light;
            }
        }
        light
    }

    /// `updateLight(type, x, y, z)`: the queue-based relight, with its packed relative coordinates
    /// (`x - ox + 32 | (y - oy + 32) << 6 | (z - oz + 32) << 12 | level << 18`), the `< 17` Manhattan cut-off and the
    /// queue-capacity checks exactly as in the original.
    pub fn update_light(&mut self, t: LightType, x: i32, y: i32, z: i32) {
        if self.server_relight {
            // (the extension's engine owns the light: `light_block_changed`)
            return;
        }
        let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Light);
        if !self.is_area_loaded(x, y, z, 17) {
            return;
        }
        let mut head = 0usize;
        let mut tail = 0usize;
        let current = self.get_light(t, x, y, z);
        let wanted = self.find_light(x, y, z, t);
        if wanted > current {
            self.queue[tail] = 133152;
            tail += 1;
        } else if wanted < current {
            self.queue[tail] = 133152 | current << 18;
            tail += 1;
            while head < tail {
                let e = self.queue[head];
                head += 1;
                let ex = (e & 63) - 32 + x;
                let ey = (e >> 6 & 63) - 32 + y;
                let ez = (e >> 12 & 63) - 32 + z;
                let level = e >> 18 & 15;
                let l = self.get_light(t, ex, ey, ez);
                if l == level {
                    self.set_light(t, ex, ey, ez, 0);
                    if level > 0 {
                        let d = (ex - x).abs() + (ey - y).abs() + (ez - z).abs();
                        if d < 17 {
                            for k in 0..6 {
                                let nx = ex + DX[k];
                                let ny = ey + DY[k];
                                let nz = ez + DZ[k];
                                let op = 1.max(block::opacity(self.get_block(nx, ny, nz)));
                                let nl = self.get_light(t, nx, ny, nz);
                                if nl == level - op && tail < self.queue.len() {
                                    self.queue[tail] = (nx - x + 32) | (ny - y + 32) << 6 | (nz - z + 32) << 12 | (level - op) << 18;
                                    tail += 1;
                                }
                            }
                        }
                    }
                }
            }
            head = 0;
        }
        while head < tail {
            let e = self.queue[head];
            head += 1;
            let ex = (e & 63) - 32 + x;
            let ey = (e >> 6 & 63) - 32 + y;
            let ez = (e >> 12 & 63) - 32 + z;
            let l = self.get_light(t, ex, ey, ez);
            let f = self.find_light(ex, ey, ez, t);
            if f != l {
                self.set_light(t, ex, ey, ez, f);
                if f > l {
                    let d = (ex - x).abs() + (ey - y).abs() + (ez - z).abs();
                    let room = tail < self.queue.len() - 6;
                    if d < 17 && room {
                        let enc = |px: i32, py: i32, pz: i32| (px - x + 32) + ((py - y + 32) << 6) + ((pz - z + 32) << 12);
                        if self.get_light(t, ex - 1, ey, ez) < f {
                            self.queue[tail] = enc(ex - 1, ey, ez);
                            tail += 1;
                        }
                        if self.get_light(t, ex + 1, ey, ez) < f {
                            self.queue[tail] = enc(ex + 1, ey, ez);
                            tail += 1;
                        }
                        if self.get_light(t, ex, ey - 1, ez) < f {
                            self.queue[tail] = enc(ex, ey - 1, ez);
                            tail += 1;
                        }
                        if self.get_light(t, ex, ey + 1, ez) < f {
                            self.queue[tail] = enc(ex, ey + 1, ez);
                            tail += 1;
                        }
                        if self.get_light(t, ex, ey, ez - 1) < f {
                            self.queue[tail] = enc(ex, ey, ez - 1);
                            tail += 1;
                        }
                        if self.get_light(t, ex, ey, ez + 1) < f {
                            self.queue[tail] = enc(ex, ey, ez + 1);
                            tail += 1;
                        }
                    }
                }
            }
        }
    }
}

/// The server's chunk source for a fresh world: the overworld generator and the population state that vanilla keeps
/// in long-lived objects.
pub struct ChunkSource {
    pub generator: OverworldGenerator,
    /// The generator configuration the overworld's stages and population read (`GenConfig::default()` is vanilla).
    pub config: std::sync::Arc<crate::gen_config::GenConfig>,
    /// Extension `worldgen` (WG-A4): the stamp every chunk this source generates gets (the active config's hash + the engine
    /// version). `None` (the default, and always for the Nether, the End and superflat) = no stamp = vanilla, as before.
    pub gen_stamp: Option<crate::chunk::GenStamp>,
    /// ST-4: the custom structures of the world's content packs, as given (the built-in surface ruins are added by the active config, `apply_custom_structures`).
    pack_custom: Option<std::sync::Arc<crate::structure::custom::CustomStructures>>,
    /// Extension `worldgen` (WG-C1): the frontier and old-chunk summaries of the active config version, for chunk blending (WG-C2).
    /// `None` (a new world, a world without a frontier, the extension off) = nothing to blend with = the generator runs as before.
    pub blend: Option<std::sync::Arc<crate::blend::BlendContext>>,
    /// Extension `worldgen` (AUDIT-1115 #5b): a reader of the world's stored versions, independent of the blend context (which is `None` while
    /// the frontier is missing or damaged), so the Deep of an old chunk is made from the config its stamp names whatever blending does.
    pub(crate) loader: Option<mc_worldgen_config::ConfigLoader>,
    loaded_configs: std::sync::Mutex<HashMap<String, Option<std::sync::Arc<crate::gen_config::GenConfig>>>>,
    /// The Nether's generator (then `structures` holds only the fortress): `NetherChunkGenerator`.
    pub nether: Option<crate::nether::NetherGenerator>,
    /// The End's generator: `TheEndChunkGenerator` (no structures).
    pub end: Option<crate::end::EndGenerator>,
    pub seed: i64,
    /// `placeStructures` (server.properties `generate-structures`).
    pub place_structures: bool,
    /// The level's `generate-structures` flag as it was given, before a Beta config switched `place_structures` off (a live pack swap away
    /// from Beta turns structures back on only when the level has them).
    pub map_features: bool,
    /// Each biome object's `largeTree` (`Biome.largeTree`): persistent state, see `LargeOakTreeFeature` (D31).
    pub(crate) big_oaks: HashMap<i32, LargeOakTreeFeature>,
    /// Biomes whose `FeatureDecorator` is decorating (its `world` field is set): re-entering throws "Already
    /// decorating!!" in vanilla.
    pub(crate) decorating: std::collections::HashSet<i32>,
    /// Chunks in generation order (diagnostics).
    pub load_order: Vec<(i32, i32)>,
    /// The structure features (mineshaft, village, stronghold, temple), each `None` while it places.
    pub(crate) structures: Vec<Option<crate::structure::StructureFeature>>,
    /// Populations in progress (nesting depth), and chunks generated while one was (cascading generation).
    pub(crate) populating: usize,
    pub cascades: Vec<(i32, i32)>,
    pub generator_type: crate::biome_layer::WorldGeneratorType,
    /// Not vanilla (World Studio's 3D preview, WG-B3): raw chunks already made by this source's generator config (same seed,
    /// same stages), looked up before the generator runs. `None` (always, in the game and the server) = the generator runs.
    pub raw_cache: Option<std::sync::Arc<HashMap<(i32, i32), crate::overworld::RawChunk>>>,
    /// The superflat generator (`FlatChunkGenerator`) when the world type is FLAT: the overworld's layered generator is then
    /// only the holder of the fixed biome source.
    pub flat: Option<crate::flat::FlatGenerator>,
    /// The Beta 1.7.3 generator (WG-BETA-1) when the world's config has `beta` set: it makes the raw chunks and populates them (`world/beta_pop.rs`).
    pub beta: Option<std::sync::Arc<crate::beta::BetaGenerator>>,
    /// The performance layer's terrain workers (overworld only; made on the first prediction).
    #[cfg(feature = "perf-layer")]
    pub(crate) terrain: Option<Box<crate::perf::terrain::TerrainPrefetch>>,
    /// The last [`World::prefetch_around`] call (centre, radius): repeated calls are free.
    #[cfg(feature = "perf-layer")]
    pub(crate) prefetch_last: Option<(i32, i32, i32)>,
}

impl ChunkSource {
    pub fn new(seed: i64, generator_type: crate::biome_layer::WorldGeneratorType, place_structures: bool) -> Self {
        Self::with_config(seed, generator_type, place_structures, std::sync::Arc::new(crate::gen_config::GenConfig::vanilla(generator_type)))
    }

    /// [`ChunkSource::new`] with a generator configuration (the world's; `GenConfig::vanilla(type)` is `new`).
    pub fn with_config(
        seed: i64,
        generator_type: crate::biome_layer::WorldGeneratorType,
        place_structures: bool,
        config: std::sync::Arc<crate::gen_config::GenConfig>,
    ) -> Self {
        // (the Beta 1.7.3 mode has no villages, mineshafts, strongholds or temples)
        let beta = config.beta.as_ref().map(|_| std::sync::Arc::new(crate::beta::BetaGenerator::new(seed)));
        let map_features = place_structures;
        let place_structures = place_structures && beta.is_none();
        Self {
            generator: OverworldGenerator::with_config(seed, config.clone()),
            nether: None,
            end: None,
            seed,
            place_structures,
            map_features,
            big_oaks: HashMap::new(),
            decorating: std::collections::HashSet::new(),
            load_order: Vec::new(),
            structures: Self::config_structures(&config),
            config,
            gen_stamp: None,
            pack_custom: None,
            blend: None,
            loader: None,
            loaded_configs: std::sync::Mutex::new(HashMap::new()),
            populating: 0,
            cascades: Vec::new(),
            generator_type,
            raw_cache: None,
            flat: None,
            beta,
            #[cfg(feature = "perf-layer")]
            terrain: None,
            #[cfg(feature = "perf-layer")]
            prefetch_last: None,
        }
    }

    /// The structure features a new source of `config` starts with (mineshaft, village, stronghold, temple; no start made yet).
    fn config_structures(config: &crate::gen_config::GenConfig) -> Vec<Option<crate::structure::StructureFeature>> {
        [
            crate::structure::StartKind::Mineshaft,
            crate::structure::StartKind::Village,
            crate::structure::StartKind::Stronghold,
            crate::structure::StartKind::Temple,
        ]
        .into_iter()
        .map(|k| {
            let mut f = crate::structure::StructureFeature::from_config(k, &config.structures);
            f.apply_custom_biomes(config);
            Some(f)
        })
        .collect()
    }

    /// Not vanilla (LOD V2-7, the populated near seed land): the structure state of a new source again: no start, no piece placed yet (a scratch world
    /// that makes one region after another must not carry the starts, the settled village heights and the start map's order of an earlier region over).
    pub(crate) fn reset_structures(&mut self) {
        self.structures = Self::config_structures(&self.config);
    }

    /// ST-4: the custom structures of the world's content packs (`None` = vanilla). The village feature uses the village pieces among them; the
    /// standalone ones get a feature of their own (made here, so call this before the saved structure data is loaded). Nothing changes for the
    /// Nether and the End.
    pub fn set_custom_structures(&mut self, cs: Option<std::sync::Arc<crate::structure::custom::CustomStructures>>) {
        self.pack_custom = cs;
        self.apply_custom_structures();
    }

    /// The structures the active config and the packs give the overworld: the packs' plus (STRUCTURES-1) the built-in surface ruins when
    /// `structures.surface_ruins` is on, or when a standalone feature already exists (the ruins of the saved starts keep placing; with the
    /// config off they make no new starts). A config without ruins and a world without standalone structures: the packs' alone (vanilla).
    fn apply_custom_structures(&mut self) {
        use crate::structure::StartKind;
        if self.nether.is_some() || self.end.is_some() {
            return;
        }
        let ruins_on = self.config.structures.surface_ruins;
        let have_feature = self.structures.iter().flatten().any(|f| f.kind == StartKind::Custom);
        let cs = if ruins_on || have_feature {
            Some(std::sync::Arc::new(crate::structure::custom::CustomStructures::with_more(self.pack_custom.as_deref(), crate::structure::ruins::surface_set())))
        } else {
            self.pack_custom.clone()
        };
        let no_start: Vec<String> = if ruins_on { Vec::new() } else { crate::structure::ruins::surface_set().iter().map(|p| p.key.clone()).collect() };
        // (Studio audit C) the biomes whose own switch allows or forbids the surface ruins
        let ruin_biomes = crate::structure::ruins::surface_ruin_biomes(&self.config);
        for f in self.structures.iter_mut().flatten() {
            if matches!(f.kind, StartKind::Village | StartKind::Custom) {
                f.set_custom_structures(cs.clone());
                f.set_no_start_keys(no_start.clone());
                f.set_ruin_biomes(ruin_biomes.clone());
            }
        }
        let have = self.structures.iter().flatten().any(|f| f.kind == StartKind::Custom);
        if !have && self.place_structures && cs.as_ref().is_some_and(|c| c.has_standalone()) {
            let mut f = crate::structure::StructureFeature::new(StartKind::Custom);
            f.set_custom_structures(cs);
            f.set_no_start_keys(no_start);
            f.set_ruin_biomes(ruin_biomes);
            self.structures.push(Some(f));
        }
    }

    /// The top of the world (exclusive y) the generator makes terrain for (WG-D7; 256 = vanilla bounds). The terrain workers' queue is
    /// dropped when it changes.
    pub fn set_top(&mut self, top: i32) {
        if self.generator.top() == top {
            return;
        }
        self.generator.set_top(top);
        #[cfg(feature = "perf-layer")]
        {
            self.terrain = None;
            self.prefetch_last = None;
        }
    }

    /// Extension `worldgen`: the reader of the world's stored versions ([`config_for_stamp`](Self::config_for_stamp)).
    pub fn set_config_loader(&mut self, loader: Option<mc_worldgen_config::ConfigLoader>) {
        self.loader = loader;
        self.loaded_configs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
    }

    /// The config an old chunk's stamp names, when it can be run again: the blend context's answer, else the world's stored versions.
    pub fn config_for_stamp(&self, stamp: &crate::chunk::GenStamp) -> Option<std::sync::Arc<crate::gen_config::GenConfig>> {
        if let Some(c) = self.blend.as_ref().and_then(|b| b.old_config(stamp)) {
            return Some(c);
        }
        if stamp.engine != mc_worldgen_config::ENGINE_VERSION {
            return None;
        }
        let loader = self.loader.as_ref()?;
        let mut cache = self.loaded_configs.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        cache.entry(stamp.config.clone()).or_insert_with(|| loader.config_for_hash(&stamp.config).map(|c| std::sync::Arc::new(c.gen))).clone()
    }

    /// Extension `worldgen` (chunk blending, WG-C2): new chunks near the chunks of the frontier are blended with them (`None`: no
    /// blending). The terrain workers' queue is dropped (their chunks were made without it).
    pub fn set_blend(&mut self, blend: Option<std::sync::Arc<crate::blend::BlendContext>>) {
        self.generator.set_blend(blend.clone().map(|ctx| self.blend_link(ctx)));
        for f in self.structures.iter_mut().flatten() {
            f.set_blend(blend.clone());
        }
        self.blend = blend;
        #[cfg(feature = "perf-layer")]
        {
            self.terrain = None;
            self.prefetch_last = None;
        }
    }

    /// The generator's view of a blend context: the config an unstamped old chunk was made with is the vanilla one of the level type.
    pub(crate) fn blend_link(&self, ctx: std::sync::Arc<crate::blend::BlendContext>) -> crate::overworld::BlendLink {
        crate::overworld::BlendLink { ctx, unstamped: std::sync::Arc::new(crate::gen_config::GenConfig::vanilla(self.generator_type)) }
    }

    /// Extension `worldgen`: the config (and its stamp) new chunks are generated with from now on. Chunks already made (loaded or
    /// saved) keep theirs and are not regenerated. The terrain workers' queue is dropped (their chunks were made with the old
    /// config); the structure features keep their starts and take the new spacing.
    pub fn switch_config(&mut self, config: std::sync::Arc<crate::gen_config::GenConfig>, stamp: Option<crate::chunk::GenStamp>) {
        let top = self.generator.top();
        self.generator = OverworldGenerator::with_config(self.seed, config.clone());
        self.generator.set_top(top);
        // (a new generator: it has no blend context until the caller gives it one)
        if let Some(ctx) = self.blend.clone() {
            self.generator.set_blend(Some(self.blend_link(ctx)));
        }
        for f in self.structures.iter_mut().flatten() {
            f.apply_config(&config.structures);
            f.apply_custom_biomes(&config);
            // (audit 1125 M3: a world with versions keeps its stronghold positions across pack switches and restarts)
            f.set_pin_positions(true);
        }
        // (WG-BETA-1: the Beta 1.7.3 mode makes its own chunks and has no structures)
        self.beta = config.beta.as_ref().map(|_| std::sync::Arc::new(crate::beta::BetaGenerator::new(self.seed)));
        // (AUDIT-1115 #6: and back on when a swap leaves Beta; without this no structure started until the server restarted)
        self.place_structures = self.map_features && self.beta.is_none();
        self.config = config;
        self.gen_stamp = stamp;
        // (STRUCTURES-1: the built-in surface ruins follow the active config)
        self.apply_custom_structures();
        #[cfg(feature = "perf-layer")]
        {
            self.terrain = None;
            self.prefetch_last = None;
        }
    }

    /// The superflat world's chunk source: `FlatChunkGenerator(world, seed, structures, options)`. The structure features it
    /// builds from the settings are, in order, the village (option `size` 1 unless given), the temples (`biome_1`), the mineshaft
    /// and the stronghold; each only when the settings name it and `place_structures` is on.
    pub fn new_flat(seed: i64, options: &str, place_structures: bool) -> Self {
        use crate::structure::{StartKind, StructureFeature};
        let flat = crate::flat::FlatGenerator::new(options);
        // Dimension.initBiomeSource: FixedBiomeSource(Biome.BY_ID[biome], 0.5F, 0.5F)
        let mut s = Self::new(seed, crate::biome_layer::WorldGeneratorType::Default, place_structures);
        s.generator.biome_source = crate::biome_source::BiomeSource::fixed(flat.settings.biome, 0.5, 0.5);
        s.structures = Vec::new();
        if place_structures {
            let features = &flat.settings.features;
            if let Some(opts) = features.get("village") {
                let mut opts = opts.clone();
                opts.entry("size".to_string()).or_insert_with(|| "1".to_string());
                s.structures.push(Some(StructureFeature::with_options(StartKind::Village, &opts)));
            }
            if let Some(opts) = features.get("biome_1") {
                s.structures.push(Some(StructureFeature::with_options(StartKind::Temple, opts)));
            }
            if let Some(opts) = features.get("mineshaft") {
                s.structures.push(Some(StructureFeature::with_options(StartKind::Mineshaft, opts)));
            }
            if let Some(opts) = features.get("stronghold") {
                s.structures.push(Some(StructureFeature::with_options(StartKind::Stronghold, opts)));
            }
        }
        s.flat = Some(flat);
        s
    }

    /// The Nether's chunk source: `NetherChunkGenerator` with its fortress (the overworld generator is there but unused).
    pub fn new_nether(seed: i64) -> Self {
        let mut s = Self::new(seed, crate::biome_layer::WorldGeneratorType::Default, true);
        s.nether = Some(crate::nether::NetherGenerator::new(seed));
        s.structures = vec![Some(crate::structure::StructureFeature::new(crate::structure::StartKind::Fortress))];
        s
    }

    /// The End's chunk source: `TheEndChunkGenerator`, no structures.
    pub fn new_end(seed: i64) -> Self {
        let mut s = Self::new(seed, crate::biome_layer::WorldGeneratorType::Default, false);
        s.end = Some(crate::end::EndGenerator::new(seed));
        s.structures = Vec::new();
        s
    }

    /// How many structure starts the features hold (loaded or made while chunks generated).
    pub fn structure_start_count(&self) -> usize {
        self.structures.iter().flatten().map(|f| f.starts.len()).sum()
    }

    /// The names of the structure features' saved data (`data/<name>.dat`), in the order the features were made.
    pub fn structure_data_names(&self) -> Vec<&'static str> {
        self.structures.iter().flatten().map(|f| f.data_name()).collect()
    }

    /// `loadSavedData(world)` of the feature named `name`, when its file exists: `data` is the file's "data" compound. Nothing
    /// happens in a world without structures (`mapFeatures` off: the original never asks the features, so never reads the file).
    pub fn load_structure_data(&mut self, name: &str, data: &NbtCompound) {
        if !self.place_structures {
            return;
        }
        if let Some(f) = self.structures.iter_mut().flatten().find(|f| f.data_name() == name) {
            f.load_saved_data(data);
        }
    }

    /// The features' `SavedFeatureData` that `SavedDataStorage.save()` would write now (the dirty ones): name and the "data"
    /// compound. Each is marked clean (the original clears the flag even when the file could not be written).
    pub fn take_dirty_structure_data(&mut self) -> Vec<(&'static str, NbtCompound)> {
        let mut out = Vec::new();
        for f in self.structures.iter_mut().flatten() {
            if f.is_dirty() {
                out.push((f.data_name(), f.saved_data_nbt()));
                f.clear_dirty();
            }
        }
        out
    }

    /// Whether each feature's `SavedFeatureData` is dirty (a save would write it), by file name.
    pub fn structure_dirty_flags(&self) -> Vec<(&'static str, bool)> {
        self.structures.iter().flatten().map(|f| (f.data_name(), f.is_dirty())).collect()
    }

    /// The start chunks of the feature named `name` in the order of its `structures` map.
    pub fn structure_start_order(&self, name: &str) -> Vec<(i32, i32)> {
        self.structures.iter().flatten().find(|f| f.data_name() == name).map(|f| f.start_chunks()).unwrap_or_default()
    }

    /// Every feature forgets what it loaded or saved (see [`StructureFeature::unload_saved_data`]).
    pub fn unload_structure_data(&mut self) {
        for f in self.structures.iter_mut().flatten() {
            f.unload_saved_data();
        }
    }

    /// Every structure start made so far: kind, start chunk, valid (has pieces).
    pub fn structure_starts(&self) -> Vec<(crate::structure::StartKind, i32, i32, bool)> {
        self.structures
            .iter()
            .flatten()
            .flat_map(|f| f.starts.iter().map(|s| (s.kind, s.chunk_x, s.chunk_z, s.is_valid())))
            .collect()
    }
}

#[cfg(test)]
mod wg_perf1_tests {
    use super::*;

    /// The bitmaps answer like `contains` on the lists they were made from, for every id (and outside the table).
    #[test]
    fn id_bitmaps_equal_the_lists() {
        for id in -5..4200 {
            assert_eq!(in_bitmap(&REMOVABLE_MAP, id), REMOVABLE.contains(&id), "removable {id}");
            assert_eq!(in_bitmap(&PLACEABLE_MAP, id), PLACEABLE.contains(&id), "placeable {id}");
            assert_eq!(World::can_place_id(id), PLACEABLE.contains(&id) || mc_worldgen_config::PLACEABLE_BACKPORT_IDS.contains(&id), "can_place_id {id}");
        }
    }

    /// Every id the `onRemoved` / `onAdded` chains of `set_block_in_chunk` test for is in the bitmap that guards the chain.
    #[test]
    fn callback_bitmaps_cover_the_chains() {
        for id in [18, 17, 76, 66, 27, 28, 157, 55, 132, 131, 69, 70, 72, 147, 148, 93, 94, 149, 150, 34, 36, 77, 143, 203] {
            assert!(in_bitmap(&REMOVED_CALLBACK_MAP, id), "removed {id}");
        }
        for id in [
            12, 13, 145, 122, 8, 9, 10, 11, 54, 146, 119, 50, 75, 76, 66, 27, 28, 157, 55, 132, 29, 33, 93, 94, 149, 150, 23, 158, 61, 62,
            46, 51, 123, 124, 154,
        ] {
            assert!(in_bitmap(&ADDED_CALLBACK_MAP, id), "added {id}");
        }
        // the config validator's lists (patch sizes, placeable blocks) are this file's
        for id in 0..4096 {
            let placeable_backport = mc_worldgen_config::PLACEABLE_BACKPORT_IDS.contains(&id);
            assert_eq!(mc_worldgen_config::is_generatable_block(id), (id >= 1 && PLACEABLE.contains(&id)) || placeable_backport, "generatable {id}");
            assert_eq!(World::can_place_id(id), PLACEABLE.contains(&id) || placeable_backport, "placeable {id}");
            // the backport list is the registry's: the blocks 200..=231 the registry knows are the ones the config may place
            assert_eq!(crate::bp_ext::blocks::is_block(id), placeable_backport, "registered backport {id}");
            assert_eq!(
                mc_worldgen_config::placing_reads_neighbours(id),
                in_bitmap(&ADDED_CALLBACK_MAP, id) && id != 12 && id != 13,
                "reads neighbours {id}"
            );
        }
        // a plain block takes neither chain
        for id in [1, 2, 3, 4, 14, 15, 16, 21, 56, 73, 87, 153] {
            assert!(!in_bitmap(&REMOVED_CALLBACK_MAP, id) && !in_bitmap(&ADDED_CALLBACK_MAP, id), "plain {id}");
        }
    }
}

// (declared last: np_triage reads everything after the first `#[cfg(test)]` of a file as test code)
#[cfg(test)]
#[path = "world/dormant_tests.rs"]
mod dormant_tests;
#[cfg(test)]
#[path = "world/zoom_tests.rs"]
mod zoom_tests;
#[cfg(test)]
#[path = "world/deep_hunt_tests.rs"]
mod deep_hunt_tests;
#[cfg(test)]
#[path = "world/enderman_reach_tests.rs"]
mod enderman_reach_tests;
#[cfg(test)]
#[path = "world/dmd_ai_tests.rs"]
mod dmd_ai_tests;
#[cfg(test)]
#[path = "world/deep_entities_tests.rs"]
mod deep_entities_tests;
#[cfg(test)]
#[path = "world/precipitation_tests.rs"]
mod precipitation_tests;
#[cfg(test)]
#[path = "world/deep_audit_tests.rs"]
mod deep_audit_tests;
#[cfg(test)]
#[path = "world/chicken_ground_tests.rs"]
mod chicken_ground_tests;
#[cfg(test)]
#[path = "world/deep_portal_tests.rs"]
mod deep_portal_tests;
#[cfg(test)]
#[path = "world/push_fused_tests.rs"]
mod push_fused_tests;
#[cfg(test)]
#[path = "world/srv_ent_tests.rs"]
mod srv_ent_tests;
#[cfg(test)]
#[path = "world/random_tick_tests.rs"]
mod random_tick_tests;
#[cfg(test)]
#[path = "world/ent_collide_bench.rs"]
mod ent_collide_bench;
#[cfg(test)]
#[path = "world/bp_tests.rs"]
mod bp_tests;
#[cfg(test)]
#[path = "world/bp_baby_tests.rs"]
mod bp_baby_tests;
#[cfg(test)]
#[path = "world/parity_gone_tests.rs"]
mod parity_gone_tests;
#[cfg(test)]
#[path = "world/parity_blast_credit_tests.rs"]
mod parity_blast_credit_tests;
#[cfg(test)]
#[path = "world/bp2_tests.rs"]
mod bp2_tests;
#[cfg(test)]
#[path = "world/bp4_tests.rs"]
mod bp4_tests;
#[cfg(test)]
#[path = "world/ghost_refresh_tests.rs"]
mod ghost_refresh_tests;
#[cfg(test)]
#[path = "world/bp5_tests.rs"]
mod bp5_tests;
#[cfg(test)]
#[path = "world/np4b_fall_tests.rs"]
mod np4b_fall_tests;
#[cfg(test)]
#[path = "world/bp6_tests.rs"]
mod bp6_tests;
#[cfg(test)]
#[path = "world/f2_unknown_ids_tests.rs"]
mod f2_unknown_ids_tests;
#[cfg(test)]
#[path = "world/bp7_tests.rs"]
mod bp7_tests;
#[cfg(test)]
#[path = "world/uuid_tests.rs"]
mod uuid_tests;
#[cfg(test)]
#[path = "world/bp8_tests.rs"]
mod bp8_tests;
#[cfg(test)]
#[path = "world/bp_air_tests.rs"]
mod bp_air_tests;
#[cfg(test)]
#[path = "world/bp_dispenser_jukebox_tests.rs"]
mod bp_dispenser_jukebox_tests;

#[cfg(test)]
#[path = "world/bp_jukebox_auto_tests.rs"]
mod bp_jukebox_auto_tests;

#[cfg(test)]
#[path = "world/bp_hopper_bowl_tests.rs"]
mod bp_hopper_bowl_tests;
#[cfg(test)]
#[path = "world/dispenser_bonemeal_tests.rs"]
mod dispenser_bonemeal_tests;
#[cfg(test)]
#[path = "world/bp10_tests.rs"]
mod bp10_tests;
#[cfg(test)]
#[path = "world/bp_dust_tests.rs"]
mod bp_dust_tests;
#[cfg(test)]
#[path = "world/bp11_tests.rs"]
mod bp11_tests;
#[cfg(test)]
#[path = "world/hit_chip_tests.rs"]
mod hit_chip_tests;
#[cfg(test)]
#[path = "world/bp13_tests.rs"]
mod bp13_tests;
#[cfg(test)]
#[path = "world/ca_tests.rs"]
mod ca_tests;
#[cfg(test)]
#[path = "world/ext_block_tests.rs"]
mod ext_block_tests;
#[cfg(test)]
#[path = "world/bp13_modern_tests.rs"]
mod bp13_modern_tests;
#[cfg(test)]
#[path = "world/bp12_tests.rs"]
mod bp12_tests;
#[cfg(test)]
#[path = "world/vox_blocks_tests.rs"]
mod vox_blocks_tests;
#[cfg(test)]
#[path = "world/crash_fix_tests.rs"]
mod crash_fix_tests;
#[cfg(test)]
#[path = "world/bp_ice_dirt_tests.rs"]
mod bp_ice_dirt_tests;
