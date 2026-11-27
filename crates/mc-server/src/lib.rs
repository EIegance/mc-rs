//! The server side of multiplayer, bug-for-bug: `PlayerManager` (a player joining), `ChunkMap` (which chunks a player
//! has, block changes sent to them), the connection's keep-alive, and the packet stream a player's connection receives.
//! Packets are encoded as the original does (`mc-net`); what the tests compare is the stream (tick, id, length, hash).
//!
//! The server's state lives in a [`Net`] owned by the world's hook slot (a player's `tick()` runs inside
//! `World.tickEntities`, the chunk map's inside `ServerWorld.tick`); [`Server`] is the handle.

pub mod chunk_map;
pub mod save_notice;
pub mod save_writer;
pub mod crash;
pub mod crash_watch;
pub mod data;
#[cfg(feature = "perf-layer")]
pub mod deferred;
pub mod dimension;
pub mod handler;
pub mod hardening;
pub mod host;
pub mod pause_empty;
pub(crate) mod local_clock;
pub mod shutdown_signal;
pub mod integrated;
pub mod lan;
pub mod tracker;
pub mod prec_net;

use mc_core::entity::{Entity, PlayerAbilities as Abilities, PlayerEntity};
use mc_core::world::{ServerHooks, World};
use mc_jvm::JavaRandom;
use mc_net::packets::*;
use mc_net::packets_gen::*;
use mc_net::{JString, Out, Packet};

pub use chunk_map::ChunkMap;
pub mod netio;
pub mod properties;
pub mod query;
pub mod rcon;
pub mod settings;
pub mod serverlog;
pub mod world_stamp;
pub mod console;
pub mod interact;
pub mod achievement_ext;
pub mod stats_survival;
pub mod ench_config_file;
pub mod vox_config_file;
pub mod dmd_config_file;
pub mod bedrock_config_file;
pub mod chat;
pub mod commands;
pub use mc_core::item_display_names as item_names;
pub mod menu_net;
pub mod respawn;
pub mod singleplayer;
pub mod skin_share;
pub mod ench_net;
pub mod pending_chunks;
pub mod vox_net;
pub mod sort_net;
pub mod vox_patrol_net;
pub mod ext_net;
pub mod spectator;
pub mod ragdoll;
pub mod chan_gate;
pub mod pick_net;
pub mod vehicle_net;
pub mod biome_net;
pub mod gen_net;
pub mod chunk_pace_net;
pub mod voice_net;
pub mod art_admin;
pub mod art_fallback;
pub mod art_limits;
pub mod art_net;
pub mod art_prune;
pub mod art_scan;
pub mod art_store;
pub mod art_validate;
pub mod disc_net;
pub mod sonar;
pub mod fallback_sub;
pub mod ids_net;
pub mod easel_net;
pub mod far_ring;
pub mod lod_service;

/// SAVE-FIX-D F10: keeps an unreadable `<name>.dat` as `<name>.dat.corrupt` (the next one as `.corrupt.1`, `.corrupt.2` ...: an earlier
/// copy is never overwritten). Returns the file written.
pub fn keep_unreadable_player_file(dir: &std::path::Path, name: &str, bytes: &[u8]) -> std::io::Result<std::path::PathBuf> {
    let mut bad = dir.join(format!("{name}.dat.corrupt"));
    let mut n = 0;
    while bad.exists() {
        n += 1;
        bad = dir.join(format!("{name}.dat.corrupt.{n}"));
    }
    std::fs::write(&bad, bytes)?;
    Ok(bad)
}

#[cfg(test)]
mod lod_service_tests;
pub mod shared_chunks;
#[cfg(test)]
mod shared_chunks_tests;
#[cfg(test)]
mod far_ring_bench;
#[cfg(test)]
mod pkg3_bench;
#[cfg(test)]
mod menu_viewer_tests;
#[cfg(test)]
mod far_ring_tests;
#[cfg(test)]
mod tracker_moved_tests;
#[cfg(test)]
mod fix_traveller_tests;
#[cfg(test)]
mod portal_death_tests;
#[cfg(test)]
mod deep_entities_tests;
#[cfg(test)]
mod dupe_tests;
#[cfg(test)]
mod fishing_dim_tests;
pub mod content_net;
pub mod proto2_net;
pub mod tickstat;
pub mod win_timer;
pub mod worldgen_admin;
#[cfg(test)]
mod played_tests;

/// A packet a connection was sent: when, what, and a hash of its bytes (the bytes themselves when short).
#[derive(Clone, Debug)]
pub struct Sent {
    pub tick: i32,
    pub id: u8,
    pub len: usize,
    pub hash: i64,
    pub bytes: Option<Vec<u8>>,
}

/// FNV-1a 64 over the bytes (the oracle's packet hash).
pub fn fnv(b: &[u8]) -> i64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &x in b {
        h = (h ^ x as u64).wrapping_mul(0x100000001b3);
    }
    h as i64
}

/// `ServerPlayerEntity.onUpdate` sends a player at most five chunks a tick (`list.size() < 5`).
pub const VANILLA_CHUNK_SEND_RATE: usize = 5;
/// The extension `chunk-send-rate` as a `Net` field: the setting while the performance layer is on, else vanilla's five. A view of 12 chunks
/// (625 columns) is 6.3 s of sending at five a tick; the setting's default is 12. The chunks are the same, only more of them go in a tick.
pub fn chunk_send_rate_for(setting: i32) -> usize {
    #[cfg(feature = "perf-layer")]
    if mc_core::perf::config().enabled {
        // (0 is Auto: the fixed rate is what a client without `MCRS|Chunks` is sent)
        return if setting <= 0 { FALLBACK_CHUNK_SEND_RATE } else { setting.clamp(VANILLA_CHUNK_SEND_RATE as i32, 40) as usize };
    }
    let _ = setting;
    VANILLA_CHUNK_SEND_RATE
}
/// `far-upload-limit` (Mbit/s, all players together; 0 = none) as bytes a tick.
pub fn far_upload_bytes_per_tick(mbit: i32) -> usize {
    mbit.max(0) as usize * 6_250
}
/// The fixed rate of a client that cannot ack when `chunk-send-rate` is Auto (the rate before Auto existed).
pub const FALLBACK_CHUNK_SEND_RATE: usize = 12;
/// The `Net` field `chunk_send_auto` for the setting: Auto (0) while the performance layer is on.
pub fn chunk_send_auto_for(setting: i32) -> bool {
    #[cfg(feature = "perf-layer")]
    if mc_core::perf::config().enabled {
        return setting <= 0;
    }
    let _ = setting;
    false
}
/// With Auto on a dedicated server: the raw chunk bytes a player may be sent in a tick (about 80 Mbit/s once compressed).
pub const REMOTE_CHUNK_BYTES_PER_TICK: usize = 1_536 * 1024;

/// `LocalConnection.tick` reads packets while `n-- >= 0` from `n = 2500`: 2501 per tick.
pub const MEMORY_PACKETS_PER_TICK: usize = 2501;
/// `RemoteConnection.tick` polls while `n-- >= 0` from `n = 1000`: 1001 per tick.
pub const SOCKET_PACKETS_PER_TICK: usize = 1001;

/// `MinecraftServer.getTimeMillis()` (`System.currentTimeMillis()`).
pub fn time_millis() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// `ServerPlayerEntity`'s connection side and `ServerPlayNetworkHandler`'s state.
#[derive(Debug)]
pub struct ServerPlayer {
    /// The connection (stays the same when a respawn gives the player a new entity).
    pub conn: u32,
    /// The entity's id in the world.
    pub eid: u64,
    /// `Entity.networkId`.
    pub network_id: i32,
    pub name: String,
    /// The address of the connection (`ServerPlayerEntity.getIp()`; None: no address, `getIp()` throws a NullPointerException,
    /// as for the oracle's in-process connections).
    pub ip: Option<String>,
    /// `pendingChunks` (a `LinkedList<ChunkPos>`).
    pub pending_chunks: pending_chunks::PendingChunks,
    /// The performance layer: packets sent whose compression is still on a worker (`deferred.rs`).
    #[cfg(feature = "perf-layer")]
    pub(crate) deferred: Vec<deferred::Deferred>,
    pub tracked_x: f64,
    pub tracked_z: f64,
    pub ping: i32,
    /// `ServerPlayNetworkHandler.ticks` and `lastKeepAliveUpdateTime`.
    pub handler_ticks: i32,
    pub last_keepalive: i32,
    /// Entities to tell the client about the removal of (`removedEntities`).
    pub removed_entities: Vec<i32>,
    pub sent: Vec<Sent>,
    /// Network mode: the bytes to put on the socket (each packet: the id, then the body).
    pub outbox: Vec<u8>,
    /// `ServerPlayNetworkHandler`: `teleported`, the teleport target, `moved`, `floatingTime`.
    pub teleported: bool,
    pub teleport_target: (f64, f64, f64),
    pub moved: bool,
    pub floating_time: i32,
    /// `Entity.dimension`: which world the player's entity is in (0 the overworld, -1 the Nether).
    pub dim: i32,
    /// `ServerPlayerEntity.leavingTheEnd`: the player went through the exit portal and waits for the credits to end (the
    /// client's respawn request brings it back); the entity it had, as the handler left it (`respawn` copies from it).
    pub leaving_the_end: bool,
    pub leaving_stash: Option<Box<PlayerEntity>>,
    /// `ServerPlayerEntity`: what the client was last told (`lastHealth` ...).
    pub last_health: f32,
    pub last_hunger: i32,
    pub was_hungry: bool,
    pub last_sent_xp: i32,
    /// `ServerPlayerEntity.completeHealth` (`Float.MIN_VALUE`): health plus absorption as the `health` criterion last saw it.
    pub complete_health: f32,
    /// Packets the client sent that are still to be read by the handler: (tick to read at, bytes with the id).
    pub incoming: Vec<(i32, Vec<u8>)>,
    /// The bytes in `incoming` (the queue's limit).
    pub incoming_bytes: usize,
    /// An integrated game's use packets' cursors as the client's packet objects held them, in order (`LocalConnection` passes the object, so
    /// `(int)(faceX * 16.0F)` never rounds them): `handle_player_use` takes the front one when it quantizes to what the bytes say.
    pub exact_use: std::collections::VecDeque<[f32; 3]>,
    /// Network mode: how much of the outbox was sent before the connection closed (a 255 `handleDisconnect`, or the handler's own
    /// `disconnect`): `LocalConnection.send` drops everything after it. Set on the player when it leaves.
    pub closed_at: Option<usize>,
    /// ROBUST-NET: the outbox of a socket connection reached [`MAX_TICK_OUTBOX`] inside one tick; what came after was dropped and the socket layer
    /// closes the connection at its next write (`disconnect.overflow`).
    pub send_overflow: bool,
    /// ROBUST-NET (audit 1122 #7): the bytes of packets that are not chunk data in the outbox since it was last emptied (counted against [`MAX_TICK_ANSWER_OUTBOX`]).
    pub answer_bytes: usize,
    /// The bytes handed to the socket and not yet written at the end of the last flush (set by the transport; the far ring keeps it small so a real
    /// chunk is not queued behind far data).
    pub write_backlog: usize,
    /// A memory connection's 255 was read (`handleDisconnect` closed the connection): once the tick's packets are handled
    /// `onDisconnect` runs (the socket layer never sets this: it ends a connection by itself).
    pub close_requested: bool,
    /// The player's connection is a memory connection (`LocalConnection`: the integrated server's owner), not a socket: its
    /// handler keeps handling the queue after a kick, a packet's exception is a crash, 2501 packets are read per tick.
    pub memory: bool,
    /// `ServerPlayNetworkHandler.disconnected`: set by `disconnect` and by `onDisconnect` (the player has left the list).
    pub disconnected: bool,
    /// `interactionManager`'s mining state.
    pub interaction: interact::Interaction,
    /// The player menu's tracked stacks (`Menu.trackedStacks`, 45 slots).
    pub menu_tracked: Vec<Option<mc_core::item::ItemStack>>,
    /// `ServerPlayNetworkHandler.messageCooldown`.
    pub message_cooldown: i32,
    /// `ServerPlayNetworkHandler.dropItemCooldown` (the creative menu's drops, packet 107).
    pub drop_item_cooldown: i32,
    /// `ServerPlayerEntity.chatVisibility` (0 everything, 1 commands only, 2 hidden).
    pub chat_visibility: i32,
    /// `keepAliveTime`, `savedKeepAliveTime`: when and which keep-alive id was last sent (network mode measures the ping).
    pub keepalive_sent: Option<(std::time::Instant, i32)>,
    /// The keep-alive is queued and its bytes are not written yet: the write stamps its send time (what the wire sees, not the tick).
    pub keepalive_unwritten: bool,
    /// `InventoryMenu.isSynced(player)` of the current menu (and of the player's own while another is open), the rejected
    /// clicks' ids by menu (`transactions`), `ServerPlayerEntity.menuId` (the last menu number given), the open menu's
    /// id (0: the player's own) and its tracked stacks.
    pub menu_synced: bool,
    pub own_synced: bool,
    pub transactions: Vec<(i32, i16)>,
    pub menu_counter: i32,
    pub open_id: i32,
    /// The dimension an open window's container is in when it is not the player's (the player changed dimension with the window open:
    /// `(window id, dimension)`); the chest's viewer count is still that world's to take back when the window closes.
    pub menu_dim: Option<(i32, i32)>,
    pub open_tracked: Vec<Option<mc_core::item::ItemStack>>,
    /// An open furnace menu's last sent properties (cook, fuel, total fuel time).
    pub furnace_props: [i32; 3],
    /// `MCRS|Skin` (extension, `skin_share`): the client registered the channel, the skin it uploaded (the 64x32 RGBA sheet) and how
    /// many uploads it made.
    pub skin_channel: bool,
    /// `MCRS|Ench` (ENCH-4, extension): the client registered the channel and was sent the Config; it acknowledged it (ext-capable).
    pub ench_registered: bool,
    pub ench_capable: bool,
    /// `MCRS|Vox` (the Balanced Villager Overhaul, extension): the client registered the channel and was sent the Hello.
    pub vox_registered: bool,
    /// `server-hardening` (audit 1115): the tick of the player's last village edit, and of its last voice state / group change (at most one each per
    /// [`hardening::VOX_EDIT_GAP`] / [`hardening::VOICE_GAP`] ticks).
    pub vox_edit_tick: i32,
    pub voice_change_tick: i32,
    /// VOICE: the player's REGISTER listed `MCRS|Voice` (kept with voice off, so an Open to LAN that starts the relay later can register it), and a State
    /// change that the one-per-second gate held back from the broadcast (flushed by `voice_publish`).
    pub voice_listed: bool,
    pub voice_state_pending: bool,
    pub art_action_tick: i32,
    /// `server-hardening` (audit 1122 #1): the tick of the player's last Guards-tab patrol edit (at most one per [`hardening::VOX_EDIT_GAP`] ticks).
    pub vox_patrol_tick: i32,
    /// `server-hardening` (audit 1122 #3): the ticks of the player's last art upload start and My Art listing.
    pub art_begin_tick: i32,
    pub art_list_tick: i32,
    /// `server-hardening`: the tick of the last accepted Proto2 deep-view toggle, and the tab completions answered in the tick `tab_tick`.
    pub deep_toggle_tick: i32,
    /// Packets audit 1125 S1: the tick of the last Proto2 bounds echo taken.
    pub bounds_echo_tick: i32,
    pub tab_tick: i32,
    pub tab_count: u8,
    /// `server-hardening` (audit 1122 #6): the REGISTER messages of the connection taken so far.
    pub register_count: u8,
    /// `MCRS|Vox.Enter` (A3-4): the client listed it, so it is sent Title kind 2 (the village entered); the throttle of those titles.
    pub vox_enter: Option<crate::vox_net::EnterTracker>,
    /// The client lists `MCRS|Vox.Setup`: it draws the Ledger setup screen (2026-11-15).
    pub vox_setup: bool,
    /// VOX-UI: the client listed `MCRS|Vox.Station`: a right-click on a function-less workstation shows it the station screen.
    pub vox_station: bool,
    /// The world time of the last SetupAsk answered (an ask is answered at most every 5 ticks).
    pub vox_setup_at: i64,
    /// VOX-UI (review): the world time of the last Station message sent (a held right-click repeats every 4 ticks: one scan per 5 ticks at most).
    pub vox_station_at: i64,
    /// VOX: the world tick of the last Inspect this player was answered (audit 1115 #10: one scan of the world per 5 ticks at most).
    pub vox_inspect_at: i64,
    /// VOX (sync audit 1116 #8): the same for an Ask (its own stamp: the Economy tab's poll must not swallow a click on the Villagers tab).
    pub vox_ask_at: i64,
    /// VOX (A5-7): the village record of the Ledger UI this player has open (-1: none); a Stores Ask answers for it.
    pub vox_ledger_village: i32,
    /// `MCRS|Sort` (EXT-SORT-8, extension): the client registered the channel and was sent `Hello`, and the tick of its last accepted or refused Apply.
    pub sort_registered: bool,
    pub sort_last_tick: i32,
    /// `MCRS|Sonar` (SPAWN-SONAR): the client listed the channel in its `REGISTER`, so it knows the Sonar block (level 31, `ids_net`) and gets the ping data.
    pub sonar_registered: bool,
    /// FALLBACKS (`ids_net`): what the client announced on `MCRS|Ids` (its `COMPAT`), whether it listed `MCRS|Ext`, and the level they make (0 before any `REGISTER`: a vanilla
    /// client). Below `mc_core::fallback::sub_ceiling()` everything sent is rewritten to what the client knows (`fallback_sub`).
    pub fb_announced: Option<u32>,
    pub fb_ext: bool,
    pub fb_vox: bool,
    /// The real stacks of the creative slots this (stand-in-holding) client cleared lately: what it sends back as a stand-in is put back as the real stack (`menu_net`).
    pub fb_creative_cleared: Vec<mc_core::item::ItemStack>,
    pub fb_level: u32,
    /// Packets audit 1125 M1: the lowest level a rise since the last resend came from (the resend is pending), the tick of the last resend, the rises taken and the resends done.
    pub fb_resend_from: Option<u32>,
    pub fb_resend_tick: i32,
    pub fb_rises: u8,
    pub fb_resends: u32,
    /// The entities (ids) that are not sent to this client (`EntityFallback::Marker`): none of their later packets is sent either.
    pub fb_hidden: std::collections::HashSet<i32>,
    /// ENCH-5: the last anvil quote line sent to a vanilla client as chat and the tick it was sent (at most one line a second).
    pub ench_quote_text: String,
    pub ench_quote_tick: i32,
    /// The newest quote line held back by that limit with the window it belongs to; sent once the window is over (`ench_quote_flush`).
    pub ench_quote_pending: Option<(i32, String)>,
    pub skin: Option<Vec<u8>>,
    pub skin_uploads: u8,
    /// `MCRS|Proto2` (WG-D5): the protocol v2 negotiation and the band sections this client has (see `proto2_net`).
    pub v2: proto2_net::V2Link,
    /// `MCRS|Biomes` (WG-E2): the band biome definitions this client has (see `biome_net`).
    pub biomes: biome_net::BiomeLink,
    /// `MCRS|Gen` (SEEDGEN-LOD S3): the client registered the channel and has the world's generator message (see `gen_net`).
    pub gen: gen_net::GenLink,
    /// `MCRS|Chunks` (HZ-2): the client registered the channel and the send rate its acks adapt (see `chunk_pace_net`).
    pub pace: chunk_pace_net::PaceLink,
    /// `MCRS|Sugg` (CMD-SUGGEST): the client registered the channel (it got the Hello), and its requests of the current tick (tick, count).
    pub sugg_registered: bool,
    /// The gated extension channels (`chan_gate::CH_*`) the client listed in its `REGISTER`: a message on one of them goes only to a player that did.
    pub channels: u8,
    /// `MCRS|Prec` (MOB-WALL-SNAP): the client registered the channel; the residuals of this tick (see `prec_net`).
    pub prec: prec_net::PrecLink,
    /// `MCRS|Zstd` (ZSTD-WIRE): the client registered the channel, so its chunk data may be zstd frames.
    pub zstd_wire: bool,
    pub sugg_budget: (i32, u8),
    /// `MCRS|Far` (SRV-RD): the client registered the channel and told its render distance; the chunks it holds past the real view (see `far_ring`).
    pub far: far_ring::FarLink,
    /// `MCRS|Lod` (LOD-SERVER-CACHE): the client said Hello; the distant-terrain nodes it asked for and holds (see `lod_service`).
    pub lod: lod_service::LodLink,
    /// `MCRS|Content` (ST-3): the content packs this client was offered (see `content_net`).
    pub content: content_net::ContentLink,
    pub(crate) content_offer: Option<std::sync::Arc<mc_content::wire::ServerOffer>>,
    /// `ServerPlayerEntity.lastActionTime` (`getTimeMillis()` at the last packet that counts as an action; 0: none yet).
    pub last_action_ms: i64,
}

impl ServerPlayer {
    /// A player record for a new connection (nothing sent, nothing received yet).
    pub(crate) fn new(conn: u32, network_id: i32, name: String, dim: i32) -> Self {
        Self {
            conn,
            eid: 0,
            network_id,
            name,
            ip: None,
            pending_chunks: Default::default(),
            far: Default::default(),
            lod: Default::default(),
            #[cfg(feature = "perf-layer")]
            deferred: Vec::new(),
            tracked_x: 0.0,
            tracked_z: 0.0,
            ping: 0,
            handler_ticks: 0,
            last_keepalive: 0,
            removed_entities: Vec::new(),
            sent: Vec::new(),
            outbox: Vec::new(),
            teleported: true,
            teleport_target: (0.0, 0.0, 0.0),
            moved: false,
            floating_time: 0,
            dim,
            leaving_the_end: false,
            leaving_stash: None,
            last_health: -1.0E8f32,
            last_hunger: -99999999,
            was_hungry: true,
            last_sent_xp: -99999999,
            complete_health: f32::from_bits(1),
            incoming: Vec::new(),
            incoming_bytes: 0,
            exact_use: std::collections::VecDeque::new(),
            close_requested: false,
            memory: false,
            disconnected: false,
            closed_at: None,
            send_overflow: false,
            answer_bytes: 0,
            write_backlog: 0,
            interaction: Default::default(),
            menu_tracked: vec![None; 45],
            message_cooldown: 0,
            drop_item_cooldown: 0,
            chat_visibility: 0,
            keepalive_sent: None,
            keepalive_unwritten: false,
            menu_synced: true,
            own_synced: true,
            transactions: Vec::new(),
            menu_counter: 0,
            open_id: 0,
            menu_dim: None,
            open_tracked: Vec::new(),
            furnace_props: [0; 3],
            skin_channel: false,
            ench_registered: false,
            vox_registered: false,
            vox_edit_tick: i32::MIN / 2,
            voice_change_tick: i32::MIN / 2,
            voice_listed: false,
            voice_state_pending: false,
            art_action_tick: i32::MIN / 2,
            vox_patrol_tick: i32::MIN / 2,
            art_begin_tick: i32::MIN / 2,
            art_list_tick: i32::MIN / 2,
            deep_toggle_tick: i32::MIN / 2,
            bounds_echo_tick: i32::MIN / 2,
            tab_tick: i32::MIN / 2,
            tab_count: 0,
            register_count: 0,
            vox_enter: None,
            vox_setup: false,
            vox_station: false,
            vox_setup_at: i64::MIN,
            vox_station_at: i64::MIN,
            vox_inspect_at: i64::MIN,
            vox_ask_at: i64::MIN,
            vox_ledger_village: -1,
            ench_capable: false,
            sort_registered: false,
            sort_last_tick: i32::MIN / 2,
            sonar_registered: false,
            fb_announced: None,
            fb_ext: false,
            fb_vox: false,
            fb_creative_cleared: Vec::new(),
            fb_level: mc_core::fallback::VANILLA_LEVEL,
            fb_resend_from: None,
            fb_resend_tick: i32::MIN / 2,
            fb_rises: 0,
            fb_resends: 0,
            fb_hidden: Default::default(),
            ench_quote_text: String::new(),
            ench_quote_tick: i32::MIN,
            ench_quote_pending: None,
            skin: None,
            skin_uploads: 0,
            v2: Default::default(),
            biomes: Default::default(),
            gen: Default::default(),
            pace: Default::default(),
            sugg_registered: false,
            channels: 0,
            prec: Default::default(),
            zstd_wire: false,
            sugg_budget: (i32::MIN, 0),
            content: Default::default(),
            content_offer: None,
            last_action_ms: 0,
        }
    }
}

/// The most data bytes of one plugin message (packet 250) the reader takes (`size < 32767`).
pub const MAX_PLUGIN_PAYLOAD: usize = 32766;
/// ROBUST-NET: the most bytes a socket player's outbox may gather inside one tick (a login chunk burst is some MB; 1001 queued big answers are
/// hundreds). Past it the connection is closed with "disconnect.overflow" and nothing more is kept for it.
pub const MAX_TICK_OUTBOX: usize = 64 * 1024 * 1024;
/// ROBUST-NET (audit 1122 #7): the most bytes of one tick's packets other than chunk data (51, 56): answers, plugin messages, chat. A request that is answered with far
/// more than it cost (a listing, a tab completion) forced 64 MB of allocation a tick per connection before the overflow kick; a real tick sends well under 1 MB of these.
pub const MAX_TICK_ANSWER_OUTBOX: usize = 8 * 1024 * 1024;

/// A dimension waiting out of the server's world slot (see [`Net::other`]).
pub struct OtherDimension {
    pub world: World,
    pub chunk_map: ChunkMap,
    pub entity_map: tracker::EntityMap,
}

/// A transport's mid-tick flush of one player's outbox ([`Net::eager_flush`]).
pub type EagerFlush = std::rc::Rc<dyn Fn(&mut Net, usize)>;

/// The server's state (see the module comment).
pub struct Net {
    /// `MinecraftServer.ticks`.
    pub ticks: i32,
    pub players: Vec<ServerPlayer>,
    pub chunk_map: ChunkMap,
    pub entity_map: tracker::EntityMap,
    /// The dimensions that are not in the server's world slot just now - the Nether and the End while the overworld is
    /// there, and so on - each with its chunk map and entity tracker (which `chunk_map` / `entity_map` hold for the world in
    /// the slot): see [`Net::swap_to`]. Empty when the server has the overworld only.
    pub others: Vec<Box<OtherDimension>>,
    /// The overworld's time as it was when it last left the slot (the other dimensions read it: `DerivedWorldData`).
    pub overworld_time: (i64, i64),
    /// The overworld's played time (the F3 day counter) as of the last tick: what the other dimensions' and the logins' `MCRS|Day` carry.
    pub played_cache: i64,
    /// A player changing dimension keeps its synced data and attribute changes across the tracker's removal and the new
    /// one's addition: set before the removal, taken by the addition.
    pub(crate) carry_tracking: bool,
    pub(crate) carried_tracking: Option<(mc_net::packets::SyncedData, Vec<(&'static str, f64)>)>,
    /// Identity hashes of the (maxHealth, movementSpeed) attribute instances of living entities, by network id (the oracle
    /// records them: `HashSet` order of the instances is by identity).
    pub attr_hashes: std::collections::HashMap<i32, (i32, i32)>,
    /// The identity hash of a horse's jump strength attribute instance, by network id (the probe's `horsehash`).
    pub jump_hashes: std::collections::HashMap<i32, i32>,
    /// `server.properties`: `max-players`, `spawn-protection`.
    pub max_players: i32,
    pub spawn_protection: i32,
    /// `ServerPlayNetworkHandler.random` (static, unseeded in vanilla).
    pub keepalive_random: JavaRandom,
    /// server.properties `allow-flight` (`MinecraftServer.isFlightAllowed`, false by default).
    pub allow_flight: bool,
    ping_update_time: i32,
    /// Keep the bytes of packets up to this length in the log.
    pub keep_bytes_up_to: usize,
    /// The buffer a packet is encoded into (kept between sends: one allocation per packet before).
    pub(crate) send_scratch: Vec<u8>,
    /// A direct-mapped guess of the index in `players` of a network id (see [`Net::player_index_of`]).
    pub(crate) player_slot: Vec<(i32, u32)>,
    /// Real sockets: packets go to each player's outbox and are not logged.
    pub net_mode: bool,
    /// Tests that compare no entity packets: any fixed identity hash will do for an entity's attributes.
    pub arbitrary_attr_hashes: bool,
    /// The extension `server-relight`: when `Some`, every light resend is logged here as (tick, cx, cz, sections) (tests).
    pub light_resend_log: Option<Vec<(i32, i32, i32, i32)>>,
    /// The extension `server-relight`: (resends, sections, lazy sections, compressed bytes sent) of the light resend pass (benches).
    pub light_resend_stats: [u64; 4],
    /// The players that left, with their packet logs (not kept in network mode).
    pub departed: Vec<ServerPlayer>,
    /// The entity ids a respawned player's connection had before (the old player object, which things that were made by it still
    /// hold, belongs to the handler that now serves the new one): old entity id -> connection.
    pub(crate) former_eids: std::collections::HashMap<u64, u32>,
    /// Between ticks (a login, a lost connection): the tick the packets are logged at.
    log_tick: Option<i32>,
    /// `AlphaWorldStorage.playerDataDir` (`players/`): player files are read on login and written on leaving / saving.
    pub player_dir: Option<std::path::PathBuf>,
    /// SAVE-LOAD-FIX M2: names whose `players/NAME.dat` exists but could not be read at the login: their file is never written (the
    /// player joined without its data; saving would replace the real file). A later login that reads the file clears the name.
    pub unreadable_player_files: std::collections::HashSet<String>,
    /// The minute scan of the saved players' spawn points (VOX A4-6): only changed files are read again.
    pub(crate) saved_spawns: vox_net::SavedSpawnCache,
    /// Console lines queued for the end of the tick's worlds (`DedicatedServer.queueCommand`; `console::run`).
    pub pending_console: Vec<String>,
    /// Test hook (crash safety): handling a packet with this id panics, with the player taken out of the world's entity map.
    pub test_panic_packet: Option<u8>,
    /// Test hook (crash safety): the server tick with this number panics.
    pub test_panic_tick: Option<i32>,
    /// Test hook (crash safety): the first server tick with this number or a later one at which a player is logged in panics (a test
    /// that logs a player in over a real socket cannot know how many ticks a loaded machine needs for it).
    pub test_panic_tick_with_player: Option<i32>,
    /// The next connection number.
    pub next_conn: u32,
    /// The integrated server's `ServerPlayNetworkHandler.onDisconnect` calls (a memory connection that ended): the names, kept
    /// while `track_connection_losses` is set (the owner's ends the server). The dedicated server leaves it off.
    pub connection_losses: Vec<String>,
    pub track_connection_losses: bool,
    /// The integrated server's Open to LAN (`IntegratedServer.publish`): the listener and the pinger. Shared with the client's pipe handling.
    pub lan: Option<std::rc::Rc<std::cell::RefCell<lan::LanHost>>>,
    /// Hands a player's outbox to the transport in the middle of a tick ([`Net::flush_now`]); set by the integrated server's pipe and the socket
    /// listener, none in log mode. In vanilla a packet is on the connection's queue the moment `sendPacket` returns and the client's thread reads
    /// it while the server thread goes on; here the outboxes are written once per tick, so a packet sent before something that takes long (the
    /// dimension change: the portal search and the chunks it generates) would reach the client only after it.
    pub eager_flush: Option<EagerFlush>,
    /// Commands (D208): `PlayerManager.ops` (lower-cased names), the permission level operators have
    /// (`op-permission-level`), whether this is a dedicated server (else an integrated one), `isSingleplayer()`, the world's
    /// `allowCommands` (cheats), the integrated server's user, `PlayerManager.allowCommands`.
    pub ops: mc_jvm::JavaHashMap<()>,
    pub op_level: i32,
    pub dedicated: bool,
    pub singleplayer: bool,
    pub cheats: bool,
    pub single_user: String,
    pub allow_commands: bool,
    /// `MinecraftServer.areCommandBlocksEnabled()` (`enable-command-block`): the `MC|AdvCdm` editor works only with it.
    pub command_blocks: bool,
    /// The command block whose command runs now (`CommandBlockBlockEntity` as the `CommandSource`): [`commands::Source::Block`].
    pub(crate) block_source: Option<commands::BlockSource>,
    /// `share-skins` (extension): the server takes the skins of registered Rust clients and relays them (`skin_share`).
    pub share_skins: bool,
    /// `lod-share-worldgen` (extension, SEEDGEN-LOD S3): a Rust client that registered `MCRS|Gen` is sent the world's seed, bounds and generator config, so it
    /// builds the distant terrain of unexplored land itself (`gen_net`). Default true.
    pub lod_share_worldgen: bool,
    /// The wire form of the overworld's generator as last made (`gen_net`).
    pub(crate) gen_cache: Option<gen_net::GenCache>,
    /// `sort-assist` (extension, EXT-SORT-8): a Rust client that registered `MCRS|Sort` is sent `Hello` and may sort a window in one step (`sort_net`).
    pub sort_assist: bool,
    /// `chunk-send-rate` (extension): how many chunks a player is sent each tick while its view fills in. [`VANILLA_CHUNK_SEND_RATE`] (5) is vanilla and what
    /// a bare `Net` has; the hosts set [`chunk_send_rate_for`] of the setting.
    pub chunk_send_rate: usize,
    /// VOICE (V2, extension): the proximity voice relay when the server runs it (`voice-enabled`); None is vanilla and every voice entry point returns at once.
    pub voice: Option<voice_net::VoiceState>,
    /// The voice settings an Open to LAN starts the relay with (the integrated server's; disabled unless the client's `voice_lan` is on).
    pub voice_cfg: voice_net::VoiceConfig,
    /// CUSTOM-ART (A2, extension `ca-enabled`): the `MCRS|Art` store and transfers; disabled (every entry point returns at once) unless the host opened a store.
    pub art: art_net::ArtState,
    /// ART-MANAGE M5: the uses scan that is running (`art scan`), and who asked for it.
    pub art_scan: Option<(art_scan::LiveScan, commands::Source)>,
    /// CUSTOM-ART discs: the Custom Discs playing in jukebox, for the players who arrive mid-song (`disc_net`).
    pub discs: disc_net::Discs,
    /// SPAWN-SONAR: the running scans of Sonar pings (`sonar`).
    pub sonar: sonar::SonarState,
    /// `chunk-send-rate` Auto (HZ-2): a client that registered `MCRS|Chunks` is sent chunks by its acks ([`chunk_send_auto_for`]); `chunk_send_rate` is
    /// the fixed rate for the others. A bare `Net` is not paced.
    pub chunk_send_auto: bool,
    /// HZ-4: the bulk chunk packet (`WorldChunks`) of a memory connection carries its data uncompressed (a 0 byte, then the raw bytes: `data::store_uncompressed`);
    /// the client's decoder tells it from zlib by that byte. Sockets always get zlib. Set by the client's `setup` from `local_chunks_raw`.
    pub memory_raw_chunks: bool,
    /// With Auto: the most raw (uncompressed) chunk bytes a player is sent in a tick, for a thin link (0: no cap, the integrated server).
    pub chunk_bytes_cap: usize,
    /// `max-lod-render-distance` (SRV-RD, extension, 0 = off = vanilla): the farthest chunk, past `view-distance`, a client is sent from the save (`far_ring`).
    pub far_max: i32,
    /// `far-upload-limit` (SRV-RD slice C): the most far-ring bytes a tick all players together are sent (0: no limit; a bare `Net` and the integrated server have none).
    pub far_upload_bytes_per_tick: usize,
    /// The server-wide far byte bucket, the tick it was last refilled, and each active player's share of it this tick (`far_ring`).
    pub(crate) far_credit: i64,
    pub(crate) far_credit_tick: i32,
    pub(crate) far_share: i64,
    /// The view distance the server should have now: a live change ([`Server::set_view_distance`]) is made by every dimension's chunk map at its next
    /// tick (`chunk_map_resize_view`); equal to the chunk map's own while nothing changes.
    pub wanted_view: i32,
    /// Reader threads of the far ring.
    pub far_threads: usize,
    /// The far ring's brake: it follows the server's tick times.
    pub far_brake: mc_net::far_ring::Brake,
    pub(crate) far_pool: Option<std::sync::Arc<far_ring::FarPool>>,
    /// The last ring ticket handed out (`far_ring`: reader results are routed by it; unique over every player and dimension).
    pub(crate) far_ticket: u64,
    pub far_stats: far_ring::FarStats,
    /// Set around the one send of a packet that needs no `fallback_sub` rewrite (a far chunk of vanilla ids only).
    pub(crate) fb_skip: bool,
    /// `lod-server-cache` (LOD-SERVER-CACHE, extension, needs `max-lod-render-distance` above 0): the server keeps an on-disk LOD store of the world and sends
    /// distant-terrain sections to clients that ask (`lod_service`). Off: no thread, no file, no message.
    pub lod_cache: bool,
    pub(crate) lod_svc: Option<lod_service::LodService>,
    /// The service is being opened on a thread (`lod_service`, audit S5).
    pub(crate) lod_opening: Option<std::sync::mpsc::Receiver<std::io::Result<lod_service::LodService>>>,
    /// The raw bytes of the chunks the last bulk packet carried (what the pacer measures a chunk by).
    pub(crate) chunks_raw_last: usize,
    /// `announce-achievements` (EXT-ACH, extension, default off): a first achievement is announced in chat (`achievement_ext.rs`).
    pub announce_achievements: bool,
    /// `stats-survival-only` (STATS-SURVIVAL, extension, default off): the statistics of a player who is not in survival do not count (`stats_survival.rs`).
    pub stats_survival_only: bool,
    /// `entity-net-smooth` (MOB-WALL-SNAP, extension, default off here, on from the settings): a client that registered `MCRS|Prec` is sent the exact position
    /// of each entity its tracker moves (`prec_net`). Off sends nothing.
    pub entity_net_smooth: bool,
    pub fix_traveller_position: bool,
    /// `fix-traveller-position` (extension, default on in the servers, off in the core): a player who changed dimension is put at its
    /// placed position for its watchers at once (`tracker_sync_placed_player`); off is vanilla's misplaced spawn.
    /// `spectator-mode` (SPECTATOR, extension, default on in the servers, off in the core): game mode 3 exists (`/gamemode spectator`,
    /// `/defaultgamemode`, a saved `playerGameType` 3); off is vanilla's three modes (`spectator.rs`).
    pub spectator_mode: bool,
    /// `ragdoll-physics` (RAGDOLL V2, extension, default on in the servers, off in the core): the ragdoll key's collapse is simulated here and
    /// streamed on `MCRS|Ragdoll` (`ragdoll/`).
    pub ragdoll_physics: bool,
    /// `ragdoll-mob-death-odds` (RAGDOLL V2): a mob a player kills dies as a ragdoll, 1 in this (0 = never, the core's default).
    pub ragdoll_mob_odds: u32,
    /// The ragdolls by network id (players and mob corpses), and each player's `MCRS|Ragdoll` messages in the current second.
    pub(crate) ragdolls: std::collections::BTreeMap<i32, ragdoll::Ragdoll>,
    pub(crate) ragdoll_rate: std::collections::HashMap<i32, (i32, u8, bool)>,
    /// `server-hardening` (extension, default on in the servers, off in the core): the limits of `hardening.rs` on what one client can ask of the server in
    /// a packet: a move that is too far, a far block use that would load chunks, a book of too many pages. Off is vanilla 1.6.4.
    pub hardening: bool,
    /// `network-io-threads` (NIO-3, extension; the servers read it from their settings, the core's default is off = inline): the transport a LAN game's listener
    /// opens with ([`lan::LanHost::publish`]); `mc_serve` reads the setting itself when it binds.
    pub network_io_threads: bool,
    /// `modern-commands` (COMMANDS, extension, default on in the servers, off in the core): `/locate`, `/setblock`, `/fill`, `/clone`, `/summon` of any
    /// entity, names for ids in `/give` `/effect` `/enchant`, `/kill` with a target, `/time query`, `/tp` with a rotation (`commands/modern.rs`); off is
    /// vanilla's command set.
    pub modern_commands: bool,
    /// `content-packs` (ST-5, extension): the world's content packs are loaded; `/summon <pack:name>` exists only while it is on.
    pub content_packs: bool,
    /// The names of the players in game mode 3 (`spectator.rs`), for the tab list (`MCRS|Spec`).
    pub spectators: Vec<String>,
    /// SAVE-AUDIT 1115 (3): players whose file said mode 3 while `spectator-mode` is off; the file keeps the 3 (`spectator.rs`).
    pub kept_spectators: Vec<String>,
    /// SAVE-AUDIT 1115 (8): the `Riding` compound of a player's file that did not read, by player name; written back by `save_player`.
    pub kept_riding: std::collections::HashMap<String, mc_core::nbt::NbtCompound>,
    /// `enchanting-rework` (ENCH-1, extension, default off = None): the rework's parameters. Inert: nothing reads them yet.
    pub ench_config: Option<std::sync::Arc<mc_core::ench_ext::EnchConfig>>,
    /// `modern-trapdoors` is on: a client that registers `MCRS|Ext` is told so (`ext_net`). Off = nothing is sent.
    pub modern_trapdoors: bool,
    /// `craft-shift-into-grid` is on: a client that registers `MCRS|Ext` is told the grid shift-click is served (`ext_net`).
    pub craft_shift_grid: bool,
    /// The backports in force ([`Server::set_backports`]): a client that registers `MCRS|Ext` is told the ones it predicts (`ext_net`).
    pub backports: mc_backports::Backports,
    /// `mob-difficulty` (DMD-1, extension, default off = None): the Dynamic Mob Difficulty parameters (the commands of DMD-3 read it).
    pub dmd_config: Option<std::sync::Arc<mc_core::dmd_ext::DmdConfig>>,
    /// The parameter file `mob-difficulty.properties` (DMD-3: the exemption commands rewrite its `exempt.players` line, `reload` reads it).
    /// Set by the host together with `dmd_config`.
    pub dmd_file: Option<std::path::PathBuf>,
    /// The extension `villager-overhaul` is on (set by [`Server::set_villager_overhaul`]): `/village` exists.
    pub villager_overhaul: bool,
    /// The world folder, when the `worldgen` extension is on (WG-UPG: `/worldgen upgrade` works on it); `None` = off. Set by the host.
    pub worldgen_dir: Option<std::path::PathBuf>,
    /// What joining Rust clients are offered over `MCRS|Content` (ST-3): the active packs of the world; `None` = nothing (no packs, or the extension is off).
    pub content_offer: Option<std::sync::Arc<mc_content::wire::ServerOffer>>,
    /// `/worldgen upgrade confirm <preset>` asked for: the host saves, backs up, upgrades the world folder and stops the server.
    pub worldgen_upgrade_request: Option<String>,
    /// The achievements each player has earned on this server (`achievement_ext`), loaded on the player's first earn.
    pub(crate) achievement_records: std::collections::HashMap<String, std::collections::BTreeSet<i32>>,
    /// The command registry (built on first use), and the English text of the server's language (the console log).
    pub(crate) registry: Option<Box<commands::Registry>>,
    pub lang: commands::Lang,
    /// What the console logged (`MinecraftServer.sendMessage`), for the tests and the binary's console.
    pub console_lines: Vec<String>,
    /// What the `Rcon` command source has been told by the RCON command in progress (`Console.INSTANCE`'s buffer); None outside one.
    pub rcon_text: Option<String>,
    /// `new Random()` of `/weather` and `Collections.shuffle`'s Random, unpinned in vanilla: the oracle pins them.
    pub cmd_random: Option<JavaRandom>,
    pub shuffle_random: Option<JavaRandom>,
    /// The seeds of the `new Random()` of `/spreadplayers`, one per run, unpinned in vanilla: the oracle pins them (the clock when none is left).
    pub spread_seeds: std::collections::VecDeque<i64>,
    /// `WorldData.defaultGameMode` ("GameType") and `force-gamemode`; `hardcore`.
    pub default_game_mode: i32,
    pub force_game_mode: bool,
    pub hardcore: bool,
    /// `WorldData.getGeneratorType().getKey()` ("default", "flat", "largeBiomes", "default_1_1"): the login and respawn packets carry it.
    pub generator_key: String,
    /// The integrated server's player manager (`IntegratedPlayerManager`): `WorldData.playerData`, the `Player` compound level.dat had
    /// when the world was loaded (the owner's login reads it instead of `players/NAME.dat`) ...
    pub sp_player_data: Option<mc_core::nbt::NbtCompound>,
    /// ... `IntegratedPlayerManager.playerData`, the owner's data as last saved (written to level.dat as `Player` by every save; null
    /// until the owner is first saved) ...
    pub sp_save: Option<mc_core::nbt::NbtCompound>,
    /// ... and `PlayerManager.defaultGameMode` (`IntegratedServer.setDefaultGameMode`: `/defaultgamemode`; null at first, it then wins over
    /// the player's own saved mode). A dedicated server's `/defaultgamemode` changes the level's data instead (`default_game_mode`).
    pub pm_default_game_mode: Option<i32>,
    /// `MinecraftServer.deleteWorldAndStop()` was called (the owner died in a hardcore world): the world folder goes, nothing is saved.
    pub delete_world_requested: bool,
    /// Bans, IP bans, the white list and whether it is enforced; the folder their files live in; `setidletimeout`.
    pub bans: commands::admin::BanList,
    pub ip_bans: commands::admin::BanList,
    pub whitelist: mc_jvm::JavaHashMap<()>,
    pub enforce_whitelist: bool,
    /// `DedicatedServer.properties` when the server keeps a server.properties: `setEnforceWhitelist` writes `white-list` to it.
    pub properties: Option<properties::ServerProperties>,
    pub files_dir: Option<std::path::PathBuf>,
    /// `MinecraftServer.profiling` (`/debug start` asked for it; the next tick turns the profiler on), `Profiler.profiling`, and
    /// `DebugCommand.startMillis` / `startTicks`.
    pub profile_requested: bool,
    pub profiler_on: bool,
    pub debug_start: (i64, i32),
    pub idle_timeout: i32,
    /// `server.properties` `allow-nether`: only the overworld is ticked while false (the worlds' portal steps do nothing).
    pub nether_allowed: bool,
    /// `server.properties` `texture-pack` (`MinecraftServer.getResourcePackUrl`): sent to each player at login (`MC|TPack`) when not empty.
    pub texture_pack: String,
    /// `MinecraftServer.getWorldHeight()` (`max-build-height`, 64 to 256 in steps of 16): the build limit of the packet handlers.
    pub world_height: i32,
    /// `DedicatedServer.getDefaultGameMode()` (the `gamemode` property; `/defaultgamemode` changes the levels' data, not this): what
    /// `force-gamemode` puts a returning player in.
    pub property_game_mode: i32,
    /// Players whose idle timeout ran out in their tick (their entity ids): kicked once the world's entities have ticked.
    pub(crate) idle_kicks: Vec<u64>,
    /// `stop` / `save-all` asked for (the binary does it after the tick), `save-off`.
    pub stop_requested: bool,
    pub save_requested: bool,
    pub saving_disabled: bool,
    /// The performance layer: the chunk packets' compression workers, and the next job's key.
    #[cfg(feature = "perf-layer")]
    pub(crate) chunk_zlib: Option<Box<deferred::ZlibPool>>,
    #[cfg(feature = "perf-layer")]
    pub(crate) next_deferred: u64,
    /// The performance layer: the deferred packets by job, until `resolve_deferred` encodes them.
    #[cfg(feature = "perf-layer")]
    pub(crate) deferred_packets: mc_core::pos_hash::PosMap<u64, deferred::DeferredPacket>,
    /// SHARED-CHUNK-PACKETS: what the compression of a bulk chunk packet (56) and of protocol v2 band sections (240) made, for the next player
    /// that is sent the same bytes (see `shared_chunks`). Not vanilla, identical on the wire.
    pub(crate) chunk_memo: std::sync::Arc<shared_chunks::Shared>,
    pub(crate) band_memo: std::sync::Arc<shared_chunks::Shared>,
    /// ZSTD-WIRE: a player that registered `MCRS|Zstd` is sent zstd chunk data (default on; `MC_CHUNK_CODEC=zlib` = zlib to everyone, as before).
    pub zstd_wire_on: bool,
    /// SHARED-CHUNK-PACKETS: false = every packet is compressed again for each player (the bench's A/B arm, `MC_SHARED_CHUNKS=off`).
    pub shared_chunk_packets: bool,
}

fn js(s: &str) -> JString {
    JString::from(s)
}

/// `Text.translatable(key, name).setColor(YELLOW)` as the chat packet carries it (`sendSystemMessage`).
fn system_message(key: &str, name: &str) -> ChatMessage {
    let json = chat::translatable(key, Some("yellow"), &[name]);
    ChatMessage { message: js(&json), system: true }
}

fn abilities_packet(a: &Abilities) -> PlayerAbilities {
    PlayerAbilities { invulnerable: a.invulnerable, flying: a.flying, allowFlying: a.allow_flying, creativeMode: a.creative_mode, flySpeed: a.fly_speed, walkSpeed: a.walk_speed }
}

/// `GameMode.apply(abilities)`.
fn apply_game_mode(p: &mut PlayerEntity) {
    p.apply_game_mode();
}

impl Net {
    pub fn new(view_distance: i32, max_players: i32, spawn_protection: i32) -> Self {
        Self {
            ticks: 0,
            players: Vec::new(),
            chunk_map: ChunkMap::new(view_distance),
            entity_map: tracker::EntityMap::new(view_distance * 16 - 16),
            others: Vec::new(),
            overworld_time: (0, 0),
            played_cache: 0,
            carry_tracking: false,
            carried_tracking: None,
            attr_hashes: std::collections::HashMap::new(),
            jump_hashes: std::collections::HashMap::new(),
            max_players,
            spawn_protection,
            keepalive_random: JavaRandom::new(0),
            allow_flight: false,
            ping_update_time: 0,
            keep_bytes_up_to: 300,
            send_scratch: Vec::new(),
            player_slot: vec![(0, 0); 256],
            net_mode: false,
            eager_flush: None,
            arbitrary_attr_hashes: false,
            light_resend_log: None,
            light_resend_stats: [0; 4],
            departed: Vec::new(),
            former_eids: std::collections::HashMap::new(),
            log_tick: None,
            player_dir: None,
            unreadable_player_files: std::collections::HashSet::new(),
            saved_spawns: Default::default(),
            pending_console: Vec::new(),
            test_panic_packet: None,
            test_panic_tick: None,
            test_panic_tick_with_player: None,
            next_conn: 1,
            connection_losses: Vec::new(),
            track_connection_losses: false,
            lan: None,
            ops: mc_jvm::JavaHashMap::new(),
            op_level: 4,
            dedicated: true,
            singleplayer: false,
            cheats: false,
            single_user: String::new(),
            allow_commands: false,
            command_blocks: false,
            block_source: None,
            share_skins: true,
            lod_share_worldgen: true,
            gen_cache: None,
            sort_assist: true,
            chunk_send_rate: VANILLA_CHUNK_SEND_RATE,
            voice: None,
            voice_cfg: voice_net::VoiceConfig::default(),
            art: art_net::ArtState::disabled(),
            art_scan: None,
            discs: Default::default(),
            sonar: Default::default(),
            chunk_send_auto: false,
            memory_raw_chunks: false,
            chunk_bytes_cap: 0,
            far_max: 0,
            far_upload_bytes_per_tick: 0,
            far_credit: 0,
            far_credit_tick: i32::MIN,
            far_share: i64::MAX,
            wanted_view: view_distance,
            far_threads: 2,
            far_brake: Default::default(),
            far_pool: None,
            far_ticket: 0,
            far_stats: Default::default(),
            fb_skip: false,
            lod_cache: false,
            lod_svc: None,
            lod_opening: None,
            chunks_raw_last: 0,
            announce_achievements: false,
            stats_survival_only: false,
            entity_net_smooth: false,
            fix_traveller_position: false,
            spectator_mode: false,
            ragdoll_physics: false,
            ragdoll_mob_odds: 0,
            ragdolls: Default::default(),
            ragdoll_rate: Default::default(),
            hardening: false,
            network_io_threads: false,
            modern_commands: false,
            content_packs: false,
            spectators: Vec::new(),
            kept_spectators: Vec::new(),
            kept_riding: std::collections::HashMap::new(),
            ench_config: None,
            modern_trapdoors: false,
            craft_shift_grid: false,
            backports: mc_backports::Backports::none(),
            dmd_config: None,
            villager_overhaul: false,
            dmd_file: None,
            worldgen_dir: None,
            content_offer: None,
            worldgen_upgrade_request: None,
            achievement_records: std::collections::HashMap::new(),
            registry: None,
            lang: commands::Lang::default(),
            console_lines: Vec::new(),
            rcon_text: None,
            cmd_random: None,
            shuffle_random: None,
            spread_seeds: std::collections::VecDeque::new(),
            default_game_mode: 0,
            force_game_mode: false,
            hardcore: false,
            generator_key: "default".to_string(),
            sp_player_data: None,
            sp_save: None,
            pm_default_game_mode: None,
            delete_world_requested: false,
            bans: Default::default(),
            ip_bans: Default::default(),
            whitelist: mc_jvm::JavaHashMap::new(),
            enforce_whitelist: false,
            properties: None,
            files_dir: None,
            profile_requested: false,
            profiler_on: false,
            debug_start: (0, 0),
            idle_timeout: 0,
            nether_allowed: true,
            texture_pack: String::new(),
            world_height: 256,
            property_game_mode: 0,
            idle_kicks: Vec::new(),
            stop_requested: false,
            save_requested: false,
            saving_disabled: false,
            #[cfg(feature = "perf-layer")]
            chunk_zlib: None,
            #[cfg(feature = "perf-layer")]
            next_deferred: 0,
            #[cfg(feature = "perf-layer")]
            deferred_packets: Default::default(),
            chunk_memo: Default::default(),
            band_memo: Default::default(),
            zstd_wire_on: !mc_core::compression::env_forces_zlib(),
            shared_chunk_packets: std::env::var("MC_SHARED_CHUNKS").map_or(true, |v| v != "off"),
        }
    }

    /// Whether the Nether (the overworld's partner) exists.
    pub fn has_other_dimension(&self) -> bool {
        !self.others.is_empty()
    }

    /// Whether dimension `dim` exists (in the slot or waiting).
    pub fn has_dimension(&self, world: &World, dim: i32) -> bool {
        world.dimension == dim || self.others.iter().any(|o| o.world.dimension == dim)
    }

    /// Puts dimension `dim` in `world`'s place (and `world` in its): the chunk map and entity tracker follow, the
    /// statics the worlds share (counters, Randoms) carry over, the other dimensions' time is the overworld's. The queued
    /// events of the world leaving are handled first. From here on `world` is that dimension - the code that called this
    /// goes on in the new world, as vanilla's entity does after `changeDimension`.
    pub fn swap_to(&mut self, world: &mut World, dim: i32) {
        self.drain_entity_events(world);
        self.apply_foreign_hook_clears(world);
        let k = self.others.iter().position(|o| o.world.dimension == dim).unwrap_or_else(|| panic!("dimension {dim} exists"));
        let mut o = self.others.remove(k);
        o.world.put_statics(world.take_statics());
        // the maps are the dimensions' common storage: the world in the slot has them
        o.world.maps = std::mem::take(&mut world.maps);
        o.world.map_count = world.map_count;
        if world.dimension == 0 {
            self.overworld_time = (world.time, world.day_time);
        }
        std::mem::swap(world, &mut o.world);
        std::mem::swap(&mut self.chunk_map, &mut o.chunk_map);
        std::mem::swap(&mut self.entity_map, &mut o.entity_map);
        if world.dimension != 0 {
            world.time = self.overworld_time.0;
            world.day_time = self.overworld_time.1;
        }
        self.others.insert(k, o);
        self.refresh_foreign_throwers(world);
    }

    /// The players that are not in `world`, as the fishing bobbers of `world` read their throwers (`ForeignThrower`).
    pub fn refresh_foreign_throwers(&self, world: &mut World) {
        world.foreign_throwers = self
            .players
            .iter()
            .filter(|p| p.dim != world.dimension)
            .filter_map(|p| match self.others.iter().find(|o| o.world.dimension == p.dim)?.world.entity_map.get(&p.eid) {
                Some(mc_core::entity::Entity::Player(pl)) => Some(World::foreign_thrower_of(pl)),
                _ => None,
            })
            .collect();
        // the maps are the dimensions' common storage: a holder is the very player object, wherever it is
        // (only the players some map has a holder for are looked up by `tickHolder`, and only what it reads of them is kept)
        world.foreign_map_players = if world.maps.is_empty() {
            Vec::new()
        } else {
            self.players
                .iter()
                .filter(|p| p.dim != world.dimension && world.map_has_holder(p.eid, p.network_id))
                .filter_map(|p| match self.others.iter().find(|o| o.world.dimension == p.dim)?.world.entity_map.get(&p.eid) {
                    Some(mc_core::entity::Entity::Player(pl)) => Some(mc_core::world::maps::MapPlayerView::of(pl)),
                    _ => None,
                })
                .collect()
        };
    }

    /// B2: a player who is in another dimension is the very object the mobs of `world` still hold a reference to (an angry pigman's
    /// target that went home through the portal keeps moving there: the pigman looks at where it is now), so the ghost of such a
    /// player in `world` is the player as it is now.
    pub fn refresh_ghost_players(&self, world: &mut World) {
        if world.ghosts_is_empty() {
            return;
        }
        let dim = world.dimension;
        let away: Vec<(i32, &mc_core::entity::Entity)> = self
            .players
            .iter()
            .filter(|p| p.dim != dim)
            .filter_map(|p| Some((p.network_id, self.others.iter().find(|o| o.world.dimension == p.dim).and_then(|o| o.world.entity_map.get(&p.eid))?)))
            .collect();
        if !away.is_empty() {
            world.refresh_ghost_players(&away);
        }
    }

    /// `thrower.fishingBobber = null` for the players in other dimensions that a bobber of `world` let go of.
    fn apply_foreign_hook_clears(&mut self, world: &mut World) {
        for id in std::mem::take(&mut world.foreign_hook_clears) {
            for o in self.others.iter_mut() {
                if let Some(mc_core::entity::Entity::Player(p)) = o.world.entity_map.get_mut(&id) {
                    p.fish_hook = None;
                }
            }
        }
    }

    /// The Nether and the overworld exchange places (the two-dimension server).
    pub fn swap_world(&mut self, world: &mut World) {
        let to = if world.dimension == 0 { -1 } else { 0 };
        assert!(world.dimension == 0 || world.dimension == -1, "swap_world is for the overworld and the Nether");
        self.swap_to(world, to);
    }

    /// Makes `world` the dimension `dim` (swapping if it is another one).
    pub fn enter_dim(&mut self, world: &mut World, dim: i32) {
        if world.dimension != dim {
            self.swap_to(world, dim);
        }
    }

    /// The players whose entity is in `world`.
    pub(crate) fn in_world(&self, world: &World, i: usize) -> bool {
        self.players[i].dim == world.dimension
    }

    pub(crate) fn player_index(&self, eid: u64) -> usize {
        self.players.iter().position(|p| p.eid == eid).expect("a connected player")
    }

    /// `ServerPlayNetworkHandler.sendPacket`: encode and log (the stream a client would read).
    pub fn send(&mut self, player: usize, tick: i32, packet: &dyn Packet) {
        let tick = self.log_tick.unwrap_or(tick);
        let mut o = Out { buf: std::mem::take(&mut self.send_scratch) };
        o.buf.clear();
        packet.write(&mut o).expect("a server packet encodes");
        // a plugin message's length is a signed 16 bit number and the reader takes data only below 32767: a longer payload wraps and
        // the rest is parsed as packets (a desync and a disconnect), so it is dropped here (the channels cap their own payloads)
        if packet.id() == 250 && !self.channel_allowed(player, &chan_gate::channel_of(&o.buf).unwrap_or_default()) {
            return;
        }
        if packet.id() == 250 && !Self::plugin_payload_fits(&o.buf) {
            crate::slog!("[net] dropped a plugin message of {} bytes for {} (over {})", o.buf.len(), self.players[player].name, MAX_PLUGIN_PAYLOAD);
            return;
        }
        let hash = if self.net_mode { 0 } else { fnv(&o.buf) };
        self.send_encoded(player, tick, packet.id(), &o.buf, hash);
        self.recycle_scratch(o.buf);
    }

    /// Keeps the encode buffer for the next packet (one a chunk burst grew large is let go).
    pub(crate) fn recycle_scratch(&mut self, buf: Vec<u8>) {
        if buf.capacity() <= 1 << 20 {
            self.send_scratch = buf;
        }
    }

    /// [`Net::send`] of a packet that is already encoded: `bytes` is its body (after the id byte), `hash` is `fnv(bytes)` (read in log
    /// mode only). The tracker encodes a packet once for all its viewers.
    pub(crate) fn send_encoded(&mut self, player: usize, tick: i32, id: u8, bytes: &[u8], hash: i64) {
        // (FALLBACKS F3: a client that does not know some of the ids is sent their stand-ins; a client at or above the ceiling is sent the bytes as they are, one comparison)
        if self.fallback_sub_for(player) && !self.fb_skip {
            let level = self.players[player].fb_level;
            let hidden = &mut self.players[player].fb_hidden;
            if !hidden.is_empty() {
                if id == 29 {
                    fallback_sub::forget(hidden, bytes);
                } else if fallback_sub::leading_eid(id, bytes).is_some_and(|e| hidden.contains(&e)) {
                    return;
                }
            }
            if fallback_sub::may_carry(id) {
                match fallback_sub::substitute(level, id, bytes) {
                    fallback_sub::Sub::Same => {}
                    fallback_sub::Sub::New(patched) => {
                        let hash = if self.net_mode { 0 } else { fnv(&patched) };
                        return self.push_encoded(player, tick, id, &patched, hash);
                    }
                    fallback_sub::Sub::Drop => return,
                    fallback_sub::Sub::Hide(eid) => {
                        self.players[player].fb_hidden.insert(eid);
                        return;
                    }
                }
            }
        }
        self.push_encoded(player, tick, id, bytes, hash);
    }

    /// Whether what is sent to player `idx` is rewritten (its level is below what the table substitutes: a vanilla or an older client).
    #[inline]
    pub(crate) fn fallback_sub_for(&self, idx: usize) -> bool {
        self.players[idx].fb_level < mc_core::fallback::sub_ceiling()
    }

    fn push_encoded(&mut self, player: usize, tick: i32, id: u8, bytes: &[u8], hash: i64) {
        let tick = self.log_tick.unwrap_or(tick);
        let p = &mut self.players[player];
        if self.net_mode {
            // ROBUST-NET: the 2 MB limit of the socket layer is measured after a write, so within one tick the outbox of a socket player had no bound
            if !p.memory {
                if p.outbox.is_empty() {
                    // (emptied since the last packet: by the end-of-tick write or a mid-tick flush)
                    p.answer_bytes = 0;
                }
                let chunk = id == 51 || id == 56;
                if p.outbox.len() + bytes.len() > MAX_TICK_OUTBOX || (!chunk && p.answer_bytes + bytes.len() > MAX_TICK_ANSWER_OUTBOX) {
                    p.send_overflow = true;
                    return;
                }
                if !chunk {
                    p.answer_bytes += bytes.len() + 1;
                }
            }
            p.outbox.push(id);
            p.outbox.extend_from_slice(bytes);
            return;
        }
        let keep = bytes.len() <= self.keep_bytes_up_to;
        p.sent.push(Sent { tick, id, len: bytes.len(), hash, bytes: keep.then(|| bytes.to_vec()) });
    }

    /// The index in `players` of the player with network id `nid`: a guess kept per id is checked against the list (so a login, a leave or any
    /// reorder only costs the scan it was before), else the first match of a scan.
    pub(crate) fn player_index_of(&mut self, nid: i32) -> Option<usize> {
        let slot = (nid as u32 & 255) as usize;
        let (guess_nid, guess) = self.player_slot[slot];
        if guess_nid == nid && self.players.get(guess as usize).is_some_and(|q| q.network_id == nid) {
            return Some(guess as usize);
        }
        let i = self.players.iter().position(|q| q.network_id == nid)?;
        self.player_slot[slot] = (nid, i as u32);
        Some(i)
    }

    /// Whether the body of a packet 250 (the channel string, the length, the data) carries at most [`MAX_PLUGIN_PAYLOAD`] data bytes.
    pub(crate) fn plugin_payload_fits(body: &[u8]) -> bool {
        let chars = body.get(..2).map_or(0, |b| u16::from_be_bytes([b[0], b[1]]) as usize);
        body.len().saturating_sub(4 + chars * 2) <= MAX_PLUGIN_PAYLOAD
    }

    /// What the packets sent so far to player `idx` are doing on the wire when the tick is not over: they go to the transport now (see
    /// [`Net::eager_flush`]), with the compression of any deferred chunk packet before them finished first, so the outbox holds whole
    /// packets only. Nothing with no transport set (log mode: the oracle tests; a test may set one to see when the call comes), or for a
    /// player whose connection was closed (its outbox is cut at `closed_at`).
    pub(crate) fn flush_now(&mut self, idx: usize) {
        let Some(f) = self.eager_flush.clone() else { return };
        if self.players[idx].closed_at.is_some() || self.players[idx].disconnected {
            return;
        }
        #[cfg(feature = "perf-layer")]
        self.resolve_deferred();
        f(self, idx);
    }

    /// `ServerPlayNetworkHandler.sendPacket` of a chat packet: dropped when the player hides chat (2), and for a
    /// non-system message when it shows commands only (1).
    pub fn send_chat(&mut self, player: usize, tick: i32, msg: &ChatMessage) {
        let v = self.players[player].chat_visibility;
        if v == 2 || v == 1 && !msg.system {
            return;
        }
        self.send(player, tick, msg);
    }

    /// [`Net::send_chat`] to every player.
    pub fn broadcast_chat(&mut self, tick: i32, msg: &ChatMessage) {
        for i in 0..self.players.len() {
            self.send_chat(i, tick, msg);
        }
    }

    /// `PlayerManager.sendPacket(packet)` to every player.
    pub fn broadcast(&mut self, tick: i32, packet: &dyn Packet) {
        for i in 0..self.players.len() {
            self.send(i, tick, packet);
        }
    }

    /// `PlayerManager.sendPacket(packet, dimension)`: to the players in that dimension.
    pub fn broadcast_dim(&mut self, dim: i32, tick: i32, packet: &dyn Packet) {
        for i in 0..self.players.len() {
            if self.players[i].dim == dim {
                self.send(i, tick, packet);
            }
        }
    }

    fn world_time_packet(world: &World) -> WorldTime {
        // WorldTimePacket(time, timeOfDay, doDaylightCycle): without the cycle the time of day is sent negated (-1 for 0)
        let mut time_of_day = world.day_time;
        if !world.game_rules.get_bool("doDaylightCycle") {
            time_of_day = time_of_day.wrapping_neg();
            if time_of_day == 0 {
                time_of_day = -1;
            }
        }
        WorldTime { time: world.time, timeOfDay: time_of_day }
    }

    /// `MCRS|Day`: the world's played time (the F3 day counter) to a client that listed the channel (the gate drops it for any other).
    pub(crate) fn send_played(&mut self, idx: usize, tick: i32) {
        let data = mc_net::day_channel::encode(self.played_cache);
        self.send(idx, tick, &CustomPayload { channel: JString::from(mc_net::day_channel::CHANNEL), size: data.len() as i32, data: Some(data) });
    }

    /// `PlayerManager.sendWorldInfo`: the time, and rain.
    fn send_world_info(&mut self, world: &World, idx: usize, tick: i32) {
        self.send(idx, tick, &Self::world_time_packet(world));
        self.send_played(idx, tick);
        if world.is_raining() {
            self.send(idx, tick, &GameEvent { event: 1, data: 0 });
        }
    }

    /// `ServerPlayNetworkHandler.teleport` when the player stands at (x, y, z): the client is told where it is.
    fn teleport_packet(x: f64, y: f64, z: f64, yaw: f32, pitch: f32) -> PlayerMovePositionAndAngles {
        PlayerMovePositionAndAngles { x, minY: y + 1.62f32 as f64, z, y, yaw, pitch, onGround: false, hasPos: true, hasAngles: true }
    }

    /// `PlayerManager.onLogin` for a player created by `new ServerPlayerEntity`: the packets of the login, the player
    /// joining the lists and the chunk map.
    fn on_login(&mut self, world: &mut World, mut p: PlayerEntity, riding: Option<mc_core::nbt::NbtCompound>, tick: i32) -> usize {
        let spawn = world.spawn_point;
        // copyGameMode: `PlayerManager.defaultGameMode` (an integrated server's `/defaultgamemode`) when it has one, else the mode the
        // player has (read from its data) or the level's default; the abilities follow it (no connection yet: nothing is sent)
        if let Some(m) = self.pm_default_game_mode {
            p.game_mode = m;
        }
        // (SPECTATOR: the mode 3 of a saved player or a level is survival where the extension is off)
        p.game_mode = self.clamp_game_mode(p.game_mode);
        apply_game_mode(&mut p);
        let game_mode_of_login = p.game_mode;
        let (x, y, z) = (p.base.x, p.base.y, p.base.z);
        let (yaw, pitch) = (p.base.yaw, p.living.pitch);
        let name = p.name.clone();
        let idx = self.players.len();
        // the entity gets its network id when it is added; the login packet carries it, so add it first (the lists are
        // joined in vanilla's order below: nothing is observable in between)
        let network_id = world.next_network_id;
        let conn = self.next_conn;
        self.next_conn += 1;
        self.players.push(ServerPlayer::new(conn, network_id, name.clone(), world.dimension));
        let login = Login {
            gameVersion: network_id,
            generatorType: Some(self.generator_type()),
            hardcore: self.hardcore,
            gameMode: Some(GameMode::by_id(p.game_mode)),
            dimension: world.dimension,
            difficulty: world.difficulty as i8,
            worldHeight: 256i32 as i8,
            maxPlayerCount: self.max_players as i8,
        };
        let abilities = abilities_packet(&p.abilities);
        let selected = p.selected_slot;
        self.send(idx, tick, &login);
        self.send(idx, tick, &CustomPayload { channel: js("MC|Brand"), size: 7, data: Some(b"vanilla".to_vec()) });
        self.send(idx, tick, &SpawnPoint { x: spawn.0, y: spawn.1, z: spawn.2 });
        self.send(idx, tick, &abilities);
        self.send(idx, tick, &SelectSlot { slot: selected });
        // PlayerManager.updateScoreboard: the teams, then the objectives in the display slots
        for p in world.scoreboard.join_packets() {
            self.send_sb_packet(idx, tick, &p);
        }
        self.send_world_info(world, idx, tick);
        // sendSystemMessage(joined): to the players already in the list (not this one yet)
        let joined = system_message("multiplayer.player.joined", &world.player_display_name(&name));
        for i in 0..idx {
            self.send_chat(i, tick, &joined);
        }
        // add(player): everyone already online is told
        let info = PlayerInfo { playerName: js(&name), online: true, ping: 1000 };
        for i in 0..idx {
            self.send(i, tick, &info);
        }
        world.players.push((x, y, z));
        world.add_entity(Entity::Player(Box::new(p)));
        let eid = *world.entity_order.last().expect("the player was added");
        self.players[idx].eid = eid;
        world.player_ids.push(eid);
        world.update_players_sleeping_status(None);
        // (notifyEntityAdded ran inside addEntity: the tracker takes the player on)
        self.drain_entity_events(world);
        // onChangedDimension -> chunkMap.addPlayer
        self.chunk_map_add_player(world, eid, x, z);
        self.players[idx].tracked_x = x;
        self.players[idx].tracked_z = z;
        for i in 0..self.players.len() {
            let info = PlayerInfo { playerName: js(&self.players[i].name), online: true, ping: self.players[i].ping };
            self.send(idx, tick, &info);
        }
        self.spectator_login(idx, game_mode_of_login);
        {
            // ServerPlayNetworkHandler.teleport: the client must answer with this position
            let sp = &mut self.players[idx];
            sp.teleported = false;
            sp.teleport_target = (x, y, z);
        }
        self.send(idx, tick, &Self::teleport_packet(x, y, z, yaw, pitch));
        self.send(idx, tick, &Self::world_time_packet(world));
        self.send_played(idx, tick);
        if !self.texture_pack.is_empty() {
            // ServerPlayerEntity.sendResourcePack(url, 16): `MC|TPack`, the url, a NUL, the resolution (`String.getBytes()`: UTF-8 here)
            let data = format!("{}\u{0}{}", self.texture_pack, 16).into_bytes();
            self.send(idx, tick, &CustomPayload { channel: js("MC|TPack"), size: data.len() as i32, data: Some(data) });
        }
        // the player's status effects (a saved player's ActiveEffects), before initMenu
        if let Some(Entity::Player(pl)) = world.entity_map.get(&eid) {
            let nid = pl.base.network_id;
            let fx: Vec<_> = pl.living.effects.values().map(tracker::effect_packet_of(nid)).collect();
            for pkt in fx {
                self.send(idx, tick, &pkt);
            }
        }
        // initMenu: the player menu's listener is told the 45 slots (what a saved player's inventory holds), then the cursor, then
        // `addListener`'s `updateListeners()` sends every slot it has not seen: the stacks (nothing for a new player)
        self.send_menu_contents(world, idx);
        if let Some(Entity::Player(pl)) = world.entity_map.get(&eid) {
            let pl = (**pl).clone();
            self.menu_update_player(&pl, idx, true);
        }
        // the player's file says it rode something: that is made and mounted (`Entities.create(Riding)`, `teleporting` so it is
        // added whatever its chunk, `addEntity`, `player.startRiding`)
        if let Some(rn) = riding {
            if let Some(mut e) = world.read_entity(&rn) {
                e.base_mut().teleporting = true;
                if let Some(vid) = world.add_read_entity(e) {
                    // (addEntity's listeners ran inside it: the tracker took the vehicle on while it was still `teleporting`)
                    self.drain_entity_events(world);
                    handler::with_player(world, eid, |w, pl| w.player_start_riding(pl, Some(vid)));
                    // (`var10.teleporting = false`, after `startRiding`)
                    if let Some(ve) = world.entity_map.get_mut(&vid) {
                        ve.base_mut().teleporting = false;
                    }
                    self.drain_entity_events(world);
                }
            } else {
                // SAVE-AUDIT 1115 (8): a vehicle this build cannot read (a newer build's, or a damaged tag) is kept and written back with the
                // player's next saves, with whatever it holds
                self.kept_riding.insert(name.clone(), rn);
            }
        }
        idx
    }

    /// `ServerPlayNetworkHandler.onDisconnect` (the connection was lost): everyone is told, then `PlayerManager.remove`.
    pub(crate) fn lost_connection(&mut self, world: &mut World, idx: usize, tick: i32) {
        let name = self.players[idx].name.clone();
        let left = system_message("multiplayer.player.left", &world.player_display_name(&name));
        self.broadcast_chat(tick, &left);
        // remove: the player file is written, the entity is flagged removed and leaves the world's players, the chunk
        // map lets go of it, it leaves the list, the others are told
        let eid = self.players[idx].eid;
        self.save_player(world, eid, &name);
        self.drop_kept_spectator(&name);
        self.kept_riding.remove(&name);
        // a player on a vehicle: the vehicle is removed at once (and its tracking ends), then the player gets off it
        // (`removeEntity(player)` -> `startRiding(null)`: `dismountRider` beside the vehicle's last position, the
        // attach and teleport packets to the connection that is going away)
        let vehicle = world.entity_map[&eid].base().vehicle;
        if vehicle.is_some_and(|v| !world.entity_map.contains_key(&v)) {
            // (the vehicle was removed in this very tick - a boat broken, a cart destroyed - and left the map: the rider's field is cleared
            // by its next `Entity.tick`, which the connection's end pre-empts; `removeEntity(vehicle)` finds nothing to remove. Found by the
            // chaos soak. The dismount's packets would only go to the closing connection)
            if let Some(Entity::Player(p)) = world.entity_map.get_mut(&eid) {
                p.base.vehicle = None;
            }
        } else if let Some(v) = vehicle {
            let gone = world.remove_entity_now(v).expect("the vehicle");
            world.removed_entities.insert(v, gone);
            self.on_entity_removed(world, v);
            handler::with_player(world, eid, |w, p| w.player_start_riding(p, None));
            self.drain_entity_events(world);
            world.removed_entities.remove(&v);
        }
        if let Some(Entity::Player(p)) = world.entity_map.get_mut(&eid) {
            p.base.removed = true;
        }
        // PlayerEntity.remove(): the menus close (the cursor and the crafting grid are dropped, a chest's viewer count goes down)
        self.player_removed_menus(world, idx);
        if let Some(k) = world.player_ids.iter().position(|&e| e == eid) {
            world.players.remove(k);
            world.player_ids.remove(k);
        }
        world.update_players_sleeping_status(None);
        self.chunk_map_remove_player(world, eid);
        // A player whose dead body already left the world (`tickPostDeath`, D193) is no longer in `entity_order`, so no removal
        // event will come to take it out of the trackers' viewer sets: vanilla leaves it there for good, and the trackers' packets
        // go to its closed handler (S2: an item falling 20 ticks after the player was kicked for "flying" while dead still sends its
        // velocity and teleport packets there, and the departed connection's list shows them). `tracker_send` and the other users of
        // a viewer's connection look the player up and fall back to the departed list.
        self.far_release(idx);
        let mut gone = self.players.remove(idx);
        gone.disconnected = true;
        if self.net_mode {
            // (the socket layer writes what is left in the outbox, then closes)
            gone.sent.clear();
            gone.pending_chunks.clear();
        }
        self.departed.push(gone);
        let info = PlayerInfo { playerName: js(&name), online: false, ping: 9999 };
        self.broadcast(tick, &info);
        self.spectator_left(&name);
    }

    /// `AlphaWorldStorage.savePlayerData(player)`: players/NAME.dat (gzip; via .dat.tmp).
    pub fn save_player(&mut self, world: &World, eid: u64, name: &str) {
        let Some(Entity::Player(p)) = world.entity_map.get(&eid) else { return };
        // (RAGDOLL V2: a limp player is saved standing where a player fits, never at the body's lowest point)
        let saved = self.ragdoll_saved(p);
        let mut nbt = mc_core::entity_nbt::write_player(saved.as_ref().unwrap_or(p));
        self.spectator_kept_nbt(name, p.game_mode, &mut nbt);
        // Entity.writeNbtWithoutId, last: the vehicle's compound
        // (`vehicle.writeNbt(riding)` is false for a vehicle that was removed: the rider still points at it until its next tick
        // clears the field (`Entity.tick`), and the removed vehicle has left the entity map - a boat broken or a cart destroyed under a
        // player whose connection ends in the same tick; found by the chaos soak)
        if let Some(v) = p.base.vehicle {
            if let Some(riding) = world.entity_map.get(&v).and_then(mc_core::entity_nbt::write_entity_with_rider) {
                nbt.put("Riding", mc_core::nbt::Nbt::Compound(riding));
            }
        } else if let Some(kept) = self.kept_riding.get(name) {
            nbt.put("Riding", mc_core::nbt::Nbt::Compound(kept.clone()));
        }
        // `IntegratedPlayerManager.save`: the owner's data is kept for level.dat (`getSingleplayerData`), then `super.save` writes the file
        if self.is_owner(name) {
            self.sp_save = Some(nbt.clone());
        }
        let Some(dir) = &self.player_dir else { return };
        if self.unreadable_player_files.contains(name) {
            // (SAVE-LOAD-FIX M2: the real file could not be read at the login: this session's data would replace it)
            return;
        }
        let raw = mc_core::nbt::write_ref(&JString::new(), &nbt).expect("player NBT encodes");
        let bytes = mc_core::compression::gzip_compress(&raw);
        let _ = std::fs::create_dir_all(dir);
        if !path_safe(name) {
            // (a name with a path separator would write outside `players/`; logins refuse them, a memory connection's name is the user's own)
            return;
        }
        let dat = dir.join(format!("{name}.dat"));
        // SAVE-AUDIT 6: the file is replaced in one step (vanilla deletes `NAME.dat` and then renames the temporary file in: a failed rename
        // or a crash in between lost the player's inventory); a failure is reported, the old file stays
        // (SRV-SAVE-THREAD: queued by the autosave, written at once otherwise)
        crate::save_writer::write_guarded(&dat, bytes, &format!("Failed to save player data for {name}"));
    }

    /// `PlayerManager.saveAll()`.
    pub fn save_all_players(&mut self, world: &World) {
        // (each player's entity is in its dimension's world: the one given)
        let mine: Vec<(u64, String)> = self.players.iter().filter(|p| p.dim == world.dimension).map(|p| (p.eid, p.name.clone())).collect();
        for (eid, name) in mine {
            self.save_player(world, eid, &name);
        }
    }

    /// Handles the world's queued entity events (see `World::flush_entity_events`).
    pub(crate) fn drain_entity_events(&mut self, world: &mut World) {
        while !world.entity_events.is_empty() {
            let ev = world.entity_events.remove(0);
            let swapped = world.begin_entity_event(ev);
            self.entity_event_impl(world, ev);
            world.end_entity_event(swapped);
            world.after_entity_event(ev);
        }
    }

    /// `ChunkMap.isChunkWithinView(player, x, z)`.
    pub(crate) fn chunk_within_view(&self, player: usize, cx: i32, cz: i32) -> bool {
        match self.chunk_map.holders.get(&(cx, cz)) {
            None => false,
            Some(h) => h.players.contains(&self.players[player].eid) && !self.players[player].pending_chunks.contains(&(cx, cz)),
        }
    }

    /// `ServerPlayerEntity.tick()`, called inside `World.tickEntities` for the player.
    pub(crate) fn server_player_tick(&mut self, world: &mut World, p: &mut PlayerEntity) {
        let idx = self.player_index(p.base.id);
        let tick = self.ticks;
        // (the world ticks a copy of the player: the interaction manager works on the world's, then the copy follows)
        let eid = p.base.id;
        world.entity_map.insert(eid, Entity::Player(Box::new(p.clone())));
        self.interaction_tick(world, idx);
        if let Some(Entity::Player(q)) = world.entity_map.get(&eid) {
            *p = (**q).clone();
        }
        p.spawn_protection_ticks -= 1;
        // menu.updateListeners() (the player is taken out of the world here: its inventory is the one passed); an open
        // menu that is no longer valid is closed (on the world's copy of the player, then the copy follows)
        Self::refresh_container(world, p);
        self.menu_update_player(p, idx, true);
        self.furnace_properties(world, idx, p, false);
        self.brewing_properties(world, idx, p, 0);
        if !self.check_open_menu(world, &menu_net::MenuViewer::of(p)) {
            world.entity_map.insert(eid, Entity::Player(Box::new(p.clone())));
            self.close_menu(world, idx);
            if let Some(Entity::Player(q)) = world.entity_map.get(&eid) {
                *p = (**q).clone();
            }
        }
        while !self.players[idx].removed_entities.is_empty() {
            let n = self.players[idx].removed_entities.len().min(127);
            let ids: Vec<i32> = self.players[idx].removed_entities.drain(..n).collect();
            self.send(idx, tick, &RemoveEntities { ids: Some(ids) });
        }
        // WG-E2: a world with band biomes: the client gets the definitions before its chunks and the cells right after each chunk packet
        self.biomes_tick(world, idx);
        self.gen_tick(world, idx);
        self.content_tick(idx);
        // (SRV-RD: the far ring works only on ticks with no real chunk waiting or sent)
        let mut real_busy = !self.players[idx].pending_chunks.is_empty();
        if !self.players[idx].pending_chunks.is_empty() {
            let mut list: Vec<(i32, i32)> = Vec::new();
            let mut entities: Vec<(i32, i32, i32)> = Vec::new();
            // (HZ-2: with Auto and a client that acks, the rate follows its acks and may be 0 for a tick)
            let rate = self.pace_budget(idx);
            while !self.players[idx].pending_chunks.is_empty() && list.len() < rate {
                let pos = self.players[idx].pending_chunks.remove(0);
                if world.is_chunk_loaded_at(pos.0, pos.1) {
                    list.push(pos);
                    entities.extend(data::block_entities_in(world, pos.0 * 16, 0, pos.1 * 16, pos.0 * 16 + 16, 256, pos.1 * 16 + 16));
                }
            }
            if !list.is_empty() {
                // the performance layer: compressed on a worker, encoded into its place at the end of the tick
                #[cfg(feature = "perf-layer")]
                let sent = self.send_chunks_deferred(world, idx, tick, &list);
                #[cfg(not(feature = "perf-layer"))]
                let sent = false;
                if !sent {
                    let (mut pkt, all) = data::chunks_packet_parts(world, &list);
                    self.chunks_raw_last = all.len();
                    // (HZ-4: a memory connection gets the bytes as they are)
                    let body = if self.raw_chunks_for(idx) { data::store_uncompressed(&all) } else { self.bulk_compressed_inline(idx, all) };
                    data::finish_chunks_packet(&mut pkt, body);
                    self.send(idx, tick, &pkt);
                }
                let raw = self.chunks_raw_last;
                self.pace_sent(idx, list.len(), raw);
                for (x, y, z) in entities {
                    if let Some(pkt) = data::block_entity_packet(world, x, y, z) {
                        self.send(idx, tick, pkt.as_ref());
                    }
                }
                if world.server_relight {
                    // (the extension `server-relight`: the full chunks carry the light as it is now)
                    for &key in &list {
                        let to = self.players[idx].eid;
                        self.light_full_chunk_sent(world, key, to);
                    }
                }
                self.biomes_send_cells(world, idx, &list);
                self.dust_send_cells(world, idx, &list);
                // entityMap.addPlayer(player, chunk): the tracked entities in each chunk are shown to the player
                for &(cx, cz) in &list {
                    self.entity_map_add_player(world, p.base.network_id, cx, cz);
                }
            }
        }
        real_busy |= !self.players[idx].pending_chunks.is_empty();
        self.far_tick(world, idx, real_busy);
        self.lod_tick(world, idx, p.base.x, p.base.z);
        // WG-D5: a world with bands: the bounds are announced, and the band sections in the player's vertical window are sent
        self.proto2_tick(world, idx, (p.base.x, p.base.y, p.base.z));
        // a player that has done nothing for `player-idle-timeout` minutes is kicked (`getPlayerIdleTimeout() * 1000 * 60` is an int)
        let last = self.players[idx].last_action_ms;
        if last > 0 && self.idle_timeout > 0 && time_millis() - last > self.idle_timeout.wrapping_mul(1000).wrapping_mul(60) as i64 {
            self.idle_kicks.push(p.base.id);
        }
    }

    /// HZ-4: whether player `idx`'s bulk chunk packets go uncompressed (a memory connection and `memory_raw_chunks`).
    pub(crate) fn raw_chunks_for(&self, idx: usize) -> bool {
        self.memory_raw_chunks && self.players[idx].memory
    }

    /// `ServerPlayerEntity.updateLastActionTime()`.
    pub(crate) fn touch(&mut self, idx: usize) {
        self.players[idx].last_action_ms = time_millis();
    }

    /// `ServerPlayNetworkHandler.tick()` (called by the connection listener each server tick).
    fn handler_tick(&mut self, world: &mut World, idx: usize) {
        let tick = self.ticks;
        self.players[idx].moved = false;
        self.players[idx].handler_ticks += 1;
        // connection.tick(): the packets the client sent are handled
        let mut due: Vec<Vec<u8>> = {
            let inc = &mut self.players[idx].incoming;
            let mut due = Vec::new();
            // (moved, not cloned: the packets of other ticks stay in order)
            for (t, b) in std::mem::take(inc) {
                if t == tick {
                    due.push(b);
                } else {
                    inc.push((t, b));
                }
            }
            due
        };
        let conn = self.players[idx].conn;
        let memory = self.players[idx].memory;
        // `LocalConnection.tick`: `int n = 2500; while (n-- >= 0 && !readQueue.isEmpty())` reads 2501 packets; `RemoteConnection.tick`:
        // `int n = 1000; while (n-- >= 0) poll()` reads 1001. The rest waits in the queue for the next tick, ahead of what arrives later.
        let cap = if memory { MEMORY_PACKETS_PER_TICK } else { SOCKET_PACKETS_PER_TICK };
        let leftover: Vec<Vec<u8>> = if due.len() > cap { due.split_off(cap) } else { Vec::new() };
        let handled_count = due.len();
        let mut idx = idx;
        // a kick while the queue is handled (`ServerPlayNetworkHandler.disconnect`: the player leaves the list and the connection closes)
        let mut kicked_while_handling = false;
        for b in due {
            if kicked_while_handling {
                // `LocalConnection.tick` goes on with the queue: the handler (disconnected, its player removed) handles the packet. A
                // socket's `RemoteConnection.tick` still polls but `!listener.isDisconnected()` keeps it from handling the rest.
                if !memory {
                    break;
                }
                self.handle_on_departed(world, conn, &b);
                continue;
            }
            // `ConnectionListener.tick`: an exception of one connection's handler kicks that player ("Internal server error"),
            // the others go on; what the handler would have done after the exception does not happen
            let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.handle_incoming(world, idx, &b)));
            if let Err(payload) = handled {
                // (`var2.connection instanceof LocalConnection`: the exception is rethrown as a crash of the server)
                if !memory && self.contain_packet_panic(world, conn, &*payload) {
                    return;
                }
                std::panic::resume_unwind(payload);
            }
            // (a respawn moves the player to the end of the list with a new entity)
            match self.players.iter().position(|p| p.conn == conn) {
                Some(i) => idx = i,
                None => {
                    if !memory {
                        break;
                    }
                    kicked_while_handling = true;
                }
            }
        }
        // (packets audit 1125 M1: the level rises of this tick's packets make one resend)
        if let Some(i) = self.players.iter().position(|p| p.conn == conn) {
            self.ids_flush(world, i);
        }
        if memory && handled_count >= MEMORY_PACKETS_PER_TICK - 1 {
            // (`readQueue.size() > n` after the loop: a log line only)
            crate::slog!("Memory connection overburdened; after processing 2500 packets, we still have {} to go!", leftover.len());
        }
        let queue_empty = leftover.is_empty();
        if let Some(i) = self.players.iter().position(|p| p.conn == conn) {
            // (the packets left stay first in the queue; a removed handler is never ticked again, they are dropped with it)
            let mut queue: Vec<(i32, Vec<u8>)> = leftover.into_iter().map(|b| (tick + 1, b)).collect();
            queue.append(&mut self.players[i].incoming);
            self.players[i].incoming_bytes = queue.iter().map(|(_, b)| b.len()).sum();
            self.players[i].incoming = queue;
        }
        // `LocalConnection.tick`'s end: `if (closed && readQueue.isEmpty()) listener.onDisconnect(...)`. Closed: a 255 was handled
        // (`handleDisconnect`), or the handler kicked the player (`disconnect` closes the connection; its `onDisconnect` has no
        // `!disconnected` guard: the player is told as gone and removed a second time).
        if memory && queue_empty {
            match self.players.iter().position(|p| p.conn == conn) {
                Some(i) if self.players[i].close_requested => {
                    let name = self.players[i].name.clone();
                    // (`handleDisconnect` closed the connection when the 255 was handled: `closed_at`, set then, cuts what the
                    // packets after it, this removal and the keep-alive send)
                    self.lost_connection(world, i, tick);
                    if self.track_connection_losses {
                        self.connection_losses.push(name);
                    }
                }
                Some(_) => {}
                None if kicked_while_handling => {
                    let name = self.on_disconnect_departed(world, conn, tick);
                    if self.track_connection_losses {
                        self.connection_losses.push(name);
                    }
                }
                None => {}
            }
        }
        let here = self.players.iter().position(|p| p.conn == conn);
        let sp = match here {
            Some(i) => &mut self.players[i],
            None => self.departed.iter_mut().rev().find(|p| p.conn == conn).expect("the departed player"),
        };
        let due_keepalive = sp.handler_ticks - sp.last_keepalive > 20;
        if due_keepalive {
            sp.last_keepalive = sp.handler_ticks;
        }
        if sp.message_cooldown > 0 {
            sp.message_cooldown -= 1;
        }
        if sp.drop_item_cooldown > 0 {
            sp.drop_item_cooldown -= 1;
        }
        if due_keepalive {
            let id = self.keepalive_random.next_int();
            sp.keepalive_sent = Some((std::time::Instant::now(), id));
            sp.keepalive_unwritten = true;
            self.send_conn(conn, tick, &KeepAlive { timeMillis: id });
        }
    }

    /// A packet of a memory connection whose player has been removed (a kick earlier in the queue): the handler still handles it,
    /// on the player entity it kept (flagged removed, in its world until the next tick sweeps it). The departed player is put
    /// back on the list for the call, so that the handler finds it where it expects it, and taken off again.
    fn handle_on_departed(&mut self, world: &mut World, conn: u32, bytes: &[u8]) {
        let k = self.departed.iter().rposition(|p| p.conn == conn).expect("the departed player");
        let sp = self.departed.remove(k);
        let eid = sp.eid;
        self.players.push(sp);
        let idx = self.players.len() - 1;
        self.handle_incoming(world, idx, bytes);
        if let Some(i) = self.players.iter().position(|p| p.conn == conn) {
            assert_eq!(self.players[i].eid, eid, "a respawn of a removed player is not ported");
            self.far_release(i);
            let sp = self.players.remove(i);
            self.departed.push(sp);
        }
    }

    /// `ServerPlayNetworkHandler.onDisconnect` of a handler whose player was already removed by `disconnect`: no guard, so the
    /// leaving message goes out again, the player is saved again (with what the rest of the queue did to it), removed from the world
    /// and the chunk map again (nothing left to do there, unless the packets after the kick put it back into a chunk) and the
    /// player list is told again. Returns the player's name.
    fn on_disconnect_departed(&mut self, world: &mut World, conn: u32, tick: i32) -> String {
        let k = self.departed.iter().rposition(|p| p.conn == conn).expect("the departed player");
        let sp = self.departed.remove(k);
        let name = sp.name.clone();
        self.players.push(sp);
        let idx = self.players.len() - 1;
        self.lost_connection(world, idx, tick);
        name
    }

    /// `handleKeepAlive`: an answer with the last id updates the ping, `(ping * 3 + delay) / 4` (the delay is wall
    /// time: only measured in network mode).
    pub(crate) fn handle_keepalive(&mut self, idx: usize, id: i32) {
        self.keepalive_answered(idx, id, std::time::Instant::now());
    }

    /// The same with the moment the answer arrived. The socket layer stamps it as it reads it (a tick handles what was read up to a tick
    /// earlier, which put up to 50 ms on a loopback ping): the delay is from the send to that moment, the smoothing is the same.
    pub(crate) fn keepalive_answered(&mut self, idx: usize, id: i32, arrived: std::time::Instant) {
        let net_mode = self.net_mode;
        let sp = &mut self.players[idx];
        if let Some((at, saved)) = sp.keepalive_sent {
            if saved == id && net_mode {
                let delay = arrived.saturating_duration_since(at).as_millis() as i32;
                sp.ping = (sp.ping * 3 + delay) / 4;
            }
        }
    }

    /// The connection `conn` is closed: its departed player is dropped for good, with its per-player records ([`Net::forget_conn`]).
    pub(crate) fn drop_departed(&mut self, conn: u32) {
        let gone: Vec<(i32, String)> = self.departed.iter().filter(|p| p.conn == conn).map(|p| (p.network_id, p.name.clone())).collect();
        self.departed.retain(|p| p.conn != conn);
        for (nid, name) in gone {
            self.forget_conn(conn, nid, &name);
        }
    }

    /// The player of connection `conn` (network id `nid`, name `name`) is finally dropped from `departed`: its per-player records go too
    /// (the entity ids its respawns replaced, the ragdoll rate entry, and the achievement record when the player directory holds it;
    /// without a directory the memory is the record, so it stays).
    pub(crate) fn forget_conn(&mut self, conn: u32, nid: i32, name: &str) {
        self.former_eids.retain(|_, c| *c != conn);
        self.ragdoll_rate.remove(&nid);
        if self.player_dir.is_some() {
            self.achievement_records.remove(name);
        }
    }

    /// The connection of the player object with entity id `eid`: a connected one, one that left, or one a respawn replaced (the
    /// handler of the object that things made by it still hold).
    pub(crate) fn conn_for_eid(&self, eid: u64) -> Option<u32> {
        self.players
            .iter()
            .find(|p| p.eid == eid)
            .or_else(|| self.departed.iter().rev().find(|p| p.eid == eid))
            .map(|p| p.conn)
            .or_else(|| self.former_eids.get(&eid).copied())
    }

    /// [`Net::send`] to the player on connection `conn`, connected or departed (a handler that disconnected its player
    /// still sends until its tick ends).
    pub(crate) fn send_conn(&mut self, conn: u32, tick: i32, packet: &dyn Packet) {
        if let Some(i) = self.players.iter().position(|p| p.conn == conn) {
            return self.send(i, tick, packet);
        }
        let tick = self.log_tick.unwrap_or(tick);
        let mut o = Out::new();
        packet.write(&mut o).expect("a server packet encodes");
        let keep = o.buf.len() <= self.keep_bytes_up_to;
        let net_mode = self.net_mode;
        let p = self.departed.iter_mut().rev().find(|p| p.conn == conn).expect("the departed player");
        if net_mode {
            p.outbox.push(packet.id());
            p.outbox.extend_from_slice(&o.buf);
        } else {
            p.sent.push(Sent { tick, id: packet.id(), len: o.buf.len(), hash: fnv(&o.buf), bytes: keep.then(|| o.buf.clone()) });
        }
    }


    /// `PlayerManager.move(player)`: the chunk map follows the player; the world's player positions are refreshed.
    pub(crate) fn player_manager_move(&mut self, world: &mut World, eid: u64) {
        self.chunk_map_move_player(world, eid);
    }

    /// `PlayerManager.tick()`: one player's ping is re-sent every 600 ticks.
    fn player_manager_tick(&mut self) {
        self.ping_update_time += 1;
        if self.ping_update_time > 600 {
            self.ping_update_time = 0;
        }
        let i = self.ping_update_time as usize;
        if i < self.players.len() {
            let info = PlayerInfo { playerName: js(&self.players[i].name), online: true, ping: self.players[i].ping };
            let tick = self.ticks;
            self.broadcast(tick, &info);
        }
    }
}

/// The server: a world whose hook slot holds the [`Net`].
pub struct Server {
    /// Boxed: a `World` is ~31 KB, and every by-value holder of a server (`Host`, `IntegratedServer`, a `Result` of either, a test's tuple)
    /// copied it into its stack frame. A test thread has a 2 MB stack and the spawn-area population of a new world recurses deeply (liquid
    /// cascades, ~1.1 MB), so those frames put `net_client` tests over the limit.
    pub world: Box<World>,
}

impl Server {
    /// Takes the world boxed or not (a boxed one is not copied onto the caller's stack: the stack of a test thread is 2 MB).
    pub fn new(world: impl Into<Box<World>>, view_distance: i32, max_players: i32, spawn_protection: i32) -> Self {
        let mut world: Box<World> = world.into();
        world.log_changes = true;
        world.populate_entities = true;
        world.hooks = Some(Box::new(Net::new(view_distance, max_players, spawn_protection)));
        Self { world }
    }

    /// The entities a loaded world already holds (the chunks of the spawn area were read before the server existed) are shown to the
    /// entity tracker, as `World.addLoadedEntities` does in vanilla when it loads their chunk (the server binary calls this once).
    pub fn track_existing_entities(&mut self) {
        let mut ids: Vec<u64> = self.world.entity_map.iter().filter(|(_, e)| !matches!(e, mc_core::entity::Entity::Player(_))).map(|(id, _)| *id).collect();
        ids.sort_unstable();
        for id in ids {
            self.world.entity_notify(mc_core::world::EntityEvent::Added(id));
        }
    }

    /// Slice M1 (`MC_MEMSTAT`): the sizes of the server's collections that could grow, the overworld's and the other worlds'.
    pub fn mem_counts(&mut self) -> Vec<(&'static str, usize)> {
        let mut v = self.world.mem_counts();
        let net = self.net();
        v.push(("net_players", net.players.len()));
        v.push(("net_departed", net.departed.len()));
        v.push(("net_sent", net.players.iter().chain(net.departed.iter()).map(|p| p.sent.len()).sum()));
        v.push(("net_outbox", net.players.iter().chain(net.departed.iter()).map(|p| p.outbox.len()).sum()));
        v.push(("net_incoming", net.players.iter().map(|p| p.incoming.len()).sum()));
        v.push(("net_pending_chunks", net.players.iter().map(|p| p.pending_chunks.len()).sum()));
        v.push(("net_console", net.console_lines.len()));
        v.push(("net_holders", net.chunk_map.holders.len()));
        v.push(("net_tracked", net.entity_map.entities.len()));
        v.push(("net_others", net.others.len()));
        v.push(("net_others_chunks", net.others.iter().map(|o| o.world.mem_counts()[0].1).sum()));
        v.push(("net_others_regions", net.others.iter().map(|o| o.world.mem_counts()[8].1).sum()));
        v.push(("net_others_region_MB", net.others.iter().map(|o| o.world.mem_counts()[9].1).sum()));
        v
    }

    pub fn net(&mut self) -> &mut Net {
        let net = self.world.hooks.as_mut().expect("the server's state").as_any_mut().downcast_mut::<Net>().expect("a Net");
        // (the performance layer: whoever looks at the packet streams sees every packet in place)
        #[cfg(feature = "perf-layer")]
        net.resolve_deferred();
        net
    }

    /// Runs `f` on the server's state and the world (the state is taken out of the world meanwhile: do not tick the
    /// world inside).
    pub fn with_net<R>(&mut self, f: impl FnOnce(&mut Net, &mut World) -> R) -> R {
        let mut h = self.world.hooks.take().expect("the server's state");
        let net = h.as_any_mut().downcast_mut::<Net>().expect("a Net");
        // (the state goes back into the world even when `f` panics: a server that contains the panic still has it)
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(net, &mut self.world)));
        self.world.hooks = Some(h);
        match r {
            Ok(r) => {
                self.world.flush_entity_events();
                r
            }
            Err(e) => std::panic::resume_unwind(e),
        }
    }

    /// The backport blocks (ids 200..=231) any dimension stored since the server started: bit n = id 200 + n ([`World::bp_blocks_used`]). The world stamp
    /// `<world>/mcrs/backports.json` is written from it when the worlds are saved.
    pub fn bp_blocks_used(&mut self) -> u32 {
        self.with_net(|net, world| net.others.iter().fold(world.bp_blocks_used, |m, o| m | o.world.bp_blocks_used))
    }

    /// [`World::bp_mounts_used`] in any dimension.
    pub fn bp_mounts_used(&mut self) -> bool {
        self.with_net(|net, world| world.bp_mounts_used || net.others.iter().any(|o| o.world.bp_mounts_used))
    }

    /// Sets [`World::bp_mounts_used`] on every dimension (from the world stamp when the world opens).
    pub fn set_bp_mounts_used(&mut self, used: bool) {
        self.world.bp_mounts_used = used;
        for o in self.net().others.iter_mut() {
            o.world.bp_mounts_used = used;
        }
    }

    /// [`Server::with_net`] with the dimension `dim` in the world slot (the overworld again afterwards).
    pub fn with_net_in<R>(&mut self, dim: i32, f: impl FnOnce(&mut Net, &mut World) -> R) -> R {
        self.with_net(|net, world| {
            net.enter_dim(world, dim);
            let r = f(net, world);
            net.enter_dim(world, 0);
            r
        })
    }

    /// The extension `monster-spawn-max-light` (PT3): sets [`World::monster_spawn_block_light_limit`] on the overworld, the Nether and the End,
    /// clamped to 0..=15; returns the value used. 7 is vanilla.
    pub fn set_monster_spawn_block_light_limit(&mut self, n: i32) -> i32 {
        let n = n.clamp(*mc_core::world::MONSTER_SPAWN_BLOCK_LIGHT_LIMIT_RANGE.start(), *mc_core::world::MONSTER_SPAWN_BLOCK_LIGHT_LIMIT_RANGE.end());
        self.world.monster_spawn_block_light_limit = n;
        for o in self.net().others.iter_mut() {
            o.world.monster_spawn_block_light_limit = n;
        }
        n
    }

    /// The extension mob caps (`mob-cap-*`): sets [`World::mob_caps`] on the overworld, the Nether and the End, each value clamped to
    /// [`mc_core::world::MobCaps::RANGE`]; returns what is used. [`mc_core::world::MobCaps::VANILLA`] is vanilla.
    /// ST-5: the entity variants and spawn rules of the world's content packs on the overworld, the Nether and the End (`None` = vanilla).
    pub fn set_variants(&mut self, table: Option<std::sync::Arc<mc_core::variants::VariantTable>>) {
        self.world.set_variants(table.clone());
        for o in self.net().others.iter_mut() {
            o.world.set_variants(table.clone());
        }
    }

    /// ST-6: the loot tables of the world's content packs on the overworld, the Nether and the End (`None` = vanilla).
    pub fn set_loot(&mut self, reg: Option<std::sync::Arc<mc_core::loot::LootRegistry>>) {
        self.world.set_loot(reg.clone());
        for o in self.net().others.iter_mut() {
            o.world.set_loot(reg.clone());
        }
    }

    pub fn set_mob_caps(&mut self, caps: mc_core::world::MobCaps) -> mc_core::world::MobCaps {
        let c = |n: i32| n.clamp(*mc_core::world::MobCaps::RANGE.start(), *mc_core::world::MobCaps::RANGE.end());
        let caps = mc_core::world::MobCaps { monster: c(caps.monster), creature: c(caps.creature), ambient: c(caps.ambient), water: c(caps.water), monster_surface: c(caps.monster_surface), monster_underground: c(caps.monster_underground), deep_monster: c(caps.deep_monster), deep_creature: c(caps.deep_creature), deep_ambient: c(caps.deep_ambient), deep_water: c(caps.deep_water), ..caps };
        self.world.mob_caps = caps;
        for o in self.net().others.iter_mut() {
            o.world.mob_caps = caps;
        }
        caps
    }

    /// The extension `mob-difficulty` (DMD-1): sets [`World::dmd`] on the overworld, the Nether and the End (each with its own Random
    /// seeded from its world seed) and remembers the config for the commands. `None` is vanilla: every world's `dmd` stays `None`.
    /// Call after the dimensions exist. Inert in DMD-1: nothing reads the runtime yet.
    pub fn set_mob_difficulty(&mut self, cfg: Option<std::sync::Arc<mc_core::dmd_ext::DmdConfig>>) {
        let make = |w: &mut mc_core::world::World| {
            let seed = w.source.as_ref().map_or(0, |s| s.seed);
            w.dmd = cfg.as_ref().map(|c| Box::new(mc_core::dmd_ext::DmdWorld::new(c.clone(), seed)));
        };
        make(&mut self.world);
        for o in self.net().others.iter_mut() {
            make(&mut o.world);
        }
        self.net().dmd_config = cfg.clone();
    }

    /// The extension `breakable-bedrock` (BEDROCK-TNT): sets [`World::bedrock_tnt`] on the overworld, the Nether and the End; the damage of each is
    /// saved in `dir` (`data/`, `DIM-1/`, `DIM1/`) and read from there now. `None` is vanilla. Call after the dimensions exist.
    pub fn set_breakable_bedrock(&mut self, cfg: Option<std::sync::Arc<mc_core::bedrock_ext::BedrockConfig>>, dir: Option<&std::path::Path>) {
        let make = |w: &mut mc_core::world::World, file: Option<std::path::PathBuf>| {
            w.bedrock_tnt = cfg.as_ref().map(|c| {
                let mut b = mc_core::bedrock_ext::BedrockTnt::new(c.clone());
                b.file = file;
                b.load();
                Box::new(b)
            });
        };
        make(&mut self.world, dir.map(|d| d.join("data").join("bedrock-tnt.dat")));
        for o in self.net().others.iter_mut() {
            let sub = if o.world.dimension == -1 { "DIM-1" } else { "DIM1" };
            let file = dir.map(|d| d.join(sub).join("bedrock-tnt.dat"));
            make(&mut o.world, file);
        }
    }

    /// The extension `villager-overhaul` (VOX): sets [`World::vox`] on the overworld, the Nether and the End. `None` is vanilla: every world's `vox`
    /// stays `None` and no villager code path changes. Call after the dimensions exist.
    pub fn set_villager_overhaul(&mut self, cfg: Option<std::sync::Arc<mc_core::vox_ext::VoxConfig>>) {
        self.net().villager_overhaul = cfg.is_some();
        let make = |w: &mut mc_core::world::World| {
            w.vox = cfg.as_ref().map(|c| Box::new(mc_core::vox_ext::VoxWorld::new(c.clone())));
        };
        make(&mut self.world);
        for o in self.net().others.iter_mut() {
            make(&mut o.world);
        }
    }

    /// The extension `server-relight` (P7-14, SRL-1): sets [`World::server_relight`] on the overworld, the Nether and the End.
    /// False is vanilla. Call after the dimensions exist.
    pub fn set_server_relight(&mut self, on: bool) {
        let was = self.world.server_relight;
        self.world.server_relight = on;
        if on && !was {
            // (what was generated or loaded before the switch is checked too)
            self.world.server_relight_queue_loaded();
        }
        for o in self.net().others.iter_mut() {
            let was = o.world.server_relight;
            o.world.server_relight = on;
            if on && !was {
                o.world.server_relight_queue_loaded();
            }
        }
    }

    /// The extension `modern-trapdoors`: sets [`World::modern_trapdoors`] on the overworld, the Nether and the End. False is vanilla.
    pub fn set_modern_trapdoors(&mut self, on: bool) {
        self.world.modern_trapdoors = on;
        for o in self.net().others.iter_mut() {
            o.world.modern_trapdoors = on;
        }
        self.net().modern_trapdoors = on;
    }

    /// A live change of the view distance (single player: Render Distance and Server View change while the world runs; like 1.8's
    /// `PlayerManager.setPlayerViewRadius`). Limited to 3..=80; every dimension's chunk map adds or removes the ring of chunks at its next tick.
    pub fn set_view_distance(&mut self, view: i32) {
        self.net().wanted_view = view.clamp(3, settings::MAX_VIEW_DISTANCE);
    }

    /// The extension `craft-shift-into-grid`: sets [`World::craft_shift_grid`] on the overworld, the Nether and the End, and whether clients are told.
    /// False is vanilla (the button of the grid shift-click does nothing).
    pub fn set_craft_shift_grid(&mut self, on: bool) {
        self.world.craft_shift_grid = on;
        for o in self.net().others.iter_mut() {
            o.world.craft_shift_grid = on;
        }
        self.net().craft_shift_grid = on;
    }

    /// The backports (BP-1): sets [`World::backports`] on the overworld, the Nether and the End, the process-wide mushroom subtype switch, and what
    /// the clients are told. None is vanilla.
    pub fn set_backports(&mut self, b: mc_backports::Backports) {
        self.world.backports = b;
        for o in self.net().others.iter_mut() {
            o.world.backports = b;
        }
        self.net().backports = b;
        mc_core::bp_ext::set_process_flags(b);
        mc_core::bp_ext::blocks::set_keep_on_load(!b.is_empty());
    }

    /// The extension `announce-sleep`: the `announceSleep` game rule exists (listed, read) and a player getting into a bed is announced in
    /// chat ([`World::set_announce_sleep`]). Off is vanilla: no such rule.
    pub fn set_announce_sleep(&mut self, on: bool) {
        self.world.set_announce_sleep(on);
    }

    /// The extension `modern-commands`: the `doWeatherCycle` game rule exists (listed, read, halts the weather when false) in every dimension.
    pub fn set_weather_rule(&mut self, on: bool) {
        self.world.set_weather_rule(on);
        for o in self.net().others.iter_mut() {
            o.world.set_weather_rule(on);
        }
    }

    /// The extension `enderman-griefing`: sets [`World::enderman_griefing`] on the overworld, the Nether and the End. True is vanilla.
    pub fn set_enderman_griefing(&mut self, on: bool) {
        self.world.enderman_griefing = on;
        for o in self.net().others.iter_mut() {
            o.world.enderman_griefing = on;
        }
    }

    /// The extensions `dormant-mobs` and `crowd-push-cap`: sets [`World::mob_perf`] on the overworld, the Nether and the End.
    pub fn set_mob_perf(&mut self, p: mc_core::world::MobPerf) {
        self.world.set_mob_perf(p);
        for o in self.net().others.iter_mut() {
            o.world.set_mob_perf(p);
        }
    }

    /// The extensions `deep-hunt` and `deep-no-portals`: sets [`World::deep_rules`] on the overworld, the Nether and the End.
    pub fn set_deep_rules(&mut self, r: mc_core::world::DeepRules) {
        self.world.set_deep_rules(r);
        for o in self.net().others.iter_mut() {
            o.world.set_deep_rules(r);
        }
    }

    /// The extension `snow-golem-damage`: sets [`World::snow_golem_damage`] on the overworld, the Nether and the End, clamped to 0..=20.
    /// 0 is vanilla.
    pub fn set_snow_golem_damage(&mut self, n: i32) {
        let n = n.clamp(0, 20);
        self.world.snow_golem_damage = n;
        for o in self.net().others.iter_mut() {
            o.world.snow_golem_damage = n;
        }
    }

    /// The extension `simulation-distance` (D1): sets [`World::simulation_distance`] on the overworld, the Nether and the End, clamped
    /// to [`mc_core::world::SIMULATION_DISTANCE_RANGE`]; returns the value used. Call after the dimensions exist. 7 is vanilla.
    pub fn set_simulation_distance(&mut self, n: i32) -> i32 {
        let range = mc_core::world::SIMULATION_DISTANCE_RANGE;
        let n = n.clamp(*range.start(), *range.end());
        self.world.simulation_distance = n;
        for o in self.net().others.iter_mut() {
            o.world.simulation_distance = n;
        }
        n
    }

    /// The extension `tick-limit-to-view`. On: limits the random ticks, the thunder / snow / ice rolls and the spawner of every dimension to the
    /// chunks the players hold (the view distance): vanilla's radii 7 and 8 reach past a small view distance, where `getChunkAt` would generate
    /// chunks no holder keeps (they never unload). With a view of 8 or more, the usual case, nothing changes. Off: [`World::held_view`] is
    /// None, the radii are vanilla's (the simulation distance, 7). Call after the dimensions exist.
    pub fn set_tick_limit_to_view(&mut self, on: bool) {
        let view = on.then(|| self.net().chunk_map.view_distance);
        self.world.held_view = view;
        for o in self.net().others.iter_mut() {
            o.world.held_view = view;
        }
    }

    /// The extension `drop-unloaded-ticks` (LOD-FLY-LEAK) on every dimension: see [`World::drop_unloaded_ticks`]. Call after the dimensions exist.
    pub fn set_drop_unloaded_ticks(&mut self, on: bool) {
        self.world.drop_unloaded_ticks = on;
        for o in self.net().others.iter_mut() {
            o.world.drop_unloaded_ticks = on;
        }
    }

    /// [`Server::set_tick_limit_to_view`] on.
    pub fn limit_ticking_to_view(&mut self) {
        self.set_tick_limit_to_view(true);
    }

    /// Makes the Nether (`new ServerWorld(.., -1)`): its chunk source from the world seed, and the Randoms vanilla leaves
    /// unseeded (`World.random`, `randomTickLCG`, `ambientSoundCooldown`; the oracle pins them, a live server picks them).
    /// The overworld must be in the slot.
    pub fn enable_nether(&mut self, seed: i64, random_seed: i64, random_tick_lcg: i32, ambient_sound_cooldown: i32) {
        assert_eq!(self.world.dimension, 0);
        let mut nether = World::new_nether_of(&self.world, seed, random_seed);
        nether.random_tick_lcg = random_tick_lcg;
        nether.ambient_sound_cooldown = ambient_sound_cooldown;
        let net = self.net();
        assert!(!net.others.iter().any(|o| o.world.dimension == -1), "the Nether exists already");
        let view = net.chunk_map.view_distance;
        // (the Nether is at index 0: the dimensions tick in the order overworld, Nether, End)
        net.others.insert(0, Box::new(OtherDimension { world: nether, chunk_map: ChunkMap::new(view), entity_map: tracker::EntityMap::new(view * 16 - 16) }));
    }

    /// Makes the End (`new ServerWorld(.., dimension 1)` with a `DerivedWorldData`), as [`Server::enable_nether`] makes the
    /// Nether: its chunk source (`TheEndChunkGenerator`) and the Randoms vanilla leaves unseeded. The overworld must be in the slot.
    pub fn enable_end(&mut self, seed: i64, random_seed: i64, random_tick_lcg: i32, ambient_sound_cooldown: i32) {
        assert_eq!(self.world.dimension, 0);
        let mut end = World::new_end_of(&self.world, seed, random_seed);
        end.random_tick_lcg = random_tick_lcg;
        end.ambient_sound_cooldown = ambient_sound_cooldown;
        let net = self.net();
        assert!(!net.others.iter().any(|o| o.world.dimension == 1), "the End exists already");
        let view = net.chunk_map.view_distance;
        net.others.push(Box::new(OtherDimension { world: end, chunk_map: ChunkMap::new(view), entity_map: tracker::EntityMap::new(view * 16 - 16) }));
    }

    /// The End, wherever it is (the slot or waiting), for the tests: runs `f` on it.
    pub fn with_end<R>(&mut self, f: impl FnOnce(&mut World) -> R) -> R {
        self.with_net(|net, world| {
            if world.dimension == 1 {
                f(world)
            } else {
                f(&mut net.others.iter_mut().find(|o| o.world.dimension == 1).expect("the End exists").world)
            }
        })
    }

    /// The Nether, wherever it is (the slot or waiting), for the tests: runs `f` on it.
    pub fn with_nether<R>(&mut self, f: impl FnOnce(&mut World) -> R) -> R {
        self.with_net(|net, world| {
            if world.dimension == -1 {
                f(world)
            } else {
                f(&mut net.others.iter_mut().find(|o| o.world.dimension == -1).expect("the Nether exists").world)
            }
        })
    }

    /// A packet the client sends, to be handled by the connection at the given server tick (`bytes`: the id, then the body).
    pub fn queue_incoming(&mut self, player: usize, tick: i32, bytes: Vec<u8>) {
        let p = &mut self.net().players[player];
        p.incoming_bytes += bytes.len();
        p.incoming.push((tick, bytes));
    }

    /// Whether player `player`'s queue of packets for the handler is at its limit (a socket client that sends faster than the handler reads).
    pub fn incoming_full(&mut self, player: usize) -> bool {
        let p = &self.net().players[player];
        p.incoming.len() >= netio::MAX_QUEUED_PACKETS || p.incoming_bytes >= netio::MAX_QUEUED_BYTES
    }

    /// `PlayerManager.onLogin(connection, new ServerPlayerEntity(...))`: returns the player's index.
    pub fn login(&mut self, name: &str) -> usize {
        let t = self.net().ticks;
        self.login_at(name, t)
    }

    /// [`Server::login`] with the packets logged at `tick` (a login between ticks t-1 and t is logged at t).
    pub fn login_at(&mut self, name: &str, tick: i32) -> usize {
        self.with_net(|net, world| {
            let spawn = world.spawn_point;
            let mut p = world.new_server_player(name, spawn, net.spawn_protection, net.default_game_mode);
            let mut riding = None;
            // PlayerManager.load: the owner of an integrated world gets the `Player` compound level.dat had at the load
            // (`IntegratedPlayerManager.getSingleplayerData` is the compound level.dat will be saved with: `WorldData.getPlayerData`
            // is the one read at the start); anyone else, and an owner level.dat had no data for, the player's file, if it has one
            let level_data = if net.is_owner(name) { net.sp_player_data.clone() } else { None };
            if let Some(c) = level_data {
                mc_core::entity_nbt::read_player(&mut p, &c).expect("the player data of level.dat reads");
                if net.force_game_mode && c.get("playerGameType").is_some() {
                    p.game_mode = net.property_game_mode;
                }
                net.restore_spectator(&mut p, &c);
                net.keep_saved_spectator(name, &c);
                world.player_read_asleep(&mut p);
                if let Some(mc_core::nbt::Nbt::Compound(r)) = c.get("Riding") {
                    riding = Some(r.clone());
                }
                crate::slog!("loading single player");
            } else if let Some(dir) = net.player_dir.as_ref().filter(|_| path_safe(name)) {
                // (SRV-SAVE-THREAD: an autosave may still have this player's file queued)
                crate::save_writer::drain_pending();
                let file = mc_core::atomic_io::read_existing(&dir.join(format!("{name}.dat")));
                match &file {
                    // (SAVE-LOAD-FIX M2: a file that exists but cannot be read is not "a new player": `can_login` refuses it; a login that
                    // gets here anyway (a memory connection, a race) starts without data and never writes the file)
                    Err(e) => {
                        crate::slog!("Failed to read the player file of {name}: {e}; it is left as it is");
                        net.unreadable_player_files.insert(name.to_string());
                    }
                    Ok(_) => {
                        net.unreadable_player_files.remove(name);
                    }
                }
                if let Ok(Some(bytes)) = file {
                    let decoded = mc_core::nbt::read_compressed(&bytes).map_err(|e| format!("{e:?}")).and_then(|root| {
                        // (SAVE-FIX-D F10: a gzip-valid file with a wrong tag type is as unreadable as a damaged one: the player starts fresh)
                        mc_core::entity_nbt::read_player(&mut p, &root.compound).map(|()| root).ok_or_else(|| "the NBT has a wrong tag".to_string())
                    });
                    match decoded {
                        Ok(root) => {
                            // ServerPlayerEntity.readCustomNbt: with force-gamemode the saved mode gives way to the server's
                            if net.force_game_mode && root.compound.get("playerGameType").is_some() {
                                p.game_mode = net.property_game_mode;
                            }
                            net.restore_spectator(&mut p, &root.compound);
                            net.keep_saved_spectator(name, &root.compound);
                            world.player_read_asleep(&mut p);
                            if let Some(mc_core::nbt::Nbt::Compound(c)) = root.compound.get("Riding") {
                                riding = Some(c.clone());
                            }
                        }
                        Err(e) => {
                            crate::slog!("Failed to load player data for {name}: {e}");
                            // (a read that stopped half way left a half-filled player: a new one)
                            p = world.new_server_player(name, spawn, net.spawn_protection, net.default_game_mode);
                            // SAVE-AUDIT 6: the player starts fresh and the next save replaces the file: the unreadable one is kept
                            match keep_unreadable_player_file(dir, name, &bytes) {
                                Ok(bad) => crate::slog!("(the unreadable file is kept as {})", bad.display()),
                                Err(e2) => crate::slog!("(the unreadable file could not be kept: {e2})"),
                            }
                        }
                    }
                }
            }
            net.log_tick = Some(tick);
            // PlayerManager.onLogin: the world of the dimension the player file says (the Nether, when it exists)
            // `MinecraftServer.getWorld`: -1 is the Nether, 1 the End, every other id (a hand-edited file) the overworld; the
            // player keeps its odd id until a respawn (`base.dimension` is only read when a portal moves it)
            let dim = p.base.dimension;
            if (dim == -1 || dim == 1) && net.has_dimension(world, dim) {
                net.enter_dim(world, dim);
            }
            net.relocate_kept_spectator(world, &mut p);
            let idx = net.on_login(world, p, riding, tick);
            net.enter_dim(world, 0);
            net.log_tick = None;
            idx
        })
    }

    /// `ServerPlayerEntity.setGameMode(mode)` between ticks (logged at `tick`): `GameMode.apply(abilities)`, then game event 3
    /// (the `/gamemode` command's last step).
    pub fn set_game_mode_at(&mut self, idx: usize, tick: i32, mode: i32) {
        let dim = self.net().players[idx].dim;
        self.with_net_in(dim, |net, world| {
            net.log_tick = Some(tick);
            let eid = net.players[idx].eid;
            let mode = net.clamp_game_mode(mode);
            net.drop_kept_spectator(&net.players[idx].name.clone());
            if let Some(Entity::Player(p)) = world.entity_map.get_mut(&eid) {
                p.game_mode = mode;
                apply_game_mode(p);
                // (the interaction manager's setGameMode sends the abilities, then the game event follows)
                let pkt = abilities_packet(&p.abilities);
                net.send(idx, tick, &pkt);
            }
            net.send(idx, tick, &GameEvent { event: 3, data: mode });
            net.spectator_mode_changed(world, idx, mode);
            net.log_tick = None;
        });
    }

    /// The player `idx` takes damage between ticks (logged at `tick`), as `takeDamage` from outside the tick.
    pub fn damage_player_at(&mut self, idx: usize, tick: i32, source: mc_core::world::mining::PlayerDamage, amount: f32) -> bool {
        let dim = self.net().players[idx].dim;
        self.with_net_in(dim, |net, world| {
            net.log_tick = Some(tick);
            let eid = net.players[idx].eid;
            let r = handler::with_player(world, eid, |w, p| w.player_take_damage(p, source, amount));
            net.drain_entity_events(world);
            net.log_tick = None;
            r
        })
    }

    /// `World.addEntity(entity)` between ticks (the trackers' packets logged at `tick`).
    pub fn add_entity_at(&mut self, e: mc_core::entity::Entity, tick: i32) -> bool {
        self.with_net(|net, world| {
            net.log_tick = Some(tick);
            let r = world.add_entity(e);
            net.drain_entity_events(world);
            net.log_tick = None;
            r
        })
    }

    /// A change of the world between ticks (a block set by the probe), the trackers' packets logged at `tick`.
    pub fn world_edit_at(&mut self, tick: i32, f: impl FnOnce(&mut World)) {
        self.with_net(|net, world| {
            net.log_tick = Some(tick);
            f(world);
            net.drain_entity_events(world);
            net.log_tick = None;
        });
    }

    /// `ServerPlayNetworkHandler.teleport(x, y, z, yaw, pitch)` of player `idx` between ticks (logged at `tick`).
    #[allow(clippy::too_many_arguments)]
    pub fn teleport_player_at(&mut self, idx: usize, tick: i32, x: f64, y: f64, z: f64, yaw: f32, pitch: f32) {
        let dim = self.net().players[idx].dim;
        self.with_net_in(dim, |net, world| {
            net.log_tick = Some(tick);
            net.handler_teleport(world, idx, x, y, z, yaw, pitch);
            net.drain_entity_events(world);
            net.log_tick = None;
        });
    }

    /// `ServerPlayerEntity.changeDimension(to)` of player `idx` between ticks (logged at `tick`), as a portal does it (the packet fuzz and tests
    /// use it; false and nothing done when the pair of dimensions is not one the game travels).
    pub fn change_dimension_at(&mut self, idx: usize, tick: i32, to: i32) -> bool {
        let dim = self.net().players[idx].dim;
        if !matches!((dim, to), (0, -1) | (-1, 0) | (0, 1) | (1, -1) | (-1, 1)) {
            return false;
        }
        self.with_net_in(dim, |net, world| {
            net.log_tick = Some(tick);
            net.change_dimension(world, idx, to);
            net.drain_entity_events(world);
            net.log_tick = None;
        });
        true
    }

    /// A change of the world of dimension `dim` between ticks, the trackers' packets logged at `tick`.
    pub fn world_edit_in_at(&mut self, dim: i32, tick: i32, f: impl FnOnce(&mut World)) {
        self.with_net_in(dim, |net, world| {
            net.log_tick = Some(tick);
            f(world);
            net.drain_entity_events(world);
            net.log_tick = None;
        });
    }

    /// `PlayerManager.saveAll()`.
    pub fn save_players(&mut self) {
        self.with_net(|net, world| {
            net.save_all_players(world);
            for dim in [-1, 1] {
                if net.has_dimension(world, dim) {
                    net.swap_to(world, dim);
                    net.save_all_players(world);
                    net.swap_to(world, 0);
                }
            }
        });
    }

    /// The connection of player `idx` was lost (between ticks; its packets are logged at `tick`). Later players move
    /// down one index.
    pub fn lost_connection(&mut self, idx: usize, tick: i32) {
        self.with_net(|net, world| {
            net.log_tick = Some(tick);
            let dim = net.players[idx].dim;
            net.enter_dim(world, dim);
            net.lost_connection(world, idx, tick);
            net.enter_dim(world, 0);
            net.log_tick = None;
        });
    }

    /// `PlayerManager.createForLogin`'s first half: every player whose name equals `name` ignoring case is disconnected with `reason`
    /// (`networkHandler.disconnect`: the player is saved and leaves).
    pub fn kick_same_name(&mut self, name: &str, reason: &str) {
        let conns: Vec<u32> = self.net().players.iter().filter(|p| p.name.eq_ignore_ascii_case(name)).map(|p| p.conn).collect();
        for conn in conns {
            let Some(idx) = self.net().players.iter().position(|p| p.conn == conn) else { continue };
            let dim = self.net().players[idx].dim;
            self.with_net_in(dim, |net, world| net.disconnect(world, idx, reason));
        }
    }

    /// `ServerPlayNetworkHandler.disconnect(reason)` for the player of connection number `conn` (a packet the game has no handler for).
    pub fn disconnect_conn(&mut self, conn: u32, reason: &str) {
        let Some(idx) = self.net().players.iter().position(|p| p.conn == conn) else { return };
        let dim = self.net().players[idx].dim;
        self.with_net_in(dim, |net, world| net.disconnect(world, idx, reason));
    }

    /// `PlayerManager.onServerClosed`: every player is disconnected with `reason` (`ServerPlayNetworkHandler.disconnect`: the
    /// reason packet, the player leaves and is saved). The packets stay in the departed players' outboxes.
    pub fn close_connections(&mut self, reason: &str) {
        while !self.net().players.is_empty() {
            let dim = self.net().players[0].dim;
            self.with_net_in(dim, |net, world| net.disconnect(world, 0, reason));
        }
    }

    /// `MinecraftServer.tick()`: the overworld, then the Nether (when it exists), then the connections.
    ///
    /// Mod tick events (planned, item 3) will run before and after this vanilla body, never inside it.
    pub fn tick(&mut self) {
        self.tick_with(|_| {});
    }

    /// [`Server::tick`] with the connection listener's own work: `connection` runs where `tickWorlds` calls
    /// `getConnection().tick()`, after every world's tick, entities and tracker and before the connections' handlers tick
    /// (`IntegratedConnectionListener.tick`: a pending local login, then the handlers - the new one included).
    pub fn tick_with(&mut self, connection: impl FnOnce(&mut Server)) {
        let started = std::time::Instant::now();
        self.with_net(|net, world| {
            net.ticks += 1;
            // (the F3 day counter runs while a player is online, in any dimension)
            world.played_active = !net.players.is_empty();
            net.played_cache = world.played_ticks;
            // (`MinecraftServer.tick`: the profiler starts at the first tick after `/debug start`)
            if net.profile_requested {
                net.profile_requested = false;
                net.profiler_on = true;
            }
            if net.test_panic_tick == Some(net.ticks) {
                panic!("crash-safety test: the tick {} panics", net.ticks);
            }
            if net.test_panic_tick_with_player.is_some_and(|n| net.ticks >= n) && !net.players.is_empty() {
                panic!("crash-safety test: the tick {} with a player panics", net.ticks);
            }
            if net.ticks % 20 == 0 {
                // the time sync goes to the world's own players (`sendPacket(pkt, dimension)`)
                let pkt = Net::world_time_packet(world);
                let t = net.ticks;
                net.broadcast_dim(0, t, &pkt);
                for i in 0..net.players.len() {
                    net.send_played(i, t);
                }
            }
        });
        // (`save-off` sets `ServerWorld.savingDisabled` on every world: `ServerChunkCache.tick` unloads nothing)
        self.world.saving_disabled = self.net().saving_disabled;
        self.world.tick_server();
        self.with_net(|net, world| net.refresh_foreign_throwers(world));
        self.with_net(|net, world| net.refresh_ghost_players(world));
        self.world.tick_entities();
        self.with_net(|net, world| net.process_transfers(world));
        // (RAGDOLL V2: nothing while no ragdoll exists)
        self.with_net(|net, world| net.ragdoll_tick(world));
        self.with_net(|net, world| net.entity_map_tick(world));
        // (SPAWN-SONAR: the pings the overworld asked for, and this tick's share of the scans; nothing with the switch off)
        self.with_net(|net, world| net.sonar_tick(world));
        self.with_net(|net, world| net.vox_flush_titles(world));
        self.with_net(|net, world| net.vox_enter_titles(world));
        self.with_net(|net, world| net.vox_saved_spawns(world));
        for dim in [-1, 1] {
            let exists = self.with_net(|net, world| net.has_dimension(world, dim));
            // (`MinecraftServer.tickWorlds`: `var1 == 0 || isNetherAllowed()`)
            if !exists || !self.net().nether_allowed {
                continue;
            }
            // the dimension takes the slot (and the Net with it) for its tick; its time is the overworld's, just ticked
            self.with_net(|net, world| net.swap_to(world, dim));
            self.with_net(|net, world| {
                if net.ticks % 20 == 0 {
                    let pkt = Net::world_time_packet(world);
                    let t = net.ticks;
                    net.broadcast_dim(dim, t, &pkt);
                }
            });
            self.world.saving_disabled = self.net().saving_disabled;
            self.world.tick_server();
            self.with_net(|net, world| net.refresh_foreign_throwers(world));
            self.with_net(|net, world| net.refresh_ghost_players(world));
            self.world.tick_entities();
            self.with_net(|net, world| net.process_transfers(world));
            self.with_net(|net, world| net.ragdoll_tick(world));
            self.with_net(|net, world| net.entity_map_tick(world));
            // (SPAWN-SONAR: a Sonar of this dimension does nothing: its requests are dropped)
            self.with_net(|net, world| net.sonar_tick(world));
            // (audit 1115 #8: the tier-up and conquest titles of this dimension's villages)
            self.with_net(|net, world| net.vox_flush_titles(world));
            self.with_net(|net, world| net.swap_to(world, 0));
        }
        connection(self);
        self.with_net(|net, world| {
            // (ConnectionListener's handler list: a player disconnected on the way leaves the list, the rest go on)
            // (the connection listener's handlers are in the order the connections were made: a respawned player moves
            // to the end of the player list, not of this one)
            let mut conns: Vec<u32> = net.players.iter().map(|p| p.conn).collect();
            conns.sort_unstable();
            for conn in conns {
                if let Some(i) = net.players.iter().position(|p| p.conn == conn) {
                    // (a player's handler works in its dimension's world, and may carry the player to the other one)
                    let dim = net.players[i].dim;
                    net.enter_dim(world, dim);
                    net.handler_tick(world, i);
                    // (CUSTOM-ART: a Custom Disc that plays near the player and it was not told of; nothing while none plays)
                    if let Some(i) = net.players.iter().position(|p| p.conn == conn) {
                        net.disc_join(world, i);
                    }
                    // (VOICE: where the player's head is after its tick; nothing with voice off)
                    if net.voice.is_some() {
                        net.voice_sample(world, conn);
                    }
                }
            }
            net.voice_publish();
            net.art_tick();
            net.enter_dim(world, 0);
            // (ART-MANAGE M5: a few loaded chunks of a running `art scan`; nothing without one)
            net.art_scan_tick(world);
            net.player_manager_tick();
            #[cfg(feature = "perf-layer")]
            net.resolve_deferred();
            net.memo_tick();
        });
        // `DedicatedServer.tickWorlds` ends with `runPendingCommands`: after `MinecraftServer.tickWorlds` (the worlds, the
        // connections' ticks, the player manager's)
        let lines = std::mem::take(&mut self.net().pending_console);
        let t = self.net().ticks;
        for line in lines {
            console::run(self, &line, t);
        }
        // (SRV-RD: the far ring's brake follows the work of the tick)
        let net = self.net();
        if net.far_max > 0 {
            net.far_brake.tick(started.elapsed().as_secs_f32() * 1000.0);
        }
    }
}

/// Whether a player name can be a file name under `players/`: no path separator, drive colon or Windows-reserved character (the world's
/// own files stay out of reach of a name like `../level`). Anything else the original accepts (accents, a NUL ...) stays valid. Logins
/// refuse the other names; this guards the save and load themselves.
pub(crate) fn path_safe(name: &str) -> bool {
    !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
}
