//! `ClientNetworkHandler`: the Rust client's multiplayer connection (offline mode). `Remote` logs in on a 1.6.4 server (handshake, the key
//! exchange - answered locally, the session server is never asked - then the login packet), then applies what the server sends
//! to a client-side `World` (chunks, blocks) and to its own table of entities, and turns the rest into [`Event`]s for the game.

pub mod block_entities;
pub mod chunk_decode;
pub mod scoreboard;
pub mod chunks;
pub mod conn;
pub mod entities;
pub mod entity_table;
pub mod far;
pub mod interaction;
pub mod mining_progress;
pub mod predict;
pub mod text;

use chunk_decode::{ChunkDecoder, Decoded, Env, Policy, Poll, Ticket};
use conn::{Connection, Item, OpenError, Raw};
use entities::{stack_of, Entities};
use mc_core::item::ItemStack;
use mc_core::world::World;
use mc_net::packets::{CustomPayload, ClientSettings, PlayerAbilities, AddEntity, AddMob, AddPainting, AddPlayer, BlocksUpdate, ClientReply, EntityData, Key, Login, PlayerRespawn, PlayerUse, RemoveEntities, WorldChunk, WorldChunks};
use mc_net::packets_gen::*;
use mc_net::{JString, Packet};
use rsa::pkcs8::DecodePublicKey;
use rsa::{Pkcs1v15Encrypt, RsaPublicKey};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::{Duration, Instant};

/// The chunks the client holds back at most (a bulk packet counts its columns): the read of the connection stops until the world has taken some.
const BACKLOG_COLUMNS: usize = 256;

/// A packet that was read and not yet applied.
enum Queued {
    Raw(Raw),
    Chunk(ChunkSlot),
}

/// A chunk packet (51, 56) on its way into the world.
struct ChunkSlot {
    id: u8,
    columns: usize,
    ticket: Ticket,
    ready: Option<Ready>,
}

/// A decoded chunk packet; a bulk packet goes into the world a column at a time (`next`).
enum Ready {
    One(Box<WorldChunk>),
    Bulk { p: Box<WorldChunks>, built: Vec<Option<mc_core::chunk::Chunk>>, lit: Vec<Option<crate::client_light::LightChunk>>, env: Env, next: usize },
}

/// What the login packet said.
#[derive(Clone, Debug)]
pub struct LoginInfo {
    /// The player's entity id (`networkId`).
    pub entity_id: i32,
    pub game_mode: i32,
    pub hardcore: bool,
    pub dimension: i32,
    pub difficulty: i32,
    pub max_players: i32,
    pub generator: String,
}

/// The settings `GameOptions.syncClientSettings` sends.
#[derive(Clone, Debug)]
pub struct Settings {
    pub language: String,
    pub view_distance: i32,
    pub chat_visibility: i32,
    pub chat_colors: bool,
    pub difficulty: i32,
    pub show_cape: bool,
    /// The skin to share with the other Rust players (`MCRS|Skin`: the 64x32 RGBA sheet); None shares nothing.
    pub skin: Option<Vec<u8>>,
}

static CONTENT_CACHE: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Where received content packs are cached by hash (`<game dir>/cache/content`); set once at start-up. Unset (tests), a folder in the temp dir.
pub fn set_content_cache_dir(game_dir: &std::path::Path) {
    let _ = CONTENT_CACHE.set(mc_content::wire::cache_dir(game_dir));
}

static ART_CACHE: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Where downloaded custom art is cached by hash (`<game dir>/cache/custom_art`, shared by all servers); set once at start-up. Unset (tests), a folder in the temp dir.
pub fn set_art_cache_dir(game_dir: &std::path::Path) {
    let _ = ART_CACHE.set(mc_net::art_client::ArtCache::dir_in(game_dir));
}

fn art_cache_dir() -> std::path::PathBuf {
    ART_CACHE.get().cloned().unwrap_or_else(|| std::env::temp_dir().join("mc-rs-art-cache"))
}

fn content_cache_dir() -> std::path::PathBuf {
    CONTENT_CACHE.get().cloned().unwrap_or_else(|| std::env::temp_dir().join("mc-rs-content-cache"))
}

/// How a connection ended, as `DisconnectedScreen` shows it.
#[derive(Clone, Debug)]
pub enum Failure {
    /// `handleDisconnect`: kicked, with the server's reason ("Disconnected by Server").
    Kicked(String),
    /// `onDisconnect(reason, args)`: the language key of the reason and its arguments ("Connection Lost").
    Lost { key: String, args: Option<Vec<String>> },
    /// The integrated server's thread threw (`Minecraft.integratedServerCrashed`): vanilla's game crashes with the report and exits. A
    /// panic that says "not ported" is a gap of this port, not a crash: it is a [`Failure::Lost`] with the message.
    Crashed(String),
}

impl Failure {
    /// The title's key, the reason's key and its arguments of the `DisconnectedScreen`.
    pub fn screen(&self) -> (&'static str, String, Option<Vec<String>>) {
        match self {
            Failure::Kicked(reason) => ("disconnect.disconnected", "disconnect.genericReason".into(), Some(vec![reason.clone()])),
            Failure::Lost { key, args } => ("disconnect.lost", key.clone(), args.clone()),
            Failure::Crashed(message) => ("disconnect.lost", "disconnect.genericReason".into(), Some(vec![message.clone()])),
        }
    }

    /// `RemoteConnection`'s read errors: the end of the stream, anything else is an internal exception.
    pub fn from_closed(reason: &str) -> Failure {
        if let Some(message) = reason.strip_prefix(conn::SERVER_CRASH) {
            if message.contains("not ported") {
                Failure::Lost { key: "disconnect.genericReason".into(), args: Some(vec![message.to_string()]) }
            } else {
                Failure::Crashed(message.to_string())
            }
        } else if let Some(message) = reason.strip_prefix(conn::SERVER_ERROR) {
            // the integrated server ended with an error (vanilla's crash screen would end the game: the message is shown instead)
            Failure::Lost { key: "disconnect.genericReason".into(), args: Some(vec![message.to_string()]) }
        } else if reason == "End of stream" {
            Failure::Lost { key: "disconnect.endOfStream".into(), args: None }
        } else {
            Failure::Lost { key: "disconnect.genericReason".into(), args: Some(vec![format!("Internal exception: {reason}")]) }
        }
    }

    fn text(&self) -> String {
        match self {
            Failure::Kicked(r) => format!("kicked: {r}"),
            Failure::Lost { key, args } => format!("lost: {key} {args:?}"),
            Failure::Crashed(m) => format!("crashed: {m}"),
        }
    }
}

/// `ConnectScreen`'s failures to open the socket: the reason shown under "Failed to connect to the server".
pub fn open_failure(e: &OpenError, address: &str) -> String {
    match e {
        OpenError::UnknownHost => format!("Unknown host '{address}'"),
        OpenError::Other(m) => m.clone(),
        OpenError::Failed(io) => match io.kind() {
            std::io::ErrorKind::ConnectionRefused => "Connection refused: connect".to_string(),
            std::io::ErrorKind::TimedOut => "Connection timed out: connect".to_string(),
            _ => format!("java.net.ConnectException: {io}"),
        },
    }
}

/// The modifiers of an attribute in packet 44: (amount, operation, uuid).
pub type WireMods = Vec<(f64, i32, (i64, i64))>;
/// An attribute of packet 44: (name, base value, modifiers).
pub type WireAttribute = (String, f64, WireMods);

/// What a packet asks the game to do.
#[derive(Debug)]
pub enum Event {
    /// `handleOpenSignEditor` (133): the sign (or other block entity) at the place is to be edited; `action` 0 makes a sign when the
    /// world has no block entity there yet.
    OpenSignEditor { action: i32, x: i32, y: i32, z: i32 },
    /// `handleBlockEvent`: a piston extends or retracts, a chest opens or closes, a note block sounds.
    BlockAction { x: i32, y: i32, z: i32, block: i32, kind: i32, data: i32 },
    /// The raw (JSON) chat line.
    Chat(String),
    /// The connection ended: kicked (the server's reason) or lost.
    Disconnected(Failure),
    /// `handleCommandSuggestions`: the completions the server offers for the chat line.
    Suggestions(Vec<String>),
    /// `MCRS|Sugg`: the server's structured suggestions for the popup's newest request.
    SuggestAnswer(mc_net::suggest_channel::Answer),
    /// A game event with a message (`GameEventPacket.EVENT_MESSAGES`): the language key, shown in the chat.
    GameMessage(String),
    /// A position packet (13): the eye position (`minY` of the packet), the feet, the angles; the game moves the body and echoes it.
    Teleport { x: f64, eye_y: f64, feet_y: f64, z: f64, yaw: f32, pitch: f32 },
    Health { health: f32, food: i32, saturation: f32 },
    Xp { progress: f32, total: i32, level: i32 },
    /// `handleStat` (200): `incrementRemoteStat(Stats.byKey(id), value)`.
    Stat { id: i32, value: i32 },
    /// `window == 0`: the player's inventory (slot 36..44 the hotbar).
    Slot { window: i32, slot: i32, item: Option<ItemStack> },
    Items { window: i32, items: Vec<Option<ItemStack>> },
    /// `at`: the block this client last clicked (a use packet with a block) when the window opens within [`OPEN_WINDOW_TICKS`] of it, the chest the
    /// sorting extension may remember (EXT-SORT-7; nothing else reads it).
    OpenWindow { id: i32, kind: i32, title: String, slots: i32, custom_name: bool, owner: i32, at: Option<(i32, i32, i32)> },
    /// `handleInventoryMenuData`: a window property (furnace progress, enchantment costs, ...).
    MenuData { window: i32, id: i32, value: i32 },
    CloseWindow(i32),
    Confirm { window: i32, id: i16, accepted: bool },
    Time { time: i64, day_time: i64 },
    /// `MCRS|Day`: the world's played time, the ticks the F3 day counter reads.
    Played(i64),
    /// `MCRS|Ragdoll` (RAGDOLL V2): a body's pose or its end, simulated by the server.
    Ragdoll(mc_net::ragdoll_channel::Down),
    SpawnPoint(i32, i32, i32),
    SelectSlot(i32),
    GameMode(i32),
    Rain(bool),
    Respawn { dimension: i32, difficulty: i32, game_mode: i32 },
    Abilities { invulnerable: bool, flying: bool, allow_flying: bool, creative: bool, fly_speed: f32, walk_speed: f32 },
    ChunkLoaded(i32, i32),
    /// A partial update of a loaded chunk: the sections of the mask (a bit per section) were rewritten.
    ChunkUpdated(i32, i32, i32),
    ChunkUnloaded(i32, i32),
    /// WG-D6: band sections of a column came or went (protocol v2; the mask has bit `sy + 8` for each): those render chunks are marked, with the
    /// ones next to them (DEEP-SLOW-CHUNKS: not the whole band of the column and its neighbours at every packet).
    BandsLoaded(i32, i32, u64),
    /// `MCRS|Biomes` (WG-E2): the column's 3D biome cells arrived; its meshes read them for the tints.
    BiomesLoaded(i32, i32),
    /// `MCRS|Dust` (`bp_dust_dots`): the redstone dust at the cell became a cross or a dot; the meshes round it are marked.
    DustChanged(i32, i32, i32),
    /// `handleGameEvent` 4: `openScreen(new CreditsScreen())` (the way out of the End; its end answers with `ClientStatus 1`).
    Credits,
    /// The entity the player is riding changed (`attach`): the id, or -1.
    Attach { rider: i32, vehicle: i32 },
    /// `handleBlockMiningProgress` (55): another player's block-break progress (`world.updateBlockMiningProgress`).
    MiningProgress { id: i32, x: i32, y: i32, z: i32, progress: i32 },
    /// `handleWorldEvent` (61): the event and its cell; `global` is `doGlobalEvent` (a sound heard anywhere).
    Aux { event: i32, x: i32, y: i32, z: i32, data: i32, global: bool },
    /// The skin of another player, relayed by the server (`MCRS|Skin`, an extension): the name and the 64x32 RGBA sheet.
    Skin { name: String, rgba: Vec<u8> },
    /// The server's `MCRS|Ench` Config (the canonical `EnchConfig` text of a version this client knows, already checked to parse).
    EnchConfig { text: String },
    /// A message of the server on `MCRS|Sort` (EXT-SORT-8): `Hello` (the server sorts a window in one step), `Done` or `Refused` of an Apply.
    Sort(mc_net::sort_channel::ToClient),
    /// `handleCustomPayload` of `MC|TrList`: the trade offers of the window (`TradeOffers.deserialize`).
    Trades { window: i32, offers: Vec<mc_core::village::TradeOffer> },
    /// `handleSoundEvent` (62): `world.playSound(x, y, z, name, volume, pitch, false)` at the place the packet names.
    Sound { name: String, x: f64, y: f64, z: f64, volume: f32, pitch: f32 },
    /// `handleParticle` (63): one particle of the packet (`ClientNetworkHandler.random` has scattered it).
    Particle { name: String, x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64 },
    /// `handleEntityEvent` (38) of the player's own entity (hurt, death, the item finished: `PlayerEntity.doEvent`).
    SelfStatus(i8),
    /// `handleEntityStatusEffect` (41) of the player's own entity.
    SelfEffect { effect: i32, amplifier: i32, duration: i32 },
    /// `handleEntityRemoveStatusEffect` (42) of the player's own entity.
    SelfEffectRemoved(i32),
    /// `handleEntityAttributes` (44) of the player's own entity: (name, base value, modifiers (amount, operation, uuid)).
    SelfAttributes(Vec<WireAttribute>),
    /// `handleEntityData` (40) of the player's own entity: the synced potion colour (7) and ambient flag (8) it carries.
    SelfPotionData { color: Option<i32>, ambient: Option<bool> },
    /// `handleEntityData` (40) of the player's own entity: its synced flags (0) carry the invisibility bit (5,
    /// `Entity.setInvisible`), which `Entity.isInvisible` reads on the client's own body (the first person hand, the F5 model).
    SelfInvisible(bool),
    /// `handleEntityData` (40) of the player's own entity: its synced health (6), which `getHealth()` reads.
    SelfHealthData(f32),
    /// `handleEntityData` (40) of the player's own entity: bit 0 of its synced flags (0), `Entity.getFlag(0)`, which `isOnFire()` reads
    /// on a client (the timer is 0 there: `Entity.baseTick`) - the first person fire overlay and the F5 flames.
    SelfFire(bool),
    /// Bit 3 of the same flags (0), `Entity.isSprinting()`: the server's sprint flag, which it echoes a tick or two after a movement action (4 / 5) and
    /// which overwrites the client's own flag (the raw `DataWatcher` value: no speed modifier, no sprint timer).
    SelfSprint(bool),
    /// Synced data 9 of the local player (`LivingEntity.getStuckArrows`): the arrows its body shows in the third person views.
    SelfArrows(i32),
    /// Synced data 1 of the local player (`Entity.getAir`, a short): the server's breath, which `GameGui` draws the bubbles from.
    SelfAir(i32),
    /// Synced data 16 of the local player (`PlayerEntity.hidesCape`: bit 1 hides the cape).
    SelfPlayerFlags(i8),
    /// Synced data 17 of the local player (`PlayerEntity.getAbsorption`, a float): the absorption hearts `GameGui` draws.
    SelfAbsorption(f32),
    /// Synced data 18 of the local player (`PlayerEntity.getScore`, an int): the "Score" of the death screen.
    SelfScore(i32),
    /// `handleGameEvent` 6: the player's arrow hit another player (`random.successful_hit`).
    ArrowHit,
    /// `handlePlayerSleep` (17) with action 0: `((PlayerEntity) getEntity(id)).trySleep(x, y, z)` - the entity is the player's own or
    /// another player the client has.
    Sleep { id: i32, x: i32, y: i32, z: i32 },
    /// `handleEntityAnimation` (18) 3: `((PlayerEntity) getEntity(id)).wakeUp(false, false, false)`.
    WakeUp { id: i32 },
    /// `handleEntityAnimation` (18) 6 / 7: a critical hit's sparks (`EmitterParticle`, "magicCrit" for 7) on the entity.
    Emitter { id: i32, magic: bool },
    /// `handleEntityEvent` (38) of an entity the client has: the status and where the entity's box is.
    Status { status: i8, x: f64, y: f64, z: f64, width: f32, height: f32 },
    /// `FireworksEntity.doEvent(17)` (`isMultiplayer`): `addFireworksParticle(x, y, z, .., the item's "Fireworks" tag)` - the explosions'
    /// `(Type, Flicker)` of the rocket's synced item (data 8) where the rocket is.
    Firework { x: f64, y: f64, z: f64, velocity: (f64, f64, f64), explosions: Vec<crate::particles::fireworks::FireworkExplosion> },
    /// `handleEntityVelocity` (28) of the local player's own entity: its velocity is set (`lerpVelocity`), what the server's body
    /// has after a blow or a blast - not added to the client's own motion.
    OwnVelocity(f64, f64, f64),
    /// `handleExplosion` (60): the blast, the cells it destroyed and the change of the player's own velocity.
    Explosion { x: f64, y: f64, z: f64, power: f32, blocks: Vec<(i32, i32, i32)>, velocity: (f32, f32, f32) },
    /// `handleEntityPickup` (22) of an entity the client has: the entity as it was (`hidden`: its data had not arrived), and the
    /// network id of the collector (the local player's, or another entity's).
    Pickup { entity: Box<mc_core::entity::Entity>, hidden: bool, collector: i32 },
}

/// `PlayerInfo`: a name of the server's player list and its ping.
#[derive(Clone, Debug, PartialEq)]
pub struct OnlinePlayer {
    pub name: String,
    pub ping: i32,
}

#[derive(PartialEq, Debug, Clone, Copy)]
enum Phase {
    WaitKey,
    WaitReply,
    WaitLogin,
    Play,
    Closed,
}

/// `LocalClientPlayerEntity`'s record of what it last sent.
#[derive(Default)]
struct Sent {
    x: f64,
    min_y: f64,
    y: f64,
    z: f64,
    yaw: f32,
    pitch: f32,
    sneaking: bool,
    sprinting: bool,
    ticks_since_position: i32,
}

pub struct Remote {
    conn: Connection,
    phase: Phase,
    settings: Settings,
    pub host: String,
    pub port: i32,
    pub username: String,
    pub login: Option<LoginInfo>,
    pub entities: Entities,
    pub window0: Vec<Option<ItemStack>>,
    /// The log of what happened (the scripted run prints it).
    pub log: Vec<String>,
    /// How many notes each text prefix (up to the first ':') printed to stderr (only the first [`NOTE_STDERR_PER_PREFIX`] are).
    note_counts: BTreeMap<String, u32>,
    pub packets_in: BTreeMap<u8, u32>,
    /// `ClientNetworkHandler.onlinePlayers`: the player list (packet 201), in the order the players came.
    pub online: Vec<OnlinePlayer>,
    /// `MCRS|Spec` (SPECTATOR): the names of the players in game mode 3; the tab list shows them last, in grey.
    pub spectators: Vec<String>,
    /// `world.getScoreboard()`: the objectives, scores and teams the server sent (packets 206 to 209).
    pub scoreboard: std::rc::Rc<std::cell::RefCell<mc_core::scoreboard::Scoreboard>>,
    ignored: BTreeSet<u8>,
    sent: Sent,
    /// The first position packet came (`started`): the player stands in the world.
    pub started: bool,
    pub chunks_loaded: u32,
    pub kicked: Option<String>,
    /// `minecraft.player.dimension`: the dimension of the world the packets go into (the login's, then every respawn packet's).
    dimension: i32,
    /// A respawn packet changed the dimension: `handlePlayerRespawn` made a new world, which the packets after it belong to. The tick
    /// stopped there; the game makes the world and reads on (see [`Remote::take_world_switch`]).
    world_switch: bool,
    /// `ClientNetworkHandler.random`: scatters the particles of packet 63.
    random: mc_jvm::JavaRandom,
    /// The tests' vanilla client: it never announces the skin channel.
    #[cfg(test)]
    vanilla: bool,
    /// `MCRS|Ench` (the enchanting rework, ENCH-4): acknowledge the server's Config, which makes this client "ext-capable" (the
    /// table window with a lapis slot at menu slot 37, offer levels as window properties). The table screen of the Rust client has
    /// that layout (ENCH-6), so the acknowledgement is on by default; a test can clear it to be a vanilla-like client at an extended
    /// table (lapis from the inventory, the level cost as the green number).
    pub ench_ack: bool,
    /// `MCRS|Content` (ST-3): this join's download of the server's content packs (None until the server offered any).
    content: Option<mc_content::wire::ClientSession>,
    /// Audit 1124 S3: the cap on how often a server's offer is read.
    content_offers: mc_content::wire::OfferLimiter,
    /// `MCRS|Art` (CUSTOM-ART A2): this connection's custom art downloads and uploads (the disk cache outlives it). Nothing is sent until the server's `Hello`.
    art: mc_net::art_client::ArtClient,
    /// A server we joined over the network (not the integrated one): its `Hello` decides whether Custom Art content is offered in this game.
    art_remote: bool,
    /// The content packs of the server this client holds (name, pack), in the server's order; empty until the whole offer is in.
    pub content_packs: Vec<(String, mc_content::ContentPack)>,
    /// `MCRS|Ext` (extension `modern-trapdoors`): the server announced the switch, so this client's world predicts the modern placement.
    /// False for a vanilla server, a Rust one without the switch and a client that never registers (it then predicts vanilla). The
    /// world is set from it on every login and dimension change (`game::remote`).
    pub modern_trapdoors: bool,
    /// `MCRS|Ext` (RAGDOLL V2): the server announced `ragdoll-physics`: the ragdoll key asks it for the collapse (`MCRS|Ragdoll`); without it the
    /// key is the client's own RD-1 collapse.
    pub ragdoll_physics: bool,
    /// `MCRS|Ext` v2 (BP-1): the backports the server announced; the world predicts only these. None for a vanilla server, an older one and
    /// a client that never registers.
    pub backports: mc_backports::Backports,
    /// `MCRS|Proto2` (WG-D5): the bounds of the world protocol v2 was negotiated for (the server announced them and this client echoed them),
    /// else `None`: the packets are the v1 ones. Reset by a dimension change (the new world starts vanilla).
    pub proto2: Option<mc_net::proto2::WorldBounds>,
    /// DEEP-EXPOSED-VIEW: the "deep view" flag last told to the server (None: not yet, or no v2 in this world).
    deep_view_told: Option<bool>,
    /// A test's say instead of the option (`None`: the option `deep_view`).
    pub deep_view_force: Option<bool>,
    /// A client that never lists `MCRS|Proto2` (an old Rust client): the server serves it the core band with the v1 packets.
    pub proto2_off: bool,
    /// This connection's REGISTER listed `MCRS|Sort` (EXT-SORT-8: Inventory Sorting was on at login); only then is its `Hello` taken.
    sort_listed: bool,
    /// The block of the last use packet (15) that named one, and the ticks since it (EXT-SORT-7: a window that opens soon after is that block's).
    last_use: Option<(i32, i32, i32)>,
    use_age: u32,
    /// `MCRS|Chunks` (HZ-2): the newest chunk batch the server announced this tick, and the one from the tick before (answered now, so the backlog
    /// it reports has seen the chunks arrive). `None`: nothing to answer (a server without Auto never announces a batch).
    pace_pending: Option<u32>,
    pace_ready: Option<u32>,
    /// `MCRS|Sugg` (CMD-SUGGEST): the server said Hello, so the chat's popup may ask it for structured suggestions (else packet 203's plain list).
    pub suggest_server: bool,
    /// The chunk packets are inflated and built on a thread of their own (see [`chunk_decode`]).
    decoder: ChunkDecoder,
    /// What was read and waits to be applied, in the order it came (a chunk packet stays at its place while the decoder works on it).
    queue: VecDeque<Queued>,
    /// The chunks in `queue` that are not in the world yet (a bulk packet counts its columns): the read stops at [`BACKLOG_COLUMNS`].
    queued_columns: usize,
    decode_policy: Policy,
    /// The time of one frame the main thread may spend putting chunks in the world, what has been spent, and the columns done in this frame.
    chunk_budget: Duration,
    chunk_spent: Duration,
    chunk_done: u32,
    /// `chunk_apply_cap`: the most columns put in the world in one frame (u32::MAX: no cap), on top of the time budget: the time covers the insert
    /// itself, not what the game does with each arrival (marking its sections, the light, the events), which is what a burst of hundreds costs.
    chunk_max: u32,
    /// `MCRS|Far` (SRV-RD): the far chunks this connection holds (see `far`).
    pub far: far::FarSet,
    /// `MCRS|Far` was listed in this connection's REGISTER (Far Chunks was on at login). The option is read at the join only (NextWorld): a server
    /// that sends far chunks keeps being served (the distance, the pruning) when the option is switched off in the session.
    far_registered: bool,
    /// `MCRS|Voice` was listed in a REGISTER of this connection (at login, or late: Voice Chat switched on in the session).
    voice_registered: bool,
    /// `MCRS|Lod` (LOD-SERVER-CACHE): the server's messages not yet taken by the game's LOD code (`lod_remote`).
    lod_inbox: Vec<Vec<u8>>,
    /// `MCRS|Gen` (SEEDGEN-LOD S3): the fragments of the server's generator message in progress, and the whole messages not yet taken by the game's LOD code.
    gen_asm: mc_net::gen_channel::Assembler,
    gen_inbox: Option<Vec<u8>>,
}

/// How many ticks after a use packet a window still counts as opened by it.
pub const OPEN_WINDOW_TICKS: u32 = 20;

/// `TradeOffers.deserialize` after the window id: a count, then per offer the payment, the result, an optional second payment
/// and whether the offer is used up (`clearUses`).
fn parse_offers(r: &mut mc_net::In) -> Result<(i32, Vec<mc_core::village::TradeOffer>), mc_net::NetError> {
    let window = r.int()?;
    let count = r.byte()? as u8;
    let mut out = Vec::new();
    for _ in 0..count {
        let item = |r: &mut mc_net::In| -> Result<ItemStack, mc_net::NetError> { entities::stack_of(&r.item()?).ok_or(mc_net::NetError::Eof) };
        let primary = item(r)?;
        let result = item(r)?;
        let secondary = if r.boolean()? { Some(item(r)?) } else { None };
        let mut offer = mc_core::village::TradeOffer::new(primary, secondary, result);
        if r.boolean()? {
            offer.uses = offer.max_uses;
        }
        out.push(offer);
    }
    Ok((window, out))
}

fn http_like_name(s: &str) -> String {
    s.to_string()
}

/// A server over the network is vanilla until its announcement says otherwise: what the single-player world of this process set stays behind
/// (Illumination's switch, the load flags of the backports; `Remote::new` resets the backports' own flags and Custom Art).
fn forget_local_world_flags() {
    mc_core::illum::set_active(false);
    mc_core::sonar::set_active(false);
    mc_core::bp_ext::blocks::set_keep_on_load(false);
    mc_core::bp_ext::blocks::set_stamped_on_load(std::iter::empty());
}

/// A new connection (a server or the integrated one) starts without the tables of the earlier connection's server: the band biome definitions
/// (`MCRS|Biome`, which a server without bands never sends or clears) and the content packs' entity variants.
pub(crate) fn forget_earlier_connection() {
    mc_core::client_bands::clear();
    crate::content_entities::set_packs(&[]);
    crate::atmos_client::set_packs(&[]);
}

impl Remote {
    /// `MC_MEMSTAT` (leak hunt): the connection's parsed packets (count, KB, decoder jobs out), the game's queue, its chunk columns, the chunk decoder's queue.
    pub fn net_mem_counts(&self) -> Vec<(&'static str, usize)> {
        let [ready, ready_kb, pending] = self.conn.mem_counts();
        vec![("net_ready", ready), ("net_ready_KB", ready_kb), ("net_decode_out", pending), ("net_queue", self.queue.len()), ("net_queued_cols", self.queued_columns), ("net_chunk_decode_q", self.decoder.queued())]
    }

    /// Opens the socket (`new Socket(InetAddress.getByName(address), port)`); `ConnectScreen` does this on a thread of its own.
    pub fn open(host: &str, port: u16) -> Result<Connection, OpenError> {
        Connection::open(host, port)
    }

    /// `new ClientNetworkHandler(minecraft, server)`: the client's end of the integrated server's pipe. No handshake and no key
    /// exchange (`LocalConnection`): the server's next connection phase makes the player and sends the login packet, so this starts
    /// at the login.
    pub fn local(pipe: mc_server::integrated::MemoryPipe, username: &str, settings: Settings) -> Remote {
        pipe.connect(username);
        Self::start(Connection::memory(pipe), Phase::WaitLogin, "localhost", 0, username, settings)
    }

    /// The block bounds this game's world shares with the integrated server's worlds, if there is one.
    pub fn shared_block_bounds(&self) -> Option<mc_core::world::BlockBounds> {
        self.conn.shared_block_bounds()
    }

    /// See [`Connection::live_owner_flags`].
    pub fn live_owner_flags(&self) -> Option<i32> {
        self.conn.live_owner_flags()
    }

    /// The handshake of `ConnectScreen` (`HandshakePacket(78, username, address, port)`) over the opened socket.
    pub fn new(mut conn: Connection, host: &str, port: i32, username: &str, settings: Settings) -> Remote {
        // (a server we join over the network is vanilla until its `MCRS|Ext` says otherwise; the integrated server's setting must not linger)
        mc_core::bp_ext::set_process_flags(mc_backports::Backports::none());
        mc_core::bp_ext::render::set(mc_backports::Backports::none());
        mc_core::bp_ext::render::set_mounts_used(false);
        // (CUSTOM-ART: a server over the network offers Custom Art only when its `MCRS|Art` Hello says so; a vanilla or older one never does)
        mc_core::custom_art::set_active(false);
        // (the same for what an earlier single-player world left: Illumination, the backports' load flags)
        forget_local_world_flags();
        conn.send(&Handshake { version: 78, username: JString::from(username), address: JString::from(host), port });
        conn.flush();
        let mut remote = Self::start(conn, Phase::WaitKey, host, port, username, settings);
        remote.art_remote = true;
        remote
    }

    fn start(conn: Connection, phase: Phase, host: &str, port: i32, username: &str, settings: Settings) -> Remote {
        // (VOICE: the voice session of an earlier connection is over)
        crate::voice::net::reset();
        // (what an earlier connection's server defined: its band biomes and its content packs; unit tests share these process-wide tables and
        // reset them themselves)
        if !cfg!(test) {
            forget_earlier_connection();
        }
        // (a new connection has not been announced yet: the grid shift-click is asked for only after its `MCRS|Ext`)
        mc_core::menu::set_craft_shift_announced(false);
        crate::settings_screens::world_applied();
        Remote {
            conn,
            phase,
            settings,
            host: host.to_string(),
            port,
            username: http_like_name(username),
            login: None,
            entities: Entities::new(),
            window0: vec![None; 45],
            log: Vec::new(),
            note_counts: BTreeMap::new(),
            packets_in: BTreeMap::new(),
            online: Vec::new(),
            spectators: Vec::new(),
            scoreboard: std::rc::Rc::new(std::cell::RefCell::new(mc_core::scoreboard::Scoreboard::new())),
            ignored: BTreeSet::new(),
            sent: Sent::default(),
            started: false,
            chunks_loaded: 0,
            kicked: None,
            dimension: 0,
            world_switch: false,
            random: mc_jvm::JavaRandom::new(crate::clock_seed()),
            #[cfg(test)]
            vanilla: false,
            ench_ack: true,
            content: None,
            content_offers: Default::default(),
            art: {
                crate::custom_disc::new_connection();
                crate::custom_painting::new_connection();
                crate::my_art::new_connection();
                crate::vox_ui::new_connection();
                let cache = mc_net::art_client::ArtCache::new(art_cache_dir(), mc_net::art_client::DEFAULT_CACHE_BYTES);
                cache.sweep();
                mc_net::art_client::ArtClient::new(cache)
            },
            art_remote: false,
            content_packs: Vec::new(),
            modern_trapdoors: false,
            ragdoll_physics: false,
            backports: mc_backports::Backports::none(),
            proto2: None,
            proto2_off: false,
            sort_listed: false,
            deep_view_told: None,
            deep_view_force: None,
            last_use: None,
            use_age: 0,
            pace_pending: None,
            pace_ready: None,
            suggest_server: false,
            decoder: ChunkDecoder::new(),
            queue: VecDeque::new(),
            queued_columns: 0,
            decode_policy: if cfg!(test) { Policy::SYNC } else { Policy::GAME },
            chunk_budget: Duration::MAX,
            chunk_spent: Duration::ZERO,
            chunk_done: 0,
            chunk_max: u32::MAX,
            far: Default::default(),
            far_registered: false,
            voice_registered: false,
            lod_inbox: Vec::new(),
            gen_asm: Default::default(),
            gen_inbox: None,
        }
    }

    pub fn closed(&self) -> bool {
        self.phase == Phase::Closed
    }

    /// Whether the last [`Remote::tick`] stopped at a respawn packet that changed the dimension (once): the caller handles the
    /// events it returned - the `Respawn` among them makes the new world - and ticks again with that world.
    pub fn take_world_switch(&mut self) -> bool {
        std::mem::take(&mut self.world_switch)
    }

    /// The dimension of the world the packets go into now (the login's, then every respawn packet's).
    pub fn dimension(&self) -> i32 {
        self.dimension
    }

    /// Writes what is queued to the socket (done by every tick).
    pub fn flush(&mut self) {
        self.conn.flush();
    }

    pub fn bytes_received(&self) -> u64 {
        self.conn.received
    }

    pub fn bytes_sent(&self) -> u64 {
        self.conn.sent
    }

    pub fn send(&mut self, p: &dyn Packet) {
        if self.phase != Phase::Closed {
            self.conn.send(p);
        }
    }

    fn note(&mut self, s: String) {
        push_note(&mut self.log, &mut self.note_counts, s);
    }

    /// Reads the packets of the login until the login packet is in (the game then makes the world and calls [`Remote::tick`]). `Err`: the
    /// reason to show (`DisconnectedScreen`).
    pub fn pump_login(&mut self) -> Result<Option<LoginInfo>, Failure> {
        while self.login.is_none() {
            let Some(raw) = self.conn.next_packet() else { break };
            *self.packets_in.entry(raw.id()).or_insert(0) += 1;
            match (self.phase, raw.id()) {
                (_, 255) => {
                    let d: Disconnect = raw.parse();
                    self.phase = Phase::Closed;
                    self.note(format!("kicked: {}", d.reason));
                    return Err(Failure::Kicked(d.reason.to_string()));
                }
                (Phase::WaitKey, 253) => {
                    let k: Key = raw.parse();
                    if k.key.to_string() != "-" {
                        // (`checkSession` would ask the session server: never, offline accounts only)
                        self.phase = Phase::Closed;
                        return Err(Failure::Lost {
                            key: "disconnect.loginFailedInfo".into(),
                            args: Some(vec!["This server wants a Mojang session (online-mode); only offline accounts are supported.".into()]),
                        });
                    }
                    let internal = |m: String| Failure::Lost { key: "disconnect.genericReason".into(), args: Some(vec![format!("Internal exception: {m}")]) };
                    let der = k.publicKey.clone().ok_or_else(|| internal("the server sent no public key".into()))?;
                    let pubkey = RsaPublicKey::from_public_key_der(&der).map_err(|e| internal(format!("bad public key: {e}")))?;
                    use rand::RngCore;
                    let mut rng = rand::thread_rng();
                    let mut secret = [0u8; 16];
                    rng.fill_bytes(&mut secret);
                    let reply = ClientReply {
                        reply: pubkey.encrypt(&mut rng, Pkcs1v15Encrypt, &secret).map_err(|e| internal(e.to_string()))?,
                        nonce: pubkey.encrypt(&mut rng, Pkcs1v15Encrypt, &k.nonce).map_err(|e| internal(e.to_string()))?,
                    };
                    self.conn.send(&reply);
                    self.conn.flush();
                    self.conn.encrypt_from_now(&secret);
                    self.phase = Phase::WaitReply;
                    self.note("key exchange answered (offline mode: no session check)".into());
                }
                (Phase::WaitReply, 252) => {
                    self.conn.send(&ClientStatus { status: 0 });
                    self.phase = Phase::WaitLogin;
                }
                (Phase::WaitLogin, 1) => {
                    let l: Login = raw.parse();
                    let info = LoginInfo {
                        entity_id: l.gameVersion,
                        game_mode: l.gameMode.map_or(0, |g| g.id()),
                        hardcore: l.hardcore,
                        dimension: l.dimension,
                        difficulty: l.difficulty as i32,
                        max_players: l.maxPlayerCount as i32,
                        generator: l.generatorType.map_or("default", |g| g.key).to_string(),
                    };
                    self.note(format!("logged in: entity {} mode {} dimension {} difficulty {}", info.entity_id, info.game_mode, info.dimension, info.difficulty));
                    self.phase = Phase::Play;
                    self.dimension = info.dimension;
                    self.entities.own_id = Some(info.entity_id);
                    self.login = Some(info.clone());
                    let s = self.settings.clone();
                    // handleLogin: syncClientSettings, then the brand
                    self.conn.send(&ClientSettings {
                        language: JString::from(s.language.as_str()),
                        viewDistance: s.view_distance,
                        chatVisibility: s.chat_visibility,
                        chatColors: s.chat_colors,
                        difficulty: s.difficulty,
                        showCape: s.show_cape,
                    });
                    self.conn.send(&CustomPayload { channel: JString::from("MC|Brand"), size: 7, data: Some(b"vanilla".to_vec()) });
                    // the Rust port's skin channel (extension): announce it, then share our skin; a vanilla server ignores both messages
                    self.register_skin_channel(s.skin.as_deref());
                    self.conn.flush();
                    return Ok(Some(info));
                }
                (Phase::WaitLogin, 0) => self.keepalive(&raw),
                (p, id) => {
                    self.phase = Phase::Closed;
                    return Err(Failure::Lost { key: "disconnect.genericReason".into(), args: Some(vec![format!("Unexpected packet {id} during the login ({p:?})")]) });
                }
            }
        }
        if let Some(r) = self.conn.closed.clone() {
            self.phase = Phase::Closed;
            return Err(Failure::from_closed(&r));
        }
        Ok(None)
    }

    /// `MCRS|Vox`: what the trading screen and the Ledger screen asked for goes out (nothing before the server's `Hello`: the screens ask only after it).
    fn vox_pump(&mut self) {
        for data in crate::vox_ui::take_outbox() {
            self.conn.send(&CustomPayload { channel: JString::from(mc_net::vox_channel::CHANNEL), size: data.len() as i32, data: Some(data) });
        }
    }

    /// `MCRS|Art`: the wants and upload chunks that are due go out (nothing before the server's `Hello`).
    fn art_pump(&mut self) {
        // (CUSTOM-ART discs: the Disc Lathe's upload and write, the jukeboxes' Custom Discs; `crate::custom_disc`)
        crate::custom_disc::pump(&mut self.art);
        // (ART-MANAGE: a fallback record is cut when the disc's song is over)
        crate::custom_disc::tick();
        // (CUSTOM-ART paintings: the Easel's upload and write, the pictures of the paintings on walls; `crate::custom_painting`)
        crate::custom_painting::pump(&mut self.art);
        let mut out = self.art.poll();
        // (ART-MANAGE M3: the "My Art" screen's requests and the thumbnails it draws)
        crate::my_art::pump(&mut self.art, &mut out);
        for ev in self.art.take_events() {
            crate::my_art::on_event(&self.art, &ev);
            crate::custom_painting::on_event(&mut self.art, &ev, &mut out);
            crate::custom_disc::on_event(&mut self.art, ev, &mut out);
        }
        for data in out {
            self.conn.send(&CustomPayload { channel: JString::from(mc_net::art_channel::CHANNEL), size: data.len() as i32, data: Some(data) });
        }
    }

    /// `MCRS|Art` of the server. Its `Hello` also says whether Custom Art is on there, which the creative list and the crafting follow for a server over the
    /// network; a payload that does not decode is refused and ignored.
    fn art_message(&mut self, data: Option<&[u8]>) {
        let Some(d) = data else { return };
        match mc_net::art_channel::ToClient::decode(d) {
            Ok(mc_net::art_channel::ToClient::Hello(h)) if self.art_remote => mc_core::custom_art::set_active(h.enabled),
            // CUSTOM-ART: a Custom Painting hangs in the world (handled here, in order with the ordinary entity packets: a removal that follows must find it)
            Ok(mc_net::art_channel::ToClient::AddCustomPainting(p)) => {
                if self.entities.add_custom_painting(&p) {
                    crate::custom_painting::wanted(&mut self.art, p.hash);
                } else {
                    self.note("a custom painting of an unknown size or facing is not drawn".to_string());
                }
                return;
            }
            _ => {}
        }
        match self.art.on_message(d) {
            Ok(replies) => {
                for data in replies {
                    self.conn.send(&CustomPayload { channel: JString::from(mc_net::art_channel::CHANNEL), size: data.len() as i32, data: Some(data) });
                }
            }
            Err(e) => self.note(format!("{}: refused ({e})", mc_net::art_channel::CHANNEL)),
        }
    }

    /// The custom art of this connection: downloads wanted, uploads, the cache and the events (`take_events`).
    pub fn art(&mut self) -> &mut mc_net::art_client::ArtClient {
        &mut self.art
    }

    /// `MCRS|Chunks` (HZ-2): answers the batch of the tick before with the sections waiting to be meshed and the meshing rate (the game
    /// publishes them each frame, `chunk_pace_client`), and holds this tick's batch for the next answer.
    fn pace_answer(&mut self) {
        if let Some(seq) = self.pace_ready.take() {
            let (backlog, throughput) = crate::chunk_pace_client::snapshot();
            let data = mc_net::chunk_pace::encode_ack(&mc_net::chunk_pace::Ack { seq, backlog, throughput });
            self.conn.send(&CustomPayload { channel: JString::from(mc_net::chunk_pace::CHANNEL), size: data.len() as i32, data: Some(data) });
        }
        self.pace_ready = self.pace_pending.take();
    }

    /// VOICE: what the voice engine wants to send over this connection (its control messages, the TCP fallback's frames), written now; called every frame
    /// so the fallback does not wait for a tick. Nothing when voice has no session.
    pub fn voice_pump(&mut self) {
        if self.phase != Phase::Play {
            return;
        }
        // (the settings are looked up only until the channel is listed: this runs every frame)
        if !self.voice_registered {
            self.voice_late_register(crate::voice::Settings::current().enabled);
        }
        let (control, tcp) = crate::voice::net::take_outgoing();
        if control.is_empty() && tcp.is_empty() {
            return;
        }
        for data in control {
            self.conn.send(&CustomPayload { channel: JString::from(mc_voice::control::CHANNEL), size: data.len() as i32, data: Some(data) });
        }
        for body in tcp {
            if let Some(f) = mc_net::voice_packet::VoiceFrame::from_mic_payload(&body) {
                self.conn.send(&f);
            }
        }
        self.conn.flush();
    }

    /// `MCRS|Far` (SRV-RD), once a tick after the packets: tells the server our render distance when it changed, and every 20th tick drops the far
    /// chunks that are beyond it (their events are returned). Nothing without the setting at the join (it is latched, see `far_registered`) or on a
    /// server that runs no far ring.
    pub fn far_tick(&mut self, world: &mut World, center: (i32, i32), render_distance: i32) -> Vec<Event> {
        let mut ev = Vec::new();
        if !self.far_registered || self.phase != Phase::Play {
            return ev;
        }
        if self.far.due() {
            if render_distance != self.far.sent_rd {
                let data = mc_net::far_ring::encode_distance(render_distance);
                self.conn.send(&CustomPayload { channel: JString::from(mc_net::far_ring::CHANNEL), size: data.len() as i32, data: Some(data) });
                self.far.sent_rd = render_distance;
            }
            for (x, z) in self.far.beyond(center, render_distance) {
                if let chunks::ChunkEvent::Unloaded(x, z) = chunks::unload(world, x, z) {
                    ev.push(Event::ChunkUnloaded(x, z));
                }
                self.far.unloaded((x, z));
            }
        }
        ev
    }

    /// LIVE-APPLY: Voice Chat switched on in the session (it was off at the login, so the channel is not in the REGISTER sent then) lists the channel
    /// in a REGISTER of its own, once: the server (which takes any REGISTER) then gives it the session and the Hello, as at a join. Nothing when the
    /// channel was listed already, with the switch off, and in the tests' vanilla-like client.
    fn voice_late_register(&mut self, enabled: bool) {
        #[cfg(test)]
        let skip = self.vanilla;
        #[cfg(not(test))]
        let skip = false;
        if skip || !enabled || self.voice_registered || self.phase != Phase::Play {
            return;
        }
        self.voice_registered = true;
        let data = mc_net::ench_channel::register_list(&[mc_voice::control::CHANNEL]);
        self.conn.send(&CustomPayload { channel: JString::from(mc_net::skin_channel::REGISTER), size: data.len() as i32, data: Some(data) });
        self.conn.flush();
    }

    /// `MCRS|Lod` (LOD-SERVER-CACHE): sends a payload (the client's Hello and Wants).
    pub fn send_lod(&mut self, data: Vec<u8>) {
        if self.phase == Phase::Play {
            self.conn.send(&CustomPayload { channel: JString::from(mc_net::lod_channel::CHANNEL), size: data.len() as i32, data: Some(data) });
        }
    }

    /// The server's generator message (`MCRS|Gen`: seed, bounds, config; `mc_core::lod_seed::SeedInfo::from_wire` reads it) when a whole one arrived since the
    /// last call: the newest.
    pub fn take_gen_info(&mut self) -> Option<Vec<u8>> {
        self.gen_inbox.take()
    }

    /// The server's `MCRS|Lod` messages since the last call.
    pub fn take_lod_inbox(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.lod_inbox)
    }

    /// `REGISTER` for `MCRS|Skin`, then the upload of our skin sheet when we share one.
    fn register_skin_channel(&mut self, skin: Option<&[u8]>) {
        // (the tests' vanilla-like client skips the announcement but still uploads: the server must drop that)
        #[cfg(test)]
        let announce = !self.vanilla;
        #[cfg(not(test))]
        let announce = true;
        if announce {
            // (one REGISTER lists the three channels; a server with the rework off ignores the second, a vanilla one all of them)
            let mut channels = vec![mc_net::skin_channel::CHANNEL, mc_net::ench_channel::CHANNEL, mc_net::ext_channel::CHANNEL];
            if !self.proto2_off {
                channels.push(mc_net::proto2::CHANNEL);
            }
            channels.push(mc_net::biome_channel::CHANNEL);
            // (SEEDGEN-LOD S3: the world's seed and generator config for the distant terrain of unexplored land; a server with `lod-share-worldgen=false` sends none)
            channels.push(mc_net::gen_channel::CHANNEL);
            channels.push(mc_content::wire::CHANNEL);
            channels.push(mc_net::chunk_pace::CHANNEL);
            // (ZSTD-WIRE: this client inflates zstd chunk data; a server that knows the channel may send it)
            channels.push(mc_net::zstd_channel::CHANNEL);
            channels.push(mc_net::art_channel::CHANNEL);
            // (SPAWN-SONAR: this client knows the Sonar block; a server sends a client that does not list the channel a note block in its place, so an older client never meets
            // the unknown id. SN-3, the view of a ping, is not built: the ping messages are ignored)
            channels.push(mc_net::sonar_channel::CHANNEL);
            // (FALLBACKS F3: the ids this client knows are announced right after the REGISTER; a server sends a client below its level the vanilla stand-ins)
            channels.push(mc_net::ids_channel::CHANNEL);
            // (the extension channels the server sends only to a client that listed them: the spectator list, the dust crosses, the bobber's hook and bite)
            channels.push(mc_net::spec_channel::CHANNEL);
            channels.push(mc_net::dust_channel::CHANNEL);
            channels.push(mc_net::hook_channel::CHANNEL);
            channels.push(mc_net::hook_channel::BITE_CHANNEL);
            // (the F3 day counter: the world's played time)
            channels.push(mc_net::day_channel::CHANNEL);
            // (RAGDOLL V2: the bodies the server simulates; a server sends them to no client without this)
            channels.push(mc_net::ragdoll_channel::CHANNEL);
            // (VOX: a server with the overhaul off ignores it and sends no Hello)
            channels.push(mc_net::vox_channel::CHANNEL);
            // (A3-4: this client draws Title kind 2, the village entered; a server sends it to no client without this)
            channels.push(mc_net::vox_channel::ENTER_CHANNEL);
            // (2026-11-15: this client draws the Ledger setup screen; a server sends the status to no client without this)
            channels.push(mc_net::vox_channel::SETUP_CHANNEL);
            // (VOX-UI: this client draws the workstation screen; a server sends the Station message to no client without this)
            channels.push(mc_net::vox_channel::STATION_CHANNEL);
            // (EXT-SORT-8: a client with Inventory Sorting off at login does not list the channel, so a server never sends it a byte of it)
            self.sort_listed = crate::inv_sort::enabled();
            if self.sort_listed {
                channels.push(mc_net::sort_channel::CHANNEL);
            }
            // (CMD-SUGGEST: with Command Suggestions off at login no structured answer is asked for or sent)
            if crate::ext_options::command_suggestions() {
                channels.push(mc_net::suggest_channel::CHANNEL);
            }
            // (VOICE: a client with Voice Chat off does not list the channel, so the server sends it no Hello and its microphone is never opened for a session)
            if crate::voice::Settings::current().enabled {
                channels.push(mc_voice::control::CHANNEL);
                self.voice_registered = true;
            }
            // (SRV-RD: a client with Far Chunks off does not list it, and the server sends it no far chunk)
            if crate::ext_options::current().far_chunks {
                channels.push(mc_net::far_ring::CHANNEL);
                self.far_registered = true;
            }
            // (MOB-WALL-SNAP: the client always lists the channel; the SERVER's `entity-net-smooth` decides whether it sends exact positions. Until the
            // first one arrives the bodies are the vanilla ones, `Entities::smooth` is set by it)
            channels.push(mc_net::prec_channel::CHANNEL);
            let data = mc_net::ench_channel::register_list(&channels);
            self.conn.send(&CustomPayload { channel: JString::from(mc_net::skin_channel::REGISTER), size: data.len() as i32, data: Some(data) });
            let ids = mc_net::ids_channel::encode(mc_update::COMPAT);
            self.conn.send(&CustomPayload { channel: JString::from(mc_net::ids_channel::CHANNEL), size: ids.len() as i32, data: Some(ids) });
        }
        if let Some(Ok(data)) = skin.map(mc_net::skin_channel::encode_upload) {
            self.conn.send(&CustomPayload { channel: JString::from(mc_net::skin_channel::CHANNEL), size: data.len() as i32, data: Some(data) });
        }
    }

    /// `MCRS|Ext` of the server: `modern-trapdoors` on sets this client's world to predict the modern placement; any other payload (an
    /// unknown VERSION included) is refused and the prediction stays vanilla.
    fn ext_message(&mut self, data: Option<&[u8]>, world: &mut World) {
        let Some((flags, backports)) = data.and_then(mc_net::ext_channel::decode_all) else {
            self.note(format!("{}: refused", mc_net::ext_channel::CHANNEL));
            return;
        };
        self.modern_trapdoors = mc_net::ext_channel::modern_trapdoors(flags);
        self.ragdoll_physics = mc_net::ext_channel::ragdoll(flags);
        world.modern_trapdoors = self.modern_trapdoors;
        mc_core::menu::set_craft_shift_announced(mc_net::ext_channel::craft_shift_grid(flags));
        // (the Sonar and Illumination: the creative tabs, the crafting preview and the helmet cones follow what the server announced)
        mc_core::sonar::set_active(mc_net::ext_channel::sonar(flags));
        mc_core::illum::set_active(mc_net::ext_channel::illumination(flags));
        // (BP-1: the backports the server runs and this client predicts: tool speeds, the placement of the mushroom items; version 1 has none)
        self.backports = mc_backports::Backports::from_flags(backports);
        world.backports = self.backports;
        mc_core::bp_ext::set_process_flags(self.backports);
        // (only ever raised here: the integrated server in this process sets it from ALL its backports, and this client only hears the announced subset, so
        // a server with only server-side backports must not make the loader erase a stonecutter placed this session)
        if !self.backports.is_empty() {
            mc_core::bp_ext::blocks::set_keep_on_load(true);
        }
        mc_core::bp_ext::render::set(self.backports);
        // (the world has floor buttons: its client copy targets them flat and the mesher draws them flat, `bp_floor_buttons` or not)
        let mounts = mc_backports::mounts_used(backports);
        world.bp_mounts_used = mounts;
        mc_core::bp_ext::render::set_mounts_used(mounts);
    }

    /// `MCRS|Hook` of the server (`bp_rod_pull`): the entity a bobber is hooked to, which the renderer glues the bobber to. A bobber or message that is
    /// not known is ignored.
    fn hook_message(&mut self, data: Option<&[u8]>) {
        let Some((bobber, hooked)) = data.and_then(mc_net::hook_channel::decode) else { return };
        if let Some(mc_core::entity::Entity::Bobber(b)) = self.entities.map.get_mut(&bobber).map(|r| &mut r.entity) {
            b.hooked_entity = (hooked >= 0).then_some(hooked as u64);
        }
    }

    /// `MCRS|Dust` of the server (`bp_dust_dots`): a redstone dust cell is a cross (or a dot again). A message that is not known, or a cell in a chunk
    /// this client does not have, is ignored.
    fn dust_message(&mut self, data: Option<&[u8]>, world: &mut World, ev: &mut Vec<Event>) {
        let Some((x, y, z, cross)) = data.and_then(mc_net::dust_channel::decode) else { return };
        if world.dust_set_cell(x, y, z, cross) {
            ev.push(Event::DustChanged(x, y, z));
        }
    }

    /// `MCRS|Bite` of the server (`bp_fishing`): the fish at a modern bobber bites, so the bobber is pulled down as the server's is. A bobber or message that is
    /// not known is ignored.
    fn bite_message(&mut self, data: Option<&[u8]>) {
        let Some((bobber, biting)) = data.and_then(mc_net::hook_channel::decode_bite) else { return };
        if let Some(mc_core::entity::Entity::Bobber(b)) = self.entities.map.get_mut(&bobber).map(|r| &mut r.entity) {
            b.modern.get_or_insert_with(Default::default).biting = biting;
        }
    }

    /// `MCRS|Proto2` of the server: the bounds of this world. A good announcement (the rules of `WorldBounds`, taller than vanilla) is echoed
    /// and the world takes the bounds; the v2 packets and the band sections follow. Anything else is refused and the connection stays v1.
    fn proto2_message(&mut self, data: Option<&[u8]>, world: &mut World) {
        match data.and_then(mc_net::proto2::decode_bounds) {
            Some(b) if !b.is_vanilla() && !self.proto2_off => {
                world.set_bounds(b);
                self.proto2 = Some(b);
                let ack = mc_net::proto2::encode_bounds(b);
                self.conn.send(&CustomPayload { channel: JString::from(mc_net::proto2::CHANNEL), size: ack.len() as i32, data: Some(ack) });
                self.note(format!("{}: bounds {}..{}", mc_net::proto2::CHANNEL, b.min_y, b.max_y));
            }
            _ => self.note(format!("{}: refused", mc_net::proto2::CHANNEL)),
        }
    }

    /// DEEP-EXPOSED-VIEW: tells the server whether this client draws the Deep seen through an opening in the bedrock (the option `deep_view`, live):
    /// a 2-byte message once v2 is on, and again when the option changes. The server sends the Deep sections under openings only to a client that said yes.
    fn deep_view_pump(&mut self) {
        if self.proto2.is_none() {
            self.deep_view_told = None;
            return;
        }
        let on = self.deep_view_force.unwrap_or_else(crate::gfx_options::deep_view);
        if self.deep_view_told != Some(on) {
            self.deep_view_told = Some(on);
            let msg = vec![mc_net::proto2::VERSION, if on { mc_net::proto2::DEEP_VIEW_FLAG } else { 0 }];
            self.conn.send(&CustomPayload { channel: JString::from(mc_net::proto2::CHANNEL), size: msg.len() as i32, data: Some(msg) });
        }
    }

    /// `MCRS|Content` of the server (ST-3): its offer of content packs (answered with the ones the cache lacks), then their chunks. Each pack is checked
    /// against its hash and read before it is cached; anything malformed is ignored (the world then plays without the pack data).
    fn content_message(&mut self, data: Option<&[u8]>) {
        use mc_content::wire::{self, Message};
        let Some(msg) = data.and_then(|d| wire::decode(d).ok()) else {
            self.note(format!("{}: refused", wire::CHANNEL));
            return;
        };
        let send = |this: &mut Self, payloads: Vec<Vec<u8>>| {
            for p in payloads {
                this.conn.send(&CustomPayload { channel: JString::from(wire::CHANNEL), size: p.len() as i32, data: Some(p) });
            }
        };
        match msg {
            // (ATM-6: the server removed its last pack while this client is in the world: the packs and the atmosphere go, no rejoin)
            Message::Offer(items) if items.is_empty() => {
                self.content = None;
                self.content_packs.clear();
                crate::content_entities::set_packs(&self.content_packs);
                crate::atmos_client::set_packs(&self.content_packs);
                self.note(format!("{}: the server offers no packs any more", wire::CHANNEL));
            }
            Message::Offer(_) if !self.content_offers.allow(std::time::Instant::now()) => {
                self.note(format!("{}: an offer ignored (too many in a minute)", wire::CHANNEL));
            }
            Message::Offer(items) => {
                let mut session = wire::ClientSession::new(content_cache_dir());
                let n = items.len();
                match session.on_offer(items) {
                    Ok(replies) => {
                        self.note(format!("{}: the server offers {n} pack{} ({} in the cache)", wire::CHANNEL, if n == 1 { "" } else { "s" }, session.from_cache));
                        if session.is_complete() {
                            self.content_packs = session.packs();
                            crate::content_entities::set_packs(&self.content_packs);
                            crate::atmos_client::set_packs(&self.content_packs);
                        }
                        self.content = Some(session);
                        send(self, replies);
                    }
                    Err(e) => self.note(format!("{}: the offer was refused: {e}", wire::CHANNEL)),
                }
            }
            Message::Chunk { index, offset, data } => {
                let Some(mut session) = self.content.take() else { return };
                match session.on_chunk(index, offset, &data) {
                    Ok(ready) => {
                        if let Some(r) = ready {
                            self.content_packs = session.packs();
                            crate::content_entities::set_packs(&self.content_packs);
                            crate::atmos_client::set_packs(&self.content_packs);
                            self.note(format!("{}: {} pack{} received", wire::CHANNEL, self.content_packs.len(), if self.content_packs.len() == 1 { "" } else { "s" }));
                            for n in session.notes.clone() {
                                self.note(format!("{}: {n}", wire::CHANNEL));
                            }
                            send(self, vec![r]);
                        }
                        self.content = Some(session);
                    }
                    Err(e) => self.note(format!("{}: dropped the download: {e}", wire::CHANNEL)),
                }
            }
            // (the server never sends these)
            Message::Need(_) | Message::Ready => {}
        }
    }

    /// `MCRS|Biomes` of the server (WG-E2): the band biome definitions of the world (they replace the list) or the 3D biome cells of a column
    /// (stored in the chunk, which must be there: the server sends them right after the chunk packet). Anything malformed is ignored, and the
    /// client then reads the column biome everywhere.
    fn biomes_message(&mut self, data: Option<&[u8]>, world: &mut World, ev: &mut Vec<Event>) {
        use mc_net::biome_channel::Message;
        match data.and_then(mc_net::biome_channel::decode) {
            Some(Message::Defs(defs)) => {
                let n = defs.len();
                mc_core::client_bands::set(
                    defs.into_iter()
                        .map(|d| {
                            let biome = mc_core::biome::Biome::custom_raw(i32::from(d.id), if d.title.is_empty() { &d.name } else { &d.title }, d.temperature, d.rainfall, 1, 1, d.snowy, d.rainy);
                            (d.id, mc_core::client_bands::ClientBand { biome, grass: d.grass, foliage: d.foliage, water: d.water, sky: d.sky, fog: d.fog })
                        })
                        .collect(),
                );
                self.note(format!("{}: {n} band biome definitions", mc_net::biome_channel::CHANNEL));
            }
            Some(Message::Cells { chunk_x, chunk_z, sections }) => {
                if let Some(chunk) = world.chunk_mut(chunk_x, chunk_z) {
                    let mut cells = mc_core::band_cells::BiomeCells::new();
                    for (sy, palette) in sections {
                        cells.insert_section(sy, palette);
                    }
                    // (not cut to the chunk's bounds: they may still be the vanilla ones, the tall world's are echoed after the first chunks; the
                    // server only sends cells inside its world, and `adopt_bounds` cuts them again if the bounds shrink)
                    chunk.biome3d = (!cells.is_empty()).then(|| Box::new(cells));
                    ev.push(Event::BiomesLoaded(chunk_x, chunk_z));
                }
            }
            None => self.note(format!("{}: refused", mc_net::biome_channel::CHANNEL)),
        }
    }

    /// A `MCRS|Ench` message of the server: its Config is acknowledged (when this client has the table layout, `ench_ack`), a Notice
    /// is shown as a chat line; a Config of an unknown version is ignored (this client then behaves as a vanilla one).
    fn ench_message(&mut self, data: Option<&[u8]>, ev: &mut Vec<Event>) {
        use mc_net::ench_channel as ench;
        match data.map(ench::decode) {
            Some(Ok(ench::Message::Config { text })) => {
                if mc_core::ench_ext::EnchConfig::parse(&text).is_err() {
                    self.note("MCRS|Ench: a Config that does not parse is ignored".to_string());
                    return;
                }
                if self.ench_ack {
                    let ack = ench::encode_ack();
                    self.conn.send(&CustomPayload { channel: JString::from(ench::CHANNEL), size: ack.len() as i32, data: Some(ack) });
                }
                self.note(format!("MCRS|Ench: the server's rework Config ({} bytes{})", text.len(), if self.ench_ack { ", acknowledged" } else { "" }));
                ev.push(Event::EnchConfig { text });
            }
            Some(Ok(ench::Message::Notice { text, .. })) => {
                let escaped: String = text.chars().flat_map(|c| if c == '"' || c == '\\' { vec!['\\', c] } else { vec![c] }).collect();
                ev.push(Event::Chat(format!("{{\"text\":\"{escaped}\"}}")));
            }
            Some(Err(ench::EnchError::Version(_))) => {}
            other => self.note(format!("{}: refused {:?}", ench::CHANNEL, other.map(|r| r.err()))),
        }
    }

    fn keepalive(&mut self, raw: &Raw) {
        let k: KeepAlive = raw.parse();
        self.conn.send(&KeepAlive { timeMillis: k.timeMillis });
    }

    /// The keep-alive answers already in the socket go out now (`Connection::answer_keepalives`); the tick answers the rest.
    pub fn answer_keepalives(&mut self) {
        if self.phase == Phase::Play {
            self.conn.answer_keepalives();
        }
    }

    /// `ClientNetworkHandler.tick`: reads the socket, applies every packet to `world`, moves the entities one tick.
    pub fn tick(&mut self, world: &mut World) -> Vec<Event> {
        let mut ev = Vec::new();
        if self.phase != Phase::Play {
            return ev;
        }
        self.use_age = self.use_age.saturating_add(1);
        self.pace_answer();
        self.art_pump();
        self.vox_pump();
        self.deep_view_pump();
        let mut budget = 4000;
        let mut apply_us = 0u64;
        self.fetch(world);
        while budget > 0 {
            if self.queue.is_empty() {
                self.fetch(world);
            }
            let Some(front) = self.queue.pop_front() else { break };
            budget -= 1;
            match front {
                Queued::Raw(raw) => {
                    *self.packets_in.entry(raw.id()).or_insert(0) += 1;
                    // (the flight recorder: the time the packets take to apply, apart from the time they took to decode)
                    let t = crate::flight::enabled().then(Instant::now);
                    self.apply(&raw, world, &mut ev);
                    if let Some(t) = t {
                        apply_us += t.elapsed().as_micros() as u64;
                    }
                }
                Queued::Chunk(mut slot) => {
                    if !self.apply_chunk_slot(&mut slot, world, &mut ev) {
                        // (over the frame's time, or the decoder has not finished it: it stays at the head, and everything after it waits)
                        self.queue.push_front(Queued::Chunk(slot));
                        break;
                    }
                }
            }
            if self.phase == Phase::Closed || self.world_switch {
                break;
            }
        }
        crate::flight::stage_add(crate::flight::Stage::NetApply, apply_us);
        if self.world_switch {
            // (the packets after a respawn packet belong to the world it made: they stay queued until the game has switched worlds)
            self.conn.flush();
            return ev;
        }
        if self.phase != Phase::Closed && self.queue.is_empty() && self.conn.drained() {
            if let Some(r) = self.conn.closed.clone() {
                self.phase = Phase::Closed;
                let f = Failure::from_closed(&r);
                self.note(f.text());
                ev.push(Event::Disconnected(f));
            }
        }
        for p in self.entities.tick(world) {
            ev.push(Event::Particle { name: p.name.to_string(), x: p.pos.0, y: p.pos.1, z: p.pos.2, vx: p.vel.0, vy: p.vel.1, vz: p.vel.2 });
        }
        // (`bp_boats`: the driver's client moves the boat, the server follows)
        if let Some(m) = self.entities.vehicle_out.take() {
            let data = mc_net::vehicle_channel::encode(&m);
            self.send(&CustomPayload { channel: JString::from(mc_net::vehicle_channel::CHANNEL), size: data.len() as i32, data: Some(data) });
        }
        for s in self.entities.sounds.drain(..) {
            ev.push(Event::Sound { name: s.name.into(), x: s.pos.0, y: s.pos.1, z: s.pos.2, volume: s.volume, pitch: s.pitch });
        }
        self.conn.flush();
        ev
    }

    /// A new frame: the time `budget` the main thread may spend on putting chunks in the world starts again.
    pub fn begin_frame(&mut self, budget: Duration) {
        self.chunk_budget = budget;
        self.chunk_spent = Duration::ZERO;
        self.chunk_done = 0;
    }

    /// `chunk_apply_cap`: at most `max` columns go into the world per frame from now on (`u32::MAX`: no cap).
    pub fn set_chunk_cap(&mut self, max: u32) {
        self.chunk_max = max.max(1);
    }

    /// Between two ticks: the chunk packets at the head of the queue go into the world (the ones before the first packet of another kind; that one
    /// waits for the tick), as far as the frame's time allows. The events are the ones a tick would have returned.
    pub fn pump_chunks(&mut self, world: &mut World) -> Vec<Event> {
        let mut ev = Vec::new();
        if self.phase != Phase::Play || self.world_switch {
            return ev;
        }
        self.fetch(world);
        while matches!(self.queue.front(), Some(Queued::Chunk(_))) {
            let Some(Queued::Chunk(mut slot)) = self.queue.pop_front() else { break };
            if !self.apply_chunk_slot(&mut slot, world, &mut ev) {
                self.queue.push_front(Queued::Chunk(slot));
                break;
            }
            if self.phase == Phase::Closed {
                break;
            }
        }
        ev
    }

    /// Reads what the connection has into the queue (a chunk packet goes to the decoder on the way), as far as the limits allow.
    fn fetch(&mut self, world: &World) {
        let env = Env { has_sky: world.has_sky_light, bounds: world.bounds() };
        while self.queue.len() < 4000 && self.queued_columns < BACKLOG_COLUMNS {
            match self.conn.next_item(Some((&mut self.decoder, env))) {
                Some(Item::Raw(raw)) => self.queue.push_back(Queued::Raw(raw)),
                Some(Item::Chunk { id, columns, ticket }) => {
                    self.queued_columns += columns;
                    self.queue.push_back(Queued::Chunk(ChunkSlot { id, columns, ticket, ready: None }));
                }
                None => break,
            }
        }
    }

    /// Puts the chunk packet at the head of the queue into the world. False: not finished (the frame's time is used up or the decoder is still on it);
    /// ask again later.
    fn apply_chunk_slot(&mut self, slot: &mut ChunkSlot, world: &mut World, ev: &mut Vec<Event>) -> bool {
        crate::frame_log::span("net_apply_chunk", || self.apply_chunk_slot_inner(slot, world, ev))
    }

    fn over_budget(&self) -> bool {
        // (one chunk a frame at least)
        self.chunk_done > 0 && (self.chunk_spent >= self.chunk_budget || self.chunk_done >= self.chunk_max)
    }

    fn apply_chunk_slot_inner(&mut self, slot: &mut ChunkSlot, world: &mut World, ev: &mut Vec<Event>) -> bool {
        if slot.ready.is_none() {
            if self.over_budget() {
                return false;
            }
            match self.decoder.poll(&slot.ticket, self.decode_policy) {
                Poll::Pending => return false,
                Poll::Ready(Err(e)) => {
                    // `Connection.next_packet`'s answer to a packet that does not read: the connection ends, what is still unread is dropped
                    self.conn.fail(format!("Protocol error in packet {}: {e:?}", slot.id));
                    self.queue.clear();
                    self.queued_columns = 0;
                    return true;
                }
                Poll::Ready(Ok(Decoded::One(p))) => slot.ready = Some(Ready::One(p)),
                Poll::Ready(Ok(Decoded::Bulk { p, built, lit, env })) => slot.ready = Some(Ready::Bulk { p, built, lit, env, next: 0 }),
            }
        }
        match slot.ready.as_mut() {
            Some(Ready::One(p)) => {
                let t = Instant::now();
                let p = std::mem::take(p);
                *self.packets_in.entry(slot.id).or_insert(0) += 1;
                self.apply_single_chunk(&p, world, ev);
                self.chunk_spent += t.elapsed();
                self.chunk_done += 1;
                self.queued_columns = self.queued_columns.saturating_sub(slot.columns);
                true
            }
            Some(Ready::Bulk { p, built, lit, env, next }) => {
                let n = match chunks::bulk_len(p) {
                    Ok(n) => n,
                    Err(e) => {
                        self.note(format!("bulk chunks: {e}"));
                        0
                    }
                };
                while *next < n {
                    if self.over_budget() {
                        return false;
                    }
                    let t = Instant::now();
                    let i = *next;
                    *next += 1;
                    self.queued_columns = self.queued_columns.saturating_sub(1);
                    let column = built.get_mut(i).and_then(Option::take);
                    let light = lit.get_mut(i).and_then(Option::take);
                    match chunks::insert_column_lit(world, p, i, column, light, *env) {
                        Ok(chunks::ChunkEvent::Loaded(x, z)) => {
                            self.chunks_loaded += 1;
                            self.far.loaded((x, z));
                            ev.push(Event::ChunkLoaded(x, z));
                        }
                        Ok(_) => {}
                        Err(e) => {
                            // (`apply_chunks` stops at the column that fails: the rest of the packet is not applied)
                            *next = n;
                            self.note(format!("bulk chunks: {e}"));
                        }
                    }
                    self.chunk_spent += t.elapsed();
                    self.chunk_done += 1;
                }
                *self.packets_in.entry(slot.id).or_insert(0) += 1;
                // (a column count that was larger than what the packet held)
                self.queued_columns = self.queued_columns.saturating_sub(slot.columns.saturating_sub(n));
                true
            }
            None => true,
        }
    }

    /// `handleWorldChunk` (packet 51) for the events the game needs.
    fn apply_single_chunk(&mut self, p: &WorldChunk, world: &mut World, ev: &mut Vec<Event>) {
        match chunks::apply_chunk(world, p) {
            Ok(chunks::ChunkEvent::Loaded(x, z)) => {
                self.chunks_loaded += 1;
                self.far.loaded((x, z));
                ev.push(Event::ChunkLoaded(x, z));
            }
            Ok(chunks::ChunkEvent::Updated(x, z, mask)) => {
                self.chunks_loaded += 1;
                ev.push(Event::ChunkUpdated(x, z, mask));
            }
            Ok(chunks::ChunkEvent::Unloaded(x, z)) => {
                self.far.unloaded((x, z));
                ev.push(Event::ChunkUnloaded(x, z));
            }
            Ok(chunks::ChunkEvent::Ignored | chunks::ChunkEvent::Bands(..)) => {}
            Err(e) => self.note(format!("chunk {} {}: {e}", p.chunkX, p.chunkZ)),
        }
    }

    fn apply(&mut self, raw: &Raw, world: &mut World, ev: &mut Vec<Event>) {
        match raw.id() {
            0 => self.keepalive(raw),
            3 => ev.push(Event::Chat(raw.parse::<ChatMessage>().message.to_string())),
            4 => {
                let p: WorldTime = raw.parse();
                ev.push(Event::Time { time: p.time, day_time: p.timeOfDay });
            }
            5 => {
                let p: EntityEquipment = raw.parse();
                self.entities.equipment(p.id, p.slot, stack_of(&p.item));
            }
            6 => {
                let p: SpawnPoint = raw.parse();
                ev.push(Event::SpawnPoint(p.x, p.y, p.z));
            }
            8 => {
                let p: PlayerHealth = raw.parse();
                ev.push(Event::Health { health: p.health, food: p.hunger, saturation: p.saturation });
            }
            9 => {
                let p: PlayerRespawn = raw.parse();
                if p.dimension != self.dimension {
                    // handlePlayerRespawn: another dimension is a new `ClientWorld` - nothing of the old one stays (the entities it
                    // held are gone with it; the chunks and entities of the new one come in the packets that follow)
                    self.dimension = p.dimension;
                    self.proto2 = None;
                    self.far.clear();
                    self.world_switch = true;
                    self.started = false;
                    self.entities.map.clear();
                    self.entities.own_hook = None;
                }
                // (the new player of every respawn rides nothing: `EntityClientPlayerMP` is made fresh)
                self.entities.local_ride = None;
                self.entities.vehicle_out = None;
                self.entities.ride_turn = None;
                // respawnPlayer: the new player goes to the end of the world's entities (P7-12: the draw order)
                self.entities.own_joined();
                ev.push(Event::Respawn { dimension: p.dimension, difficulty: p.difficulty, game_mode: p.gameMode.map_or(0, |g| g.id()) });
            }
            13 => {
                let p: PlayerMovePositionAndAngles = raw.parse();
                ev.push(Event::Teleport { x: p.x, eye_y: p.minY, feet_y: p.y, z: p.z, yaw: p.yaw, pitch: p.pitch });
            }
            16 => ev.push(Event::SelectSlot(raw.parse::<SelectSlot>().slot)),
            18 => {
                let p: EntityAnimation = raw.parse();
                self.entities.animation(p.id, p.action);
                if p.action == 3 {
                    ev.push(Event::WakeUp { id: p.id });
                }
                if p.action == 6 || p.action == 7 {
                    ev.push(Event::Emitter { id: p.id, magic: p.action == 7 });
                }
            }
            17 => {
                let p: PlayerSleep = raw.parse();
                if p.action == 0 {
                    ev.push(Event::Sleep { id: p.id, x: p.x, y: p.y, z: p.z });
                }
            }
            20 => {
                let p: AddPlayer = raw.parse();
                self.entities.add_player(p.id, &p.name.to_string(), (p.x, p.y, p.z), p.yaw, p.pitch, p.itemInHand, &p.dataEntries);
            }
            22 => {
                let p: EntityPickup = raw.parse();
                // `handleEntityPickup`: the collected entity (as the client has it) flies to the collector, with a sound; it is
                // removed from the world at once
                if let Some(r) = self.entities.map.get(&p.id) {
                    ev.push(Event::Pickup { entity: Box::new(r.entity.clone()), hidden: r.hidden, collector: p.collectorId });
                }
                self.entities.remove(p.id);
            }
            23 => {
                let p: AddEntity = raw.parse();
                if !self.entities.add_object(p.id, p.type_, (p.x, p.y, p.z), p.yaw, p.pitch, (p.velocityX, p.velocityY, p.velocityZ), p.data) && self.ignored.insert(200 + (p.type_ & 0x3f) as u8) {
                    self.note(format!("object type {} is not drawn yet", p.type_));
                }
            }
            24 => {
                let p: AddMob = raw.parse();
                if self.entities.add_mob(p.id, p.type_, (p.x, p.y, p.z), p.yaw, p.pitch, p.headYaw, &p.dataEntries) {
                    self.entities.spawn_velocity(p.id, (p.velocityX, p.velocityY, p.velocityZ));
                } else if self.ignored.insert(p.type_ as u8) {
                    self.note(format!("mob type {} is not drawn yet", p.type_));
                }
            }
            25 => {
                let p: AddPainting = raw.parse();
                if !self.entities.add_painting(p.id, (p.x, p.y, p.z), p.facing, &p.motive.to_string()) {
                    self.note(format!("painting motive {} is unknown", p.motive));
                }
            }
            26 => {
                let p: AddExperienceOrb = raw.parse();
                self.entities.add_orb(p.id, (p.x, p.y, p.z), p.xp);
            }
            28 => {
                let p: EntityVelocity = raw.parse();
                if self.login.as_ref().is_some_and(|l| l.entity_id == p.id) {
                    // (`getEntity` finds `minecraft.player`)
                    ev.push(own_velocity_event(&p));
                } else {
                    self.entities.velocity(p.id, (p.velocityX, p.velocityY, p.velocityZ));
                }
            }
            29 => {
                let p: RemoveEntities = raw.parse();
                for id in p.ids.iter().flatten() {
                    self.entities.remove(*id);
                }
            }
            30 => {
                let p: EntityMove = raw.parse();
                self.entities.moved(world, p.id, (0, 0, 0), None);
            }
            31 => {
                let p: EntityMovePosition = raw.parse();
                self.entities.moved(world, p.id, (p.dx, p.dy, p.dz), None);
            }
            32 => {
                let p: EntityMoveAngles = raw.parse();
                self.entities.moved(world, p.id, (0, 0, 0), Some((p.yaw, p.pitch)));
            }
            33 => {
                let p: EntityMovePositionAndAngles = raw.parse();
                self.entities.moved(world, p.id, (p.dx, p.dy, p.dz), Some((p.yaw, p.pitch)));
            }
            34 => {
                let p: EntityTeleport = raw.parse();
                self.entities.teleport(world, p.id, (p.x, p.y, p.z), p.yaw, p.pitch);
            }
            35 => {
                let p: EntityHeadAngles = raw.parse();
                self.entities.head(p.id, p.headYaw);
            }
            38 => {
                let p: EntityEvent = raw.parse();
                self.entities.event(p.id, p.event);
                if self.login.as_ref().is_some_and(|l| l.entity_id == p.id) {
                    ev.push(Event::SelfStatus(p.event));
                }
                // `ZombieEntity.doEvent(16)`: the cure starts, `playSound(x + 0.5, y + 0.5, z + 0.5, "mob.zombie.remedy", 1.0F + nextFloat(), nextFloat() * 0.7F + 0.3F, false)`
                if let Some(r) = self.entities.map.get(&p.id).filter(|r| p.event == 16 && r.kind == "zombie") {
                    let b = r.entity.base();
                    let volume = 1.0f32 + self.random.next_float();
                    let pitch = self.random.next_float() * 0.7f32 + 0.3f32;
                    ev.push(Event::Sound { name: "mob.zombie.remedy".into(), x: b.x + 0.5, y: b.y + 0.5, z: b.z + 0.5, volume, pitch });
                }
                if let Some(r) = self.entities.map.get(&p.id) {
                    let b = r.entity.base();
                    ev.push(Event::Status { status: p.event, x: b.x, y: b.y, z: b.z, width: b.width, height: b.height });
                    // `FireworksEntity.doEvent(17)`: `syncedData.getItem(8)`, `hasNbt()` -> `getNbt().getCompound("Fireworks")`
                    if p.event == 17 && matches!(r.entity, mc_core::entity::Entity::Firework(_)) {
                        let tag = match r.data.get(&8) {
                            Some(mc_net::packets::SyncedValue::Item(Some(item))) => item.nbt.as_ref().and_then(|n| match n.compound.get("Fireworks") {
                                Some(mc_core::nbt::Nbt::Compound(c)) => Some(c),
                                _ => None,
                            }),
                            _ => None,
                        };
                        ev.push(Event::Firework { x: b.x, y: b.y, z: b.z, velocity: (b.velocity_x, b.velocity_y, b.velocity_z), explosions: crate::particles::fireworks::explosions_of(tag) });
                    }
                }
            }
            39 => {
                let p: AttachEntity = raw.parse();
                if p.r#type == 0 {
                    // handleAttachEntity: `startRiding` of any entity the client has, the player's own mount reaches the game
                    let own = self.login.as_ref().map_or(-1, |l| l.entity_id);
                    self.entities.attach(p.id, p.attachedId, own);
                    ev.push(Event::Attach { rider: p.id, vehicle: p.attachedId });
                } else if p.r#type == 1 {
                    // a lead: the mob is held by the entity (the player's own, a knot, another player), or let go
                    self.entities.leash(p.id, p.attachedId);
                }
            }
            40 => {
                let p: EntityData = raw.parse();
                self.entities.data(p.id, &p.dataEntries);
                if self.login.as_ref().is_some_and(|l| l.entity_id == p.id) {
                    let (mut color, mut ambient, mut invisible, mut burning, mut arrows) = (None, None, None, None, None);
                    let (mut air, mut flags, mut absorption, mut score) = (None, None, None, None);
                    let mut sprint = None;
                    for e in p.dataEntries.iter().flatten().flatten() {
                        match (e.id, &e.value) {
                            (6, Some(mc_net::packets::SyncedValue::Float(h))) => ev.push(Event::SelfHealthData(*h)),
                            (7, Some(mc_net::packets::SyncedValue::Int(c))) => color = Some(*c),
                            (8, Some(mc_net::packets::SyncedValue::Byte(b))) => ambient = Some(*b > 0),
                            (9, Some(mc_net::packets::SyncedValue::Byte(b))) => arrows = Some(*b as i32),
                            (1, Some(mc_net::packets::SyncedValue::Short(a))) => air = Some(*a as i32),
                            (16, Some(mc_net::packets::SyncedValue::Byte(b))) => flags = Some(*b),
                            (17, Some(mc_net::packets::SyncedValue::Float(a))) => absorption = Some(*a),
                            (18, Some(mc_net::packets::SyncedValue::Int(n))) => score = Some(*n),
                            // `Entity.isInvisible`: bit 5 of synced data 0
                            (0, Some(mc_net::packets::SyncedValue::Byte(b))) => {
                                invisible = Some(*b & 0x20 != 0);
                                // `Entity.isOnFire`: bit 0 of the same byte
                                burning = Some(*b & 1 != 0);
                                sprint = Some(*b & 8 != 0);
                            }
                            _ => {}
                        }
                    }
                    if color.is_some() || ambient.is_some() {
                        ev.push(Event::SelfPotionData { color, ambient });
                    }
                    if let Some(v) = invisible {
                        ev.push(Event::SelfInvisible(v));
                    }
                    if let Some(n) = arrows {
                        ev.push(Event::SelfArrows(n));
                    }
                    if let Some(v) = burning {
                        ev.push(Event::SelfFire(v));
                    }
                    if let Some(v) = sprint {
                        ev.push(Event::SelfSprint(v));
                    }
                    if let Some(v) = air {
                        ev.push(Event::SelfAir(v));
                    }
                    if let Some(v) = flags {
                        ev.push(Event::SelfPlayerFlags(v));
                    }
                    if let Some(v) = absorption {
                        ev.push(Event::SelfAbsorption(v));
                    }
                    if let Some(v) = score {
                        ev.push(Event::SelfScore(v));
                    }
                }
            }
            41 => {
                // handleEntityStatusEffect: `new StatusEffectInstance(effect, duration, amplifier)`, `addStatusEffect` (of a living entity)
                let p: EntityStatusEffect = raw.parse();
                if self.login.as_ref().is_some_and(|l| l.entity_id == p.id) {
                    ev.push(Event::SelfEffect { effect: p.effect as i32, amplifier: p.amplifier as i32, duration: p.duration as i32 });
                }
            }
            42 => {
                let p: EntityRemoveStatusEffect = raw.parse();
                if self.login.as_ref().is_some_and(|l| l.entity_id == p.id) {
                    ev.push(Event::SelfEffectRemoved(p.effect as i32));
                }
            }
            44 => {
                let p: mc_net::packets::EntityAttributes = raw.parse();
                if self.login.as_ref().is_some_and(|l| l.entity_id == p.id) {
                    let entries = p.entries.iter().map(|e| (e.id.to_string(), e.baseValue, e.modifiers.iter().map(|m| (m.value, m.operation, m.id)).collect())).collect();
                    ev.push(Event::SelfAttributes(entries));
                }
            }
            43 => {
                let p: PlayerXp = raw.parse();
                ev.push(Event::Xp { progress: p.levelProgress, total: p.xp, level: p.level });
            }
            51 => {
                let p: WorldChunk = raw.parse();
                self.apply_single_chunk(&p, world, ev);
            }
            52 => {
                let p: BlocksUpdate = raw.parse();
                chunks::apply_blocks(world, &p);
            }
            53 => {
                let p: BlockUpdate = raw.parse();
                chunks::apply_block(world, &p);
            }
            // protocol v2 (WG-D5): only sent after the bounds were echoed; a packet that arrives without them is dropped
            240 if self.proto2.is_some() => {
                let p: mc_net::proto2::BandSections = raw.parse();
                match chunks::apply_bands(world, &p) {
                    Ok(chunks::ChunkEvent::Bands(x, z, mask)) => ev.push(Event::BandsLoaded(x, z, mask)),
                    Ok(_) => {}
                    Err(e) => self.note(e),
                }
            }
            249 if self.proto2.is_some() => {
                let p: mc_net::proto2::BandLight = raw.parse();
                match chunks::apply_band_light(world, &p) {
                    Ok(chunks::ChunkEvent::Bands(x, z, mask)) => ev.push(Event::BandsLoaded(x, z, mask)),
                    Ok(_) => {}
                    Err(e) => self.note(e),
                }
            }
            241 if self.proto2.is_some() => {
                let p: mc_net::proto2::BandUnload = raw.parse();
                if let chunks::ChunkEvent::Bands(x, z, mask) = chunks::apply_band_unload(world, &p) {
                    ev.push(Event::BandsLoaded(x, z, mask));
                }
            }
            242 if self.proto2.is_some() => {
                let p: mc_net::proto2::BlockChangeV2 = raw.parse();
                chunks::apply_block_v2(world, &p);
            }
            243 if self.proto2.is_some() => {
                let p: mc_net::proto2::BlocksChangeV2 = raw.parse();
                chunks::apply_blocks_v2(world, &p);
            }
            246 if self.proto2.is_some() => {
                let p: mc_net::proto2::UseBedV2 = raw.parse();
                if p.action == 0 {
                    ev.push(Event::Sleep { id: p.id, x: p.x, y: p.y, z: p.z });
                }
            }
            // (VOICE 248: the connection hands the frames of the TCP fallback to the voice engine as it decodes them, `Connection::absorb`)
            247 if self.proto2.is_some() => {
                let p: mc_net::proto2::EffectV2 = raw.parse();
                ev.push(Event::Aux { event: p.event, x: p.x, y: p.y, z: p.z, data: p.data, global: p.global });
            }
            // `handleAddGlobalEntity`: type 1 is a lightning bolt (anything else makes nothing); the client's bolt starts no fire and strikes
            // nothing, it flashes the sky and is drawn
            71 => {
                let p: mc_net::packets_gen::AddGlobalEntity = raw.parse();
                if p.r#type == 1 {
                    world.client_add_lightning_bolt(p.id, p.x as f64 / 32.0, p.y as f64 / 32.0, p.z as f64 / 32.0);
                }
            }
            // `handleMapData`: the filled map's data (item 358) takes the update, made when the client has none; any other item id is only
            // a log line ("Unknown itemid")
            131 => {
                let p: mc_net::packets::MapData = raw.parse();
                if p.type_ as i32 == mc_core::world::maps::FILLED_MAP {
                    let data = world.client_map_data(p.id);
                    data.update(p.data.as_deref().unwrap_or(&[]));
                    // (MAP-TEX: the colours may have changed: the map's texture is written again at its next draw)
                    crate::map_render::note_update(p.id as i32, data);
                } else {
                    self.note(format!("Unknown itemid: {}", p.id));
                }
            }
            130 => {
                let p: mc_net::packets::SignUpdate = raw.parse();
                ev.extend(block_entities::apply_sign(world, &p).map(Event::Chat));
            }
            // `handleOpenSignEditor`: the game looks for the block entity (it is the world's) and opens the screen
            133 => {
                let p: OpenSignEditor = raw.parse();
                ev.push(Event::OpenSignEditor { action: p.action, x: p.x, y: p.y, z: p.z });
            }
            132 => {
                let p: mc_net::packets::BlockEntityUpdate = raw.parse();
                block_entities::apply_update(world, &p);
            }
            54 => {
                let p: mc_net::packets_gen::BlockEvent = raw.parse();
                ev.push(Event::BlockAction { x: p.x, y: p.y, z: p.z, block: p.block, kind: p.r#type, data: p.data });
                // NoteBlock.doEvent adds the note whatever the instrument (`type` 0 to 4); the game's handler of the action makes the
                // harp's (type 0) alone, so the others (bass drum, snare, clicks, bass guitar) are made here
                ev.extend(other_instrument_note(&p));
            }
            56 => {
                let p: WorldChunks = raw.parse();
                match chunks::apply_chunks(world, &p) {
                    Ok(list) => {
                        for e in list {
                            if let chunks::ChunkEvent::Loaded(x, z) = e {
                                self.chunks_loaded += 1;
                                self.far.loaded((x, z));
                                ev.push(Event::ChunkLoaded(x, z));
                            }
                        }
                    }
                    Err(e) => self.note(format!("bulk chunks: {e}")),
                }
            }
            60 => {
                let p: mc_net::packets::Explosion = raw.parse();
                ev.push(explosion_event(&p, world));
            }
            55 => {
                let p: mc_net::packets_gen::BlockMiningProgress = raw.parse();
                ev.push(Event::MiningProgress { id: p.id, x: p.x, y: p.y, z: p.z, progress: p.progress });
            }
            61 => {
                let p: WorldEvent = raw.parse();
                ev.push(Event::Aux { event: p.event, x: p.x, y: p.y, z: p.z, data: p.data, global: p.global });
            }
            62 => {
                // SoundEventPacket: the place is in eighths (`x / 8.0F`), the pitch in 63rds (`pitch / 63.0F`)
                let p: mc_net::packets_gen::SoundEvent = raw.parse();
                ev.push(Event::Sound { name: p.name.to_string(), x: (p.x as f32 / 8.0f32) as f64, y: (p.y as f32 / 8.0f32) as f64, z: (p.z as f32 / 8.0f32) as f64, volume: p.volume, pitch: named_sound_pitch(p.pitch) });
            }
            63 => {
                let p: Particle = raw.parse();
                if p.count == 0 {
                    // (ours, as in modern Minecraft: one particle at the place, its velocity the offsets times the speed; 1.6.4's server never sends a count of 0)
                    let s = p.velocityScale as f64;
                    ev.push(Event::Particle { name: p.r#type.to_string(), x: p.x as f64, y: p.y as f64, z: p.z as f64, vx: p.velocityX as f64 * s, vy: p.velocityY as f64 * s, vz: p.velocityZ as f64 * s });
                }
                for _ in 0..p.count {
                    let (var3, var5, var7) = (self.random.next_gaussian() * p.velocityX as f64, self.random.next_gaussian() * p.velocityY as f64, self.random.next_gaussian() * p.velocityZ as f64);
                    let s = p.velocityScale as f64;
                    let (var9, var11, var13) = (self.random.next_gaussian() * s, self.random.next_gaussian() * s, self.random.next_gaussian() * s);
                    ev.push(Event::Particle { name: p.r#type.to_string(), x: p.x as f64 + var3, y: p.y as f64 + var5, z: p.z as f64 + var7, vx: var9, vy: var11, vz: var13 });
                }
            }
            70 => {
                let p: GameEvent = raw.parse();
                // EVENT_MESSAGES = {"tile.bed.notValid", null, null, "gameMode.changed"}
                match p.event {
                    0 => ev.push(Event::GameMessage("tile.bed.notValid".into())),
                    3 => ev.push(Event::GameMessage("gameMode.changed".into())),
                    _ => {}
                }
                match p.event {
                    1 => ev.push(Event::Rain(true)),
                    2 => ev.push(Event::Rain(false)),
                    3 => ev.push(Event::GameMode(p.data)),
                    4 => ev.push(Event::Credits),
                    6 => ev.push(Event::ArrowHit),
                    _ => {}
                }
            }
            100 => {
                let p: mc_net::packets::OpenInventoryMenu = raw.parse();
                let at = self.last_use.filter(|_| self.use_age <= OPEN_WINDOW_TICKS);
                ev.push(Event::OpenWindow { id: p.menuId, kind: p.type_, title: p.displayName.to_string(), slots: p.size, custom_name: p.hasCustomName, owner: p.ownerId, at });
            }
            105 => {
                let p: InventoryMenuData = raw.parse();
                ev.push(Event::MenuData { window: p.menuId, id: p.dataId, value: p.value });
            }
            101 => ev.push(Event::CloseWindow(raw.parse::<CloseInventoryMenu>().id)),
            103 => {
                let p: InventoryMenuSlotContent = raw.parse();
                let item = stack_of(&p.item);
                if p.menuId == 0 && (0..45).contains(&p.slot) {
                    self.window0[p.slot as usize] = item.clone();
                }
                ev.push(Event::Slot { window: p.menuId, slot: p.slot, item });
            }
            104 => {
                let p: mc_net::packets::InventoryMenuContent = raw.parse();
                let items: Vec<Option<ItemStack>> = p.items.iter().flatten().map(stack_of).collect();
                if p.menuId == 0 {
                    for (i, it) in items.iter().enumerate().take(45) {
                        self.window0[i] = it.clone();
                    }
                }
                ev.push(Event::Items { window: p.menuId, items });
            }
            106 => {
                let p: InventoryMenuConfirm = raw.parse();
                ev.push(Event::Confirm { window: p.menuId, id: p.interactionId, accepted: p.accepted });
            }
            203 => {
                // handleCommandSuggestions: `getCommand().split("\u0000")`
                let p: mc_net::packets::CommandSuggestions = raw.parse();
                let mut parts: Vec<String> = p.command.to_string().split('\0').map(String::from).collect();
                while parts.last().is_some_and(|l| l.is_empty()) {
                    parts.pop();
                }
                ev.push(Event::Suggestions(parts));
            }
            201 => {
                // handlePlayerInfo: a name that is not known and comes online is added; one that goes offline is removed;
                // an online one has its ping set
                let p: mc_net::packets_gen::PlayerInfo = raw.parse();
                let name = p.playerName.to_string();
                let at = self.online.iter().position(|o| o.name == name);
                if at.is_none() && p.online {
                    self.online.push(OnlinePlayer { name: name.clone(), ping: 0 });
                }
                if let (Some(i), false) = (at, p.online) {
                    self.online.remove(i);
                }
                if p.online {
                    if let Some(o) = self.online.iter_mut().find(|o| o.name == name) {
                        o.ping = p.ping;
                    }
                }
            }
            200 => {
                let p: mc_net::packets_gen::Stat = raw.parse();
                ev.push(Event::Stat { id: p.statId, value: p.value });
            }
            202 => {
                let p: PlayerAbilities = raw.parse();
                ev.push(Event::Abilities { invulnerable: p.invulnerable, flying: p.flying, allow_flying: p.allowFlying, creative: p.creativeMode, fly_speed: p.flySpeed, walk_speed: p.walkSpeed });
            }
            250 => {
                // handleCustomPayload: `MC|TrList` hands the trader screen its offers; `MC|Brand` is the server's name (not shown)
                let p: mc_net::packets::CustomPayload = raw.parse();
                let ch = p.channel.to_string();
                if ch == mc_net::skin_channel::CHANNEL {
                    // a relayed skin (only sent to a client that registered the channel); anything malformed is dropped
                    match p.data.as_deref().map(mc_net::skin_channel::decode_relay) {
                        Some(Ok((name, rgba))) => ev.push(Event::Skin { name, rgba }),
                        other => self.note(format!("{}: refused {:?}", mc_net::skin_channel::CHANNEL, other.map(|r| r.err()))),
                    }
                }
                if ch == mc_net::vehicle_channel::CHANNEL {
                    // (`bp_boats`) the server refused a move of the boat this client drives and says where its boat is
                    if let Some(m) = p.data.as_deref().and_then(mc_net::vehicle_channel::decode) {
                        self.entities.vehicle_correction(&m);
                    }
                }
                if ch == mc_net::ench_channel::CHANNEL {
                    self.ench_message(p.data.as_deref(), ev);
                }
                if ch == mc_net::sort_channel::CHANNEL {
                    // (EXT-SORT-8: only a client that listed the channel is ever sent a byte of it; a message that does not decode is ignored)
                    match p.data.as_deref().map(mc_net::sort_channel::decode_to_client) {
                        Some(Ok(m)) if self.sort_listed => ev.push(Event::Sort(m)),
                        other => self.note(format!("{}: ignored {:?}", mc_net::sort_channel::CHANNEL, other)),
                    }
                }
                if ch == mc_net::art_channel::CHANNEL {
                    self.art_message(p.data.as_deref());
                }
                if ch == mc_net::vox_channel::CHANNEL {
                    // (VOX: the Hello, the trader's Offers and Needs, the Ledger's VillageInfo; a payload that does not decode is ignored)
                    if let Some(d) = p.data.as_deref() {
                        crate::vox_ui::on_message(d);
                        // (alpha 2: a tier-up or a conquest title shows as the overlay line over the hotbar, like the jukebox's text; a chat line when no sound engine runs)
                        for text in crate::vox_ui::take_titles() {
                            if crate::sound::with(|e| e.overlay = Some(text.clone())).is_none() {
                                let escaped: String = text.chars().flat_map(|c| if c == '"' || c == '\\' { vec!['\\', c] } else { vec![c] }).collect();
                                ev.push(Event::Chat(format!("{{\"text\":\"{escaped}\"}}")));
                            }
                        }
                    }
                }
                if ch == mc_net::ext_channel::CHANNEL {
                    self.ext_message(p.data.as_deref(), world);
                }
                if ch == mc_net::proto2::CHANNEL {
                    self.proto2_message(p.data.as_deref(), world);
                }
                if ch == mc_net::ragdoll_channel::CHANNEL {
                    // (RAGDOLL V2) a body's pose or end; a payload that does not decode is ignored
                    if let Some(m) = p.data.as_deref().and_then(mc_net::ragdoll_channel::decode_down) {
                        ev.push(Event::Ragdoll(m));
                    }
                }
                if ch == mc_net::day_channel::CHANNEL {
                    if let Some(played) = p.data.as_deref().and_then(mc_net::day_channel::decode) {
                        ev.push(Event::Played(played));
                    }
                }
                if ch == mc_net::hook_channel::CHANNEL {
                    self.hook_message(p.data.as_deref());
                }
                if ch == mc_net::spec_channel::CHANNEL {
                    // the spectators online (a message that does not decode is ignored)
                    if let Some(names) = p.data.as_deref().and_then(mc_net::spec_channel::decode) {
                        self.spectators = names;
                    }
                }
                if ch == mc_net::dust_channel::CHANNEL {
                    self.dust_message(p.data.as_deref(), world, ev);
                }
                if ch == mc_net::hook_channel::BITE_CHANNEL {
                    self.bite_message(p.data.as_deref());
                }
                if ch == mc_net::biome_channel::CHANNEL {
                    self.biomes_message(p.data.as_deref(), world, ev);
                }
                if ch == mc_content::wire::CHANNEL {
                    self.content_message(p.data.as_deref());
                }
                if ch == mc_net::far_ring::CHANNEL {
                    // which chunks are far (drawn-only): announced before their chunk packets, or demoted from the real view
                    if let Some(d) = p.data.as_deref() {
                        self.far.message(d);
                    }
                }
                if ch == mc_net::gen_channel::CHANNEL {
                    // the world's generator, in fragments (a payload that does not decode is ignored)
                    if let Some(whole) = p.data.as_deref().and_then(|d| self.gen_asm.push(d)) {
                        self.gen_inbox = Some(whole);
                    }
                }
                if ch == mc_net::lod_channel::CHANNEL {
                    // distant-terrain sections (LOD-SERVER-CACHE): kept for the LOD code, which runs on its own threads (a server that is not asked sends none)
                    if let Some(d) = p.data.as_deref() {
                        if self.lod_inbox.len() < 8192 {
                            self.lod_inbox.push(d.to_vec());
                        }
                    }
                }
                if ch == mc_voice::control::CHANNEL {
                    // the server's voice Hello (a message that does not decode is ignored)
                    if let (Some(d), Some(ip)) = (p.data.as_deref(), self.conn.peer_ip()) {
                        crate::voice::net::on_control(d, ip);
                    }
                }
                if ch == mc_net::prec_channel::CHANNEL {
                    // the exact positions behind this tick's position packets (MOB-WALL-SNAP; a message that does not decode is ignored)
                    if let Some(es) = p.data.as_deref().and_then(mc_net::prec_channel::decode) {
                        self.entities.smooth = true;
                        for e in es {
                            self.entities.precise(e.id, e.r);
                        }
                    }
                }
                if ch == mc_net::chunk_pace::CHANNEL {
                    // a batch marker (HZ-2): answered with the mesh backlog a tick later (`pace_answer`); anything else is ignored
                    if let Some(b) = p.data.as_deref().and_then(mc_net::chunk_pace::decode_batch) {
                        self.pace_pending = Some(b.seq);
                    }
                }
                if ch == mc_net::suggest_channel::CHANNEL {
                    // the server's Hello (it has the channel) or an answer (a message that does not decode is ignored)
                    match p.data.as_deref().and_then(mc_net::suggest_channel::decode) {
                        Some(mc_net::suggest_channel::ToClient::Hello) => self.suggest_server = true,
                        Some(mc_net::suggest_channel::ToClient::Answer(a)) => ev.push(Event::SuggestAnswer(a)),
                        None => {}
                    }
                }
                if ch == "MC|TrList" {
                    let data = p.data.unwrap_or_default();
                    match parse_offers(&mut mc_net::In::new(&data)) {
                        Ok((window, offers)) => ev.push(Event::Trades { window, offers }),
                        Err(e) => self.note(format!("MC|TrList: {e:?}")),
                    }
                }
            }
            206 => {
                let p: ScoreboardObjective = raw.parse();
                let result = scoreboard::objective(&mut self.scoreboard.borrow_mut(), &p);
                if let Err(e) = result {
                    self.note(e);
                }
            }
            207 => {
                let p: mc_net::packets::ScoreboardScore = raw.parse();
                let result = scoreboard::score(&mut self.scoreboard.borrow_mut(), &p);
                if let Err(e) = result {
                    self.note(e);
                }
            }
            208 => {
                let p: ScoreboardDisplay = raw.parse();
                let result = scoreboard::display(&mut self.scoreboard.borrow_mut(), &p);
                if let Err(e) = result {
                    self.note(e);
                }
            }
            209 => {
                let p: mc_net::packets::Team = raw.parse();
                let result = scoreboard::team(&mut self.scoreboard.borrow_mut(), &p);
                if let Err(e) = result {
                    self.note(e);
                }
            }
            255 => {
                let d: Disconnect = raw.parse();
                let reason = d.reason.to_string();
                self.note(format!("kicked: {reason}"));
                self.kicked = Some(reason.clone());
                self.phase = Phase::Closed;
                ev.push(Event::Disconnected(Failure::Kicked(reason)));
            }
            // known, drawn or heard elsewhere (or not yet): block events, sounds, particles, effects, stats, scoreboards, signs, maps...
            id => {
                if self.ignored.insert(id) {
                    self.note(format!("packet {id}: not handled yet"));
                }
            }
        }
    }

    // ---- sending

    /// `LocalClientPlayerEntity.sendMovement`: the sprint and sneak actions, then the position packet that fits what changed.
    #[allow(clippy::too_many_arguments)]
    pub fn send_movement(&mut self, x: f64, min_y: f64, y: f64, z: f64, yaw: f32, pitch: f32, on_ground: bool, sneaking: bool, sprinting: bool) {
        let id = self.login.as_ref().map_or(0, |l| l.entity_id);
        if sprinting != self.sent.sprinting {
            self.send(&PlayerMovementAction { id, action: if sprinting { 4 } else { 5 }, data: 0 });
            self.sent.sprinting = sprinting;
        }
        if sneaking != self.sent.sneaking {
            self.send(&PlayerMovementAction { id, action: if sneaking { 1 } else { 2 }, data: 0 });
            self.sent.sneaking = sneaking;
        }
        let (dx, dy, dz) = (x - self.sent.x, min_y - self.sent.min_y, z - self.sent.z);
        let (dyaw, dpitch) = (yaw as f64 - self.sent.yaw as f64, pitch as f64 - self.sent.pitch as f64);
        let moved = dx * dx + dy * dy + dz * dz > 9.0E-4 || self.sent.ticks_since_position >= 20;
        let turned = dyaw != 0.0 || dpitch != 0.0;
        let base = PlayerMove { x, minY: min_y, z, y, yaw, pitch, onGround: on_ground, hasPos: moved, hasAngles: turned };
        if moved && turned {
            self.send(&PlayerMovePositionAndAngles { x, minY: min_y, z, y, yaw, pitch, onGround: on_ground, hasPos: true, hasAngles: true });
        } else if moved {
            self.send(&PlayerMovePosition { x, minY: min_y, z, y, yaw, pitch, onGround: on_ground, hasPos: true, hasAngles: false });
        } else if turned {
            self.send(&PlayerMoveAngles { x, minY: min_y, z, y, yaw, pitch, onGround: on_ground, hasPos: false, hasAngles: true });
        } else {
            self.send(&base);
        }
        self.sent.ticks_since_position += 1;
        if moved {
            self.sent.x = x;
            self.sent.min_y = min_y;
            self.sent.y = y;
            self.sent.z = z;
            self.sent.ticks_since_position = 0;
        }
        if turned {
            self.sent.yaw = yaw;
            self.sent.pitch = pitch;
        }
    }

    /// `MC_TRACE_P86` (MVAUDIT harness): what `sendMovement` last remembered (the original logs its `sent*` fields in the same order).
    pub fn sent_trace(&self, on_ground: bool) -> String {
        let s = &self.sent;
        format!("{},{},{},{},{},{},{},{},{},{}", s.x, s.min_y, s.y, s.z, s.yaw, s.pitch, on_ground, s.sneaking, s.sprinting, s.ticks_since_position)
    }

    /// `handlePlayerMove`'s answer: the packet goes back with the position the body took (`sentX` and the others stay).
    pub fn send_teleport_echo(&mut self, x: f64, min_y: f64, y: f64, z: f64, yaw: f32, pitch: f32) {
        self.send(&PlayerMovePositionAndAngles { x, minY: min_y, z, y, yaw, pitch, onGround: false, hasPos: true, hasAngles: true });
        self.started = true;
    }

    pub fn send_chat(&mut self, message: &str) {
        self.send(&ChatMessage { message: JString::from(message), system: false });
    }

    /// `PlayerHandActionPacket` (14): 0 start digging, 1 abort, 2 finish, 3 / 4 drop.
    pub fn send_dig(&mut self, action: i32, x: i32, y: i32, z: i32, face: i32) {
        // (WG-D5: a row outside the core band does not fit the byte of packet 14: `DigV2`, once the server's bounds were echoed)
        if self.proto2.is_some() && !(0..256).contains(&y) {
            self.send(&mc_net::proto2::DigV2 { action, x, y, z, face });
            return;
        }
        self.send(&PlayerHandAction { x, y, z, face, action });
    }

    /// `PlayerUsePacket` (15): the block clicked (y 255 / face -1 for an item used in the air).
    #[allow(clippy::too_many_arguments)]
    pub fn send_use(&mut self, x: i32, y: i32, z: i32, face: i32, item: &Option<ItemStack>, cursor: (f32, f32, f32)) {
        if face != 255 && (y >= 0 || self.proto2.is_some()) {
            self.last_use = Some((x, y, z));
            self.use_age = 0;
        }
        let item = item.as_ref().map(entities::net_item);
        let p = PlayerUse { x, y, z, face, itemInHand: item, faceX: cursor.0, faceY: cursor.1, faceZ: cursor.2 };
        if self.proto2.is_some() && !(0..256).contains(&y) {
            // (WG-D5: `PlaceV2`, as for the dig packet)
            self.send(&mc_net::proto2::PlaceV2(p));
            return;
        }
        self.send(&p);
    }

    /// What the menus queued (`ClientPlayerInteractionManager.clickSlot`, `closeMenu`, `clickMenuButton`, the `MC|` payloads).
    pub fn send_menu_out(&mut self, o: crate::player::NetOut) {
        use crate::player::NetOut;
        match o {
            NetOut::Click { window, slot, click_data, action, item, id } => {
                self.send(&InventoryMenuClickSlot { menuId: window, slot, clickData: click_data, interactionId: id, item: item.as_ref().map(entities::net_item), action });
            }
            NetOut::Close(window) => self.send(&CloseInventoryMenu { id: window }),
            NetOut::Button { window, button } => self.send(&MenuClickButton { menuId: window, buttonId: button }),
            NetOut::Creative { slot, item } => {
                eprintln!("[net] creative slot {slot} {:?}", item.as_ref().map(|s| (s.id, s.size, s.metadata)));
                self.send(&mc_net::packets_gen::CreativeMenuSlot { slot, item: item.as_ref().map(entities::net_item) });
            }
            NetOut::SignUpdate { x, y, z, lines } => {
                self.send(&mc_net::packets::SignUpdate { x, y, z, lines: Some(lines.to_vec()) });
            }
            NetOut::Payload { channel, data } => {
                let size = data.len() as i32;
                self.send(&CustomPayload { channel: JString::from(channel), size, data: Some(data) });
            }
        }
    }

    /// `GameOptions.syncClientSettings` after the login: `ClientSettingsPacket(language, viewDistance, chatVisibility, chatColors,
    /// difficulty, showCape)` again with the options as they are now (every `GameOptions.save`).
    pub fn send_client_settings(&mut self, s: &Settings) {
        self.send(&ClientSettings {
            language: JString::from(s.language.as_str()),
            viewDistance: s.view_distance,
            chatVisibility: s.chat_visibility,
            chatColors: s.chat_colors,
            difficulty: s.difficulty,
            showCape: s.show_cape,
        });
        self.settings = s.clone();
    }

    /// `InventoryMenuConfirmPacket(window, id, true)`: the answer to a refused click.
    /// `MCRS|Ragdoll` to the server (RAGDOLL V2): collapse or get up. Only to a server that announced `ragdoll-physics`.
    pub fn send_ragdoll(&mut self, m: mc_net::ragdoll_channel::Up) {
        if self.ragdoll_physics {
            let data = mc_net::ragdoll_channel::encode_up(m);
            self.send(&CustomPayload { channel: JString::from(mc_net::ragdoll_channel::CHANNEL), size: data.len() as i32, data: Some(data) });
        }
    }

    pub fn send_confirm(&mut self, window: i32, id: i16) {
        self.send(&InventoryMenuConfirm { menuId: window, interactionId: id, accepted: true });
    }

    /// `PlayerInteractEntityPacket(player, target, action)`: 0 interact, 1 attack.
    pub fn send_interact_entity(&mut self, target: i32, action: i32) {
        let player = self.login.as_ref().map_or(0, |l| l.entity_id);
        self.send(&PlayerInteractEntity { playerId: player, targetId: target, action });
    }

    /// `LocalClientPlayerEntity.tick` of a rider: the angles packet, then `PlayerInputPacket` (the sideways and forward speeds, jump, sneak).
    #[allow(clippy::too_many_arguments)]
    pub fn send_ride(&mut self, yaw: f32, pitch: f32, on_ground: bool, sideways: f32, forward: f32, jumping: bool, sneaking: bool) {
        self.send(&PlayerMoveAngles { x: 0.0, minY: 0.0, z: 0.0, y: 0.0, yaw, pitch, onGround: on_ground, hasPos: false, hasAngles: true });
        self.send(&PlayerInput { sidewaysSpeed: sideways, forwardSpeed: forward, jumping, sneaking });
        self.sent.yaw = yaw;
        self.sent.pitch = pitch;
    }

    pub fn send_slot(&mut self, slot: i32) {
        self.send(&SelectSlot { slot });
    }

    pub fn send_swing(&mut self) {
        let id = self.login.as_ref().map_or(0, |l| l.entity_id);
        self.send(&EntityAnimation { id, action: 1 });
    }

    /// `ClientStatusPacket(1)`: the respawn button.
    pub fn send_respawn(&mut self) {
        self.send(&ClientStatus { status: 1 });
    }

    /// Leaves as `Minecraft.stopWorld` / `ClientNetworkHandler.disconnect` does: the quit packet, then the socket closes.
    pub fn disconnect(&mut self) {
        if self.phase != Phase::Closed {
            eprintln!("[net] leaving: Quitting");
            // ClientWorld.disconnect: `new DisconnectPacket("Quitting")`
            self.conn.send(&Disconnect { reason: JString::from("Quitting") });
            self.conn.finish();
            self.phase = Phase::Closed;
            // (ATM-2: the world's atmosphere goes with it)
            crate::atmos_client::set_packs(&[]);
        }
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.disconnect();
    }
}

/// `NoteBlock.doEvent(type, pitch)` adds its note whatever the instrument (`type` 0 harp, 1 bass drum, 2 snare, 3 clicks, 4 bass guitar):
/// at the block's top, the pitch / 24 as the x velocity. The game's handler of the block action makes the harp's alone (and reports the
/// blocks it knows nothing of), so this is the particle of the other four.
fn other_instrument_note(p: &mc_net::packets_gen::BlockEvent) -> Option<Event> {
    (p.block == 25 && p.r#type != 0).then(|| Event::Particle { name: "note".into(), x: p.x as f64 + 0.5, y: p.y as f64 + 1.2, z: p.z as f64 + 0.5, vx: p.data as f64 / 24.0, vy: 0.0, vz: 0.0 })
}

/// `handleEntityVelocity` of the local player's entity: `lerpVelocity(velocityX / 8000.0, ...)`.
pub(crate) fn own_velocity_event(p: &EntityVelocity) -> Event {
    Event::OwnVelocity(p.velocityX as f64 / 8000.0, p.velocityY as f64 / 8000.0, p.velocityZ as f64 / 8000.0)
}

/// `handleExplosion`: `Explosion.damageBlocks(true)` over the packet's list (no ray is cast here: the cells are the server's), then
/// the player's own velocity change (left to the game). The packet's `read` already added the blast's cell to each offset: the list
/// is absolute (a second addition carved a copy of the crater, displaced by the blast's cell, wherever the client had blocks).
pub(crate) fn explosion_event(p: &mc_net::packets::Explosion, world: &mut World) -> Event {
    let mut blocks = Vec::new();
    for b in p.damagedBlocks.iter().flatten() {
        let at = (b.x, b.y, b.z);
        chunks::set_block(world, at.0, at.1, at.2, 0, 0);
        blocks.push(at);
    }
    Event::Explosion { x: p.x, y: p.y, z: p.z, power: p.power, blocks, velocity: (p.playerVelocityX, p.playerVelocityY, p.playerVelocityZ) }
}

/// `SoundEventPacket.getPitch`: the pitch byte the server wrote as `(int)(pitch * 63.0F)`, read back as `pitch / 63.0F`.
fn named_sound_pitch(byte: i32) -> f32 {
    byte as f32 / 63.0f32
}

#[cfg(test)]
mod block_entity_tests;
#[cfg(test)]
mod chunk_decode_tests;
#[cfg(test)]
mod net_decode_tests;
#[cfg(test)]
mod client_mob_tests;
#[cfg(test)]
mod sp_chicken_tests;
#[cfg(test)]
mod unknown_marker_tests;
#[cfg(test)]
mod name_tag_tests;
#[cfg(test)]
mod remote_player_tests;
#[cfg(test)]
mod data_audit_tests;

#[cfg(test)]
mod client_sound_tests;
#[cfg(test)]
mod client_particle_tests;
#[cfg(test)]
mod predict_tests;

/// The log keeps at most this many notes; past it the oldest half is dropped (a buggy or newer server must not grow it for hours).
const NOTE_LOG_MAX: usize = 4096;
/// Notes of one prefix that reach stderr.
const NOTE_STDERR_PER_PREFIX: u32 = 64;

/// One note: to stderr for the first [`NOTE_STDERR_PER_PREFIX`] of its prefix, and into the capped log.
fn push_note(log: &mut Vec<String>, counts: &mut BTreeMap<String, u32>, s: String) {
    let prefix = s.split(':').next().unwrap_or("");
    // (more than 1024 distinct prefixes share one counter: the map stays small whatever the server sends)
    let key = if counts.contains_key(prefix) || counts.len() < 1024 { prefix } else { "" };
    let n = counts.entry(key.to_string()).or_insert(0);
    if *n < NOTE_STDERR_PER_PREFIX {
        eprintln!("[net] {s}");
    }
    *n = n.saturating_add(1);
    if log.len() >= NOTE_LOG_MAX {
        log.drain(..NOTE_LOG_MAX / 2);
    }
    log.push(s);
}

#[cfg(test)]
mod tests {
    use super::*;

    mod biome_tests;
    mod dust_tests;
    mod gen_tests;
    mod entity_table_bench;
    mod entity_table_tests;
    mod prec_tests;
    mod join_reset_tests;
    mod live_apply_tests;
    mod proto2_tests;

    #[test]
    fn the_note_log_is_capped_and_keeps_the_newest() {
        let (mut log, mut counts) = (Vec::new(), BTreeMap::new());
        for i in 0..10_000 {
            push_note(&mut log, &mut counts, format!("MCRS|Skin: bad {i}"));
        }
        assert!(log.len() <= 4096);
        assert_eq!(log.last().unwrap(), "MCRS|Skin: bad 9999");
        assert_eq!(counts["MCRS|Skin"], 10_000);
    }

    /// Packet 54 of a note block: the action for the game, and the note's particle for an instrument other than the harp - not for the harp
    /// (the game's own handler of the action makes that one) and not for another block.
    #[test]
    fn a_note_block_packet_of_the_bass_drum_makes_the_action_and_the_note() {
        use std::io::Write;
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let conn = conn::Connection::open("127.0.0.1", port).unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        let mut remote = Remote::new(conn, "127.0.0.1", port as i32, "tester", settings());
        remote.phase = Phase::Play;
        for (block, r#type) in [(25, 1), (25, 0), (54, 1)] {
            let mut out = mc_net::Out::new();
            mc_net::packets_gen::BlockEvent { x: 4, y: 70, z: -9, r#type, data: 12, block }.write(&mut out).unwrap();
            peer.write_all(&[54]).unwrap();
            peer.write_all(&out.buf).unwrap();
        }
        let mut world = World::new(true);
        let mut events = Vec::new();
        // (a deadline, not a count of 10 ms rounds: a loaded machine can starve this thread for seconds)
        let give_up = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while events.len() < 4 && std::time::Instant::now() < give_up {
            events.extend(remote.tick(&mut world));
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let actions = events.iter().filter(|e| matches!(e, Event::BlockAction { .. })).count();
        let notes: Vec<_> = events.iter().filter(|e| matches!(e, Event::Particle { .. })).collect();
        assert_eq!(actions, 3, "{events:?}");
        assert_eq!(notes.len(), 1, "one note: the bass drum's, {events:?}");
        assert!(matches!(notes[0], Event::Particle { name, x, vx, .. } if name == "note" && *x == 4.5 && *vx == 0.5), "{:?}", notes[0]);
    }

    /// Mixed versions never block a join (the 0.6.10 report): an `MCRS|Ench` Config of an older server (a key fewer, 0.6.9's 111 keys), of a
    /// newer one (a key more) is taken (missing keys keep their default, unknown ones are ignored) and acknowledged; one that does not parse is
    /// ignored with a log line and the client stays in the game as a vanilla one. The connection never closes over it.
    #[test]
    fn a_config_of_another_version_never_ends_the_connection() {
        use std::io::Write;
        use std::net::TcpListener;
        let full = mc_core::ench_ext::EnchConfig::default().to_text();
        let older: String = full.lines().filter(|l| !l.starts_with("anvil.rename-cost")).map(|l| format!("{l}\n")).collect();
        assert!(older.len() < full.len(), "the default text has the rename-cost key");
        let newer = format!("{full}anvil.some-future-key=3\n");
        let broken = "table.cost.min=not-a-number\n".to_string();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let conn = conn::Connection::open("127.0.0.1", port).unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        let mut remote = Remote::new(conn, "127.0.0.1", port as i32, "tester", settings());
        remote.phase = Phase::Play;
        for text in [&older, &newer, &broken] {
            let data = mc_net::ench_channel::encode_config(text).unwrap();
            let mut out = mc_net::Out::new();
            CustomPayload { channel: JString::from(mc_net::ench_channel::CHANNEL), size: data.len() as i32, data: Some(data) }.write(&mut out).unwrap();
            peer.write_all(&[250]).unwrap();
            peer.write_all(&out.buf).unwrap();
        }
        let mut world = World::new(true);
        let mut configs = Vec::new();
        let give_up = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while remote.log.iter().filter(|l| l.starts_with("MCRS|Ench")).count() < 3 && std::time::Instant::now() < give_up {
            for e in remote.tick(&mut world) {
                if let Event::EnchConfig { text } = e {
                    configs.push(text);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(configs, vec![older, newer], "the two readable Configs are taken, the broken one is not");
        assert!(remote.conn.closed.is_none(), "{:?}", remote.conn.closed);
        assert_eq!(remote.phase, Phase::Play);
    }

    /// Packet coverage audit: `GameOptions.save` -> `syncClientSettings` sends packet 204 with the options as they are now (the difficulty
    /// of a single-player world follows the options screen through it).
    #[test]
    fn the_client_settings_go_out_again_with_the_new_options() {
        use std::io::Read;
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let conn = conn::Connection::open("127.0.0.1", port).unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        let mut remote = Remote::new(conn, "127.0.0.1", port as i32, "tester", settings());
        remote.phase = Phase::Play;
        let mut s = settings();
        s.difficulty = 3;
        s.chat_visibility = 1;
        s.show_cape = false;
        remote.send_client_settings(&s);
        remote.flush();
        let mut want = vec![204u8, 0, 5];
        for c in "en_US".encode_utf16() {
            want.extend_from_slice(&c.to_be_bytes());
        }
        // viewDistance 3, chat visibility 1 | chat colors << 3, difficulty 3, no cape
        want.extend_from_slice(&[3, 1 | 8, 3, 0]);
        peer.set_read_timeout(Some(std::time::Duration::from_millis(100))).unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 256];
        let give_up = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !got.ends_with(&want) && std::time::Instant::now() < give_up {
            remote.flush();
            match peer.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => got.extend_from_slice(&buf[..n]),
                Err(_) => {}
            }
        }
        assert!(got.ends_with(&want), "{got:?}");
        assert_eq!(remote.settings.difficulty, 3);
    }

    /// Packet coverage audit: the status 17 of a rocket (packet 38) reaches the game with the explosions of the item's "Fireworks" tag; a
    /// rocket without a tag (or any other entity with status 17) has none.
    #[test]
    fn status_17_of_a_rocket_carries_the_explosions_of_its_item() {
        use mc_core::nbt::{Nbt, NbtCompound, NbtList, NamedCompound};
        use mc_net::packets::{SyncedEntry, SyncedValue};
        use std::io::Write;
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let conn = conn::Connection::open("127.0.0.1", port).unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        let mut remote = Remote::new(conn, "127.0.0.1", port as i32, "tester", settings());
        remote.phase = Phase::Play;
        let mut explosion = NbtCompound::new();
        explosion.put("Type", Nbt::Byte(1));
        explosion.put("Flicker", Nbt::Byte(1));
        let mut list = NbtList::default();
        list.elements = vec![Nbt::Compound(explosion)];
        let mut fireworks = NbtCompound::new();
        fireworks.put("Explosions", Nbt::List(list));
        let mut tag = NbtCompound::new();
        tag.put("Fireworks", Nbt::Compound(fireworks));
        let item = mc_net::NetItem { id: 401, size: 1, metadata: 0, nbt: Some(NamedCompound { name: mc_net::JString::from("tag"), compound: tag }) };
        assert!(remote.entities.add_object(5, 76, (8 * 32, 64 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
        remote.entities.data(5, &Some(vec![Some(SyncedEntry { type_: 5, id: 8, value: Some(SyncedValue::Item(Some(item))), dirty: true })]));
        assert!(remote.entities.add_object(6, 76, (8 * 32, 64 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
        for id in [5, 6] {
            let mut out = mc_net::Out::new();
            mc_net::packets_gen::EntityEvent { id, event: 17 }.write(&mut out).unwrap();
            peer.write_all(&[38]).unwrap();
            peer.write_all(&out.buf).unwrap();
        }
        let mut world = World::new(true);
        let mut events = Vec::new();
        let give_up = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while events.iter().filter(|e| matches!(e, Event::Firework { .. })).count() < 2 && std::time::Instant::now() < give_up {
            events.extend(remote.tick(&mut world));
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let fw: Vec<_> = events.iter().filter_map(|e| if let Event::Firework { explosions, .. } = e { Some(explosions.iter().map(|x| (x.ty, x.flicker)).collect::<Vec<_>>()) } else { None }).collect();
        assert_eq!(fw, vec![vec![(1, true)], vec![]], "{events:?}");
    }

    /// Packet coverage audit: `handlePlayerAbilities` takes the fly and the walk speed too (`setFlySpeed`, `setWalkSpeed`), not only the four flags.
    #[test]
    fn packet_202_carries_the_fly_and_walk_speeds_to_the_game() {
        use std::io::Write;
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let conn = conn::Connection::open("127.0.0.1", port).unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        let mut remote = Remote::new(conn, "127.0.0.1", port as i32, "tester", settings());
        remote.phase = Phase::Play;
        let mut out = mc_net::Out::new();
        PlayerAbilities { invulnerable: true, flying: false, allowFlying: true, creativeMode: true, flySpeed: 0.125, walkSpeed: 0.25 }.write(&mut out).unwrap();
        peer.write_all(&[202]).unwrap();
        peer.write_all(&out.buf).unwrap();
        let mut world = World::new(true);
        let mut events = Vec::new();
        let give_up = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while events.is_empty() && std::time::Instant::now() < give_up {
            events.extend(remote.tick(&mut world));
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            matches!(events.as_slice(), [Event::Abilities { invulnerable: true, flying: false, allow_flying: true, creative: true, fly_speed, walk_speed }] if *fly_speed == 0.125 && *walk_speed == 0.25),
            "{events:?}"
        );
    }

    /// Packet coverage audit: packet 71 (type 1) puts a lightning bolt into the client world's global entities, at the packet's place
    /// (1/32 blocks) with the packet's network id; another type makes nothing.
    #[test]
    fn packet_71_adds_a_lightning_bolt_to_the_client_world() {
        use std::io::Write;
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let conn = conn::Connection::open("127.0.0.1", port).unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        let mut remote = Remote::new(conn, "127.0.0.1", port as i32, "tester", settings());
        remote.phase = Phase::Play;
        for (id, r#type) in [(41, 1), (42, 2)] {
            let mut out = mc_net::Out::new();
            mc_net::packets_gen::AddGlobalEntity { id, x: 8 * 32 + 16, y: 64 * 32, z: -3 * 32, r#type }.write(&mut out).unwrap();
            peer.write_all(&[71]).unwrap();
            peer.write_all(&out.buf).unwrap();
        }
        let mut world = World::new(true);
        let give_up = std::time::Instant::now() + std::time::Duration::from_secs(60);
        // (the keep-alive after the packets is not one: the loop waits for the bolt, then ticks once more for the second packet)
        while world.global_entities.is_empty() && std::time::Instant::now() < give_up {
            remote.tick(&mut world);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        for _ in 0..20 {
            remote.tick(&mut world);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(world.global_entities.len(), 1, "type 2 makes nothing");
        let b = &world.global_entities[0];
        assert_eq!((b.base.network_id, b.base.x, b.base.y, b.base.z), (41, 8.5, 64.0, -3.0));
    }

    /// Q6: packet 133 is the game's event (the place and the action), and what the sign editor hands back goes out as packet 130 with the
    /// four lines.
    #[test]
    fn packet_133_opens_the_sign_editor_and_the_screen_answers_with_packet_130() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let conn = conn::Connection::open("127.0.0.1", port).unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        let mut remote = Remote::new(conn, "127.0.0.1", port as i32, "tester", settings());
        remote.phase = Phase::Play;
        let mut out = mc_net::Out::new();
        mc_net::packets_gen::OpenSignEditor { action: 0, x: -12, y: 64, z: 7 }.write(&mut out).unwrap();
        peer.write_all(&[133]).unwrap();
        peer.write_all(&out.buf).unwrap();
        let mut world = World::new(true);
        let mut events = Vec::new();
        let give_up = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while events.is_empty() && std::time::Instant::now() < give_up {
            events.extend(remote.tick(&mut world));
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(matches!(events.as_slice(), [Event::OpenSignEditor { action: 0, x: -12, y: 64, z: 7 }]), "{events:?}");
        let mut lines: [JString; 4] = std::array::from_fn(|_| JString::new());
        lines[0] = JString::from("Hi");
        lines[3] = JString::from("end");
        remote.send_menu_out(crate::player::NetOut::SignUpdate { x: -12, y: 64, z: 7, lines });
        remote.tick(&mut world);
        let mut want = vec![130u8];
        want.extend_from_slice(&(-12i32).to_be_bytes());
        want.extend_from_slice(&64i16.to_be_bytes());
        want.extend_from_slice(&7i32.to_be_bytes());
        for l in ["Hi", "", "", "end"] {
            let u: Vec<u16> = l.encode_utf16().collect();
            want.extend_from_slice(&(u.len() as i16).to_be_bytes());
            u.iter().for_each(|c| want.extend_from_slice(&c.to_be_bytes()));
        }
        // (what the peer gets after the handshake the connection sent first; read until the packet is in, not for a quiet 300 ms)
        peer.set_read_timeout(Some(std::time::Duration::from_millis(100))).unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 256];
        let give_up = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !got.ends_with(&want) && std::time::Instant::now() < give_up {
            remote.flush();
            match peer.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => got.extend_from_slice(&buf[..n]),
                Err(_) => {}
            }
        }
        assert!(got.ends_with(&want), "{got:?}");
    }

    #[test]
    fn the_notes_of_the_other_four_instruments_are_particles_of_the_packet() {
        let packet = |block: i32, r#type: i32| mc_net::packets_gen::BlockEvent { x: 4, y: 70, z: -9, r#type, data: 12, block };
        assert!(other_instrument_note(&packet(25, 0)).is_none(), "the harp's is the game's");
        assert!(other_instrument_note(&packet(54, 2)).is_none(), "a chest");
        for t in 1..=4 {
            match other_instrument_note(&packet(25, t)) {
                Some(Event::Particle { name, x, y, z, vx, vy, vz }) => {
                    assert_eq!((name.as_str(), x, y, z, vx, vy, vz), ("note", 4.5, 70.0 + 1.2, -8.5, 0.5, 0.0, 0.0), "instrument {t}");
                }
                other => panic!("instrument {t}: {other:?}"),
            }
        }
    }

    #[test]
    fn a_named_sound_pitch_is_read_as_a_63rd() {
        // the button press at 0.6 is written as 37 (0.6F * 63 = 37.8, truncated), the release at 0.5 as 31
        assert_eq!(named_sound_pitch(37), 37.0f32 / 63.0f32);
        assert_eq!(named_sound_pitch(31), 31.0f32 / 63.0f32);
        assert_eq!(named_sound_pitch(0), 0.0);
    }

    /// Packet 60 as the server writes it (offsets from the blast's cell) read back: the cells that go are the server's, and a
    /// stone block a cell-offset away from them stays (D204: the cell was added twice).
    #[test]
    fn an_explosion_packet_removes_the_cells_it_names() {
        use mc_core::chunk::Chunk;
        use mc_net::packets::Explosion;
        let mut w = World::new(true);
        let mut blocks = vec![0u8; 16 * 16 * 256];
        for bx in 0..16 {
            for bz in 0..16 {
                for y in 0..70 {
                    blocks[bx << 11 | bz << 7 | y] = 1;
                }
            }
        }
        for cx in 0..14 {
            for cz in 0..14 {
                w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
            }
        }
        // a blast at (50.5, 10.5, 50.5) that took the cell next to it and one 3 below
        let sent = Explosion {
            x: 50.5,
            y: 10.5,
            z: 50.5,
            power: 4.0,
            damagedBlocks: Some(vec![mc_net::packets::BlockPos { x: 51, y: 10, z: 50 }, mc_net::packets::BlockPos { x: 49, y: 7, z: 53 }]),
            playerVelocityX: 0.25,
            playerVelocityY: -0.5,
            playerVelocityZ: 1.0,
        };
        let mut out = mc_net::Out::new();
        sent.write(&mut out).unwrap();
        let mut got = Explosion::default();
        got.read(&mut mc_net::In::new(&out.buf)).unwrap();
        let ev = explosion_event(&got, &mut w);
        assert_eq!((w.get_block(51, 10, 50), w.get_block(49, 7, 53)), (0, 0), "the named cells are gone");
        // (the copies a second addition of the blast's cell (50, 10, 50) made, and the blast's own cell)
        assert_eq!((w.get_block(101, 20, 100), w.get_block(99, 17, 103), w.get_block(50, 10, 50)), (1, 1, 1));
        match ev {
            Event::Explosion { blocks, velocity, .. } => {
                assert_eq!(blocks, vec![(51, 10, 50), (49, 7, 53)]);
                assert_eq!(velocity, (0.25, -0.5, 1.0));
            }
            _ => panic!("an explosion event"),
        }
    }

    /// `TradeOffers.serialize` of the server read back by `TradeOffers.deserialize`: the window id, the payments and result, the second
    /// payment when there is one, and a used-up offer.
    #[test]
    fn trade_offers_read_back() {
        let mut out = mc_net::Out::new();
        out.int(7);
        out.byte(2);
        let item = |id, n| Some(entities::net_item(&ItemStack::new(id, n, 0)));
        out.item(&item(4, 8)).unwrap();
        out.item(&item(388, 1)).unwrap();
        out.boolean(false);
        out.boolean(false);
        out.item(&item(280, 2)).unwrap();
        out.item(&item(264, 1)).unwrap();
        out.boolean(true);
        out.item(&item(263, 1)).unwrap();
        out.boolean(true);
        let (window, offers) = parse_offers(&mut mc_net::In::new(&out.buf)).unwrap();
        assert_eq!(window, 7);
        assert_eq!(offers.len(), 2);
        assert_eq!((offers[0].primary.id, offers[0].primary.size, offers[0].result.id, offers[0].secondary.is_none(), offers[0].is_disabled()), (4, 8, 388, true, false));
        assert_eq!((offers[1].secondary.as_ref().map(|s| s.id), offers[1].is_disabled()), (Some(263), true));
    }

    // ---- the integrated server's local connection (`Remote::local`, `Connection::memory`)

    fn settings() -> Settings {
        Settings { language: "en_US".into(), view_distance: 3, chat_visibility: 0, chat_colors: true, difficulty: 2, show_cape: true, skin: None }
    }

    /// The clock seed of the test worlds: the player's spawn search (its Random is the clock's in a live world) picks a spot within 5 blocks of
    /// the spawn, and a spot in a tree's canopy makes the scripted falls of the hurt tests a wall. Pinned, the spot is the same in every run.
    const CLIENT_TEST_CLOCK_SEED: i64 = 4242;

    fn host_config(dir: &std::path::Path) -> mc_server::host::HostConfig {
        mc_server::host::HostConfig {
            clock_seed: Some(CLIENT_TEST_CLOCK_SEED),
            dir: dir.join("world"),
            world_name: "local".into(),
            seed: 4242,
            level_type: "default".into(),
            generate_structures: true,
            generator_settings: String::new(),
            game_mode: 0,
            difficulty: 2,
            monsters: false,
            spawn_animals: false,
            pvp: true,
            view_distance: 3,
            simulation_distance: mc_core::world::VANILLA_SIMULATION_DISTANCE,
            monster_spawn_block_light_limit: mc_core::world::VANILLA_MONSTER_SPAWN_BLOCK_LIGHT_LIMIT,
            mob_caps: mc_core::world::MobCaps::VANILLA,
            server_relight: false,
            modern_trapdoors: false,
            craft_shift_grid: true,
            sort_assist: true,
            backports: mc_backports::Backports::none(),
            enderman_griefing: true,
            tick_limit_to_view: true,
            drop_unloaded_ticks: false,
            snow_golem_damage: 0,
            mob_perf: mc_core::world::MobPerf::OFF,
            deep_rules: mc_core::world::DeepRules::OFF,
            announce_achievements: false,
            world_stamp: false,
            stats_survival_only: false,
            entity_net_smooth: false,
            fix_traveller_position: false,
            dry_nether_end: false,
            announce_sleep: false,
            spectator_mode: false,
            ragdoll_physics: false,
            ragdoll_mob_death_odds: 0,
            modern_commands: false,
            enchanting_rework: None,
            mob_difficulty: None,
            breakable_bedrock: None,
            villagers: None,
            worldgen: None,
            worldgen_bounds: None,
            content_packs: false,
            max_players: 8,
            spawn_protection: 0,
            allow_flight: true,
            spawn_npcs: true,
            allow_nether: true,
            hardcore: false,
            files: dir.to_path_buf(),
        }
    }

    /// The client's side of `Minecraft.startGame` on the memory transport: the server thread opens the world (the stage shows meanwhile),
    /// the client connects once it is ready (no handshake, no key exchange: the phase starts at the login), the login packet arrives, the
    /// world's chunks and the first position packet follow, a chat line makes the round trip, and the quit packet ends the connection
    /// and stops the server (the owner logging out), which saves the player as the thread ends.
    #[test]
    fn a_local_connection_logs_in_plays_and_leaves() {
        use std::time::{Duration, Instant};
        let tmp = tempfile::tempdir().unwrap();
        let handle = mc_server::integrated::IntegratedServer::spawn(mc_server::integrated::IntegratedConfig::new(host_config(tmp.path()), "McLocal"));
        let pipe = handle.pipe.clone();
        let give_up = Instant::now() + Duration::from_secs(180);
        let mut staged = false;
        while !pipe.is_ready() {
            assert!(Instant::now() < give_up, "the server never became ready (error {:?})", pipe.error());
            staged |= pipe.loading_stage().as_deref() == Some("menu.loadingLevel");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(staged, "the loading stage was shown while the world opened");
        let mut remote = Remote::local(pipe.clone(), "McLocal", settings());
        let info = loop {
            assert!(Instant::now() < give_up, "no login packet (error {:?})", pipe.error());
            match remote.pump_login() {
                Ok(Some(info)) => break info,
                Ok(None) => std::thread::sleep(Duration::from_millis(5)),
                Err(f) => panic!("the login failed: {f:?}"),
            }
        };
        assert_eq!((info.dimension, info.game_mode, info.difficulty, info.max_players), (0, 0, 2, 8));
        assert!(remote.log.iter().any(|l| l.starts_with("logged in:")), "the login was noted: {:?}", remote.log);
        // the position packet and the chunks, then a chat line that comes back as the server's `chat.type.text`
        let mut world = live_client_world();
        let (mut chat, mut position) = (false, false);
        remote.send_chat("hello through the pipe");
        while !(position && chat) {
            assert!(Instant::now() < give_up, "position {position} chunks {} chat {chat}: {:?}", remote.chunks_loaded, remote.log);
            for e in remote.tick(&mut world) {
                match e {
                    Event::Chat(m) => chat |= m.contains("hello through the pipe"),
                    Event::Teleport { .. } => position = true,
                    Event::Disconnected(f) => panic!("disconnected: {f:?}"),
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(remote.chunks_loaded > 0, "chunks came through the pipe");
        // (the counters of the log: what really crossed, not a wrapped difference)
        assert!((1..1 << 20).contains(&remote.bytes_sent()) && (1..1 << 24).contains(&remote.bytes_received()), "{} / {}", remote.bytes_sent(), remote.bytes_received());
        // Save and Quit: the quit packet (the owner's logout stops the server), then the thread is joined
        remote.disconnect();
        assert!(remote.closed());
        // (no `request_stop` from here: the owner's logout stops the server by itself, as the quit packet is handled)
        while !pipe.stop_requested() {
            assert!(Instant::now() < give_up, "the quit packet did not stop the server");
            std::thread::sleep(Duration::from_millis(5));
        }
        handle.join().expect("the server thread ends cleanly");
        assert!(tmp.path().join("world").join("players").join("McLocal.dat").exists(), "the player was saved as the server stopped");
    }

    /// The backports the integrated server runs reach the mesher's process-wide switch (`render::set` on the `MCRS|Ext` announcement).
    #[test]
    fn a_local_connection_announces_the_backports_to_the_mesher() {
        use std::time::{Duration, Instant};
        let tmp = tempfile::tempdir().unwrap();
        let mut cfg = host_config(tmp.path());
        cfg.backports = mc_backports::Backports::all();
        let handle = mc_server::integrated::IntegratedServer::spawn(mc_server::integrated::IntegratedConfig::new(cfg, "McLocal"));
        let pipe = handle.pipe.clone();
        let give_up = Instant::now() + Duration::from_secs(180);
        while !pipe.is_ready() {
            assert!(Instant::now() < give_up, "the server never became ready (error {:?})", pipe.error());
            std::thread::sleep(Duration::from_millis(2));
        }
        let mut remote = Remote::local(pipe.clone(), "McLocal", settings());
        loop {
            assert!(Instant::now() < give_up, "no login packet (error {:?})", pipe.error());
            match remote.pump_login() {
                Ok(Some(_)) => break,
                Ok(None) => std::thread::sleep(Duration::from_millis(5)),
                Err(f) => panic!("the login failed: {f:?}"),
            }
        }
        let mut world = live_client_world();
        while !remote.backports.is(mc_backports::Feature::WitherRose) {
            assert!(Instant::now() < give_up, "no announcement (bits {:#x}): {:?}", remote.backports.bits(), remote.log);
            remote.tick(&mut world);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(mc_core::bp_ext::render::current().is(mc_backports::Feature::WitherRose), "the mesher's switch (bits {:#x})", mc_core::bp_ext::render::current().bits());
        remote.disconnect();
        handle.join().expect("the server thread ends cleanly");
    }

    /// K1: the skins of two Rust players cross a published game. The owner (memory pipe) uploads at its login; the guest (socket) joins
    /// later and is sent the owner's skin when it registers; the owner then receives the guest's. A vanilla-like guest (it never sends
    /// `REGISTER`) gets nothing, and what it uploads is dropped.
    #[test]
    fn a_published_game_relays_the_skins_to_the_rust_clients_that_registered() {
        use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};
        use std::time::{Duration, Instant};
        let sheet = |first: u8| {
            let mut s = vec![7u8; mc_net::skin_channel::SHEET_BYTES];
            s[0] = first;
            s
        };
        let with_skin = |first: u8| Settings { skin: Some(sheet(first)), ..settings() };
        let tmp = tempfile::tempdir().unwrap();
        let pipe = MemoryPipe::new();
        let mut cfg = IntegratedConfig::new(host_config(tmp.path()), "McOwner");
        cfg.lan_net = Some(mc_server::lan::LanNet { host: Some(std::net::Ipv4Addr::LOCALHOST) });
        let mut server = IntegratedServer::open(cfg, pipe.clone()).expect("the world opens");
        server.step();
        let mut owner = Remote::local(pipe.clone(), "McOwner", with_skin(11));
        let give_up = Instant::now() + Duration::from_secs(120);
        loop {
            server.step();
            match owner.pump_login() {
                Ok(Some(_)) => break,
                Ok(None) => assert!(Instant::now() < give_up, "no login for the owner"),
                Err(f) => panic!("the login failed: {f:?}"),
            }
        }
        // the owner's REGISTER and upload are handled in this tick
        server.step();
        server.step();
        pipe.publish(1, false);
        server.step();
        let port: u16 = pipe.take_publish_result().expect("answered").expect("a port").parse().expect("a number");
        let login = |name: &str, settings: Settings, vanilla: bool, server: &mut IntegratedServer| {
            let conn = Remote::open("127.0.0.1", port).expect("the LAN game takes connections");
            let mut guest = Remote::new(conn, "127.0.0.1", port as i32, name, settings);
            guest.vanilla = vanilla;
            loop {
                server.step();
                match guest.pump_login() {
                    Ok(Some(_)) => return guest,
                    Ok(None) => {
                        assert!(Instant::now() < give_up, "no login for {name}: {:?}", guest.log);
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(f) => panic!("{name}'s login failed: {f:?}"),
                }
            }
        };
        let mut guest = login("McGuest", with_skin(22), false, &mut server);
        let mut vanilla = login("McVanilla", with_skin(33), true, &mut server);
        let (mut world_o, mut world_g, mut world_v) = (live_client_world(), live_client_world(), live_client_world());
        let (mut owner_got, mut guest_got, mut vanilla_got) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..60 {
            server.step();
            for (remote, world, got) in [(&mut owner, &mut world_o, &mut owner_got), (&mut guest, &mut world_g, &mut guest_got), (&mut vanilla, &mut world_v, &mut vanilla_got)] {
                for e in remote.tick(world) {
                    if let Event::Skin { name, rgba } = e {
                        got.push((name, rgba[0], rgba.len()));
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let len = mc_net::skin_channel::SHEET_BYTES;
        assert_eq!(guest_got, vec![("McOwner".to_string(), 11, len)], "the late joiner got the owner's skin, and not its own");
        assert_eq!(owner_got, vec![("McGuest".to_string(), 22, len)], "the owner got the guest's skin; the vanilla-like guest's was dropped");
        assert!(vanilla_got.is_empty(), "a client that never registered gets no skin: {vanilla_got:?}");
        assert!(server.host.server.net().players.iter().find(|p| p.name == "McVanilla").is_some_and(|p| p.skin.is_none() && !p.skin_channel));
        guest.disconnect();
        vanilla.disconnect();
        owner.disconnect();
        server.step();
        server.step();
        server.shutdown();
    }

    /// Save and Quit behind the game menu: the client's end is paused (`LocalConnection.setPaused`), then it leaves. The quit ends the pause
    /// (`LocalConnection.stop()`: a closed connection never pauses the server), so the server handles the quit packet - it would never
    /// tick again otherwise - and stops; it did not save for a pause that never began.
    #[test]
    fn leaving_a_paused_game_does_not_leave_the_server_paused() {
        use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};
        let tmp = tempfile::tempdir().unwrap();
        let pipe = MemoryPipe::new();
        let mut server = IntegratedServer::open(IntegratedConfig::new(host_config(tmp.path()), "McLocal"), pipe.clone()).expect("the world opens");
        server.step();
        let mut remote = Remote::local(pipe.clone(), "McLocal", settings());
        let mut steps = 0;
        loop {
            server.step();
            steps += 1;
            match remote.pump_login() {
                Ok(Some(_)) => break,
                Ok(None) => assert!(steps < 20, "no login after {steps} ticks"),
                Err(f) => panic!("the login failed: {f:?}"),
            }
        }
        pipe.set_paused(true);
        remote.disconnect();
        server.step();
        server.step();
        assert_eq!(server.pause_saves, 0, "a client that left does not pause the server");
        assert!(pipe.stop_requested(), "the owner's quit packet was handled and stopped the server");
    }

    /// `MCRS|Ench` (ENCH-4): the Rust client lists the channel in its REGISTER, the integrated server (rework on) answers with the Config,
    /// the client reports it and acknowledges it only when `ench_ack` is set (its table screen has the lapis layout from ENCH-6 on); with
    /// the rework off the server sends nothing and the player stays unregistered.
    #[test]
    fn the_rework_config_is_sent_to_a_registered_client_and_acked_only_when_the_client_has_the_layout() {
        use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};
        let text = mc_core::ench_ext::EnchConfig::default().to_text();
        for (on, ack) in [(true, false), (true, true), (false, true)] {
            let tmp = tempfile::tempdir().unwrap();
            let pipe = MemoryPipe::new();
            let mut host = host_config(tmp.path());
            host.enchanting_rework = on.then(|| std::sync::Arc::new(mc_core::ench_ext::EnchConfig::default()));
            let mut server = IntegratedServer::open(IntegratedConfig::new(host, "McLocal"), pipe.clone()).expect("the world opens");
            server.step();
            let mut remote = Remote::local(pipe.clone(), "McLocal", settings());
            remote.ench_ack = ack;
            let mut steps = 0;
            loop {
                server.step();
                steps += 1;
                match remote.pump_login() {
                    Ok(Some(_)) => break,
                    Ok(None) => assert!(steps < 20, "no login after {steps} ticks"),
                    Err(f) => panic!("the login failed: {f:?}"),
                }
            }
            let mut world = live_client_world();
            let mut got = Vec::new();
            for _ in 0..20 {
                server.step();
                for e in remote.tick(&mut world) {
                    if let Event::EnchConfig { text } = e {
                        got.push(text);
                    }
                }
            }
            let p = &server.host.server.net().players[0];
            assert_eq!(got, if on { vec![text.clone()] } else { vec![] }, "rework {on}");
            assert_eq!((p.ench_registered, p.ench_capable), (on, on && ack), "rework {on}, ack {ack}");
            remote.disconnect();
            server.step();
            server.step();
            server.shutdown();
        }
    }

    /// `MCRS|Ext` (extension `modern-trapdoors`): the client's world predicts the modern placement only when the server announces the switch
    /// in answer to its REGISTER. A server with the switch off says nothing, and a vanilla-like client never registers: both predict vanilla.
    #[test]
    fn the_client_predicts_modern_trapdoors_only_when_the_server_announces_them() {
        use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};
        for (server_on, vanilla, want) in [(true, false, true), (false, false, false), (true, true, false)] {
            let tmp = tempfile::tempdir().unwrap();
            let pipe = MemoryPipe::new();
            let mut host = host_config(tmp.path());
            host.modern_trapdoors = server_on;
            let mut server = IntegratedServer::open(IntegratedConfig::new(host, "McLocal"), pipe.clone()).expect("the world opens");
            server.step();
            let mut remote = Remote::local(pipe.clone(), "McLocal", settings());
            remote.vanilla = vanilla;
            let mut steps = 0;
            loop {
                server.step();
                steps += 1;
                match remote.pump_login() {
                    Ok(Some(_)) => break,
                    Ok(None) => assert!(steps < 20, "no login after {steps} ticks"),
                    Err(f) => panic!("the login failed: {f:?}"),
                }
            }
            let mut world = live_client_world();
            assert!(!world.modern_trapdoors, "before the announcement the prediction is vanilla");
            for _ in 0..20 {
                server.step();
                remote.tick(&mut world);
            }
            assert_eq!((world.modern_trapdoors, remote.modern_trapdoors), (want, want), "server {server_on}, vanilla client {vanilla}");
            remote.disconnect();
            server.step();
            server.step();
            server.shutdown();
        }
    }

    /// The Sonar and Illumination switches of a network join (extension switch audit 1115): a join drops what an earlier single-player world set, and
    /// `MCRS|Ext`'s bits are the only thing that raises them again, each on its own.
    #[test]
    fn a_join_clears_the_sonar_and_illumination_and_the_announcement_sets_them() {
        use mc_net::ext_channel as ch;
        use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};
        let tmp = tempfile::tempdir().unwrap();
        let pipe = MemoryPipe::new();
        let mut server = IntegratedServer::open(IntegratedConfig::new(host_config(tmp.path()), "McLocal"), pipe.clone()).expect("the world opens");
        server.step();
        let mut remote = Remote::local(pipe.clone(), "McLocal", settings());
        let mut world = live_client_world();
        for (bits, sonar, illum) in [(ch::FLAG_SONAR, true, false), (ch::FLAG_ILLUMINATION, false, true), (0, false, false), (ch::FLAG_SONAR | ch::FLAG_ILLUMINATION, true, true)] {
            forget_local_world_flags();
            assert!(!mc_core::sonar::active() && !mc_core::illum::active(), "a join starts without both");
            remote.ext_message(Some(&ch::encode(bits)), &mut world);
            assert_eq!((mc_core::sonar::active(), mc_core::illum::active()), (sonar, illum), "bits {bits}");
        }
        forget_local_world_flags();
        remote.disconnect();
        server.step();
        server.step();
        server.shutdown();
    }

    /// The announcement's mounts-used bit (a world that has had a floor button) sets the client world's flag and the mesher's, with no
    /// backport bit on; an announcement without it clears them again.
    #[test]
    fn the_announcement_carries_whether_the_world_has_floor_buttons() {
        use mc_net::ext_channel as ch;
        use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};
        let tmp = tempfile::tempdir().unwrap();
        let pipe = MemoryPipe::new();
        let mut server = IntegratedServer::open(IntegratedConfig::new(host_config(tmp.path()), "McLocal"), pipe.clone()).expect("the world opens");
        server.step();
        let mut remote = Remote::local(pipe.clone(), "McLocal", settings());
        let mut world = live_client_world();
        let bits = mc_backports::with_mounts_used(0, true);
        remote.ext_message(Some(&ch::announcement(0, bits).expect("sent")), &mut world);
        assert!(world.bp_mounts_used && !remote.backports.is(mc_backports::Feature::FloorButtons));
        assert!(mc_core::bp_ext::render::floor_buttons_kept());
        remote.ext_message(Some(&ch::encode_v2(0, 1 << 5)), &mut world);
        assert!(!world.bp_mounts_used && !mc_core::bp_ext::render::floor_buttons_kept());
        remote.disconnect();
        server.step();
        server.step();
        server.shutdown();
    }

    /// "Open to LAN" (`IntegratedServer.publish`): the listener on a free port (the loopback here), a second player joining it through the
    /// ordinary handshake and key exchange, in the game mode the screen chose and without cheats; chat goes both ways through the connection
    /// phase of the tick (the pipe's owner and the socket's guest are in one game); the guest leaving does not stop the server, the owner
    /// leaving does.
    #[test]
    fn a_published_game_takes_a_second_player_over_the_network() {
        use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};
        use std::time::{Duration, Instant};
        let tmp = tempfile::tempdir().unwrap();
        let pipe = MemoryPipe::new();
        let mut cfg = IntegratedConfig::new(host_config(tmp.path()), "McOwner");
        cfg.lan_net = Some(mc_server::lan::LanNet { host: Some(std::net::Ipv4Addr::LOCALHOST) });
        let mut server = IntegratedServer::open(cfg, pipe.clone()).expect("the world opens");
        server.step();
        let mut owner = Remote::local(pipe.clone(), "McOwner", settings());
        let give_up = Instant::now() + Duration::from_secs(120);
        loop {
            server.step();
            match owner.pump_login() {
                Ok(Some(_)) => break,
                Ok(None) => assert!(Instant::now() < give_up, "no login for the owner"),
                Err(f) => panic!("the login failed: {f:?}"),
            }
        }
        // the Open to LAN screen's click: creative for the others, cheats off
        assert!(!pipe.is_published());
        pipe.publish(1, false);
        server.step();
        let port: u16 = pipe.take_publish_result().expect("answered at the next pass").expect("a port").parse().expect("a number");
        assert!(pipe.is_published() && port > 0);
        let conn = Remote::open("127.0.0.1", port).expect("the LAN game takes connections");
        let mut guest = Remote::new(conn, "127.0.0.1", port as i32, "McGuest", settings());
        let info = loop {
            server.step();
            match guest.pump_login() {
                Ok(Some(info)) => break info,
                Ok(None) => {
                    assert!(Instant::now() < give_up, "no login for the guest: {:?}", guest.log);
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(f) => panic!("the guest's login failed: {f:?}"),
            }
        };
        assert_eq!(info.game_mode, 1, "the players who join get the game mode of the screen");
        assert!(!server.host.server.net().is_op("McGuest"), "and no cheats");
        assert_eq!(server.host.server.net().players.len(), 2);
        guest.send_chat("hello from the lan");
        owner.send_chat("hello from the owner");
        let (mut world_o, mut world_g) = (World::new(true), World::new(true));
        // (the client worlds of a login: a block read from a chunk that has not arrived is air - `EmptyChunk`)
        for w in [&mut world_o, &mut world_g] {
            w.empty_for_missing = true;
            w.is_multiplayer = true;
        }
        let (mut owner_heard, mut guest_heard) = (false, false);
        while !(owner_heard && guest_heard) {
            assert!(Instant::now() < give_up, "owner heard {owner_heard} guest heard {guest_heard}");
            server.step();
            for e in owner.tick(&mut world_o) {
                if let Event::Chat(m) = e {
                    owner_heard |= m.contains("hello from the lan");
                }
            }
            for e in guest.tick(&mut world_g) {
                if let Event::Chat(m) = e {
                    guest_heard |= m.contains("hello from the owner");
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        // the guest leaves (the socket's 255): the game goes on
        guest.disconnect();
        for _ in 0..10 {
            server.step();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(!pipe.stop_requested(), "a guest leaving does not stop the server");
        assert_eq!(server.host.server.net().players.len(), 1, "the guest is gone");
        // the owner leaves: the server stops, the listener closes
        owner.disconnect();
        server.step();
        server.step();
        assert!(pipe.stop_requested(), "the owner's logout stops the server");
        server.shutdown();
        assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err(), "the listener closed with the server");
    }

    /// Packets 41, 42, 44 and 40 of the player's own entity reach the game as events: an effect from `/effect` arrives with its
    /// amplifier and duration, the movement speed attribute with the speed modifier, the removal with the attribute packet that
    /// takes the modifier away again.
    #[test]
    fn the_effect_packets_of_the_own_player_become_events() {
        use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};
        let tmp = tempfile::tempdir().unwrap();
        let pipe = MemoryPipe::new();
        let mut server = IntegratedServer::open(IntegratedConfig::new(host_config(tmp.path()), "McLocal"), pipe.clone()).expect("the world opens");
        server.step();
        let mut remote = Remote::local(pipe.clone(), "McLocal", settings());
        let mut steps = 0;
        loop {
            server.step();
            steps += 1;
            match remote.pump_login() {
                Ok(Some(_)) => break,
                Ok(None) => assert!(steps < 20, "no login after {steps} ticks"),
                Err(f) => panic!("the login failed: {f:?}"),
            }
        }
        server.host.server.net().cheats = true;
        let mut world = live_client_world();
        let mut events = Vec::new();
        // (the server's player ticks with the client's movement packets: the client stands where the server put it)
        let mut at = None;
        let mut run = |remote: &mut Remote, server: &mut IntegratedServer, events: &mut Vec<Event>| {
            for _ in 0..10 {
                if let Some((x, eye_y, feet_y, z, yaw, pitch)) = at {
                    remote.send_movement(x, feet_y, eye_y, z, yaw, pitch, true, false, false);
                }
                server.step();
                for e in remote.tick(&mut world) {
                    if let Event::Teleport { x, eye_y, feet_y, z, yaw, pitch } = e {
                        at = Some((x, eye_y, feet_y, z, yaw, pitch));
                    }
                    events.push(e);
                }
            }
        };
        run(&mut remote, &mut server, &mut events);
        events.clear();
        remote.send_chat("/effect McLocal 1 100 1");
        run(&mut remote, &mut server, &mut events);
        assert!(events.iter().any(|e| matches!(e, Event::SelfEffect { effect: 1, amplifier: 1, duration: 2000 })), "the effect: {}", events.len());
        let speed = events.iter().find_map(|e| match e {
            Event::SelfAttributes(a) => a.iter().find(|x| x.0 == "generic.movementSpeed").cloned(),
            _ => None,
        });
        let (_, _, mods) = speed.expect("the movement speed attribute is sent with the effect");
        assert!(mods.iter().any(|m| m.1 == 2 && (m.0 - 0.2f32 as f64 * 2.0).abs() < 1e-9), "{mods:?}");
        assert!(events.iter().any(|e| matches!(e, Event::SelfPotionData { color: Some(c), .. } if (*c >> 16 & 0xFF).abs_diff(0x7C) <= 1 && (*c >> 8 & 0xFF).abs_diff(0xAF) <= 1)), "the synced colour of Speed: {:?}", events.iter().filter(|e| matches!(e, Event::SelfPotionData { .. } | Event::SelfEffect { .. })).collect::<Vec<_>>());
        events.clear();
        remote.send_chat("/effect McLocal 1 0");
        run(&mut remote, &mut server, &mut events);
        assert!(events.iter().any(|e| matches!(e, Event::SelfEffectRemoved(1))), "the removal");
        let speed = events.iter().find_map(|e| match e {
            Event::SelfAttributes(a) => a.iter().find(|x| x.0 == "generic.movementSpeed").cloned(),
            _ => None,
        });
        assert!(speed.expect("the attribute again").2.is_empty(), "the modifier is gone");
        // the invisibility effect: `setInvisible` is bit 5 of the own entity's synced data 0 (packet 40), the flag the client's
        // own body reads (the first person arm, the F5 model); it comes on with the effect and goes off with its removal
        events.clear();
        remote.send_chat("/effect McLocal 14 100 1");
        run(&mut remote, &mut server, &mut events);
        assert!(events.iter().any(|e| matches!(e, Event::SelfInvisible(true))), "the invisibility of the own player: {:?}", events.iter().filter(|e| matches!(e, Event::SelfInvisible(_))).count());
        events.clear();
        remote.send_chat("/effect McLocal 14 0");
        run(&mut remote, &mut server, &mut events);
        assert!(events.iter().any(|e| matches!(e, Event::SelfInvisible(false))), "the invisibility goes with its removal");
    }

    /// P7-7 (reopened): the own player's health reaches the game by packet 8 and by the synced data 6 of packet 40 (in the server's
    /// order). Walking the events as `damageTo` would (`getHealth()` is the last value of either): a poison's damage is a loss packet 8
    /// sees, and the regeneration after it (a healed player, 30 seconds) never is one.
    #[test]
    fn the_own_health_events_shake_for_damage_only() {
        use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};
        let tmp = tempfile::tempdir().unwrap();
        let pipe = MemoryPipe::new();
        let mut server = IntegratedServer::open(IntegratedConfig::new(host_config(tmp.path()), "McLocal"), pipe.clone()).expect("the world opens");
        server.step();
        let mut remote = Remote::local(pipe.clone(), "McLocal", settings());
        let mut steps = 0;
        loop {
            server.step();
            steps += 1;
            match remote.pump_login() {
                Ok(Some(_)) => break,
                Ok(None) => assert!(steps < 20, "no login after {steps} ticks"),
                Err(f) => panic!("the login failed: {f:?}"),
            }
        }
        server.host.server.net().cheats = true;
        let mut world = live_client_world();
        let mut at = None;
        let mut run = |remote: &mut Remote, server: &mut IntegratedServer, ticks: usize| {
            let mut events = Vec::new();
            for _ in 0..ticks {
                if let Some((x, eye_y, feet_y, z, yaw, pitch)) = at {
                    remote.send_movement(x, feet_y, eye_y, z, yaw, pitch, true, false, false);
                }
                server.step();
                for e in remote.tick(&mut world) {
                    if let Event::Teleport { x, eye_y, feet_y, z, yaw, pitch } = e {
                        at = Some((x, eye_y, feet_y, z, yaw, pitch));
                    }
                    events.push(e);
                }
            }
            events
        };
        // (the last health either packet gave, the shakes, the losses and the gains of the server)
        let mut health = Some(20.0f32);
        let (mut shakes, mut losses, mut gains) = (0, 0, 0);
        let mut tally = |events: Vec<Event>| {
            for e in events {
                match e {
                    Event::SelfHealthData(h) => {
                        if health.is_some_and(|old| h < old) {
                            losses += 1;
                        }
                        health = Some(h);
                    }
                    Event::Health { health: h, .. } => {
                        if let Some(old) = health {
                            if h < old {
                                shakes += 1;
                                losses += 1;
                            } else if h > old {
                                gains += 1;
                            }
                        }
                        health = Some(h);
                    }
                    _ => {}
                }
            }
            (shakes, losses, gains)
        };
        let events = run(&mut remote, &mut server, 10);
        tally(events);
        remote.send_chat("/effect McLocal 19 10 0");
        let events = run(&mut remote, &mut server, 260);
        let (shakes, losses, _) = tally(events);
        assert!(shakes >= 1, "the poison hurt: shakes {shakes} losses {losses}");
        assert_eq!(shakes, losses, "every loss of the server reached packet 8 before the data ({shakes} of {losses})");
        // the poison is over: the player heals (the golden apple's regeneration) - no shake
        let before = shakes;
        remote.send_chat("/effect McLocal 10 10 1");
        let events = run(&mut remote, &mut server, 300);
        let (shakes, _, gains) = tally(events);
        assert!(gains >= 1, "the regeneration healed");
        assert_eq!(shakes, before, "a regeneration is no damage");
    }

    /// A settled game against the integrated server (the player stands, the health is known to the client), the counters at zero.
    fn hurt_game(tmp: &std::path::Path) -> (mc_server::integrated::IntegratedServer, MiniClient) {
        let (mut server, mut c) = live_game(tmp);
        server.host.server.net().cheats = true;
        run(&mut server, &mut c, 40);
        (c.shakes, c.flashes, c.health_init) = (0, 0, c.health_init);
        c.order.clear();
        (server, c)
    }

    /// The hurt effects of the player's own body in a server game (P7-7 regression, "no shake for fall damage and most damage"): the
    /// server sends status 2 (packet 38) at the hit, then the synced health (packet 40, the tracker of the same tick) and only then
    /// packet 8 (`tickPlayer` in the move packet's handling) - vanilla's order, golden `worldarmed` tick 67 - so `damageTo` finds no
    /// loss in packet 8 and the shake and the flash come from status 2 alone. The camera shake (`damagedTimer`) and the heart flash
    /// (`invulnerableTimer`) must start for every kind of damage, whichever of the packets the damage moved, and never without damage.
    #[test]
    fn every_damage_of_the_own_player_shakes_the_view() {
        use mc_core::world::mining::PlayerDamage;
        // a hit between ticks (a mob, fire, magic, hunger as the damage sources of a player): status 2, the data, packet 8
        for (name, source, amount) in [
            ("fire", PlayerDamage::OnFire, 1.0f32),
            ("fireblock", PlayerDamage::Fire, 1.0),
            ("magic", PlayerDamage::Magic, 3.0),
            ("starve", PlayerDamage::Starve, 1.0),
            ("drown", PlayerDamage::Drown, 2.0),
            ("cactus", PlayerDamage::Cactus, 1.0),
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let (mut server, mut c) = hurt_game(tmp.path());
            let t = server.host.server.net().ticks + 1;
            assert!(server.host.server.damage_player_at(0, t, source, amount), "{name}: the damage was taken");
            run(&mut server, &mut c, 30);
            assert_eq!(c.shakes, 1, "{name}: one shake, packets {:?}", c.order);
            assert!(c.flashes >= 1, "{name}: the flash, packets {:?}", c.order);
            assert_eq!(c.order, ["status2", "data", "packet8"], "{name}: the server's order");
        }
        // a zombie at the player's side hits it in the server's tick (the damage happens in the world's tick: status 2, the data of the
        // tracker, packet 8 of the move packet)
        {
            let tmp = tempfile::tempdir().unwrap();
            let (mut server, mut c) = hurt_game(tmp.path());
            let (x, y, z) = (c.eye.0, c.eye.1 - 1.62, c.eye.2);
            let zombie = mc_core::entity::Entity::PathMob(Box::new(server.host.server.world.new_animal(mc_core::entity::MobKind::Zombie, x + 1.0, y, z)));
            let t = server.host.server.net().ticks + 1;
            assert!(server.host.server.add_entity_at(zombie, t));
            run(&mut server, &mut c, 120);
            assert!(c.shakes >= 1, "a zombie hit shakes, packets {:?}", c.order);
            assert!(c.flashes >= c.shakes, "every shake flashes (a regeneration flashes too: invulnerableTimer 10)");
            assert_eq!(&c.order[..3], ["status2", "data", "packet8"], "the server's order");
        }
        // fall damage, by the movement packets of the client (the damage happens while the server handles a packet)
        {
            let tmp = tempfile::tempdir().unwrap();
            let (mut server, mut c) = hurt_game(tmp.path());
            let feet = c.eye.1 - 1.62;
            // (the spot is the player's own: a stone floor and 11 blocks of air above it, whatever the terrain of the spawn - a vine or a
            // leaf in the way of the scripted rise is a climb or a wall, not a fall)
            let t = server.host.server.net().ticks + 1;
            let (x, y, z) = (c.eye.0.floor() as i32, feet.floor() as i32, c.eye.2.floor() as i32);
            server.host.server.world_edit_at(t, |w| {
                for dx in -1..=1 {
                    for dz in -1..=1 {
                        w.set_block_with_metadata(x + dx, y - 1, z + dz, 1, 0, 2);
                        for dy in 0..=10 {
                            w.set_block_with_metadata(x + dx, y + dy, z + dz, 0, 0, 2);
                        }
                    }
                }
            });
            c.script.extend([(feet + 4.0, false), (feet + 8.0, false), (feet + 6.0, false), (feet + 4.0, false), (feet + 2.0, false), (feet, true)]);
            run(&mut server, &mut c, 30);
            assert_eq!(c.shakes, 1, "the fall shakes, packets {:?}", c.order);
            assert!(c.flashes >= 1, "the fall flashes, packets {:?}", c.order);
        }
        // drowning: 300 ticks of air under water, then 2 points a second
        {
            let tmp = tempfile::tempdir().unwrap();
            let (mut server, mut c) = hurt_game(tmp.path());
            let (x, y, z) = (c.eye.0.floor() as i32, c.eye.1.floor() as i32, c.eye.2.floor() as i32);
            let t = server.host.server.net().ticks + 1;
            server.host.server.world_edit_at(t, |w| {
                for dx in -2..=2 {
                    for dz in -2..=2 {
                        for dy in -1..=2 {
                            w.set_block_with_metadata(x + dx, y + dy, z + dz, 9, 0, 2);
                        }
                    }
                }
            });
            run(&mut server, &mut c, 400);
            assert!(c.shakes >= 1, "drowning shakes, packets {:?}", c.order);
            assert!(c.flashes >= c.shakes, "every shake flashes (a regeneration flashes too: invulnerableTimer 10)");
        }
        // starving: the hunger effect empties the food bar, then the health goes down with the difficulty
        {
            let tmp = tempfile::tempdir().unwrap();
            let (mut server, mut c) = hurt_game(tmp.path());
            c.remote.send_chat("/effect McLocal 17 1000 100");
            run(&mut server, &mut c, 900);
            assert!(c.shakes >= 1, "starving shakes, packets {:?}", c.order);
            assert!(c.flashes >= c.shakes, "every shake flashes (a regeneration flashes too: invulnerableTimer 10)");
        }
        // a healed player: no damage, no shake whatever the packets (the regeneration after a loss)
        {
            let tmp = tempfile::tempdir().unwrap();
            let (mut server, mut c) = hurt_game(tmp.path());
            let t = server.host.server.net().ticks + 1;
            assert!(server.host.server.damage_player_at(0, t, PlayerDamage::Magic, 10.0));
            run(&mut server, &mut c, 30);
            assert_eq!(c.shakes, 1, "the hit shakes, packets {:?}", c.order);
            (c.shakes, c.flashes) = (0, 0);
            c.order.clear();
            c.remote.send_chat("/effect McLocal 10 20 2");
            run(&mut server, &mut c, 400);
            assert!(c.order.contains(&"packet8"), "the regeneration reached the client: {:?}", c.order);
            assert_eq!(c.shakes, 0, "regeneration is no damage, packets {:?}", c.order);
        }
    }

    /// P8-7: the player's own fire. The server sets bit 0 of the synced flags (0) of a burning player and sends it to the player too (packet
    /// 40); `Entity.isOnFire()` of the client's own body reads it (a client's timer is 0), which the overlay and the F5 flames draw.
    #[test]
    fn the_own_player_burns_by_the_synced_flag() {
        use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};
        let tmp = tempfile::tempdir().unwrap();
        let pipe = MemoryPipe::new();
        let mut server = IntegratedServer::open(IntegratedConfig::new(host_config(tmp.path()), "McLocal"), pipe.clone()).expect("the world opens");
        server.step();
        let mut remote = Remote::local(pipe.clone(), "McLocal", settings());
        let mut steps = 0;
        loop {
            server.step();
            steps += 1;
            match remote.pump_login() {
                Ok(Some(_)) => break,
                Ok(None) => assert!(steps < 20, "no login after {steps} ticks"),
                Err(f) => panic!("the login failed: {f:?}"),
            }
        }
        let mut world = live_client_world();
        let mut at = None;
        let mut fire: Vec<bool> = Vec::new();
        let mut run = |remote: &mut Remote, server: &mut IntegratedServer, n: usize, fire: &mut Vec<bool>| {
            for _ in 0..n {
                if let Some((x, eye_y, feet_y, z, yaw, pitch)) = at {
                    remote.send_movement(x, feet_y, eye_y, z, yaw, pitch, true, false, false);
                }
                server.step();
                for e in remote.tick(&mut world) {
                    match e {
                        Event::Teleport { x, eye_y, feet_y, z, yaw, pitch } => at = Some((x, eye_y, feet_y, z, yaw, pitch)),
                        Event::SelfFire(v) => fire.push(v),
                        _ => {}
                    }
                }
            }
        };
        run(&mut remote, &mut server, 10, &mut fire);
        assert!(!fire.contains(&true), "not burning yet");
        // the server's player burns for 3 seconds (the timer the tick runs down; the flag follows it)
        let eid = server.host.server.net().players[0].eid;
        let t = server.host.server.net().ticks + 1;
        server.host.server.world_edit_at(t, |w| match w.entity_map.get_mut(&eid) {
            Some(mc_core::entity::Entity::Player(p)) => p.base.on_fire_timer = 60,
            _ => panic!("the player is in the overworld"),
        });
        run(&mut remote, &mut server, 10, &mut fire);
        assert_eq!(fire.last(), Some(&true), "the flag came to the own player: {fire:?}");
        run(&mut remote, &mut server, 80, &mut fire);
        assert_eq!(fire.last(), Some(&false), "and went when the fire was out: {fire:?}");
    }

    /// P7-12: the arrows stuck in the player's own body. The server sends synced data 9 (`getStuckArrows`) to the player too (packet 40);
    /// the client's own body takes it (`renderStuckArrows` draws them in the third person views and sets the lights again after them).
    #[test]
    fn the_own_player_gets_its_stuck_arrows_by_the_synced_data() {
        use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};
        let tmp = tempfile::tempdir().unwrap();
        let pipe = MemoryPipe::new();
        let mut server = IntegratedServer::open(IntegratedConfig::new(host_config(tmp.path()), "McLocal"), pipe.clone()).expect("the world opens");
        server.step();
        let mut remote = Remote::local(pipe.clone(), "McLocal", settings());
        let mut steps = 0;
        loop {
            server.step();
            steps += 1;
            match remote.pump_login() {
                Ok(Some(_)) => break,
                Ok(None) => assert!(steps < 20, "no login after {steps} ticks"),
                Err(f) => panic!("the login failed: {f:?}"),
            }
        }
        let mut world = live_client_world();
        let mut at = None;
        let mut arrows: Vec<i32> = Vec::new();
        let mut run = |remote: &mut Remote, server: &mut IntegratedServer, n: usize, arrows: &mut Vec<i32>| {
            for _ in 0..n {
                if let Some((x, eye_y, feet_y, z, yaw, pitch)) = at {
                    remote.send_movement(x, feet_y, eye_y, z, yaw, pitch, true, false, false);
                }
                server.step();
                for e in remote.tick(&mut world) {
                    match e {
                        Event::Teleport { x, eye_y, feet_y, z, yaw, pitch } => at = Some((x, eye_y, feet_y, z, yaw, pitch)),
                        Event::SelfArrows(n) => arrows.push(n),
                        _ => {}
                    }
                }
            }
        };
        run(&mut remote, &mut server, 10, &mut arrows);
        assert!(arrows.iter().all(|&n| n == 0), "none yet: {arrows:?}");
        let eid = server.host.server.net().players[0].eid;
        let t = server.host.server.net().ticks + 1;
        server.host.server.world_edit_at(t, |w| match w.entity_map.get_mut(&eid) {
            Some(mc_core::entity::Entity::Player(p)) => p.living.stuck_arrows = 3,
            _ => panic!("the player is in the overworld"),
        });
        run(&mut remote, &mut server, 10, &mut arrows);
        assert_eq!(arrows.last(), Some(&3), "the count came to the own player: {arrows:?}");
    }

    /// MVAUDIT: the server's sprint flag reaches the client as `SelfSprint`, and over the memory connection the value to apply is the server's
    /// CURRENT flags byte (`owner_flags`: the original's packet holds the server's live `SyncedData` entry), not the packet's.
    #[test]
    fn the_servers_sprint_flag_is_an_event_and_its_live_value_is_published_to_the_pipe() {
        use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};
        let tmp = tempfile::tempdir().unwrap();
        let pipe = MemoryPipe::new();
        let mut server = IntegratedServer::open(IntegratedConfig::new(host_config(tmp.path()), "McLocal"), pipe.clone()).expect("the world opens");
        server.step();
        let mut remote = Remote::local(pipe.clone(), "McLocal", settings());
        let mut steps = 0;
        loop {
            server.step();
            steps += 1;
            match remote.pump_login() {
                Ok(Some(_)) => break,
                Ok(None) => assert!(steps < 20, "no login after {steps} ticks"),
                Err(f) => panic!("the login failed: {f:?}"),
            }
        }
        let mut world = live_client_world();
        let mut at = None;
        let mut sprint: Vec<bool> = Vec::new();
        let mut run = |remote: &mut Remote, server: &mut IntegratedServer, n: usize, sprint: &mut Vec<bool>| {
            for _ in 0..n {
                if let Some((x, eye_y, feet_y, z, yaw, pitch)) = at {
                    remote.send_movement(x, feet_y, eye_y, z, yaw, pitch, true, false, false);
                }
                server.step();
                for e in remote.tick(&mut world) {
                    match e {
                        Event::Teleport { x, eye_y, feet_y, z, yaw, pitch } => at = Some((x, eye_y, feet_y, z, yaw, pitch)),
                        Event::SelfSprint(v) => sprint.push(v),
                        _ => {}
                    }
                }
            }
        };
        run(&mut remote, &mut server, 10, &mut sprint);
        sprint.clear();
        assert_eq!(remote.live_owner_flags().map(|f| f & 8), Some(0), "not sprinting");
        let eid = server.host.server.net().players[0].eid;
        let t = server.host.server.net().ticks + 1;
        server.host.server.world_edit_at(t, |w| match w.entity_map.get_mut(&eid) {
            Some(mc_core::entity::Entity::Player(p)) => mc_core::world::World::player_set_sprinting(p, true),
            _ => panic!("the player is in the overworld"),
        });
        run(&mut remote, &mut server, 6, &mut sprint);
        assert_eq!(sprint, vec![true], "the flag byte is sent once");
        assert_eq!(remote.live_owner_flags().map(|f| f & 8), Some(8), "the server's flags byte now");
        let t = server.host.server.net().ticks + 1;
        server.host.server.world_edit_at(t, |w| match w.entity_map.get_mut(&eid) {
            Some(mc_core::entity::Entity::Player(p)) => mc_core::world::World::player_set_sprinting(p, false),
            _ => panic!("the player is in the overworld"),
        });
        run(&mut remote, &mut server, 6, &mut sprint);
        assert_eq!(sprint, vec![true, false]);
        assert_eq!(remote.live_owner_flags().map(|f| f & 8), Some(0));
    }

    /// The synced data of the own entity the client's `PlayerEntity` reads: the air (1, the bubbles), the cape bit (16), the absorption
    /// (17, the hearts) and the score (18, the death screen). The server sends them to the player too (packet 40); the events carry them.
    #[test]
    fn the_own_player_gets_air_flags_absorption_and_score_by_the_synced_data() {
        use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};
        let tmp = tempfile::tempdir().unwrap();
        let pipe = MemoryPipe::new();
        let mut server = IntegratedServer::open(IntegratedConfig::new(host_config(tmp.path()), "McLocal"), pipe.clone()).expect("the world opens");
        server.step();
        let mut remote = Remote::local(pipe.clone(), "McLocal", settings());
        let mut steps = 0;
        loop {
            server.step();
            steps += 1;
            match remote.pump_login() {
                Ok(Some(_)) => break,
                Ok(None) => assert!(steps < 20, "no login after {steps} ticks"),
                Err(f) => panic!("the login failed: {f:?}"),
            }
        }
        let mut world = live_client_world();
        let mut at = None;
        let mut seen: Vec<Event> = Vec::new();
        let mut run = |remote: &mut Remote, server: &mut IntegratedServer, n: usize, seen: &mut Vec<Event>| {
            for _ in 0..n {
                if let Some((x, eye_y, feet_y, z, yaw, pitch)) = at {
                    remote.send_movement(x, feet_y, eye_y, z, yaw, pitch, true, false, false);
                }
                server.step();
                for e in remote.tick(&mut world) {
                    match e {
                        Event::Teleport { x, eye_y, feet_y, z, yaw, pitch } => at = Some((x, eye_y, feet_y, z, yaw, pitch)),
                        e @ (Event::SelfAir(_) | Event::SelfPlayerFlags(_) | Event::SelfAbsorption(_) | Event::SelfScore(_)) => seen.push(e),
                        _ => {}
                    }
                }
            }
        };
        run(&mut remote, &mut server, 10, &mut seen);
        let eid = server.host.server.net().players[0].eid;
        let t = server.host.server.net().ticks + 1;
        server.host.server.world_edit_at(t, |w| match w.entity_map.get_mut(&eid) {
            Some(mc_core::entity::Entity::Player(p)) => {
                p.living.absorption = 6.0;
                p.score = 41;
                p.player_flags = 2;
            }
            _ => panic!("the player is in the overworld"),
        });
        run(&mut remote, &mut server, 10, &mut seen);
        assert!(seen.iter().any(|e| matches!(e, Event::SelfAbsorption(a) if *a == 6.0)), "absorption: {seen:?}");
        assert!(seen.iter().any(|e| matches!(e, Event::SelfScore(41))), "score: {seen:?}");
        assert!(seen.iter().any(|e| matches!(e, Event::SelfPlayerFlags(2))), "flags: {seen:?}");
        // under water the server's breath runs down, and each count reaches the client
        seen.clear();
        let t = server.host.server.net().ticks + 1;
        server.host.server.world_edit_at(t, |w| {
            let (x, y, z) = match w.entity_map.get(&eid) {
                Some(mc_core::entity::Entity::Player(p)) => (p.base.x.floor() as i32, p.base.y.floor() as i32, p.base.z.floor() as i32),
                _ => panic!("the player is in the overworld"),
            };
            for dx in -2..=2 {
                for dz in -2..=2 {
                    for dy in -1..=2 {
                        w.set_block_with_metadata(x + dx, y + dy, z + dz, 9, 0, 2);
                    }
                }
            }
        });
        run(&mut remote, &mut server, 20, &mut seen);
        let air: Vec<i32> = seen.iter().filter_map(|e| if let Event::SelfAir(a) = e { Some(*a) } else { None }).collect();
        assert!(air.len() >= 10 && air.windows(2).all(|w| w[1] <= w[0]) && *air.last().unwrap() < 300, "the breath runs down: {air:?}");
    }

    /// A server that ends under the client (here: the owner's `stop`) is the kick "Server closed" the client reads, then the end of the
    /// connection; the game shows the first as the reason.
    #[test]
    fn the_end_of_the_server_is_a_kick_then_the_end_of_the_connection() {
        use std::time::{Duration, Instant};
        let tmp = tempfile::tempdir().unwrap();
        let handle = mc_server::integrated::IntegratedServer::spawn(mc_server::integrated::IntegratedConfig::new(host_config(tmp.path()), "McLocal"));
        let pipe = handle.pipe.clone();
        let give_up = Instant::now() + Duration::from_secs(180);
        while !pipe.is_ready() {
            assert!(Instant::now() < give_up, "the server never became ready (error {:?})", pipe.error());
            std::thread::sleep(Duration::from_millis(2));
        }
        let mut remote = Remote::local(pipe.clone(), "McLocal", settings());
        loop {
            assert!(Instant::now() < give_up);
            match remote.pump_login() {
                Ok(Some(_)) => break,
                Ok(None) => std::thread::sleep(Duration::from_millis(5)),
                Err(f) => panic!("the login failed: {f:?}"),
            }
        }
        // `MinecraftServer.stop()` from outside (not the owner leaving): `shutdown()` kicks everyone
        pipe.request_stop();
        let mut world = live_client_world();
        let failure = loop {
            assert!(Instant::now() < give_up, "no failure: {:?}", remote.log);
            let found = remote.tick(&mut world).into_iter().find_map(|e| if let Event::Disconnected(f) = e { Some(f) } else { None });
            if let Some(f) = found {
                break f;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        // (the kick is queued before the pipe reads as closed: it is what the client sees)
        assert!(matches!(&failure, Failure::Kicked(r) if r == "Server closed"), "{failure:?}");
        handle.join().expect("the server thread ends cleanly");
    }

    /// What the integrated server's end says to the client: an exception of its thread crashes the game (`Minecraft.integratedServerCrashed`
    /// -> `gameCrashed`), except a "not ported" guard of this port, which is a lost connection with the message; a world that did not open
    /// and an ended server are lost connections as before.
    #[test]
    fn the_end_of_the_integrated_server_is_a_crash_only_for_a_real_exception() {
        use conn::{SERVER_CRASH, SERVER_ERROR};
        assert!(matches!(Failure::from_closed(&format!("{SERVER_CRASH}index out of bounds")), Failure::Crashed(m) if m == "index out of bounds"));
        match Failure::from_closed(&format!("{SERVER_CRASH}an ender dragon part in water is not ported")) {
            Failure::Lost { key, args } => {
                assert_eq!(key, "disconnect.genericReason");
                assert_eq!(args, Some(vec!["an ender dragon part in water is not ported".to_string()]));
            }
            other => panic!("a not-ported guard is a lost connection: {other:?}"),
        }
        assert!(matches!(Failure::from_closed(&format!("{SERVER_ERROR}level.dat could not be read")), Failure::Lost { .. }));
        assert!(matches!(Failure::from_closed("End of stream"), Failure::Lost { .. }));
    }

    /// A server whose tick panics (`MinecraftServer.run`'s `catch (Throwable)`, here the crash-safety hook of `Net.test_panic_tick`) is a crash
    /// to the client: the game ends with the report (`Minecraft.integratedServerCrashed` -> `gameCrashed`), after the world was saved.
    #[test]
    fn a_server_whose_tick_panics_crashes_the_game() {
        use std::time::{Duration, Instant};
        let tmp = tempfile::tempdir().unwrap();
        let mut cfg = mc_server::integrated::IntegratedConfig::new(host_config(tmp.path()), "McLocal");
        cfg.setup = Some(Box::new(|net, _| net.test_panic_tick = Some(40)));
        let handle = mc_server::integrated::IntegratedServer::spawn(cfg);
        let pipe = handle.pipe.clone();
        let give_up = Instant::now() + Duration::from_secs(180);
        while !pipe.is_ready() && !pipe.is_finished() {
            assert!(Instant::now() < give_up, "the server never became ready");
            std::thread::sleep(Duration::from_millis(2));
        }
        let mut remote = Remote::local(pipe.clone(), "McLocal", settings());
        let mut world = live_client_world();
        let mut logged_in = false;
        let failure = loop {
            assert!(Instant::now() < give_up, "no failure: {:?}", remote.log);
            if !logged_in {
                match remote.pump_login() {
                    Ok(Some(_)) => logged_in = true,
                    Ok(None) => {}
                    Err(f) => break f,
                }
            } else if let Some(f) = remote.tick(&mut world).into_iter().find_map(|e| if let Event::Disconnected(f) = e { Some(f) } else { None }) {
                break f;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(matches!(&failure, Failure::Crashed(m) if m.contains("tick 40 panics")), "{failure:?}");
        assert!(pipe.crashed());
        assert!(handle.join().is_err());
    }

    /// A world that cannot be opened ends the server thread with its message, and the connection shows it (the disconnect screen's
    /// reason) instead of a bare end of stream.
    #[test]
    fn a_server_that_fails_to_open_tells_the_connection_why() {
        use std::time::{Duration, Instant};
        let tmp = tempfile::tempdir().unwrap();
        let cfg = host_config(tmp.path());
        std::fs::create_dir_all(&cfg.dir).unwrap();
        // (a level.dat of the McRegion format: the original converts it when it loads it; that is not ported, the open fails with the message)
        let mut level = mc_core::level::NewLevel {
            seed: 1,
            generator_name: "default".into(),
            generator_options: String::new(),
            game_type: 0,
            map_features: true,
            spawn: (0, 64, 0),
            level_name: "old".into(),
            hardcore: false,
            allow_commands: false,
            last_played: 0,
            size_on_disk: 0,
        }
        .to_nbt();
        if let Some(mc_core::nbt::Nbt::Compound(d)) = level.get_mut("Data") {
            d.put("version", mc_core::nbt::Nbt::Int(19132));
        }
        let raw = mc_core::nbt::write(&mc_core::nbt::NamedCompound { name: mc_jvm::JString::new(), compound: level }).unwrap();
        std::fs::write(cfg.dir.join("level.dat"), mc_core::compression::gzip_compress(&raw)).unwrap();
        let handle = mc_server::integrated::IntegratedServer::spawn(mc_server::integrated::IntegratedConfig::new(cfg, "McLocal"));
        let pipe = handle.pipe.clone();
        let give_up = Instant::now() + Duration::from_secs(60);
        while !pipe.is_finished() {
            assert!(Instant::now() < give_up, "the server thread never ended");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(!pipe.is_ready());
        let mut remote = Remote::local(pipe.clone(), "McLocal", settings());
        match remote.pump_login() {
            Err(Failure::Lost { key, args }) => {
                assert_eq!(key, "disconnect.genericReason");
                let message = pipe.error().expect("the server's message");
                assert_eq!(args, Some(vec![message]));
            }
            other => panic!("expected the server's message as the reason, got {other:?}"),
        }
        assert!(handle.join().is_err());
    }

    // ---- dimension changes on a live (integrated) server, Q2

    /// What `Game` does with the connection for a dimension change, without a window: the events of a tick are handled in order, a
    /// `Respawn` that changed the dimension makes the new `ClientWorld` on the spot and the tick goes on into it, a position packet is
    /// echoed (`handlePlayerMove`), and the body stands where the server put it (it sends its position every tick).
    struct MiniClient {
        remote: Remote,
        // (boxed: a World is ~31 KB; the helper's frame held three copies of it on the 2 MB test stack)
        world: Box<World>,
        eye: (f64, f64, f64),
        dimension: i32,
        respawns: Vec<i32>,
        teleports: usize,
        credits: bool,
        creditsat: Option<u32>,
        ticks: u32,
        /// The renderer's dirty bookkeeping as `Game` keeps it: a new queue for a new world (the `Respawn` event), a chunk packet marks
        /// its column (`Event::ChunkLoaded` / `ChunkUnloaded`).
        mesh: crate::mesh_queue::MeshQueue,
        /// The own body as the game keeps it, fed by [`crate::game::remote::own_health_event`] (what the game does with packets 8, 40 and
        /// 38), with its hurt timers counting down a tick at a time (`LivingEntity.onLivingUpdate`).
        body: Box<mc_core::entity::PlayerEntity>,
        health_init: bool,
        /// The hurt shakes (`damagedTimer` set to 10 from below) and the heart flashes (`invulnerableTimer` set to 10 or more from below)
        /// the events started, and the order the own health events arrived in (`status2`, `packet8`, `data`).
        shakes: u32,
        flashes: u32,
        order: Vec<&'static str>,
        /// The feet y and ground flag to send on the next ticks instead of standing still (a fall).
        script: std::collections::VecDeque<(f64, bool)>,
    }

    impl MiniClient {
        fn tick(&mut self) {
            self.ticks += 1;
            self.body.living.damaged_timer = (self.body.living.damaged_timer - 1).max(0);
            self.body.living.invulnerable_timer = (self.body.living.invulnerable_timer - 1).max(0);
            let mut events = self.remote.tick(&mut self.world);
            loop {
                for e in std::mem::take(&mut events) {
                    match e {
                        Event::ChunkLoaded(x, z) | Event::ChunkUnloaded(x, z) | Event::ChunkUpdated(x, z, _) => self.mesh.notify_chunk(x, z),
                        Event::BandsLoaded(x, z, mask) => self.mesh.notify_band_sections(x, z, mask),
                        Event::BiomesLoaded(x, z) => self.mesh.notify_chunk(x, z),
                        Event::DustChanged(x, y, z) => self.mesh.notify_position(x, y, z),
                        Event::Respawn { dimension, difficulty, .. } => {
                            if dimension != self.dimension {
                                self.dimension = dimension;
                                self.mesh = crate::mesh_queue::MeshQueue::new(crate::render_world::chunk_count(3));
                                let info = LoginInfo { entity_id: 1, game_mode: 0, hardcore: false, dimension, difficulty, max_players: 8, generator: String::new() };
                                *self.world = crate::game::remote::client_world_announced(&info, self.remote.modern_trapdoors, self.remote.backports);
                            }
                            self.respawns.push(dimension);
                        }
                        Event::Teleport { x, eye_y, z, yaw, pitch, .. } => {
                            self.eye = (x, eye_y, z);
                            self.teleports += 1;
                            self.remote.send_teleport_echo(x, eye_y - 1.62, eye_y, z, yaw, pitch);
                        }
                        Event::Credits => {
                            self.credits = true;
                            self.creditsat = Some(self.ticks + 30);
                        }
                        Event::Disconnected(f) => panic!("disconnected: {f:?}"),
                        Event::Health { .. } | Event::SelfHealthData(_) | Event::SelfStatus(2) => {
                            self.order.push(match e {
                                Event::Health { .. } => "packet8",
                                Event::SelfHealthData(_) => "data",
                                _ => "status2",
                            });
                            let (shake, flash) = (self.body.living.damaged_timer, self.body.living.invulnerable_timer);
                            crate::game::remote::own_health_event(&mut self.body, &mut self.health_init, &e);
                            self.shakes += (shake < 10 && self.body.living.damaged_timer == 10) as u32;
                            self.flashes += (flash < 10 && self.body.living.invulnerable_timer >= 10) as u32;
                        }
                        _ => {}
                    }
                }
                if !self.remote.take_world_switch() {
                    break;
                }
                events = self.remote.tick(&mut self.world);
            }
            if self.creditsat == Some(self.ticks) {
                self.remote.send_respawn();
            }
            let (x, y, z) = self.eye;
            if let Some((feet, ground)) = self.script.pop_front() {
                self.remote.send_movement(x, feet, feet + 1.62, z, 0.0, 0.0, ground, false, false);
                return;
            }
            self.remote.send_movement(x, y - 1.62, y, z, 0.0, 0.0, true, false, false);
        }

        fn chunk_under_the_body(&self) -> bool {
            self.world.chunk((self.eye.0.floor() as i32) >> 4, (self.eye.2.floor() as i32) >> 4).is_some()
        }
    }

    /// The client's world against a live server: a block read from a chunk that has not arrived (a mob the server tracks beyond the chunks
    /// sent walks there) is air - `EmptyChunk`, as in `client_world` - instead of the panic of a world with no chunk source (the effect
    /// test failed that way on 1 clock seed in about 1200).
    fn live_client_world() -> World {
        let mut w = World::new(true);
        w.empty_for_missing = true;
        w
    }

    /// The integrated server with the player logged in and its chunks around it, and the client of the above.
    fn live_game(tmp: &std::path::Path) -> (mc_server::integrated::IntegratedServer, MiniClient) {
        live_game_mode(tmp, 0)
    }

    /// [`live_game`] for a world of the given game mode (the Create New World screen's choice: 1 is creative).
    fn live_game_mode(tmp: &std::path::Path, game_mode: i32) -> (mc_server::integrated::IntegratedServer, MiniClient) {
        live_game_with(tmp, game_mode, false)
    }

    /// [`live_game_mode`] with the server's `modern-trapdoors` switch as given (it announces the switch to a client that registers `MCRS|Ext`).
    fn live_game_with(tmp: &std::path::Path, game_mode: i32, modern_trapdoors: bool) -> (mc_server::integrated::IntegratedServer, MiniClient) {
        let pipe = mc_server::integrated::MemoryPipe::new();
        let mut cfg = host_config(tmp);
        cfg.view_distance = 3;
        cfg.game_mode = game_mode;
        cfg.modern_trapdoors = modern_trapdoors;
        let mut server = mc_server::integrated::IntegratedServer::open(mc_server::integrated::IntegratedConfig::new(cfg, "McLocal"), pipe.clone()).expect("the world opens");
        server.step();
        let mut remote = Remote::local(pipe.clone(), "McLocal", settings());
        let mut steps = 0;
        let info = loop {
            server.step();
            steps += 1;
            match remote.pump_login() {
                Ok(Some(info)) => break info,
                Ok(None) => assert!(steps < 20, "no login after {steps} ticks"),
                Err(f) => panic!("the login failed: {f:?}"),
            }
        };
        let mut c = MiniClient { remote, world: Box::new(crate::game::remote::client_world(&info)), eye: (0.0, 0.0, 0.0), dimension: 0, respawns: vec![], teleports: 0, credits: false, creditsat: None, ticks: 0, mesh: crate::mesh_queue::MeshQueue::new(crate::render_world::chunk_count(3)), body: crate::game::remote::make_remote_body("McLocal", false), health_init: false, shakes: 0, flashes: 0, order: vec![], script: Default::default() };
        for _ in 0..30 {
            server.step();
            c.tick();
        }
        assert!(c.chunk_under_the_body(), "the overworld's chunks came");
        (server, c)
    }

    fn run(server: &mut mc_server::integrated::IntegratedServer, c: &mut MiniClient, n: usize) {
        for _ in 0..n {
            server.step();
            c.tick();
        }
    }

    /// [`run`] for a client that reads three server ticks at once (a slow frame, a busy socket): the respawn packet of a dimension change and
    /// the chunk packets of the ticks after it reach the client in one read.
    fn run_lagging(server: &mut mc_server::integrated::IntegratedServer, c: &mut MiniClient, n: usize) {
        for _ in 0..n {
            server.step();
            server.step();
            server.step();
            c.tick();
        }
    }

    /// The player's feet cell in the overworld.
    fn feet(server: &mut mc_server::integrated::IntegratedServer) -> (i32, i32, i32) {
        use mc_core::entity::Entity;
        let eid = server.host.server.net().players[0].eid;
        match server.host.server.world.entity_map.get(&eid) {
            Some(Entity::Player(p)) => (p.base.x.floor() as i32, p.base.shape.min_y.floor() as i32, p.base.z.floor() as i32),
            _ => panic!("the player is in the overworld"),
        }
    }

    /// A lit portal three blocks ahead of the feet cell on a stone floor; returns its cell (the player stands in it after the teleport).
    fn light_portal(server: &mut mc_server::integrated::IntegratedServer, (px, py, pz): (i32, i32, i32)) -> (i32, i32, i32) {
        let (cx, cz) = (px, pz + 3);
        let t = server.host.server.net().ticks + 1;
        server.host.server.world_edit_at(t, |w| {
            let fill = |w: &mut World, x0: i32, y0: i32, z0: i32, x1: i32, y1: i32, z1: i32, id: i32| {
                for x in x0..=x1 {
                    for y in y0..=y1 {
                        for z in z0..=z1 {
                            w.set_block_with_metadata(x, y, z, id, 0, 2);
                        }
                    }
                }
            };
            fill(w, cx - 4, py - 3, cz - 3, cx + 5, py + 8, cz + 3, 0);
            fill(w, cx - 4, py - 3, cz - 3, cx + 5, py - 1, cz + 3, 1);
            fill(w, cx, py - 1, cz, cx + 1, py - 1, cz, 49);
            fill(w, cx - 1, py, cz, cx - 1, py + 2, cz, 49);
            fill(w, cx + 2, py, cz, cx + 2, py + 2, cz, 49);
            fill(w, cx, py + 3, cz, cx + 1, py + 3, cz, 49);
            fill(w, cx, py, cz, cx + 1, py + 2, cz, 90);
        });
        server.step();
        (cx, py, cz)
    }

    fn teleport_to(server: &mut mc_server::integrated::IntegratedServer, x: f64, y: f64, z: f64) {
        let t = server.host.server.net().ticks + 1;
        server.host.server.teleport_player_at(0, t, x, y, z, 0.0, 0.0);
    }

    /// Q2: a player through a nether portal against the real server (the integrated one, stepped): the chunks of the new dimension come
    /// in the same read as the respawn packet that announces it and must land in the world the respawn packet made (the client had them
    /// in the world it was leaving, and floated in empty chunks). A death there and a second visit load the Nether's chunks saved to
    /// disk when the first visit ended.
    #[test]
    fn a_nether_portal_lands_the_chunks_in_the_new_world() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut server, mut c) = live_game(tmp.path());
        let feet_cell = feet(&mut server);
        let (cx, py, cz) = light_portal(&mut server, feet_cell);
        teleport_to(&mut server, cx as f64 + 1.0, py as f64, cz as f64 + 0.5);
        run(&mut server, &mut c, 120);
        assert_eq!(c.dimension, -1, "the player reached the Nether ({:?})", c.respawns);
        run(&mut server, &mut c, 40);
        assert!(c.chunk_under_the_body(), "the Nether's chunks landed in the Nether's world (eye {:?}, {} chunks)", c.eye, c.world.loaded_chunk_count());
        assert!(c.world.loaded_chunk_count() > 4, "{} chunks", c.world.loaded_chunk_count());
        assert_eq!(c.world.dimension, -1);
        // dies there: the respawn is in the overworld (the Nether's chunks are saved and unloaded with nobody in it)
        let t = server.host.server.net().ticks + 1;
        assert!(server.host.server.damage_player_at(0, t, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0));
        run(&mut server, &mut c, 10);
        c.remote.send_respawn();
        run(&mut server, &mut c, 100);
        assert_eq!(c.dimension, 0, "the respawn put the player in the overworld ({:?})", c.respawns);
        assert!(c.chunk_under_the_body());
        assert_eq!(c.world.dimension, 0);
        // the second visit
        teleport_to(&mut server, cx as f64 + 1.0, py as f64, cz as f64 + 0.5);
        run_lagging(&mut server, &mut c, 120);
        assert_eq!(c.dimension, -1, "the second visit reached the Nether ({:?})", c.respawns);
        run_lagging(&mut server, &mut c, 40);
        assert!(c.chunk_under_the_body(), "the saved Nether chunks landed in the Nether's world");
        assert!(c.world.loaded_chunk_count() > 4, "{} chunks", c.world.loaded_chunk_count());
    }

    /// `modern-trapdoors` (TRAPDOOR-DEF): the switch the server announced at the login is set on the client's world again at each dimension
    /// change, the Nether trip (a portal) and the death in it (a respawn in the overworld), so the placement stays predicted as the server decides it.
    #[test]
    fn the_modern_trapdoor_prediction_survives_the_dimension_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut server, mut c) = live_game_with(tmp.path(), 0, true);
        assert!(c.world.modern_trapdoors, "the login's announcement reached the world");
        let feet_cell = feet(&mut server);
        let (cx, py, cz) = light_portal(&mut server, feet_cell);
        teleport_to(&mut server, cx as f64 + 1.0, py as f64, cz as f64 + 0.5);
        run(&mut server, &mut c, 120);
        assert_eq!(c.dimension, -1, "the player reached the Nether ({:?})", c.respawns);
        run(&mut server, &mut c, 40);
        assert!(c.world.modern_trapdoors, "the Nether's world predicts the modern placement");
        let t = server.host.server.net().ticks + 1;
        assert!(server.host.server.damage_player_at(0, t, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0));
        run(&mut server, &mut c, 10);
        c.remote.send_respawn();
        run(&mut server, &mut c, 100);
        assert_eq!(c.dimension, 0, "the respawn put the player in the overworld ({:?})", c.respawns);
        assert!(c.world.modern_trapdoors, "the overworld's new world predicts the modern placement after the death");
        // a vanilla server (the switch off) announces nothing, and the same trip predicts vanilla
        let tmp = tempfile::tempdir().unwrap();
        let (mut server, mut c) = live_game_with(tmp.path(), 0, false);
        assert!(!c.world.modern_trapdoors);
        let feet_cell = feet(&mut server);
        let (cx, py, cz) = light_portal(&mut server, feet_cell);
        teleport_to(&mut server, cx as f64 + 1.0, py as f64, cz as f64 + 0.5);
        run(&mut server, &mut c, 160);
        assert_eq!(c.dimension, -1, "the vanilla player reached the Nether ({:?})", c.respawns);
        assert!(!c.world.modern_trapdoors, "the Nether's world stays vanilla");
    }

    /// Playtest 2026-10-21: an exploded primed TNT must leave the client (remove packet 29 or its own fuse, whichever comes first).
    #[test]
    fn an_exploded_primed_tnt_leaves_the_client() {
        use mc_core::entity::{Entity, PrimedTntEntity};
        for fuse in [80, 20, 5, 1, 0] {
            let tmp = tempfile::tempdir().unwrap();
            let (mut server, mut c) = live_game(tmp.path());
            let (px, py, pz) = feet(&mut server);
            let t = server.host.server.net().ticks + 1;
            server.host.server.world_edit_at(t, |w| {
                let mut e = PrimedTntEntity::new(px as f64 + 4.5, py as f64 + 1.0, pz as f64 + 0.5);
                e.fuse = fuse;
                assert!(w.add_entity(Entity::PrimedTnt(e)));
            });
            let count = |c: &MiniClient| c.remote.entities.map.values().filter(|r| matches!(r.entity, Entity::PrimedTnt(_))).count();
            let mut seen = 0;
            for n in 0..140 {
                run(&mut server, &mut c, 1);
                seen = seen.max(count(&c));
                if n > 100 {
                    assert_eq!(count(&c), 0, "fuse {fuse}: tick {n}: the TNT is still on the client");
                }
            }
            assert!(seen > 0, "fuse {fuse}: the client saw the TNT");
        }
    }

    /// [`an_exploded_primed_tnt_leaves_the_client`] for a chain: a lit block of 200 TNT (the chain's primed entities have fuses of 10 to 29
    /// ticks and go in the dozens a tick; the server's destroy packets come 127 ids at a time).
    #[test]
    fn a_chain_of_primed_tnt_leaves_the_client() {
        use mc_core::entity::Entity;
        let tmp = tempfile::tempdir().unwrap();
        let (mut server, mut c) = live_game(tmp.path());
        let (px, py, pz) = feet(&mut server);
        let t = server.host.server.net().ticks + 1;
        server.host.server.world_edit_at(t, |w| {
            for x in px + 6..px + 12 {
                for z in pz - 3..pz + 4 {
                    for y in py - 3..py + 6 {
                        w.set_block_with_metadata(x, y, z, if y < py { 1 } else { 46 }, 0, 2);
                    }
                }
            }
            w.light_tnt_block(px + 6, py, pz);
        });
        let count = |c: &MiniClient| c.remote.entities.map.values().filter(|r| matches!(r.entity, Entity::PrimedTnt(_))).count();
        let (mut seen, mut server_left) = (0, 0);
        for n in 0..400 {
            run(&mut server, &mut c, 1);
            seen = seen.max(count(&c));
            server_left = server.host.server.world.entity_map.values().filter(|e| matches!(e, Entity::PrimedTnt(_))).count();
            if n > 300 {
                assert_eq!((count(&c), server_left), (0, 0), "tick {n}: TNT left on the client / server");
            }
        }
        assert!(seen > 20, "the chain primed many: {seen}");
        let _ = server_left;
        assert_eq!(c.world.entities().count(), 0, "the client's own world holds no entity (the server's come by packets)");
        let items: Vec<i32> = server.host.server.world.entity_map.values().filter_map(|e| if let Entity::Item(i) = e { Some(i.stack.id) } else { None }).collect();
        eprintln!("server items after the chain: {items:?}");
        assert!(!items.contains(&46), "TNT dropped as an item: {items:?}");
        // and the client's blocks are the server's (no TNT block, no crater block left behind)
        let mut wrong = Vec::new();
        for x in px - 12..px + 24 {
            for z in pz - 14..pz + 14 {
                for y in py - 8..py + 14 {
                    let (a, b) = (server.host.server.world.get_block(x, y, z), c.world.get_block(x, y, z));
                    if a != b {
                        wrong.push((x - px, y - py, z - pz, a, b));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{} cells differ, first {:?}", wrong.len(), &wrong[..wrong.len().min(8)]);
    }

    /// [`an_exploded_primed_tnt_leaves_the_client`] for TNT piled at one spot, in water, over lava, far away and in the air.
    #[test]
    fn primed_tnt_in_odd_places_leaves_the_client() {
        use mc_core::entity::{Entity, PrimedTntEntity};
        let tmp = tempfile::tempdir().unwrap();
        let (mut server, mut c) = live_game(tmp.path());
        let (px, py, pz) = feet(&mut server);
        let t = server.host.server.net().ticks + 1;
        server.host.server.world_edit_at(t, |w| {
            // a pool of water at +10, a lava bed at -10
            for x in px + 8..px + 13 {
                for z in pz - 2..pz + 3 {
                    for y in py - 3..py + 4 {
                        w.set_block_with_metadata(x, y, z, if y < py - 1 { 1 } else if y < py + 2 { 9 } else { 0 }, 0, 2);
                    }
                }
            }
            for x in px - 13..px - 7 {
                for z in pz - 2..pz + 3 {
                    for y in py - 3..py + 4 {
                        w.set_block_with_metadata(x, y, z, if y < py - 1 { 1 } else if y < py { 11 } else { 0 }, 0, 2);
                    }
                }
            }
            let mut fuse = 8;
            let mut add = |w: &mut World, x: f64, y: f64, z: f64| {
                let mut e = PrimedTntEntity::new(x, y, z);
                e.fuse = fuse;
                fuse = 8 + (fuse * 7 + 3) % 70;
                assert!(w.add_entity(Entity::PrimedTnt(e)));
            };
            for _ in 0..40 {
                add(w, px as f64 + 3.5, py as f64 + 1.0, pz as f64 + 0.5);
            }
            for i in 0..10 {
                add(w, px as f64 + 10.5, py as f64 + 1.0, pz as f64 + 0.5 + (i % 3) as f64);
                add(w, px as f64 - 10.5, py as f64 + 1.0, pz as f64 + 0.5 + (i % 3) as f64);
                add(w, px as f64 + 0.5, py as f64 + 30.0, pz as f64 + 0.5);
                add(w, px as f64 + 40.5, py as f64 + 3.0, pz as f64 + 0.5);
                add(w, px as f64 + 90.5, py as f64 + 3.0, pz as f64 + 0.5);
            }
        });
        let count = |c: &MiniClient| c.remote.entities.map.values().filter(|r| matches!(r.entity, Entity::PrimedTnt(_))).count();
        let mut seen = 0;
        for n in 0..300 {
            run(&mut server, &mut c, 1);
            seen = seen.max(count(&c));
            let server_left = server.host.server.world.entity_map.values().filter(|e| matches!(e, Entity::PrimedTnt(_))).count();
            if n > 200 {
                assert_eq!((count(&c), server_left), (0, 0), "tick {n}: TNT left on the client / server");
            }
        }
        assert!(seen > 20, "{seen}");
    }

    /// A guest over a real socket (the LAN game / `mc_serve` path) sees a primed TNT chain leave, as the owner does.
    #[test]
    fn a_socket_guest_sees_primed_tnt_leave() {
        use mc_core::entity::{Entity, PrimedTntEntity};
        use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};
        use std::time::{Duration, Instant};
        let tmp = tempfile::tempdir().unwrap();
        let pipe = MemoryPipe::new();
        let mut cfg = IntegratedConfig::new(host_config(tmp.path()), "McOwner");
        cfg.lan_net = Some(mc_server::lan::LanNet { host: Some(std::net::Ipv4Addr::LOCALHOST) });
        let mut server = IntegratedServer::open(cfg, pipe.clone()).expect("the world opens");
        server.step();
        let mut owner = Remote::local(pipe.clone(), "McOwner", settings());
        let give_up = Instant::now() + Duration::from_secs(120);
        loop {
            server.step();
            match owner.pump_login() {
                Ok(Some(_)) => break,
                Ok(None) => assert!(Instant::now() < give_up, "no login for the owner"),
                Err(f) => panic!("the login failed: {f:?}"),
            }
        }
        server.step();
        server.step();
        pipe.publish(1, false);
        server.step();
        let port: u16 = pipe.take_publish_result().expect("answered").expect("a port").parse().expect("a number");
        let conn = Remote::open("127.0.0.1", port).expect("the LAN game takes connections");
        let mut guest = Remote::new(conn, "127.0.0.1", port as i32, "McGuest", settings());
        loop {
            server.step();
            match guest.pump_login() {
                Ok(Some(_)) => break,
                Ok(None) => {
                    assert!(Instant::now() < give_up, "no login for the guest");
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(f) => panic!("the guest's login failed: {f:?}"),
            }
        }
        let (mut world_o, mut world_g) = (live_client_world(), live_client_world());
        for _ in 0..40 {
            server.step();
            owner.tick(&mut world_o);
            guest.tick(&mut world_g);
            std::thread::sleep(Duration::from_millis(2));
        }
        let (px, py, pz) = feet(&mut server);
        let t = server.host.server.net().ticks + 1;
        server.host.server.world_edit_at(t, |w| {
            for i in 0..60 {
                let mut e = PrimedTntEntity::new(px as f64 + 2.5 + (i % 5) as f64, py as f64 + 1.0, pz as f64 + 0.5);
                e.fuse = 10 + (i * 3) % 60;
                assert!(w.add_entity(Entity::PrimedTnt(e)));
            }
        });
        let count = |r: &Remote| r.entities.map.values().filter(|r| matches!(r.entity, Entity::PrimedTnt(_))).count();
        let (mut seen_o, mut seen_g) = (0, 0);
        for n in 0..240 {
            server.step();
            owner.tick(&mut world_o);
            guest.tick(&mut world_g);
            std::thread::sleep(Duration::from_millis(2));
            seen_o = seen_o.max(count(&owner));
            seen_g = seen_g.max(count(&guest));
            if n > 150 {
                assert_eq!((count(&owner), count(&guest)), (0, 0), "tick {n}: TNT left on the owner / guest");
            }
        }
        assert!(seen_o > 10 && seen_g > 10, "{seen_o} {seen_g}");
        guest.disconnect();
        owner.disconnect();
        server.step();
        server.step();
        server.shutdown();
    }

    /// P6-9: a creative player (`PlayerEntity.getMaxNetherPortalTime` is 0) changes dimension on the first tick in the portal, in a world
    /// made creative and in one switched to creative by `/gamemode`; a survivor waits the 80 ticks. (The server's side is the oracle's:
    /// `oracle_portal::creative_nether_portal_matches_oracle`.)
    #[test]
    fn a_creative_player_goes_through_a_nether_portal_at_once() {
        let go = |mode: i32, switch: bool| -> Option<u32> {
            let tmp = tempfile::tempdir().unwrap();
            let (mut server, mut c) = live_game_mode(tmp.path(), if switch { 0 } else { mode });
            if switch {
                let t = server.host.server.net().ticks + 1;
                server.host.server.set_game_mode_at(0, t, mode);
                run(&mut server, &mut c, 5);
            }
            let feet_cell = feet(&mut server);
            let (cx, py, cz) = light_portal(&mut server, feet_cell);
            teleport_to(&mut server, cx as f64 + 1.0, py as f64, cz as f64 + 0.5);
            let start = c.ticks;
            for _ in 0..150 {
                run(&mut server, &mut c, 1);
                if c.dimension == -1 {
                    return Some(c.ticks - start);
                }
            }
            None
        };
        let creative_world = go(1, false).expect("the creative player reached the Nether");
        let switched = go(1, true).expect("the switched player reached the Nether");
        let survivor = go(0, false).expect("the survivor reached the Nether");
        assert!(creative_world <= 6, "a world made creative: {creative_world} ticks in the portal");
        assert!(switched <= 6, "/gamemode 1: {switched} ticks in the portal");
        assert!(survivor >= 80, "a survivor waits 80 ticks: {survivor}");
    }

    /// P6-10: entering the End by its portal (a survivor), the render state after the world switch is a fresh join's: the End's world holds
    /// the platform's chunk and the obsidian in it, the new dirty queue has the platform's column marked (nothing of the overworld's
    /// marks stays), and a second visit after the exit lands the same.
    #[test]
    fn the_end_after_the_switch_has_the_platform_in_the_world_and_marked_for_meshing() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut server, mut c) = live_game(tmp.path());
        let (px, py, pz) = feet(&mut server);
        let overworld_marks = c.mesh.len();
        assert!(overworld_marks > 0, "the overworld's chunks were marked");
        let t = server.host.server.net().ticks + 1;
        server.host.server.world_edit_at(t, |w| {
            for x in px - 5..=px + 5 {
                for z in pz - 5..=pz + 5 {
                    for y in py - 3..=py - 1 {
                        w.set_block_with_metadata(x, y, z, 1, 0, 2);
                    }
                    for y in py..=py + 4 {
                        w.set_block_with_metadata(x, y, z, 0, 0, 2);
                    }
                }
            }
            for x in px + 1..=px + 2 {
                for z in pz - 1..=pz + 1 {
                    w.set_block_with_metadata(x, py, z, 119, 0, 2);
                }
            }
        });
        run(&mut server, &mut c, 3);
        // the client walks half a block east in two packets: the second touches the portal
        for _ in 0..2 {
            c.eye.0 += 0.5;
            run(&mut server, &mut c, 1);
        }
        for _ in 0..40 {
            if c.dimension == 1 {
                break;
            }
            run(&mut server, &mut c, 1);
        }
        assert_eq!(c.dimension, 1, "the player reached the End ({:?})", c.respawns);
        run_lagging(&mut server, &mut c, 40);
        assert_eq!(c.world.dimension, 1);
        assert!(c.chunk_under_the_body(), "the End's chunk under the platform landed in the End's world");
        assert_eq!(c.world.get_block(100, 48, 0), 49, "the obsidian under the platform is in the client's End world");
        assert_eq!(c.world.get_block(100, 49, 0), 0);
        // (the sections of the platform's column: marked, never compiled here, so still dirty; the old world's marks are gone)
        let (cx, cz) = (100 >> 4, 0 >> 4);
        assert!((0..16).any(|sy| c.mesh.is_dirty((cx, sy, cz))), "the platform's column is marked for meshing");
        assert!(!(0..16).any(|sy| c.mesh.is_dirty((px >> 4, sy, pz >> 4))), "the overworld's column was dropped with the old world's queue");
    }

    /// An end portal under the player: the End (the chunks land in the End's world), then the exit portal there: the credits (game
    /// event 4) and, at their end, `ClientStatus 1`, which puts the player in the overworld with its chunks; then a death in the End
    /// and the Respawn button.
    #[test]
    fn the_end_its_exit_credits_and_a_death_there_land_the_chunks_in_the_right_world() {
        use mc_core::entity::Entity;
        let tmp = tempfile::tempdir().unwrap();
        let (mut server, mut c) = live_game(tmp.path());
        let portal = |server: &mut mc_server::integrated::IntegratedServer, dim: i32, x: i32, y: i32, z: i32| {
            let t = server.host.server.net().ticks + 1;
            server.host.server.world_edit_in_at(dim, t, |w| {
                // (`EndPortalBlock.onBlockAdded` removes the block outside the overworld unless the dragon was defeated)
                w.end_portal_force_place = true;
                for dx in -1..=1 {
                    for dz in -1..=1 {
                        w.set_block_with_metadata(x + dx, y - 1, z + dz, 1, 0, 2);
                        w.set_block_with_metadata(x + dx, y, z + dz, 119, 0, 2);
                        for h in 1..4 {
                            w.set_block_with_metadata(x + dx, y + h, z + dz, 0, 0, 2);
                        }
                    }
                }
            });
        };
        let (px, py, pz) = feet(&mut server);
        portal(&mut server, 0, px, py, pz);
        server.step();
        let t = server.host.server.net().ticks + 1;
        server.host.server.teleport_player_at(0, t, px as f64 + 0.5, py as f64, pz as f64 + 0.5, 0.0, 0.0);
        // (polled, not a fixed count: under a loaded verify the transfer can take longer)
        for _ in 0..400 {
            if c.dimension == 1 {
                break;
            }
            run_lagging(&mut server, &mut c, 1);
        }
        assert_eq!(c.dimension, 1, "the player reached the End ({:?})", c.respawns);
        run_lagging(&mut server, &mut c, 40);
        assert!(c.chunk_under_the_body(), "the End's chunks landed in the End's world");
        assert_eq!(c.world.dimension, 1);
        // the exit portal: a platform of portal blocks under the player in the End
        let eid = server.host.server.net().players[0].eid;
        let (ex, ey, ez) = server.host.server.with_end(|w| match w.entity_map.get(&eid) {
            Some(Entity::Player(p)) => (p.base.x.floor() as i32, p.base.shape.min_y.floor() as i32, p.base.z.floor() as i32),
            _ => panic!("the player is in the End"),
        });
        portal(&mut server, 1, ex, ey, ez);
        for _ in 0..100 {
            if c.credits {
                break;
            }
            run_lagging(&mut server, &mut c, 1);
        }
        assert!(c.credits, "game event 4 opened the credits");
        // (the respawn is at the world spawn, where the first portal stands: it goes before the player is back)
        let t = server.host.server.net().ticks + 1;
        server.host.server.world_edit_at(t, |w| {
            for dx in -1..=1 {
                for dz in -1..=1 {
                    w.set_block_with_metadata(px + dx, py, pz + dz, 0, 0, 2);
                }
            }
        });
        // (polled, not a fixed count: under a loaded verify the transfer can take longer)
        for _ in 0..400 {
            if c.dimension == 0 {
                break;
            }
            run_lagging(&mut server, &mut c, 1);
        }
        assert_eq!(c.dimension, 0, "the answer to the credits brought the player home ({:?})", c.respawns);
        run_lagging(&mut server, &mut c, 40);
        assert!(c.chunk_under_the_body(), "the overworld's chunks landed in the new overworld");
        assert_eq!(c.world.dimension, 0);
        // dies in the End: the death screen's Respawn is `ClientStatus 1`
        c.credits = false;
        c.creditsat = None;
        let (px, py, pz) = feet(&mut server);
        portal(&mut server, 0, px, py, pz);
        server.step();
        let t = server.host.server.net().ticks + 1;
        server.host.server.teleport_player_at(0, t, px as f64 + 0.5, py as f64, pz as f64 + 0.5, 0.0, 0.0);
        // (polled, not a fixed count: under a loaded verify the transfer can take longer)
        for _ in 0..400 {
            if c.dimension == 1 {
                break;
            }
            run_lagging(&mut server, &mut c, 1);
        }
        assert_eq!(c.dimension, 1);
        // (the respawn is at the world spawn, where this second portal stands: clear it, or a lagging run carries the
        // respawned player straight back into the End)
        let t = server.host.server.net().ticks + 1;
        server.host.server.world_edit_at(t, |w| {
            for dx in -1..=1 {
                for dz in -1..=1 {
                    w.set_block_with_metadata(px + dx, py, pz + dz, 0, 0, 2);
                }
            }
        });
        server.step();
        let t = server.host.server.net().ticks + 1;
        assert!(server.host.server.damage_player_at(0, t, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0));
        run_lagging(&mut server, &mut c, 10);
        c.remote.send_respawn();
        // (polled, not a fixed count: under a loaded verify the transfer can take longer)
        for _ in 0..400 {
            if c.dimension == 0 {
                break;
            }
            run_lagging(&mut server, &mut c, 1);
        }
        assert_eq!(c.dimension, 0, "the respawn put the player in the overworld ({:?})", c.respawns);
        assert!(c.chunk_under_the_body(), "the overworld's chunks landed after the respawn");
        assert_eq!(c.world.dimension, 0);
    }

    // ---- Q13: squids on land and at walls, against the live (integrated) server

    /// A stage near the player: a stone floor one below the feet, air above, a pond (water four deep, surface level with the floor).
    fn squid_stage(server: &mut mc_server::integrated::IntegratedServer, (px, py, pz): (i32, i32, i32)) {
        let t = server.host.server.net().ticks + 1;
        server.host.server.world_edit_at(t, |w| {
            let fill = |w: &mut World, x0: i32, y0: i32, z0: i32, x1: i32, y1: i32, z1: i32, id: i32| {
                for x in x0..=x1 {
                    for y in y0..=y1 {
                        for z in z0..=z1 {
                            w.set_block_with_metadata(x, y, z, id, 0, 2);
                        }
                    }
                }
            };
            fill(w, px - 2, py - 8, pz + 3, px + 20, py + 10, pz + 24, 0);
            fill(w, px - 2, py - 8, pz + 3, px + 20, py - 2, pz + 24, 1);
            fill(w, px - 2, py - 1, pz + 3, px + 20, py - 1, pz + 24, 1);
            // the pond: x px+10..px+16, z pz+5..pz+11
            fill(w, px + 10, py - 5, pz + 5, px + 16, py - 1, pz + 11, 9);
        });
        server.step();
    }

    fn squid_ids(server: &mut mc_server::integrated::IntegratedServer) -> Vec<i32> {
        use mc_core::entity::{Entity, MobKind};
        server.host.server.world.entity_map.values().filter_map(|e| match e {
            Entity::PathMob(m) if m.kind == MobKind::Squid => Some(m.base.network_id),
            _ => None,
        }).collect()
    }

    fn add_squid(server: &mut mc_server::integrated::IntegratedServer, x: f64, y: f64, z: f64) -> i32 {
        use mc_core::entity::{Entity, MobKind};
        let t = server.host.server.net().ticks + 1;
        let before = squid_ids(server);
        let mut m = server.host.server.world.new_animal(MobKind::Squid, x, y, z);
        mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 90.0, 0.0);
        assert!(server.host.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
        server.step();
        squid_ids(server).into_iter().find(|i| !before.contains(i)).expect("the new squid")
    }

    /// What the renderer interpolates for the squid with this network id, at a partial tick.
    fn squid_pose(c: &MiniClient, nid: i32, partial: f32) -> Option<[f32; 3]> {
        use mc_core::entity::Entity;
        let Entity::PathMob(m) = &c.remote.entities.map.get(&nid)?.entity else { return None };
        Some(crate::entity_render::squid_view(m, partial))
    }

    /// The squid's current pose, as the entity holds it.
    fn squid_current(c: &MiniClient, nid: i32) -> Option<[f32; 3]> {
        use mc_core::entity::Entity;
        let Entity::PathMob(m) = &c.remote.entities.map.get(&nid)?.entity else { return None };
        Some([m.squid.tentacle_rotation, m.squid.body_pitch, m.squid.body_roll])
    }

    /// Runs the live server and the client for `ticks` ticks and checks, every tick, that the squid is drawn from the previous tick's pose
    /// to this one's (partial 0 = the pose the frame before the tick ended on, 1 = the current pose), however many data packets rebuilt
    /// the entity on the way. Returns the number of data packets the client got and the number of ticks the pose changed.
    fn squid_draws_between_its_ticks(server: &mut mc_server::integrated::IntegratedServer, c: &mut MiniClient, nid: i32, ticks: usize) -> (u32, usize) {
        let data_before = c.remote.packets_in.get(&40).copied().unwrap_or(0);
        let mut last_now = squid_current(c, nid);
        let mut moved = 0;
        for t in 0..ticks {
            run(server, c, 1);
            let Some(now) = squid_current(c, nid) else { panic!("tick {t}: the squid is gone from the client") };
            if let Some(last) = last_now {
                for partial in [0.0f32, 0.3, 0.7, 1.0] {
                    let want = [0, 1, 2].map(|i| last[i] + (now[i] - last[i]) * partial);
                    assert_eq!(squid_pose(c, nid, partial).unwrap(), want, "tick {t}, partial {partial}: drawn from {last:?} to {now:?}");
                }
                if last != now {
                    moved += 1;
                }
            }
            last_now = Some(now);
        }
        (c.remote.packets_in.get(&40).copied().unwrap_or(0) - data_before, moved)
    }

    /// Q13: a squid dropped on dry land (its air runs down, so the server sends its data every three ticks) and one swimming along the
    /// walls and floor of a pond (touching a block flips it between wet and dry): the pose is drawn from the previous tick to this one
    /// across the data packets that rebuild the entity.
    #[test]
    fn a_squid_on_land_and_at_the_walls_of_a_pond_is_drawn_smoothly() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut server, mut c) = live_game(tmp.path());
        let feet_cell = feet(&mut server);
        squid_stage(&mut server, feet_cell);
        run(&mut server, &mut c, 10);
        let (px, py, pz) = feet_cell;
        let land = add_squid(&mut server, (px + 4) as f64 + 0.5, (py + 2) as f64, (pz + 8) as f64 + 0.5);
        let pond = add_squid(&mut server, (px + 13) as f64 + 0.5, (py - 3) as f64, (pz + 8) as f64 + 0.5);
        run(&mut server, &mut c, 3);
        let (data_packets, moved) = squid_draws_between_its_ticks(&mut server, &mut c, land, 90);
        assert!(data_packets >= 20, "the squid on land is rebuilt from its data ({data_packets} packets)");
        assert!(moved > 60, "and its pose moves ({moved} ticks)");
        let (_, moved) = squid_draws_between_its_ticks(&mut server, &mut c, pond, 160);
        assert!(moved > 100, "the pond's squid swims ({moved} ticks)");
    }

    /// Packet 131 (`handleMapData`) decoded on the wire into the client's map: a colour run (column, first row, colours), the decorations
    /// (type and rotation in one byte, x, z; the old ones go), the scale; an unknown item id is only logged; a map the client had none of
    /// is made by the first packet.
    #[test]
    fn packet_131_fills_the_clients_map_with_colours_icons_and_scale() {
        use std::io::Write;
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let conn = conn::Connection::open("127.0.0.1", port).unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        let mut remote = Remote::new(conn, "127.0.0.1", port as i32, "tester", settings());
        remote.phase = Phase::Play;
        let packets: [(i16, i16, Vec<u8>); 6] = [
            (358, 5, vec![2, 3]),
            // column 7 from row 10: 3 colours (one negative byte)
            (358, 5, vec![0, 7, 10, 8, 0xFC, 21]),
            // two icons: (type 1, rotation 15) at (-3, 100) and (type 7, rotation 2) at (127, -128)
            (358, 5, vec![1, 0x1F, 0xFD, 100, 0x72, 127, 0x80]),
            // the next icon packet replaces them: none
            (358, 5, vec![1]),
            // another map, made by its first packet
            (358, 6, vec![0, 127, 127, 9]),
            // not a filled map: logged only
            (359, 9, vec![2, 1]),
        ];
        let send = |peer: &mut std::net::TcpStream, (t, id, data): &(i16, i16, Vec<u8>)| {
            let mut out = mc_net::Out::new();
            mc_net::packets::MapData { type_: *t, id: *id, data: Some(data.clone()) }.write(&mut out).unwrap();
            peer.write_all(&[131]).unwrap();
            peer.write_all(&out.buf).unwrap();
        };
        let mut world = World::new(true);
        world.is_multiplayer = true;
        let give_up = std::time::Instant::now() + std::time::Duration::from_secs(60);
        for p in &packets[..3] {
            send(&mut peer, p);
        }
        while world.maps.get(&5).is_none_or(|m| m.decorations.is_empty()) && std::time::Instant::now() < give_up {
            remote.tick(&mut world);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let m = &world.maps[&5];
        assert_eq!(m.decorations.len(), 2);
        assert_eq!(m.decorations[0].0, "icon-0");
        assert_eq!(m.decorations[0].1, mc_core::world::MapDecoration { kind: 1, x: -3, z: 100, rotation: 15 });
        assert_eq!(m.decorations[1].0, "icon-1");
        assert_eq!(m.decorations[1].1, mc_core::world::MapDecoration { kind: 7, x: 127, z: -128, rotation: 2 });
        for p in &packets[3..] {
            send(&mut peer, p);
        }
        while !world.maps.contains_key(&6) && std::time::Instant::now() < give_up {
            remote.tick(&mut world);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        for _ in 0..20 {
            remote.tick(&mut world);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let m = &world.maps[&5];
        assert_eq!(m.scale, 3);
        assert!(m.decorations.is_empty(), "the next icon packet replaced them");
        for (row, want) in [(10, 8u8), (11, 0xFC), (12, 21)] {
            assert_eq!(m.colors[row * 128 + 7], want, "row {row}");
        }
        assert_eq!(m.colors[13 * 128 + 7], 0, "the run was 3 colours long");
        assert_eq!(m.colors.iter().filter(|&&c| c != 0).count(), 3);
        assert!(m.dirty);
        assert_eq!(world.maps[&6].colors[127 * 128 + 127], 9);
        assert_eq!(world.maps.len(), 2, "map 9 is not a filled map: nothing made");
    }

    /// `FilledMapItem.tick` is `!world.isMultiplayer`: the client's inventory tick makes no map and paints nothing; its stack keeps its damage.
    #[test]
    fn a_clients_filled_map_is_not_computed_locally() {
        let mut w = live_client_world();
        w.is_multiplayer = true;
        let mut body = crate::game::remote::make_remote_body("McLocal", false);
        body.inventory.items[0] = Some(mc_core::item::ItemStack::new(mc_core::world::maps::FILLED_MAP, 1, 4));
        body.selected_slot = 0;
        for _ in 0..5 {
            w.map_item_tick(&mut body, 0, true);
        }
        assert!(w.maps.is_empty(), "no data was made on the client");
        assert_eq!(body.inventory.items[0].as_ref().map(|s| s.metadata), Some(4));
    }

    /// The server's held map reaches the client through packet 131 alone (the integrated server, stepped): the scale first, the decorations,
    /// then the columns; once the player no longer holds it selected (nothing is painted any more) the client's colours, decorations and
    /// scale are the server's.
    #[test]
    fn a_held_map_reaches_the_client_through_the_server_packets() {
        use mc_core::entity::Entity;
        use mc_core::world::maps::FILLED_MAP;
        let tmp = tempfile::tempdir().unwrap();
        let (mut server, mut c) = live_game(tmp.path());
        let eid = server.host.server.net().players[0].eid;
        let set = |server: &mut mc_server::integrated::IntegratedServer, slot: i32, give: bool| {
            let t = server.host.server.net().ticks + 1;
            server.host.server.world_edit_at(t, |w| {
                if let Some(Entity::Player(p)) = w.entity_map.get_mut(&eid) {
                    if give {
                        p.inventory.items[0] = Some(mc_core::item::ItemStack::new(FILLED_MAP, 1, 0));
                    }
                    p.selected_slot = slot;
                }
            });
        };
        set(&mut server, 0, true);
        run(&mut server, &mut c, 60);
        assert!(c.world.maps.contains_key(&0), "the client got map_0");
        assert_eq!(c.world.maps[&0].scale, 3, "the scale packet");
        assert!(c.world.maps[&0].colors.iter().any(|&b| b != 0), "and colours");
        // (stop painting; the holder keeps its dirty columns and drains one a tick, the icons every 5th)
        set(&mut server, 1, false);
        run(&mut server, &mut c, 400);
        let ours = &c.world.maps[&0];
        let theirs = &server.host.server.world.maps[&0];
        assert_eq!(ours.scale, theirs.scale);
        assert_eq!(ours.colors, theirs.colors, "every column the server painted arrived");
        assert_eq!(ours.decorations.len(), theirs.decorations.len());
        for (a, b) in ours.decorations.iter().zip(theirs.decorations.iter()) {
            assert_eq!(a.1, b.1);
        }
        assert!(c.world.maps.len() == 1);
    }

    /// The bytes of a packet as the connection hands them on (the id, then the fields).
    fn raw_of<P: Packet>(p: &P) -> Raw {
        let mut o = mc_net::Out::new();
        p.write(&mut o).expect("the packet writes");
        let mut bytes = vec![p.id()];
        bytes.extend(o.buf);
        Raw::new(bytes)
    }

    /// `handlePlayerSleep` (17) and `handleEntityAnimation` 3 (P8-3): the packets reach the game as events naming the entity - the own
    /// player's id included, which is not in the table - and only action 0 of the sleep packet lies a player down.
    #[test]
    fn the_sleep_packet_and_the_wake_animation_become_events() {
        let mut remote = Remote::local(mc_server::integrated::MemoryPipe::new(), "McLocal", settings());
        let mut world = live_client_world();
        let mut ev = Vec::new();
        remote.apply(&raw_of(&PlayerSleep { id: 7, x: 8, y: 64, z: 9, action: 0 }), &mut world, &mut ev);
        assert!(matches!(ev.as_slice(), [Event::Sleep { id: 7, x: 8, y: 64, z: 9 }]), "{ev:?}");
        ev.clear();
        remote.apply(&raw_of(&PlayerSleep { id: 7, x: 8, y: 64, z: 9, action: 1 }), &mut world, &mut ev);
        assert!(ev.is_empty(), "{ev:?}");
        remote.apply(&raw_of(&EntityAnimation { id: 7, action: 3 }), &mut world, &mut ev);
        assert!(matches!(ev.as_slice(), [Event::WakeUp { id: 7 }]), "{ev:?}");
        ev.clear();
        remote.apply(&raw_of(&EntityAnimation { id: 7, action: 1 }), &mut world, &mut ev);
        assert!(ev.is_empty(), "{ev:?}");
    }
}

#[cfg(test)]
mod vehicle_correction_tests;
